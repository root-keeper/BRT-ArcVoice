// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Decoupled headless engine coordinator connecting ASR backends, audio capture, VAD,
//! replacement dictionary, clipboard/uinput output, and in-memory transcript history.

use crate::asr::gigaam_backend::GigaAmOpenVinoBackend;
use crate::asr::gpu_worker::{GpuWorkerBackend, resolve_worker_exe};
use crate::asr::openvino_rt::{
    OpenVinoRuntimePaths, select_runtime, run_precompile_subprocess,
};
use crate::asr::tinyasr_backend::TinyAsrBackend;
use crate::asr::whisper_backend::WhisperOpenVinoBackend;
use crate::asr::{AsrBackend, ExecutionDevice, ModelKind, StreamEvent, TranscribeRequest, capabilities_for};
use crate::audio::capture::{AudioCaptureHandle, PipeWireCapture, compute_rms};
use crate::audio::chimes::{ChimeKind, ChimePlayer};
use crate::audio::file_decode::decode_audio_file;
use crate::audio::vad::{DEFAULT_VAD_THRESHOLD, SileroVad};
use crate::config::{AppConfig, PasteMode, TranscriptionMode, XdgPaths};
use crate::history::{TranscriptEntry, TranscriptHistory};
use crate::postprocess::dictionary::{Dictionary, format_output};
use crate::store::{
    self, SnapshotManifest, gigaam_v3_manifest, whisper_turbo_manifest, whisper_v3_manifest,
};
use crate::wayland::clipboard::{
    ClipboardSnapshot, DEFAULT_MAX_CLIPBOARD_BYTES, copy_text, restore_clipboard, save_clipboard,
};
use crate::wayland::uinput::VirtualKeyboard;
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Local availability status of a model on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelAvailability {
    pub id: String,
    pub kind: ModelKind,
    pub installed: bool,
    pub resolved_dir: Option<PathBuf>,
    pub needs_openvino: bool,
    pub is_managed: bool,
}

/// One controller-owned view of usable files and runtime availability.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelInventory {
    pub models: Vec<ModelAvailability>,
    pub runtime: Option<OpenVinoRuntimePaths>,
    pub stale_runtime: bool,
    pub shared_vad: Option<PathBuf>,
}

impl ModelInventory {
    pub fn scan(cfg: &AppConfig, xdg: &XdgPaths) -> Self {
        let selection = select_runtime(cfg, xdg);
        Self {
            models: list_model_availability(cfg, xdg),
            runtime: selection.runtime,
            stale_runtime: selection.stale_preference,
            shared_vad: find_shared_vad_path(cfg, xdg),
        }
    }

    pub fn runnable(&self) -> impl Iterator<Item = &ModelAvailability> {
        self.models.iter().filter(|m| m.installed && (!m.needs_openvino || self.runtime.is_some()))
    }

    fn location(&self, kind: &ModelKind) -> Option<&Path> {
        self.runnable().find(|m| m.kind == *kind)?.resolved_dir.as_deref()
    }
}

/// Reason why the controller automatically fell back from the configured model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FallbackNotice {
    OpenVinoMissingCpuFallback { requested: String, active: String },
    OpenVinoMissingNoTinyAsr { requested: String },
    ModelMissingFallback { requested: String, active: String },
    GpuRuntimeErrorCpuFallback {
        failed_model: String,
        active: String,
        reason: String,
    },
    NoModelInstalled,
}

/// Result of resolving which model and runtime should be loaded at startup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupPlan {
    pub model_to_load: Option<ModelKind>,
    pub runtime: Option<OpenVinoRuntimePaths>,
    pub fallback_notice: Option<FallbackNotice>,
}

/// High-level state reported to the UI, HUD, and system tray.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineState {
    Idle,
    LoadingModel(String),
    Ready { model_id: String, device: String },
    Standby { model_id: String, device: String },
    Recording { model_id: String, mode: TranscriptionMode },
    Transcribing { model_id: String },
    NoModel,
    Error(String),
}

impl EngineState {
    pub fn is_recording(&self) -> bool {
        matches!(self, Self::Recording { .. })
    }

    pub fn is_busy(&self) -> bool {
        matches!(self, Self::LoadingModel(_) | Self::Transcribing { .. })
    }

    pub fn ipc_status(&self) -> String {
        match self {
            Self::Idle => "idle".to_string(),
            Self::LoadingModel(m) => format!("loading:{m}"),
            Self::Ready { model_id, device } => format!("ready:{model_id}:{device}"),
            Self::Standby { model_id, device } => format!("standby:{model_id}:{device}"),
            Self::Recording { model_id, .. } => format!("recording:{model_id}"),
            Self::Transcribing { model_id } => format!("transcribing:{model_id}"),
            Self::NoModel => "no_model".to_string(),
            Self::Error(msg) => format!("error:{msg}"),
        }
    }
}

/// Events emitted by the controller thread to UI, HUD, and tray observers.
#[derive(Clone, Debug)]
pub enum ControllerEvent {
    InventoryUpdated(ModelInventory),
    StateChanged(EngineState),
    RecordingTick { elapsed_sec: f32, rms: f32 },
    PartialText(String),
    TranscriptCompleted(TranscriptEntry),
    HistoryCleared,
    ModelLanguages(Vec<String>),
    FallbackNotice(FallbackNotice),
    UinputUnavailable,
    Error(String),
    ShowWindow,
    QuitRequested,
}

/// Commands accepted by the controller worker thread.
#[derive(Clone, Debug)]
pub enum ControllerCommand {
    Toggle,
    Start,
    Stop,
    Cancel,
    TranscribeFile(PathBuf),
    SwitchModel(String),
    UpdateConfig(AppConfig),
    UpdateDictionary(Dictionary),
    ClearHistory,
    RefreshModels,
    ShowWindow,
    Quit,
}

/// Abstraction over clipboard save/copy/restore and `/dev/uinput` paste for deterministic testing.
pub trait OutputSink: Send {
    fn save_clipboard(&mut self) -> Option<ClipboardSnapshot>;
    fn copy_text(&mut self, text: &str) -> Result<()>;
    fn restore_clipboard(&mut self, snapshot: &ClipboardSnapshot) -> Result<()>;
    /// Returns `Ok(true)` if paste keys were injected, `Ok(false)` if unavailable (copy-only fallback).
    fn send_paste(&mut self, with_shift: bool) -> Result<bool>;
}

/// Smoke sessions must never register a keyboard or touch the clipboard.
pub struct DisabledOutputSink;

impl OutputSink for DisabledOutputSink {
    fn save_clipboard(&mut self) -> Option<ClipboardSnapshot> { None }
    fn copy_text(&mut self, _: &str) -> Result<()> { Ok(()) }
    fn restore_clipboard(&mut self, _: &ClipboardSnapshot) -> Result<()> { Ok(()) }
    fn send_paste(&mut self, _: bool) -> Result<bool> { Ok(false) }
}

/// Production Wayland output sink backed by `wl-copy`, `wl-paste`, and `/dev/uinput`.
pub struct WaylandOutputSink {
    uinput: Option<VirtualKeyboard>,
    uinput_initialized: bool,
}

impl Default for WaylandOutputSink {
    fn default() -> Self {
        Self::new()
    }
}

impl WaylandOutputSink {
    pub fn new() -> Self {
        let mut sink = Self {
            uinput: None,
            uinput_initialized: false,
        };
        // Eagerly register /dev/uinput at startup (matching v3) so kwin_wayland / libinput
        // already tracks the virtual keyboard before the very first Ctrl+V paste.
        let _ = sink.ensure_uinput();
        sink
    }

    fn ensure_uinput(&mut self) -> Option<&mut VirtualKeyboard> {
        if !self.uinput_initialized {
            self.uinput_initialized = true;
            match VirtualKeyboard::try_open() {
                Ok(kb) => self.uinput = kb,
                Err(err) => {
                    log::warn!("uinput init error: {err}");
                    self.uinput = None;
                }
            }
        }
        self.uinput.as_mut()
    }
}

impl OutputSink for WaylandOutputSink {
    fn save_clipboard(&mut self) -> Option<ClipboardSnapshot> {
        save_clipboard(DEFAULT_MAX_CLIPBOARD_BYTES)
    }

    fn copy_text(&mut self, text: &str) -> Result<()> {
        copy_text(text)
    }

    fn restore_clipboard(&mut self, snapshot: &ClipboardSnapshot) -> Result<()> {
        restore_clipboard(snapshot)
    }

    fn send_paste(&mut self, with_shift: bool) -> Result<bool> {
        let Some(kb) = self.ensure_uinput() else {
            return Ok(false);
        };
        kb.send_paste(with_shift)?;
        Ok(true)
    }
}

/// Factory hook for creating ASR backends (injectable for offline regression tests).
pub type BackendFactory = Box<
    dyn Fn(&ModelKind, &AppConfig, &XdgPaths, Option<&OpenVinoRuntimePaths>) -> Result<Box<dyn AsrBackend>>
        + Send
        + Sync,
>;

/// Factory hook for creating audio capture sessions (injectable for offline & E2E streaming tests).
pub type CaptureFactory = Box<
    dyn Fn(Option<&str>, Box<dyn FnMut(&[f32]) + Send>) -> Result<Box<dyn AudioCaptureHandle>>
        + Send
        + Sync,
>;

/// Default production capture factory backed by PipeWire `pw-record`.
pub fn default_capture_factory() -> CaptureFactory {
    Box::new(|target, mut on_chunk| {
        let cap = PipeWireCapture::start(target, move |chunk| on_chunk(chunk))?;
        Ok(Box::new(cap))
    })
}

/// Check whether `kind` requires the OpenVINO GPU runtime.
pub fn model_needs_openvino(kind: &ModelKind) -> bool {
    matches!(
        kind,
        ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3 | ModelKind::GigaAmV3E2eRnnt
    )
}

/// Return the pinned snapshot manifest for a GPU model (if any).
pub fn manifest_for_model(kind: &ModelKind) -> Option<SnapshotManifest> {
    match kind {
        ModelKind::WhisperLargeV3Turbo => Some(whisper_turbo_manifest()),
        ModelKind::WhisperLargeV3 => Some(whisper_v3_manifest()),
        ModelKind::GigaAmV3E2eRnnt => Some(gigaam_v3_manifest()),
        ModelKind::TinyAsr { .. } => None,
    }
}

/// Check whether `dir` looks like a valid model folder for `kind`.
pub fn is_valid_model_dir(kind: &ModelKind, dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    match kind {
        ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3 => {
            dir.join("config.json").is_file() && dir.join("openvino_encoder_model.xml").is_file()
        }
        ModelKind::GigaAmV3E2eRnnt => {
            dir.join("v3_e2e_rnnt_encoder.xml").is_file()
                && dir.join("v3_e2e_rnnt_decoder.xml").is_file()
                && dir.join("v3_e2e_rnnt_joint.xml").is_file()
                && dir.join("tokenizer.model").is_file()
        }
        ModelKind::TinyAsr { pack_id } => {
            dir.join(format!("{pack_id}.tzf")).is_file() && dir.join("silero_vad.onnx").is_file()
        }
    }
}

/// Return the active base directory used for storing and downloading models.
pub fn effective_models_dir(cfg: &AppConfig, xdg: &XdgPaths) -> PathBuf {
    cfg.custom_models_dir
        .clone()
        .unwrap_or_else(|| xdg.models_dir.clone())
}

/// Resolve the local directory for `kind` checking custom overrides, managed snapshots, and flat folders.
pub fn resolve_model_dir(kind: &ModelKind, cfg: &AppConfig, xdg: &XdgPaths) -> Option<PathBuf> {
    let id = kind.id();
    if let Some(custom) = cfg.custom_model_paths.get(&id) {
        if is_valid_model_dir(kind, custom) {
            return Some(custom.clone());
        }
    }

    let models_root = effective_models_dir(cfg, xdg);
    match kind {
        ModelKind::TinyAsr { pack_id } => {
            if let Some(custom) = cfg.custom_model_paths.get("tinyasr") {
                if is_valid_model_dir(kind, custom) {
                    return Some(custom.clone());
                }
            }
            let flat = models_root.join("tinyasr");
            if is_valid_model_dir(kind, &flat) {
                return Some(flat);
            }
            if is_valid_model_dir(kind, &models_root) {
                return Some(models_root);
            }
            if models_root != xdg.models_dir {
                let xdg_flat = xdg.models_dir.join("tinyasr");
                if is_valid_model_dir(kind, &xdg_flat) {
                    return Some(xdg_flat);
                }
            }
            let _ = pack_id;
            None
        }
        ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3 | ModelKind::GigaAmV3E2eRnnt => {
            if let Some(manifest) = manifest_for_model(kind) {
                let managed = store::managed_dir(&models_root, &manifest);
                if store::is_owned(&models_root, &manifest) && is_valid_model_dir(kind, &managed) {
                    return Some(managed);
                }
                if models_root != xdg.models_dir {
                    let xdg_managed = store::managed_dir(&xdg.models_dir, &manifest);
                    if store::is_owned(&xdg.models_dir, &manifest)
                        && is_valid_model_dir(kind, &xdg_managed)
                    {
                        return Some(xdg_managed);
                    }
                }
            }
            let flat_name = match kind {
                ModelKind::WhisperLargeV3Turbo => "whisper-large-v3-turbo-fp16-ov",
                ModelKind::WhisperLargeV3 => "whisper-large-v3-fp16-ov",
                ModelKind::GigaAmV3E2eRnnt => "gigaam-v3-e2e-rnnt-ov",
                ModelKind::TinyAsr { .. } => unreachable!(),
            };
            let flat = models_root.join(flat_name);
            if is_valid_model_dir(kind, &flat) {
                return Some(flat);
            }
            if models_root != xdg.models_dir {
                let xdg_flat = xdg.models_dir.join(flat_name);
                if is_valid_model_dir(kind, &xdg_flat) {
                    return Some(xdg_flat);
                }
            }
            None
        }
    }
}

/// Discover installed TinyASR `.tzf` language packs inside the configured TinyASR directory.
pub fn list_installed_tinyasr_packs(cfg: &AppConfig, xdg: &XdgPaths) -> Vec<String> {
    let models_root = effective_models_dir(cfg, xdg);
    let mut dirs = Vec::new();
    if let Some(custom) = cfg.custom_model_paths.get("tinyasr") {
        dirs.push(custom.clone());
    }
    dirs.push(models_root.join("tinyasr"));
    dirs.push(models_root.clone());
    if models_root != xdg.models_dir {
        dirs.push(xdg.models_dir.join("tinyasr"));
        dirs.push(xdg.models_dir.clone());
    }

    let mut packs = Vec::new();
    for dir in dirs {
        if !dir.join("silero_vad.onnx").is_file() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("tzf") && path.is_file() {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    if !packs.iter().any(|p: &String| p == stem) {
                        packs.push(stem.to_string());
                    }
                }
            }
        }
    }
    packs.sort();
    packs
}

/// Return local availability metadata for all built-in GPU models plus installed TinyASR packs.
pub fn list_model_availability(cfg: &AppConfig, xdg: &XdgPaths) -> Vec<ModelAvailability> {
    let models_root = effective_models_dir(cfg, xdg);
    let mut out = Vec::new();
    for kind in [
        ModelKind::WhisperLargeV3Turbo,
        ModelKind::WhisperLargeV3,
        ModelKind::GigaAmV3E2eRnnt,
    ] {
        let resolved_dir = resolve_model_dir(&kind, cfg, xdg);
        let is_managed = manifest_for_model(&kind).is_some_and(|m| {
            store::is_owned(&models_root, &m) || store::is_owned(&xdg.models_dir, &m)
        });
        out.push(ModelAvailability {
            id: kind.id(),
            installed: resolved_dir.is_some(),
            resolved_dir,
            needs_openvino: true,
            is_managed,
            kind,
        });
    }

    let packs = list_installed_tinyasr_packs(cfg, xdg);
    if packs.is_empty() {
        let kind = ModelKind::TinyAsr {
            pack_id: "en-ru-uk".to_string(),
        };
        out.push(ModelAvailability {
            id: kind.id(),
            kind,
            installed: false,
            resolved_dir: None,
            needs_openvino: false,
            is_managed: false,
        });
    } else {
        for pack_id in packs {
            let kind = ModelKind::TinyAsr { pack_id };
            let resolved_dir = resolve_model_dir(&kind, cfg, xdg);
            out.push(ModelAvailability {
                id: kind.id(),
                installed: resolved_dir.is_some(),
                resolved_dir,
                needs_openvino: false,
                is_managed: false,
                kind,
            });
        }
    }
    out
}

/// Determine the effective transcription mode for `kind` respecting per-model live support and opt-in toggles.
pub fn effective_transcription_mode(kind: &ModelKind, cfg: &AppConfig) -> TranscriptionMode {
    if cfg.transcription_mode == TranscriptionMode::Batch {
        return TranscriptionMode::Batch;
    }
    match kind {
        ModelKind::TinyAsr { .. } => TranscriptionMode::RealTime,
        ModelKind::WhisperLargeV3Turbo if cfg.whisper_live_experimental => {
            TranscriptionMode::RealTime
        }
        ModelKind::GigaAmV3E2eRnnt if cfg.gigaam_live_experimental => TranscriptionMode::RealTime,
        _ => TranscriptionMode::Batch,
    }
}

/// Resolve the initial startup model and OpenVINO runtime, falling back gracefully to TinyASR CPU
/// when OpenVINO is missing or the configured model is absent.
pub fn resolve_startup_plan(cfg: &AppConfig, xdg: &XdgPaths) -> StartupPlan {
    let runtime = select_runtime(cfg, xdg).runtime;
    let requested = ModelKind::from_id(&cfg.active_model).unwrap_or(ModelKind::TinyAsr {
        pack_id: "en-ru-uk".to_string(),
    });
    let tiny_packs = list_installed_tinyasr_packs(cfg, xdg);
    let first_tiny = tiny_packs
        .first()
        .map(|p| ModelKind::TinyAsr { pack_id: p.clone() });

    if model_needs_openvino(&requested) {
        if runtime.is_none() {
            let fallback_notice = match &first_tiny {
                Some(tiny) => FallbackNotice::OpenVinoMissingCpuFallback {
                    requested: requested.id(),
                    active: tiny.id(),
                },
                None => FallbackNotice::OpenVinoMissingNoTinyAsr {
                    requested: requested.id(),
                },
            };
            return StartupPlan {
                model_to_load: first_tiny,
                runtime: None,
                fallback_notice: Some(fallback_notice),
            };
        }

        if resolve_model_dir(&requested, cfg, xdg).is_some() {
            return StartupPlan {
                model_to_load: Some(requested),
                runtime,
                fallback_notice: None,
            };
        }
    } else if resolve_model_dir(&requested, cfg, xdg).is_some() {
        return StartupPlan {
            model_to_load: Some(requested),
            runtime,
            fallback_notice: None,
        };
    }

    // Fallback order: Whisper Turbo (if runtime ready) -> GigaAM-v3 (if runtime ready) -> any TinyASR pack.
    if runtime.is_some() {
        for cand in [
            ModelKind::WhisperLargeV3Turbo,
            ModelKind::GigaAmV3E2eRnnt,
            ModelKind::WhisperLargeV3,
        ] {
            if resolve_model_dir(&cand, cfg, xdg).is_some() {
                return StartupPlan {
                    model_to_load: Some(cand.clone()),
                    runtime,
                    fallback_notice: Some(FallbackNotice::ModelMissingFallback {
                        requested: requested.id(),
                        active: cand.id(),
                    }),
                };
            }
        }
    }

    if let Some(tiny) = first_tiny {
        return StartupPlan {
            model_to_load: Some(tiny.clone()),
            runtime,
            fallback_notice: Some(FallbackNotice::ModelMissingFallback {
                requested: requested.id(),
                active: tiny.id(),
            }),
        };
    }

    StartupPlan {
        model_to_load: None,
        runtime,
        fallback_notice: Some(FallbackNotice::NoModelInstalled),
    }
}

fn find_shared_vad_path(cfg: &AppConfig, xdg: &XdgPaths) -> Option<PathBuf> {
    let models_root = effective_models_dir(cfg, xdg);
    resolve_model_dir(
        &ModelKind::TinyAsr {
            pack_id: "en-ru-uk".to_string(),
        },
        cfg,
        xdg,
    )
    .or_else(|| {
        let p = models_root.join("tinyasr");
        p.join("silero_vad.onnx").is_file().then_some(p)
    })
    .or_else(|| {
        let p = xdg.models_dir.join("tinyasr");
        p.join("silero_vad.onnx").is_file().then_some(p)
    })
    .map(|d| d.join("silero_vad.onnx"))
    .filter(|p| p.is_file())
}

fn load_shared_vad(cfg: &AppConfig, xdg: &XdgPaths) -> Option<Arc<SileroVad>> {
    find_shared_vad_path(cfg, xdg).and_then(|p| SileroVad::from_file(&p).ok().map(Arc::new))
}

/// Default production backend loader supporting TinyASR, Whisper OpenVINO, and GigaAM-v3 OpenVINO.
///
/// GPU models run inside an isolated `--gpu-worker` subprocess when available so unloading or
/// switching models reclaims 100% of GPU VRAM (`0.0 MiB`).
pub fn default_backend_factory() -> BackendFactory {
    Box::new(|kind, cfg, xdg, runtime| {
        let model_dir = resolve_model_dir(kind, cfg, xdg)
            .with_context(|| format!("model directory not found for {}", kind.id()))?;

        match kind {
            ModelKind::TinyAsr { pack_id } => {
                let tzf = model_dir.join(format!("{pack_id}.tzf"));
                let vad = model_dir.join("silero_vad.onnx");
                let lid = model_dir.join("tinylid.bin");
                let para = model_dir.join("tinypar.tpar");
                let backend = TinyAsrBackend::load(
                    pack_id.clone(),
                    &tzf,
                    &vad,
                    lid.is_file().then_some(lid.as_path()),
                    para.is_file().then_some(para.as_path()),
                    4,
                )?;
                Ok(Box::new(backend))
            }
            ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3 => {
                let rt = runtime.context("OpenVINO runtime not installed")?;
                let cache_dir = xdg.model_ov_cache(&kind.id());
                ensure_precompiled_if_cold(&kind.id(), &model_dir, &cache_dir, &rt.root);
                let vad_path = find_shared_vad_path(cfg, xdg);
                if let Some(exe) = resolve_worker_exe() {
                    let worker = GpuWorkerBackend::spawn(
                        &exe,
                        kind.clone(),
                        &model_dir,
                        &cache_dir,
                        &rt.root,
                        vad_path.as_deref(),
                    )?;
                    return Ok(Box::new(worker));
                }
                let vad = vad_path.and_then(|p| SileroVad::from_file(&p).ok().map(Arc::new));
                let backend =
                    WhisperOpenVinoBackend::load(kind.clone(), &model_dir, &cache_dir, rt)?
                        .with_vad(vad);
                Ok(Box::new(backend))
            }
            ModelKind::GigaAmV3E2eRnnt => {
                let rt = runtime.context("OpenVINO runtime not installed")?;
                let cache_dir = xdg.model_ov_cache(&kind.id());
                ensure_precompiled_if_cold(&kind.id(), &model_dir, &cache_dir, &rt.root);
                let vad_path = find_shared_vad_path(cfg, xdg);
                if let Some(exe) = resolve_worker_exe() {
                    let worker = GpuWorkerBackend::spawn(
                        &exe,
                        kind.clone(),
                        &model_dir,
                        &cache_dir,
                        &rt.root,
                        vad_path.as_deref(),
                    )?;
                    return Ok(Box::new(worker));
                }
                let vad = vad_path.and_then(|p| SileroVad::from_file(&p).ok().map(Arc::new));
                let backend = GigaAmOpenVinoBackend::load(&model_dir, &cache_dir, vad, rt)?;
                Ok(Box::new(backend))
            }
        }
    })
}

fn cache_has_blobs(cache_dir: &Path) -> bool {
    fs::read_dir(cache_dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext == "blob")
        })
    })
}

fn ensure_precompiled_if_cold(
    model_id: &str,
    model_dir: &Path,
    cache_dir: &Path,
    runtime_dir: &Path,
) {
    if cache_has_blobs(cache_dir) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // Only invoke --precompile when running the actual arc-voice binary (skip inside unit test runners).
    let is_arc_voice_bin = exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "arc-voice");
    if !is_arc_voice_bin {
        return;
    }
    log::info!("cold GPU shader cache for {model_id}; running isolated --precompile subprocess");
    if let Err(err) = run_precompile_subprocess(&exe, model_id, model_dir, cache_dir, runtime_dir) {
        log::warn!("--precompile subprocess failed for {model_id}: {err:#}; continuing in-process");
    }
}

/// Shared read-only snapshot used by IPC `--status` and tray queries without blocking the worker.
#[derive(Clone, Debug)]
pub struct SharedStatus {
    pub state: EngineState,
    pub active_model: String,
    pub history_len: usize,
}

/// Handle to the background ArcVoice engine controller thread.
pub struct Controller {
    cmd_tx: Sender<ControllerCommand>,
    shared: Arc<Mutex<SharedStatus>>,
    worker: Option<JoinHandle<()>>,
}

/// Default delay before terminating a retired GPU worker after switching to CPU TinyASR.
pub const DEFAULT_GPU_RETIRE_GRACE: Duration = Duration::from_secs(12);

impl Controller {
    /// Spawn a controller thread with the default production backend factory and Wayland output sink.
    pub fn spawn<F>(
        xdg: XdgPaths,
        cfg: AppConfig,
        dict: Dictionary,
        on_event: F,
    ) -> Self
    where
        F: Fn(ControllerEvent) + Send + Sync + 'static,
    {
        Self::spawn_with_hooks(
            xdg,
            cfg,
            dict,
            default_backend_factory(),
            Box::new(WaylandOutputSink::new()),
            true,
            on_event,
        )
    }

    /// Spawn a controller thread with injectable backend factory and output sink (for offline tests).
    pub fn spawn_with_hooks<F>(
        xdg: XdgPaths,
        cfg: AppConfig,
        dict: Dictionary,
        backend_factory: BackendFactory,
        output_sink: Box<dyn OutputSink>,
        enable_chimes: bool,
        on_event: F,
    ) -> Self
    where
        F: Fn(ControllerEvent) + Send + Sync + 'static,
    {
        Self::spawn_with_all_hooks(
            xdg,
            cfg,
            dict,
            backend_factory,
            output_sink,
            default_capture_factory(),
            enable_chimes,
            None,
            on_event,
        )
    }

    /// Spawn a controller thread with full testability hooks (backend, output sink, capture, idle timeout).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_with_all_hooks<F>(
        xdg: XdgPaths,
        cfg: AppConfig,
        dict: Dictionary,
        backend_factory: BackendFactory,
        output_sink: Box<dyn OutputSink>,
        capture_factory: CaptureFactory,
        enable_chimes: bool,
        idle_timeout_override: Option<Duration>,
        on_event: F,
    ) -> Self
    where
        F: Fn(ControllerEvent) + Send + Sync + 'static,
    {
        Self::spawn_with_timing_hooks(
            xdg,
            cfg,
            dict,
            backend_factory,
            output_sink,
            capture_factory,
            enable_chimes,
            idle_timeout_override,
            None,
            on_event,
        )
    }

    /// Spawn a controller thread with explicit idle and GPU retirement grace overrides for testing.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_with_timing_hooks<F>(
        xdg: XdgPaths,
        cfg: AppConfig,
        dict: Dictionary,
        backend_factory: BackendFactory,
        output_sink: Box<dyn OutputSink>,
        capture_factory: CaptureFactory,
        enable_chimes: bool,
        idle_timeout_override: Option<Duration>,
        gpu_retire_grace_override: Option<Duration>,
        on_event: F,
    ) -> Self
    where
        F: Fn(ControllerEvent) + Send + Sync + 'static,
    {
        let (cmd_tx, cmd_rx) = mpsc::channel::<ControllerCommand>();
        let shared = Arc::new(Mutex::new(SharedStatus {
            state: EngineState::Idle,
            active_model: cfg.active_model.clone(),
            history_len: 0,
        }));
        let shared_thr = Arc::clone(&shared);
        let cmd_tx_self = cmd_tx.clone();
        let on_event = Arc::new(on_event);
        let backend_factory: Arc<
            dyn Fn(&ModelKind, &AppConfig, &XdgPaths, Option<&OpenVinoRuntimePaths>) -> Result<Box<dyn AsrBackend>>
                + Send
                + Sync,
        > = Arc::from(backend_factory);

        let worker = thread::Builder::new()
            .name("arcvoice-controller".to_string())
            .spawn(move || {
                let mut runner = Worker {
                    xdg,
                    cfg,
                    dict,
                    backend_factory,
                    capture_factory,
                    output_sink: Some(output_sink),
                    chimes: ChimePlayer::new(!enable_chimes),
                    history: TranscriptHistory::default(),
                    backend: None,
                    retired_gpu: None,
                    standby_cpu: None,
                    inventory: ModelInventory::default(),
                    refresh_pending: false,
                    runtime: None,
                    state: EngineState::Idle,
                    shared: shared_thr,
                    on_event,
                    self_tx: cmd_tx_self,
                    active_capture: None,
                    standby_model: None,
                    pending_load: None,
                    last_activity: Instant::now(),
                    idle_timeout_override,
                    gpu_retire_grace: gpu_retire_grace_override.unwrap_or(DEFAULT_GPU_RETIRE_GRACE),
                    uinput_warned: false,
                    vad: None,
                };
                runner.chimes.set_muted(!enable_chimes || runner.cfg.chimes_muted);
                runner.initialize();
                runner.event_loop(cmd_rx);
            })
            .expect("spawn arcvoice-controller thread");

        Self {
            cmd_tx,
            shared,
            worker: Some(worker),
        }
    }

    pub fn send(&self, cmd: ControllerCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn status(&self) -> SharedStatus {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn shutdown(&mut self) {
        let _ = self.cmd_tx.send(ControllerCommand::Quit);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Pure helper: format transcribed text using dictionary + trailing space, push to history, and emit output.
pub fn deliver_transcript(
    model_id: &str,
    raw_text: &str,
    duration_sec: f32,
    elapsed_sec: f32,
    dict: &Dictionary,
    cfg: &AppConfig,
    history: &mut TranscriptHistory,
    sink: &mut dyn OutputSink,
    auto_paste: bool,
) -> Result<(Option<TranscriptEntry>, bool)> {
    let formatted = format_output(raw_text, dict, cfg.trailing_space);
    if formatted.trim().is_empty() {
        return Ok((None, true));
    }

    let entry = history.push(model_id, &formatted, duration_sec, elapsed_sec);

    let mut paste_ok = true;
    let should_paste = auto_paste && cfg.paste_mode != PasteMode::CopyOnly;
    let saved = if should_paste && cfg.preserve_clipboard {
        sink.save_clipboard()
    } else {
        None
    };

    sink.copy_text(&formatted)?;
    if should_paste {
        // Give the Wayland compositor time to propagate the new clipboard selection before Ctrl+V.
        thread::sleep(Duration::from_millis(70));
        let with_shift = cfg.paste_mode == PasteMode::CtrlShiftV;
        match sink.send_paste(with_shift) {
            Ok(true) => {
                log::info!(
                    "auto-paste sent ({})",
                    if with_shift { "Ctrl+Shift+V" } else { "Ctrl+V" }
                );
                if let Some(snap) = saved {
                    thread::sleep(Duration::from_millis(300));
                    let _ = sink.restore_clipboard(&snap);
                }
            }
            Ok(false) => {
                log::info!("auto-paste unavailable (/dev/uinput missing); text left in clipboard");
                paste_ok = false;
            }
            Err(err) => {
                log::warn!("paste failed: {err}; text remains in clipboard");
                paste_ok = false;
            }
        }
    }

    Ok((entry, paste_ok))
}

struct LiveStreamOutcome {
    commits: Vec<String>,
    paste_ok: bool,
    elapsed_sec: f32,
    error: Option<String>,
    cancelled: bool,
}

struct LiveStreamHandle {
    cancelled: Arc<AtomicBool>,
    join: JoinHandle<(Option<Box<dyn AsrBackend>>, Box<dyn OutputSink>, LiveStreamOutcome)>,
}

struct PendingModelLoad {
    model_id: String,
    kind: ModelKind,
    handle: JoinHandle<Result<Box<dyn AsrBackend>>>,
}

struct ActiveCapture {
    capture: Box<dyn AudioCaptureHandle>,
    started: Instant,
    model_id: String,
    live_stream: Option<LiveStreamHandle>,
}

struct Worker {
    xdg: XdgPaths,
    cfg: AppConfig,
    dict: Dictionary,
    backend_factory: Arc<
        dyn Fn(&ModelKind, &AppConfig, &XdgPaths, Option<&OpenVinoRuntimePaths>) -> Result<Box<dyn AsrBackend>>
            + Send
            + Sync,
    >,
    capture_factory: CaptureFactory,
    output_sink: Option<Box<dyn OutputSink>>,
    chimes: ChimePlayer,
    history: TranscriptHistory,
    backend: Option<Box<dyn AsrBackend>>,
    /// Retired GPU worker retained for `gpu_retire_grace` after switching to CPU TinyASR.
    retired_gpu: Option<(Box<dyn AsrBackend>, Instant)>,
    /// Optional preloaded TinyASR CPU backend for instant fallback on GPU errors.
    standby_cpu: Option<Box<dyn AsrBackend>>,
    inventory: ModelInventory,
    refresh_pending: bool,
    runtime: Option<OpenVinoRuntimePaths>,
    state: EngineState,
    shared: Arc<Mutex<SharedStatus>>,
    on_event: Arc<dyn Fn(ControllerEvent) + Send + Sync>,
    self_tx: Sender<ControllerCommand>,
    active_capture: Option<ActiveCapture>,
    standby_model: Option<ModelKind>,
    pending_load: Option<PendingModelLoad>,
    last_activity: Instant,
    idle_timeout_override: Option<Duration>,
    gpu_retire_grace: Duration,
    uinput_warned: bool,
    vad: Option<Arc<SileroVad>>,
}

impl Worker {
    fn emit(&self, ev: ControllerEvent) {
        (self.on_event)(ev);
    }

    fn set_state(&mut self, next: EngineState) {
        self.state = next.clone();
        if let Ok(mut st) = self.shared.lock() {
            st.state = next.clone();
            st.active_model = self.cfg.active_model.clone();
            st.history_len = self.history.len();
        }
        log::info!("Engine state: {}", match &next {
            EngineState::Error(_) => "error".to_string(),
            _ => next.ipc_status(),
        });
        self.emit(ControllerEvent::StateChanged(next));
    }

    fn load_vad_if_present(&mut self) {
        if self.vad.is_some() {
            return;
        }
        self.vad = load_shared_vad(&self.cfg, &self.xdg);
    }

    fn initialize(&mut self) {
        self.refresh_models();
    }

    fn refresh_models(&mut self) {
        if self.active_capture.is_some() || self.pending_load.is_some() {
            self.refresh_pending = true;
            return;
        }
        self.refresh_pending = false;
        let next = ModelInventory::scan(&self.cfg, &self.xdg);
        let runtime_changed = next.runtime != self.inventory.runtime;
        let vad_changed = next.shared_vad != self.inventory.shared_vad;
        let current = self.backend.as_ref().map(|b| b.kind()).or_else(|| self.standby_model.clone());
        let reload = current.as_ref().is_none_or(|kind| {
            next.location(kind).is_none()
                || next.location(kind) != self.inventory.location(kind)
                || (model_needs_openvino(kind) && (runtime_changed || vad_changed))
        });
        if runtime_changed || vad_changed || next.models != self.inventory.models {
            self.retired_gpu = None;
            self.standby_cpu = None;
        }
        if vad_changed {
            self.vad = None;
        }
        self.runtime = next.runtime.clone();
        log::info!("Inventory refresh: runtime={} runnable={} reload={reload}",
            self.runtime.is_some(), next.runnable().count());
        self.inventory = next;
        self.emit(ControllerEvent::InventoryUpdated(self.inventory.clone()));
        self.load_vad_if_present();
        if !reload {
            self.sync_standby_cpu();
            return;
        }
        self.backend = None;
        self.standby_model = None;
        let plan = resolve_startup_plan(&self.cfg, &self.xdg);
        self.runtime = plan.runtime.clone();
        if let Some(notice) = plan.fallback_notice {
            self.emit(ControllerEvent::FallbackNotice(notice));
        }
        if let Some(kind) = plan.model_to_load {
            self.load_model_kind(kind);
        } else {
            self.set_state(EngineState::NoModel);
        }
    }

    fn sync_standby_cpu(&mut self) {
        let active_is_gpu = self
            .backend
            .as_ref()
            .is_some_and(|b| b.capabilities().device == ExecutionDevice::IntelGpu)
            || self
                .standby_model
                .as_ref()
                .is_some_and(|k| model_needs_openvino(k));

        if !self.cfg.keep_tinyasr_preloaded || !active_is_gpu {
            self.standby_cpu = None;
            return;
        }
        if self.standby_cpu.is_some() {
            return;
        }
        let packs = list_installed_tinyasr_packs(&self.cfg, &self.xdg);
        let Some(pack_id) = packs.into_iter().next() else {
            return;
        };
        let kind = ModelKind::TinyAsr { pack_id };
        match (self.backend_factory)(&kind, &self.cfg, &self.xdg, None) {
            Ok(cpu) => {
                log::info!("preloaded hot-standby CPU fallback {}", cpu.kind().id());
                self.standby_cpu = Some(cpu);
            }
            Err(err) => {
                log::warn!("failed to preload TinyASR CPU fallback: {err:#}");
            }
        }
    }

    fn load_model_kind(&mut self, kind: ModelKind) {
        let model_id = kind.id();
        self.standby_model = None;
        self.runtime = select_runtime(&self.cfg, &self.xdg).runtime;
        self.load_vad_if_present();

        // If switching BACK to a retired GPU worker within the grace period, reuse it immediately.
        if let Some((retired, _)) = self.retired_gpu.take() {
            if retired.kind() == kind {
                let device = match retired.capabilities().device {
                    ExecutionDevice::Cpu => "CPU",
                    ExecutionDevice::IntelGpu => "Intel GPU",
                }
                .to_string();
                let langs = retired.supported_languages();
                self.cfg.active_model = model_id.clone();
                self.backend = Some(retired);
                self.last_activity = Instant::now();
                self.emit(ControllerEvent::ModelLanguages(langs));
                self.set_state(EngineState::Ready { model_id, device });
                self.sync_standby_cpu();
                self.chimes.play(ChimeKind::Ready);
                return;
            }
            // Different model: if target is GPU, drop retired immediately so 2 GPU workers never coexist.
            if model_needs_openvino(&kind) {
                log::info!("dropping retired GPU worker {} before loading {model_id}", retired.kind().id());
                drop(retired);
            } else {
                self.retired_gpu = Some((retired, Instant::now()));
            }
        }

        // If switching from GPU -> CPU TinyASR, keep the old GPU worker alive for `gpu_retire_grace`
        // so accidental clicks can return instantaneously without reloading.
        let prev = self.backend.take();
        if let Some(old) = prev {
            if !model_needs_openvino(&kind)
                && old.capabilities().device == ExecutionDevice::IntelGpu
                && !self.gpu_retire_grace.is_zero()
            {
                log::info!(
                    "retiring GPU worker {} for {}s grace period",
                    old.kind().id(),
                    self.gpu_retire_grace.as_secs()
                );
                self.retired_gpu = Some((old, Instant::now()));
            } else {
                drop(old);
            }
        }

        self.set_state(EngineState::LoadingModel(model_id.clone()));

        match (self.backend_factory)(&kind, &self.cfg, &self.xdg, self.runtime.as_ref()) {
            Ok(backend) => {
                let device = match backend.capabilities().device {
                    ExecutionDevice::Cpu => "CPU",
                    ExecutionDevice::IntelGpu => "Intel GPU",
                }
                .to_string();
                let langs = backend.supported_languages();
                self.cfg.active_model = model_id.clone();
                self.backend = Some(backend);
                self.last_activity = Instant::now();
                self.emit(ControllerEvent::ModelLanguages(langs));
                self.set_state(EngineState::Ready { model_id, device });
                self.sync_standby_cpu();
                self.chimes.play(ChimeKind::Ready);
            }
            Err(err) => {
                let msg = format!("Failed to load {model_id}: {err:#}");
                log::error!("{msg}");
                if model_needs_openvino(&kind) {
                    if let Some(cpu) = self.standby_cpu.take() {
                        let cpu_id = cpu.kind().id();
                        let langs = cpu.supported_languages();
                        self.cfg.active_model = cpu_id.clone();
                        self.backend = Some(cpu);
                        self.last_activity = Instant::now();
                        self.emit(ControllerEvent::FallbackNotice(
                            FallbackNotice::GpuRuntimeErrorCpuFallback {
                                failed_model: model_id,
                                active: cpu_id.clone(),
                                reason: msg,
                            },
                        ));
                        self.emit(ControllerEvent::ModelLanguages(langs));
                        self.set_state(EngineState::Ready {
                            model_id: cpu_id,
                            device: "CPU".to_string(),
                        });
                        self.chimes.play(ChimeKind::Ready);
                        return;
                    }
                }
                self.emit(ControllerEvent::Error(msg.clone()));
                self.set_state(EngineState::Error(msg));
                self.chimes.play(ChimeKind::Error);
            }
        }
    }

    fn effective_idle_timeout(&self) -> Option<Duration> {
        if self.active_capture.is_some() || self.pending_load.is_some() {
            return None;
        }
        let backend = self.backend.as_ref()?;
        if backend.capabilities().device != ExecutionDevice::IntelGpu {
            return None;
        }
        let mins = self.cfg.effective_idle_unload_minutes()?;
        Some(
            self.idle_timeout_override
                .unwrap_or_else(|| Duration::from_secs(u64::from(mins) * 60)),
        )
    }

    fn maybe_idle_unload(&mut self) {
        let Some(timeout) = self.effective_idle_timeout() else {
            return;
        };
        if self.last_activity.elapsed() < timeout {
            return;
        }
        let Some(backend) = self.backend.take() else {
            return;
        };
        let kind = backend.kind();
        let model_id = kind.id();
        let device = match backend.capabilities().device {
            ExecutionDevice::Cpu => "CPU",
            ExecutionDevice::IntelGpu => "Intel GPU",
        }
        .to_string();
        drop(backend);
        self.standby_model = Some(kind);
        log::info!(
            "idle VRAM unload: freed {model_id} after {:.1}s inactivity",
            self.last_activity.elapsed().as_secs_f32()
        );
        self.set_state(EngineState::Standby { model_id, device });
    }

    fn spawn_parallel_model_load(&mut self, kind: ModelKind) {
        if self.pending_load.is_some() {
            return;
        }
        let model_id = kind.id();
        let factory = Arc::clone(&self.backend_factory);
        let cfg = self.cfg.clone();
        let xdg = self.xdg.clone();
        let rt = self.runtime.clone();
        let kind_thr = kind.clone();
        let handle = thread::Builder::new()
            .name("arcvoice-parallel-load".to_string())
            .spawn(move || (factory)(&kind_thr, &cfg, &xdg, rt.as_ref()))
            .expect("spawn arcvoice-parallel-load thread");
        self.pending_load = Some(PendingModelLoad {
            model_id,
            kind,
            handle,
        });
    }

    fn finish_pending_load(&mut self) -> bool {
        let Some(pending) = self.pending_load.take() else {
            return self.backend.is_some();
        };
        match pending.handle.join() {
            Ok(Ok(backend)) => {
                self.cfg.active_model = pending.model_id;
                self.standby_model = None;
                self.backend = Some(backend);
                self.last_activity = Instant::now();
                true
            }
            Ok(Err(err)) => {
                let msg = format!("Failed to reload {}: {err:#}", pending.model_id);
                log::error!("{msg}");
                if let Some(cpu) = self.standby_cpu.take() {
                    let cpu_id = cpu.kind().id();
                    let langs = cpu.supported_languages();
                    self.cfg.active_model = cpu_id.clone();
                    self.standby_model = None;
                    self.backend = Some(cpu);
                    self.last_activity = Instant::now();
                    self.emit(ControllerEvent::FallbackNotice(
                        FallbackNotice::GpuRuntimeErrorCpuFallback {
                            failed_model: pending.model_id,
                            active: cpu_id.clone(),
                            reason: msg,
                        },
                    ));
                    self.emit(ControllerEvent::ModelLanguages(langs));
                    self.set_state(EngineState::Ready {
                        model_id: cpu_id,
                        device: "CPU".to_string(),
                    });
                    return true;
                }
                self.standby_model = Some(pending.kind);
                self.emit(ControllerEvent::Error(msg.clone()));
                self.set_state(EngineState::Error(msg));
                self.chimes.play(ChimeKind::Error);
                false
            }
            Err(_) => {
                let msg = format!("Parallel load thread panicked for {}", pending.model_id);
                log::error!("{msg}");
                self.standby_model = Some(pending.kind);
                self.emit(ControllerEvent::Error(msg.clone()));
                self.set_state(EngineState::Error(msg));
                self.chimes.play(ChimeKind::Error);
                false
            }
        }
    }

    fn maybe_retire_gpu(&mut self) {
        let expired = self
            .retired_gpu
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= self.gpu_retire_grace);
        if expired {
            if let Some((old, _)) = self.retired_gpu.take() {
                log::info!("delayed GPU unload completed for {}", old.kind().id());
                drop(old);
            }
        }
    }

    fn event_loop(&mut self, cmd_rx: Receiver<ControllerCommand>) {
        loop {
            self.maybe_retire_gpu();
            let idle_wait = self.effective_idle_timeout().map(|timeout| {
                timeout.saturating_sub(self.last_activity.elapsed())
            });
            let retire_wait = self.retired_gpu.as_ref().map(|(_, at)| {
                self.gpu_retire_grace.saturating_sub(at.elapsed())
            });
            let next_wait = match (idle_wait, retire_wait) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
            let wait = match next_wait {
                Some(rem) if rem.is_zero() => {
                    self.maybe_retire_gpu();
                    self.maybe_idle_unload();
                    continue;
                }
                Some(rem) => rem.min(Duration::from_millis(250)),
                None => Duration::from_millis(500),
            };

            match cmd_rx.recv_timeout(wait) {
                Ok(cmd) => {
                    if !self.handle_command(cmd) {
                        break;
                    }
                    if self.refresh_pending && self.active_capture.is_none() && self.pending_load.is_none() {
                        self.refresh_models();
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    self.maybe_retire_gpu();
                    self.maybe_idle_unload();
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    fn handle_command(&mut self, cmd: ControllerCommand) -> bool {
        match cmd {
            ControllerCommand::Toggle => {
                if self.active_capture.is_some() {
                    self.stop_recording();
                } else {
                    self.start_recording();
                }
            }
            ControllerCommand::Start => {
                if self.active_capture.is_none() {
                    self.start_recording();
                }
            }
            ControllerCommand::Stop => {
                if self.active_capture.is_some() {
                    self.stop_recording();
                }
            }
            ControllerCommand::Cancel => self.cancel_recording(),
            ControllerCommand::TranscribeFile(path) => self.transcribe_file(&path),
            ControllerCommand::SwitchModel(model_id) => {
                if self.active_capture.is_some() {
                    self.cancel_recording();
                } else if self.pending_load.is_some() {
                    let _ = self.finish_pending_load();
                }
                match ModelKind::from_id(&model_id) {
                    Ok(kind) => self.load_model_kind(kind),
                    Err(err) => self.emit(ControllerEvent::Error(format!("{err:#}"))),
                }
            }
            ControllerCommand::UpdateConfig(next_cfg) => {
                let runtime_changed = next_cfg.custom_runtime_dir != self.cfg.custom_runtime_dir;
                let models_changed = next_cfg.custom_models_dir != self.cfg.custom_models_dir
                    || next_cfg.custom_model_paths != self.cfg.custom_model_paths;
                let switched_to_realtime =
                    next_cfg.transcription_mode == TranscriptionMode::RealTime
                        && self.cfg.transcription_mode != TranscriptionMode::RealTime;
                self.chimes.set_muted(next_cfg.chimes_muted);
                self.cfg = next_cfg;
                self.last_activity = Instant::now();
                if runtime_changed || models_changed {
                    self.refresh_models();
                }
                // Keep Real-Time mode hot in VRAM: immediately reload if currently in Standby.
                if switched_to_realtime && self.backend.is_none() && self.active_capture.is_none() {
                    if let Some(kind) = self.standby_model.clone() {
                        self.load_model_kind(kind);
                    }
                }
                self.sync_standby_cpu();
            }
            ControllerCommand::UpdateDictionary(dict) => {
                self.dict = dict;
            }
            ControllerCommand::ClearHistory => {
                self.history.clear();
                if let Ok(mut st) = self.shared.lock() {
                    st.history_len = 0;
                }
                self.emit(ControllerEvent::HistoryCleared);
            }
            ControllerCommand::RefreshModels => self.refresh_models(),
            ControllerCommand::ShowWindow => self.emit(ControllerEvent::ShowWindow),
            ControllerCommand::Quit => {
                if let Some(active) = self.active_capture.take() {
                    if let Some(ls) = active.live_stream {
                        ls.cancelled.store(true, Ordering::Release);
                        active.capture.cancel();
                        let _ = ls.join.join();
                    } else {
                        active.capture.cancel();
                    }
                }
                if let Some(pending) = self.pending_load.take() {
                    let _ = pending.handle.join();
                }
                self.retired_gpu = None;
                self.standby_cpu = None;
                self.chimes.stop_all();
                self.emit(ControllerEvent::QuitRequested);
                return false;
            }
        }
        true
    }

    fn ready_state_from_backend(&self) -> EngineState {
        if let Some(b) = &self.backend {
            let device = match b.capabilities().device {
                ExecutionDevice::Cpu => "CPU",
                ExecutionDevice::IntelGpu => "Intel GPU",
            }
            .to_string();
            EngineState::Ready {
                model_id: b.kind().id(),
                device,
            }
        } else if let Some(kind) = &self.standby_model {
            let device = match capabilities_for(kind).device {
                ExecutionDevice::Cpu => "CPU",
                ExecutionDevice::IntelGpu => "Intel GPU",
            }
            .to_string();
            EngineState::Standby {
                model_id: kind.id(),
                device,
            }
        } else {
            EngineState::NoModel
        }
    }

    fn start_recording(&mut self) {
        self.last_activity = Instant::now();

        let kind = if let Some(b) = self.backend.as_ref() {
            b.kind()
        } else if let Some(standby) = self.standby_model.clone() {
            standby
        } else {
            self.emit(ControllerEvent::Error("No model loaded".to_string()));
            self.chimes.play(ChimeKind::Error);
            return;
        };

        let model_id = kind.id();
        let mode = effective_transcription_mode(&kind, &self.cfg);
        let caps = capabilities_for(&kind);
        let is_standby = self.backend.is_none();
        let use_live_stream = !is_standby
            && mode == TranscriptionMode::RealTime
            && (caps.supports_live_native || caps.supports_live_experimental);

        // If waking from Batch idle VRAM unload, warm-load on a background thread in parallel
        // while audio capture begins immediately with zero recording cutoff.
        if is_standby {
            log::info!("waking {model_id} from VRAM standby in parallel with audio capture");
            self.spawn_parallel_model_load(kind.clone());
        }

        let started = Instant::now();
        let on_event_tick = Arc::clone(&self.on_event);
        let last_tick = Arc::new(Mutex::new(Instant::now() - Duration::from_millis(100)));
        let auto_stop_sent = Arc::new(AtomicBool::new(false));
        let auto_stop_tx = self.self_tx.clone();
        let pause_ms = self.cfg.vad_auto_stop_pause_ms.max(400);
        let req_silence = pause_ms.div_ceil(32).max(1) as usize;

        let mut auto_buf = Vec::<f32>::new();
        let mut auto_state = tinyasr::VadState::new();
        let mut speech_seen = 0usize;
        let mut silence_seen = 0usize;
        // VAD auto-stop is disabled during Real-Time streaming (continuous dictation).
        let vad_shared = if self.cfg.vad_auto_stop && !use_live_stream {
            self.load_vad_if_present();
            self.vad.clone()
        } else {
            None
        };

        let (pcm_tx, pcm_rx) = if use_live_stream {
            let (tx, rx) = mpsc::channel::<Vec<f32>>();
            (Some(tx), Some(rx))
        } else {
            (None, None)
        };

        let capture_cb: Box<dyn FnMut(&[f32]) + Send> = Box::new(move |chunk: &[f32]| {
            if let Some(tx) = &pcm_tx {
                let _ = tx.send(chunk.to_vec());
            }
            let rms = compute_rms(chunk);
            if let Ok(mut last) = last_tick.lock() {
                if last.elapsed() >= Duration::from_millis(50) {
                    *last = Instant::now();
                    on_event_tick(ControllerEvent::RecordingTick {
                        elapsed_sec: started.elapsed().as_secs_f32(),
                        rms,
                    });
                }
            }
            if let Some(vad) = &vad_shared {
                if !auto_stop_sent.load(Ordering::Acquire) {
                    auto_buf.extend_from_slice(chunk);
                    while auto_buf.len() >= crate::audio::vad::VAD_CHUNK_SAMPLES {
                        let frame: Vec<f32> = auto_buf
                            .drain(..crate::audio::vad::VAD_CHUNK_SAMPLES)
                            .collect();
                        if vad.chunk_probability(&mut auto_state, &frame) >= DEFAULT_VAD_THRESHOLD {
                            speech_seen += 1;
                            silence_seen = 0;
                        } else if speech_seen >= 2 {
                            silence_seen += 1;
                            if silence_seen >= req_silence {
                                auto_stop_sent.store(true, Ordering::Release);
                                let _ = auto_stop_tx.send(ControllerCommand::Stop);
                                break;
                            }
                        }
                    }
                }
            }
        });

        let capture = match (self.capture_factory)(self.cfg.microphone.as_deref(), capture_cb) {
            Ok(cap) => cap,
            Err(err) => {
                if self.pending_load.is_some() {
                    let _ = self.finish_pending_load();
                }
                let msg = format!("Audio capture failed: {err:#}");
                log::error!("{msg}");
                self.emit(ControllerEvent::Error(msg));
                self.chimes.play(ChimeKind::Error);
                return;
            }
        };

        let live_stream = if let Some(rx) = pcm_rx {
            let mut backend = self.backend.take().expect("backend checked present");
            let mut sink = self.output_sink.take().expect("output_sink always present");
            let saved_clip = if self.cfg.preserve_clipboard
                && self.cfg.paste_mode != PasteMode::CopyOnly
            {
                sink.save_clipboard()
            } else {
                None
            };
            let req = TranscribeRequest {
                language: self.cfg.language.clone(),
                context_phrases: Vec::new(),
            };
            let dict = self.dict.clone();
            let cfg_clone = self.cfg.clone();
            let on_ev = Arc::clone(&self.on_event);
            let cancelled = Arc::new(AtomicBool::new(false));
            let cancelled_thr = Arc::clone(&cancelled);

            let join = thread::Builder::new()
                .name("arcvoice-live-stream".to_string())
                .spawn(move || {
                    let outcome = run_live_stream_worker(
                        backend.as_mut(),
                        sink.as_mut(),
                        rx,
                        cancelled_thr,
                        &req,
                        &dict,
                        &cfg_clone,
                        saved_clip,
                        move |partial| on_ev(ControllerEvent::PartialText(partial)),
                    );
                    (Some(backend), sink, outcome)
                })
                .expect("spawn arcvoice-live-stream thread");

            Some(LiveStreamHandle { cancelled, join })
        } else {
            None
        };

        self.active_capture = Some(ActiveCapture {
            capture,
            started,
            model_id: model_id.clone(),
            live_stream,
        });
        self.set_state(EngineState::Recording { model_id, mode });
        self.chimes.play(ChimeKind::RecStart);
    }

    fn stop_recording(&mut self) {
        let Some(active) = self.active_capture.take() else {
            return;
        };
        let elapsed_rec = active.started.elapsed().as_secs_f32();
        let model_id = active.model_id;
        self.chimes.play(ChimeKind::RecStop);
        self.set_state(EngineState::Transcribing {
            model_id: model_id.clone(),
        });

        let pcm = active.capture.stop();

        if let Some(ls) = active.live_stream {
            // Joining after `capture.stop()` drops `pcm_tx`, flushing `stream.finish()` and
            // restoring the original clipboard once.
            match ls.join.join() {
                Ok((backend, sink, outcome)) => {
                    self.backend = backend;
                    self.output_sink = Some(sink);
                    self.emit(ControllerEvent::PartialText(String::new()));
                    if !outcome.paste_ok && !self.uinput_warned {
                        self.uinput_warned = true;
                        self.emit(ControllerEvent::UinputUnavailable);
                    }
                    if let Some(err) = outcome.error {
                        log::error!("live streaming failed: {err}");
                        self.emit(ControllerEvent::Error(err));
                        self.chimes.play(ChimeKind::Error);
                    } else if !outcome.cancelled {
                        let combined = outcome.commits.join(" ");
                        if let Some(entry) =
                            self.history
                                .push(&model_id, &combined, elapsed_rec, outcome.elapsed_sec)
                        {
                            if let Ok(mut st) = self.shared.lock() {
                                st.history_len = self.history.len();
                            }
                            self.emit(ControllerEvent::TranscriptCompleted(entry));
                            self.chimes.play(ChimeKind::Done);
                        }
                    }
                }
                Err(_) => {
                    let msg = "Live streaming worker panicked".to_string();
                    log::error!("{msg}");
                    self.emit(ControllerEvent::Error(msg));
                    self.chimes.play(ChimeKind::Error);
                }
            }
        } else {
            if !self.finish_pending_load() {
                self.last_activity = Instant::now();
                return;
            }
            self.run_batch_over_pcm(&model_id, &pcm, true);
        }

        self.last_activity = Instant::now();
        let ready = self.ready_state_from_backend();
        self.set_state(ready);
    }

    fn cancel_recording(&mut self) {
        let Some(active) = self.active_capture.take() else {
            return;
        };
        if let Some(ls) = active.live_stream {
            ls.cancelled.store(true, Ordering::Release);
            active.capture.cancel();
            if let Ok((backend, sink, _)) = ls.join.join() {
                self.backend = backend;
                self.output_sink = Some(sink);
            }
            self.emit(ControllerEvent::PartialText(String::new()));
        } else {
            active.capture.cancel();
            if self.pending_load.is_some() {
                let _ = self.finish_pending_load();
            }
        }
        self.last_activity = Instant::now();
        self.chimes.play(ChimeKind::Cancel);
        let ready = self.ready_state_from_backend();
        self.set_state(ready);
    }

    fn run_batch_over_pcm(&mut self, model_id: &str, pcm: &[f32], auto_paste: bool) {
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        let Some(sink) = self.output_sink.as_mut() else {
            return;
        };

        let effective_pcm: &[f32] = if self.cfg.vad_trim_silence {
            if let Some(vad) = &self.vad {
                let trimmed = vad.trim_silence(pcm, DEFAULT_VAD_THRESHOLD, 120);
                if trimmed.is_empty() {
                    return;
                }
                trimmed
            } else {
                pcm
            }
        } else {
            pcm
        };

        let req = TranscribeRequest {
            language: self.cfg.language.clone(),
            context_phrases: Vec::new(),
        };

        match backend.transcribe_batch(effective_pcm, &req) {
            Ok(res) => match deliver_transcript(
                model_id,
                &res.text,
                res.duration_sec,
                res.elapsed_sec,
                &self.dict,
                &self.cfg,
                &mut self.history,
                sink.as_mut(),
                auto_paste,
            ) {
                Ok((Some(entry), paste_ok)) => {
                    if !paste_ok && !self.uinput_warned {
                        self.uinput_warned = true;
                        self.emit(ControllerEvent::UinputUnavailable);
                    }
                    if let Ok(mut st) = self.shared.lock() {
                        st.history_len = self.history.len();
                    }
                    self.emit(ControllerEvent::TranscriptCompleted(entry));
                    self.chimes.play(ChimeKind::Done);
                }
                Ok((None, _)) => {}
                Err(err) => {
                    self.emit(ControllerEvent::Error(format!("Output failed: {err:#}")));
                    self.chimes.play(ChimeKind::Error);
                }
            },
            Err(err) => {
                let err_msg = format!("{err:#}");
                log::error!("batch transcription failed: {err_msg}");
                // Instant hot-standby CPU fallback when a GPU worker fails mid-utterance.
                if let Some(mut cpu) = self.standby_cpu.take() {
                    let cpu_id = cpu.kind().id();
                    let on_ev = Arc::clone(&self.on_event);
                    on_ev(ControllerEvent::FallbackNotice(
                        FallbackNotice::GpuRuntimeErrorCpuFallback {
                            failed_model: model_id.to_string(),
                            active: cpu_id.clone(),
                            reason: err_msg.clone(),
                        },
                    ));
                    if let Ok(res) = cpu.transcribe_batch(effective_pcm, &req) {
                        if let Ok((Some(entry), _)) = deliver_transcript(
                            &cpu_id,
                            &res.text,
                            res.duration_sec,
                            res.elapsed_sec,
                            &self.dict,
                            &self.cfg,
                            &mut self.history,
                            sink.as_mut(),
                            auto_paste,
                        ) {
                            if let Ok(mut st) = self.shared.lock() {
                                st.history_len = self.history.len();
                            }
                            on_ev(ControllerEvent::TranscriptCompleted(entry));
                            self.chimes.play(ChimeKind::Done);
                        }
                    }
                    self.standby_cpu = Some(cpu);
                } else {
                    self.emit(ControllerEvent::Error(err_msg));
                    self.chimes.play(ChimeKind::Error);
                }
            }
        }
    }

    fn transcribe_file(&mut self, path: &Path) {
        if self.active_capture.is_some() {
            self.emit(ControllerEvent::Error(
                "Cannot transcribe a file while recording is active".to_string(),
            ));
            return;
        }

        let model_id = if let Some(b) = self.backend.as_ref() {
            b.kind().id()
        } else if let Some(kind) = self.standby_model.clone() {
            let id = kind.id();
            self.spawn_parallel_model_load(kind);
            id
        } else {
            self.emit(ControllerEvent::Error("No model loaded".to_string()));
            self.chimes.play(ChimeKind::Error);
            return;
        };

        self.set_state(EngineState::Transcribing {
            model_id: model_id.clone(),
        });
        let decode_res = decode_audio_file(path);
        if self.pending_load.is_some() && !self.finish_pending_load() {
            self.last_activity = Instant::now();
            return;
        }
        match decode_res {
            Ok(pcm) => {
                self.run_batch_over_pcm(&model_id, &pcm, false);
            }
            Err(err) => {
                log::error!("file decode failed for {}: {err:#}", path.display());
                self.emit(ControllerEvent::Error(format!("{err:#}")));
                self.chimes.play(ChimeKind::Error);
            }
        }
        self.last_activity = Instant::now();
        let ready = self.ready_state_from_backend();
        self.set_state(ready);
    }
}

fn starts_with_no_space_punct(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| matches!(c, '.' | ',' | '!' | '?' | ';' | ':' | ')' | ']' | '…'))
}

/// Apply smart inter-chunk spacing so consecutive live commits join cleanly whether
/// `trailing_space` is enabled or disabled.
pub fn format_live_chunk(
    raw_text: &str,
    dict: &Dictionary,
    trailing_space: bool,
    has_pasted: bool,
    prev_ended_ws: bool,
) -> Option<(String, String)> {
    let formatted = format_output(raw_text, dict, trailing_space);
    let trimmed = formatted.trim().to_string();
    if trimmed.is_empty() {
        return None;
    }
    let needs_leading_space =
        has_pasted && !prev_ended_ws && !starts_with_no_space_punct(&formatted);
    let to_paste = if needs_leading_space {
        format!(" {formatted}")
    } else {
        formatted
    };
    Some((trimmed, to_paste))
}

#[allow(clippy::too_many_arguments)]
fn run_live_stream_worker<P: FnMut(String)>(
    backend: &mut dyn AsrBackend,
    sink: &mut dyn OutputSink,
    pcm_rx: Receiver<Vec<f32>>,
    cancelled: Arc<AtomicBool>,
    req: &TranscribeRequest,
    dict: &Dictionary,
    cfg: &AppConfig,
    saved_clip: Option<ClipboardSnapshot>,
    mut on_partial: P,
) -> LiveStreamOutcome {
    let t0 = Instant::now();
    let mut commits = Vec::new();
    let mut paste_ok = true;
    let mut has_pasted = false;
    let mut prev_ended_ws = false;

    let res = (|| -> Result<()> {
        let mut stream = backend.start_stream(req)?;
        while let Ok(mut batch) = pcm_rx.recv() {
            while let Ok(more) = pcm_rx.try_recv() {
                batch.extend(more);
            }
            if cancelled.load(Ordering::Acquire) {
                return Ok(());
            }
            let events = stream.push(&batch)?;
            let mut saw_partial = false;
            let mut saw_commit = false;
            for ev in events {
                match ev {
                    StreamEvent::Partial(text) => {
                        saw_partial = true;
                        on_partial(text);
                    }
                    StreamEvent::Commit(text) => {
                        if let Some((trimmed, to_paste)) = format_live_chunk(
                            &text,
                            dict,
                            cfg.trailing_space,
                            has_pasted,
                            prev_ended_ws,
                        ) {
                            saw_commit = true;
                            commits.push(trimmed);
                            prev_ended_ws = to_paste.ends_with(char::is_whitespace);
                            has_pasted = true;
                            paste_ok &= emit_commit_chunk(&to_paste, cfg.paste_mode, sink)?;
                        }
                    }
                }
            }
            if saw_commit && !saw_partial {
                on_partial(String::new());
            }
        }

        if cancelled.load(Ordering::Acquire) {
            return Ok(());
        }

        for ev in stream.finish()? {
            if let StreamEvent::Commit(text) = ev {
                if let Some((trimmed, to_paste)) = format_live_chunk(
                    &text,
                    dict,
                    cfg.trailing_space,
                    has_pasted,
                    prev_ended_ws,
                ) {
                    commits.push(trimmed);
                    prev_ended_ws = to_paste.ends_with(char::is_whitespace);
                    has_pasted = true;
                    paste_ok &= emit_commit_chunk(&to_paste, cfg.paste_mode, sink)?;
                }
            }
        }
        on_partial(String::new());
        Ok(())
    })();

    if has_pasted {
        if let Some(snap) = saved_clip {
            if cfg.paste_mode != PasteMode::CopyOnly {
                thread::sleep(Duration::from_millis(250));
            }
            let _ = sink.restore_clipboard(&snap);
        }
    }

    LiveStreamOutcome {
        commits,
        paste_ok,
        elapsed_sec: t0.elapsed().as_secs_f32(),
        error: res.err().map(|e| format!("{e:#}")),
        cancelled: cancelled.load(Ordering::Acquire),
    }
}

/// Run native or experimental streaming recognition over `pcm`, emitting partials via callback,
/// committing finalized chunks with a single session-level clipboard save/restore.
#[allow(clippy::too_many_arguments)]
pub fn deliver_stream_pcm<P: FnMut(String)>(
    model_id: &str,
    backend: &mut dyn AsrBackend,
    pcm: &[f32],
    dur_override: f32,
    req: &TranscribeRequest,
    dict: &Dictionary,
    cfg: &AppConfig,
    history: &mut TranscriptHistory,
    sink: &mut dyn OutputSink,
    pre_saved_clipboard: Option<ClipboardSnapshot>,
    mut on_partial: P,
) -> Result<(Option<TranscriptEntry>, bool)> {
    let t0 = Instant::now();
    let saved_clip = pre_saved_clipboard.or_else(|| {
        if cfg.preserve_clipboard && cfg.paste_mode != PasteMode::CopyOnly {
            sink.save_clipboard()
        } else {
            None
        }
    });

    let mut commits = Vec::new();
    let mut paste_ok = true;
    let mut has_pasted = false;
    let mut prev_ended_ws = false;

    let res = (|| -> Result<()> {
        let mut stream = backend.start_stream(req)?;
        for chunk in pcm.chunks(1600) {
            for ev in stream.push(chunk)? {
                match ev {
                    StreamEvent::Partial(text) => on_partial(text),
                    StreamEvent::Commit(text) => {
                        if let Some((trimmed, to_paste)) = format_live_chunk(
                            &text,
                            dict,
                            cfg.trailing_space,
                            has_pasted,
                            prev_ended_ws,
                        ) {
                            commits.push(trimmed);
                            prev_ended_ws = to_paste.ends_with(char::is_whitespace);
                            has_pasted = true;
                            paste_ok &= emit_commit_chunk(&to_paste, cfg.paste_mode, sink)?;
                        }
                    }
                }
            }
        }
        for ev in stream.finish()? {
            if let StreamEvent::Commit(text) = ev {
                if let Some((trimmed, to_paste)) = format_live_chunk(
                    &text,
                    dict,
                    cfg.trailing_space,
                    has_pasted,
                    prev_ended_ws,
                ) {
                    commits.push(trimmed);
                    prev_ended_ws = to_paste.ends_with(char::is_whitespace);
                    has_pasted = true;
                    paste_ok &= emit_commit_chunk(&to_paste, cfg.paste_mode, sink)?;
                }
            }
        }
        Ok(())
    })();

    if has_pasted {
        if let Some(snap) = saved_clip {
            if cfg.paste_mode != PasteMode::CopyOnly {
                thread::sleep(Duration::from_millis(250));
            }
            let _ = sink.restore_clipboard(&snap);
        }
    }

    res?;
    let combined = commits.join(" ");
    let elapsed = t0.elapsed().as_secs_f32();
    let entry = history.push(model_id, &combined, dur_override, elapsed);
    Ok((entry, paste_ok))
}

fn emit_commit_chunk(text: &str, paste_mode: PasteMode, sink: &mut dyn OutputSink) -> Result<bool> {
    sink.copy_text(text)?;
    if paste_mode == PasteMode::CopyOnly {
        return Ok(true);
    }
    thread::sleep(Duration::from_millis(70));
    let with_shift = paste_mode == PasteMode::CtrlShiftV;
    match sink.send_paste(with_shift) {
        Ok(ok) => {
            if ok {
                log::info!(
                    "live auto-paste sent ({})",
                    if with_shift { "Ctrl+Shift+V" } else { "Ctrl+V" }
                );
            }
            Ok(ok)
        }
        Err(err) => {
            log::warn!("live paste failed: {err}");
            Ok(false)
        }
    }
}
