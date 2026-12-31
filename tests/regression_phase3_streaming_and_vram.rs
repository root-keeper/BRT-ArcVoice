// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Offline regression tests for ArcVoice v4 Phase 3:
//! - Sliding-window LocalAgreement streaming engine
//! - Live streaming during active speech inside `Controller`
//! - Clean mid-speech cancellation
//! - Mode-aware Batch-only idle GPU VRAM unload (`Standby`)
//! - Parallel warm-load while recording after idle unload
//! - Smart inter-chunk spacing & punctuation rules

#[path = "support/runtime.rs"]
mod runtime;

use arc_voice::asr::live_window::{
    LiveWindowConfig, SlidingWindowStream, align_uncommitted_start, common_normalized_prefix_len,
    normalize_word,
};
use arc_voice::asr::{
    AsrBackend, AsrStream, BackendCapabilities, ModelKind, StreamEvent, TranscribeRequest,
    TranscribeResult, capabilities_for,
};
use arc_voice::audio::capture::AudioCaptureHandle;
use arc_voice::config::{AppConfig, PasteMode, TranscriptionMode, XdgPaths};
use arc_voice::controller::{
    CaptureFactory, Controller, ControllerCommand, ControllerEvent, EngineState, OutputSink,
    effective_transcription_mode, format_live_chunk,
};
use arc_voice::postprocess::dictionary::{Dictionary, ReplacementRule};
use arc_voice::wayland::clipboard::ClipboardSnapshot;
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

#[derive(Default)]
struct SinkLog {
    saves: usize,
    copies: Vec<String>,
    pastes: Vec<bool>,
    restores: usize,
    current: Option<ClipboardSnapshot>,
    events_seen_at_copy: Vec<String>,
}

struct RecordingSink {
    log: Arc<Mutex<SinkLog>>,
    label: String,
}

impl OutputSink for RecordingSink {
    fn save_clipboard(&mut self) -> Option<ClipboardSnapshot> {
        let mut st = self.log.lock().unwrap();
        st.saves += 1;
        st.current.clone()
    }

    fn copy_text(&mut self, text: &str) -> anyhow::Result<()> {
        let mut st = self.log.lock().unwrap();
        st.copies.push(text.to_string());
        st.events_seen_at_copy.push(self.label.clone());
        st.current = Some(ClipboardSnapshot {
            mime: "text/plain;charset=utf-8".to_string(),
            bytes: text.as_bytes().to_vec(),
        });
        Ok(())
    }

    fn restore_clipboard(&mut self, snapshot: &ClipboardSnapshot) -> anyhow::Result<()> {
        let mut st = self.log.lock().unwrap();
        st.restores += 1;
        st.current = Some(snapshot.clone());
        Ok(())
    }

    fn send_paste(&mut self, with_shift: bool) -> anyhow::Result<bool> {
        self.log.lock().unwrap().pastes.push(with_shift);
        Ok(true)
    }
}

struct MockCaptureHandle {
    pcm: Arc<Mutex<Vec<f32>>>,
    stop_flag: Arc<AtomicBool>,
    feeder: Option<thread::JoinHandle<()>>,
}

impl AudioCaptureHandle for MockCaptureHandle {
    fn stop(mut self: Box<Self>) -> Vec<f32> {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(h) = self.feeder.take() {
            let _ = h.join();
        }
        std::mem::take(&mut *self.pcm.lock().unwrap())
    }

    fn cancel(mut self: Box<Self>) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(h) = self.feeder.take() {
            let _ = h.join();
        }
        self.pcm.lock().unwrap().clear();
    }
}

fn mock_capture_factory(
    chunks: Vec<Vec<f32>>,
    delay: Duration,
    start_times: Arc<Mutex<Vec<Instant>>>,
) -> CaptureFactory {
    Box::new(move |_target, mut on_chunk| {
        start_times.lock().unwrap().push(Instant::now());
        let pcm = Arc::new(Mutex::new(Vec::<f32>::new()));
        let pcm_thr = Arc::clone(&pcm);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_thr = Arc::clone(&stop_flag);
        let chunks = chunks.clone();
        let feeder = thread::spawn(move || {
            for chunk in chunks {
                if stop_thr.load(Ordering::Acquire) {
                    break;
                }
                on_chunk(&chunk);
                pcm_thr.lock().unwrap().extend_from_slice(&chunk);
                if !delay.is_zero() {
                    thread::sleep(delay);
                }
            }
        });
        Ok(Box::new(MockCaptureHandle {
            pcm,
            stop_flag,
            feeder: Some(feeder),
        }))
    })
}

struct DropCountingBackend {
    kind: ModelKind,
    drops: Arc<AtomicUsize>,
    stream_events_per_push: Vec<Vec<StreamEvent>>,
    finish_events: Vec<StreamEvent>,
    batch_texts: Arc<Mutex<Vec<usize>>>,
    fixed_batch: String,
    push_idx: usize,
    finish_called: Arc<AtomicBool>,
}

impl Drop for DropCountingBackend {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

impl AsrBackend for DropCountingBackend {
    fn kind(&self) -> ModelKind {
        self.kind.clone()
    }

    fn capabilities(&self) -> BackendCapabilities {
        capabilities_for(&self.kind)
    }

    fn transcribe_batch(
        &mut self,
        pcm_16k: &[f32],
        _req: &TranscribeRequest,
    ) -> anyhow::Result<TranscribeResult> {
        self.batch_texts.lock().unwrap().push(pcm_16k.len());
        Ok(TranscribeResult {
            text: self.fixed_batch.clone(),
            detected_language: Some("ru".to_string()),
            duration_sec: pcm_16k.len() as f32 / 16_000.0,
            elapsed_sec: 0.01,
        })
    }

    fn start_stream(&mut self, _req: &TranscribeRequest) -> anyhow::Result<Box<dyn AsrStream + '_>> {
        let pushes = self.stream_events_per_push.clone();
        let fin = self.finish_events.clone();
        let idx = self.push_idx;
        self.push_idx += 1;
        let finish_called = Arc::clone(&self.finish_called);
        Ok(Box::new(ScriptedStream {
            pushes,
            fin,
            cursor: idx,
            finish_called,
        }))
    }
}

struct ScriptedStream {
    pushes: Vec<Vec<StreamEvent>>,
    fin: Vec<StreamEvent>,
    cursor: usize,
    finish_called: Arc<AtomicBool>,
}

impl AsrStream for ScriptedStream {
    fn push(&mut self, _pcm_16k: &[f32]) -> anyhow::Result<Vec<StreamEvent>> {
        let evs = self.pushes.get(self.cursor).cloned().unwrap_or_default();
        self.cursor += 1;
        Ok(evs)
    }

    fn finish(&mut self) -> anyhow::Result<Vec<StreamEvent>> {
        self.finish_called.store(true, Ordering::Release);
        Ok(self.fin.clone())
    }
}

fn prepare_xdg(dir: &std::path::Path) -> XdgPaths {
    let mut xdg = XdgPaths::discover();
    xdg.models_dir = dir.join("models");
    xdg.runtime_dir_managed = dir.join("runtime");
    xdg.config_dir = dir.join("cfg");
    xdg.cache_dir = dir.join("cache");
    xdg.ov_cache_dir = dir.join("ov_cache");
    let tiny = xdg.models_dir.join("tinyasr");
    fs::create_dir_all(&tiny).unwrap();
    fs::write(tiny.join("en-ru-uk.tzf"), b"x").unwrap();
    fs::write(tiny.join("silero_vad.onnx"), b"x").unwrap();
    let giga = xdg.models_dir.join("gigaam-v3-e2e-rnnt-ov");
    fs::create_dir_all(&giga).unwrap();
    fs::write(giga.join("v3_e2e_rnnt_encoder.xml"), b"<n/>").unwrap();
    fs::write(giga.join("v3_e2e_rnnt_decoder.xml"), b"<n/>").unwrap();
    fs::write(giga.join("v3_e2e_rnnt_joint.xml"), b"<n/>").unwrap();
    fs::write(giga.join("tokenizer.model"), b"x").unwrap();
    let rt = xdg.runtime_dir_managed.join("runtime/lib/intel64");
    fs::create_dir_all(&rt).unwrap();
    runtime::write_runtime(&rt, &xdg.runtime_dir_managed.join("runtime/3rdparty/tbb/lib"));
    xdg
}

fn wait_until<F: Fn() -> bool>(timeout: Duration, desc: &str, pred: F) {
    let dl = Instant::now() + timeout;
    while Instant::now() < dl {
        if pred() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out after {timeout:?} waiting for: {desc}");
}

#[test]
fn local_agreement_partial_commit_dedup_and_silence_suppression() {
    assert_eq!(normalize_word("«Привет,»"), "привет");
    assert_eq!(normalize_word("Wayland!"), "wayland");

    let a: Vec<String> = vec!["Привет", "мир,", "как"].into_iter().map(String::from).collect();
    let b: Vec<String> = vec!["привет", "мир", "дела"].into_iter().map(String::from).collect();
    assert_eq!(common_normalized_prefix_len(&a, &b), 2);

    // Alignment tolerates punctuation revision and trailing word changes.
    let committed: Vec<String> = vec!["Привет", "мир"].into_iter().map(String::from).collect();
    let current: Vec<String> = vec!["привет,", "мир!", "это", "тест"].into_iter().map(String::from).collect();
    assert_eq!(align_uncommitted_start(&committed, &current), 2);

    // Pure silence must never invoke the decoder.
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_c = Arc::clone(&calls);
    let mut cfg = LiveWindowConfig::gigaam_default();
    cfg.min_decode_sec = 0.2;
    cfg.decode_step_sec = 0.2;
    cfg.pause_commit_ms = 250;
    let mut silence_stream = SlidingWindowStream::new(cfg.clone(), None, move |_| {
        calls_c.fetch_add(1, Ordering::SeqCst);
        Ok("hallucination".to_string())
    });
    let ev1 = silence_stream.push(&vec![0.0f32; 16_000]).unwrap();
    let ev2 = silence_stream.finish().unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(ev1.is_empty() && ev2.is_empty());

    // Progressive hypotheses -> partial -> stable LocalAgreement commit -> pause commit.
    let hyps = vec![
        "Привет мир я",
        "Привет, мир! я говорю",
        "Привет, мир! я говорю сегодня",
    ];
    let idx = Arc::new(AtomicUsize::new(0));
    let idx_c = Arc::clone(&idx);
    let mut stream = SlidingWindowStream::new(cfg, None, move |_| {
        let i = idx_c.fetch_add(1, Ordering::SeqCst);
        Ok(hyps[i.min(hyps.len() - 1)].to_string())
    });

    let speech = vec![0.15f32; 4_096]; // ~256 ms loud tone
    let mut all_events = Vec::new();
    for _ in 0..4 {
        all_events.extend(stream.push(&speech).unwrap());
    }
    // Trailing silence triggers pause flush.
    all_events.extend(stream.push(&vec![0.0f32; 6_400]).unwrap());
    all_events.extend(stream.finish().unwrap());

    let commits: Vec<String> = all_events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Commit(t) => Some(t.clone()),
            _ => None,
        })
        .collect();
    let partials: Vec<String> = all_events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Partial(t) if !t.is_empty() => Some(t.clone()),
            _ => None,
        })
        .collect();

    assert!(!partials.is_empty(), "expected partial updates");
    assert!(commits.len() >= 2, "expected mid-utterance + pause commits, got {commits:?}");
    let joined = commits.join(" ");
    assert!(joined.contains("сегодня"), "missing final word in {joined:?}");
    assert_eq!(
        joined.to_lowercase().matches("привет").count(),
        1,
        "duplicate word detected in {joined:?}"
    );
}

#[test]
fn sliding_window_max_duration_hard_reset() {
    let mut cfg = LiveWindowConfig::gigaam_default();
    cfg.min_decode_sec = 0.5;
    cfg.decode_step_sec = 0.5;
    cfg.max_window_sec = 1.0;
    cfg.pause_commit_ms = 5_000;

    let max_len_seen = Arc::new(AtomicUsize::new(0));
    let max_c = Arc::clone(&max_len_seen);
    let seg_num = Arc::new(AtomicUsize::new(0));
    let seg_c = Arc::clone(&seg_num);

    let mut stream = SlidingWindowStream::new(cfg, None, move |pcm| {
        max_c.fetch_max(pcm.len(), Ordering::SeqCst);
        let n = seg_c.fetch_add(1, Ordering::SeqCst);
        Ok(format!("seg{n}"))
    });

    // Push 2.6 s of continuous speech without pauses.
    let speech = vec![0.15f32; 1_600];
    let mut commits = Vec::new();
    for _ in 0..26 {
        for ev in stream.push(&speech).unwrap() {
            if let StreamEvent::Commit(t) = ev {
                commits.push(t);
            }
        }
    }
    for ev in stream.finish().unwrap() {
        if let StreamEvent::Commit(t) = ev {
            commits.push(t);
        }
    }

    assert!(
        max_len_seen.load(Ordering::SeqCst) <= 16_512,
        "window exceeded max_window_sec ceiling: {}",
        max_len_seen.load(Ordering::SeqCst)
    );
    assert!(
        commits.len() >= 2,
        "expected hard-reset flush to emit multiple segments, got {commits:?}"
    );
}

#[test]
fn controller_live_streaming_emits_partials_and_commits_during_active_speech() {
    let dir = tempdir().unwrap();
    let xdg = prepare_xdg(dir.path());
    let mut dict = Dictionary::default();
    dict.add_rule(ReplacementRule::literal("1", "вайланд", "Wayland"))
        .unwrap();

    let cfg = AppConfig {
        active_model: "tinyasr:en-ru-uk".to_string(),
        transcription_mode: TranscriptionMode::RealTime,
        paste_mode: PasteMode::CtrlV,
        preserve_clipboard: true,
        trailing_space: false,
        ..Default::default()
    };

    let sink_log = Arc::new(Mutex::new(SinkLog {
        current: Some(ClipboardSnapshot {
            mime: "text/plain;charset=utf-8".to_string(),
            bytes: b"USER_CLIP".to_vec(),
        }),
        ..Default::default()
    }));
    let events = Arc::new(Mutex::new(Vec::<ControllerEvent>::new()));
    let ev_c = Arc::clone(&events);
    let drops = Arc::new(AtomicUsize::new(0));
    let fin_flag = Arc::new(AtomicBool::new(false));
    let start_times = Arc::new(Mutex::new(Vec::new()));

    let chunks = vec![
        vec![0.1f32; 1600],
        vec![0.1f32; 1600],
        vec![0.1f32; 1600],
    ];
    let mut ctrl = Controller::spawn_with_all_hooks(
        xdg,
        cfg,
        dict,
        Box::new(move |kind, _, _, _| {
            Ok(Box::new(DropCountingBackend {
                kind: kind.clone(),
                drops: Arc::clone(&drops),
                stream_events_per_push: vec![
                    vec![StreamEvent::Partial("привет".to_string())],
                    vec![StreamEvent::Commit("привет вайланд".to_string())],
                    vec![StreamEvent::Partial("гото".to_string())],
                ],
                finish_events: vec![StreamEvent::Commit("готово".to_string())],
                batch_texts: Arc::new(Mutex::new(Vec::new())),
                fixed_batch: String::new(),
                push_idx: 0,
                finish_called: Arc::clone(&fin_flag),
            }))
        }),
        Box::new(RecordingSink {
            log: Arc::clone(&sink_log),
            label: "live".to_string(),
        }),
        mock_capture_factory(chunks, Duration::from_millis(80), start_times),
        false,
        None,
        move |ev| ev_c.lock().unwrap().push(ev),
    );

    wait_until(Duration::from_secs(3), "Ready", || {
        matches!(ctrl.status().state, EngineState::Ready { .. })
    });

    ctrl.send(ControllerCommand::Start);
    // BEFORE sending Stop, both PartialText AND the live Commit copy/paste must occur!
    wait_until(Duration::from_secs(3), "mid-speech partial", || {
        events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, ControllerEvent::PartialText(t) if t == "привет"))
    });
    wait_until(Duration::from_secs(3), "mid-speech commit paste", || {
        !sink_log.lock().unwrap().copies.is_empty()
    });
    assert!(
        ctrl.status().state.is_recording(),
        "commit must happen while recording is STILL active"
    );
    assert_eq!(sink_log.lock().unwrap().restores, 0, "must not restore before Stop");

    ctrl.send(ControllerCommand::Stop);
    wait_until(Duration::from_secs(3), "history updated after Stop", || {
        ctrl.status().history_len == 1
    });
    ctrl.shutdown();

    let st = sink_log.lock().unwrap();
    assert_eq!(st.saves, 1, "clipboard saved once at session start");
    assert_eq!(st.restores, 1, "clipboard restored once at session end");
    assert_eq!(st.current.as_ref().unwrap().bytes, b"USER_CLIP");
    assert_eq!(
        st.copies,
        vec!["привет Wayland".to_string(), " готово".to_string()]
    );
    assert_eq!(st.pastes, vec![false, false]);
}

#[test]
fn controller_live_streaming_cancel_mid_speech_is_clean() {
    let dir = tempdir().unwrap();
    let xdg = prepare_xdg(dir.path());
    let cfg = AppConfig {
        active_model: "tinyasr:en-ru-uk".to_string(),
        transcription_mode: TranscriptionMode::RealTime,
        paste_mode: PasteMode::CtrlV,
        preserve_clipboard: true,
        ..Default::default()
    };

    let sink_log = Arc::new(Mutex::new(SinkLog {
        current: Some(ClipboardSnapshot {
            mime: "text/plain;charset=utf-8".to_string(),
            bytes: b"KEEP_ME".to_vec(),
        }),
        ..Default::default()
    }));
    let fin_called = Arc::new(AtomicBool::new(false));
    let fin_c = Arc::clone(&fin_called);
    let drops = Arc::new(AtomicUsize::new(0));
    let start_times = Arc::new(Mutex::new(Vec::new()));

    let mut ctrl = Controller::spawn_with_all_hooks(
        xdg,
        cfg,
        Dictionary::default(),
        Box::new(move |kind, _, _, _| {
            Ok(Box::new(DropCountingBackend {
                kind: kind.clone(),
                drops: Arc::clone(&drops),
                stream_events_per_push: vec![vec![StreamEvent::Commit("первый".to_string())]],
                finish_events: vec![StreamEvent::Commit("недолжен".to_string())],
                batch_texts: Arc::new(Mutex::new(Vec::new())),
                fixed_batch: String::new(),
                push_idx: 0,
                finish_called: Arc::clone(&fin_c),
            }))
        }),
        Box::new(RecordingSink {
            log: Arc::clone(&sink_log),
            label: "cancel".to_string(),
        }),
        mock_capture_factory(
            vec![vec![0.1f32; 1600]; 30],
            Duration::from_millis(40),
            start_times,
        ),
        false,
        None,
        |_| {},
    );

    wait_until(Duration::from_secs(3), "Ready", || {
        matches!(ctrl.status().state, EngineState::Ready { .. })
    });
    ctrl.send(ControllerCommand::Start);
    wait_until(Duration::from_secs(3), "first live commit", || {
        !sink_log.lock().unwrap().copies.is_empty()
    });
    ctrl.send(ControllerCommand::Cancel);
    wait_until(Duration::from_secs(3), "Ready after Cancel", || {
        matches!(ctrl.status().state, EngineState::Ready { .. })
    });
    ctrl.shutdown();

    assert!(!fin_called.load(Ordering::Acquire), "Cancel must skip stream.finish()");
    let st = sink_log.lock().unwrap();
    assert_eq!(st.copies, vec!["первый".to_string()]);
    assert_eq!(st.restores, 1, "clipboard must still be restored if a chunk was pasted");
    assert_eq!(st.current.as_ref().unwrap().bytes, b"KEEP_ME");
}

#[test]
fn controller_live_streaming_mode_gating_all_models() {
    let mut cfg = AppConfig {
        transcription_mode: TranscriptionMode::RealTime,
        whisper_live_experimental: false,
        gigaam_live_experimental: false,
        ..Default::default()
    };

    assert_eq!(
        effective_transcription_mode(
            &ModelKind::TinyAsr {
                pack_id: "en-ru-uk".into()
            },
            &cfg
        ),
        TranscriptionMode::RealTime
    );
    assert_eq!(
        effective_transcription_mode(&ModelKind::WhisperLargeV3Turbo, &cfg),
        TranscriptionMode::Batch
    );
    assert_eq!(
        effective_transcription_mode(&ModelKind::GigaAmV3E2eRnnt, &cfg),
        TranscriptionMode::Batch
    );
    assert_eq!(
        effective_transcription_mode(&ModelKind::WhisperLargeV3, &cfg),
        TranscriptionMode::Batch
    );

    cfg.whisper_live_experimental = true;
    cfg.gigaam_live_experimental = true;
    assert_eq!(
        effective_transcription_mode(&ModelKind::WhisperLargeV3Turbo, &cfg),
        TranscriptionMode::RealTime
    );
    assert_eq!(
        effective_transcription_mode(&ModelKind::GigaAmV3E2eRnnt, &cfg),
        TranscriptionMode::RealTime
    );
    assert_eq!(
        effective_transcription_mode(&ModelKind::WhisperLargeV3, &cfg),
        TranscriptionMode::Batch,
        "Whisper Large-v3 (non-turbo) must stay Batch only"
    );
}

#[test]
fn controller_idle_vram_unload_batch_only_and_realtime_exempt() {
    let dir = tempdir().unwrap();
    let xdg = prepare_xdg(dir.path());
    let drops = Arc::new(AtomicUsize::new(0));
    let loads = Arc::new(AtomicUsize::new(0));
    let drops_c = Arc::clone(&drops);
    let loads_c = Arc::clone(&loads);

    let cfg = AppConfig {
        active_model: "gigaam-v3".to_string(),
        transcription_mode: TranscriptionMode::Batch,
        idle_unload_minutes: 1,
        gigaam_live_experimental: true,
        ..Default::default()
    };

    let mut ctrl = Controller::spawn_with_all_hooks(
        xdg.clone(),
        cfg.clone(),
        Dictionary::default(),
        Box::new(move |kind, _, _, _| {
            loads_c.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(DropCountingBackend {
                kind: kind.clone(),
                drops: Arc::clone(&drops_c),
                stream_events_per_push: Vec::new(),
                finish_events: Vec::new(),
                batch_texts: Arc::new(Mutex::new(Vec::new())),
                fixed_batch: "ok".to_string(),
                push_idx: 0,
                finish_called: Arc::new(AtomicBool::new(false)),
            }))
        }),
        Box::new(RecordingSink {
            log: Arc::new(Mutex::new(SinkLog::default())),
            label: "idle".to_string(),
        }),
        mock_capture_factory(Vec::new(), Duration::ZERO, Arc::new(Mutex::new(Vec::new()))),
        false,
        Some(Duration::from_millis(120)),
        |_| {},
    );

    wait_until(Duration::from_secs(3), "GPU Standby", || {
        matches!(ctrl.status().state, EngineState::Standby { .. })
    });
    assert_eq!(drops.load(Ordering::SeqCst), 1, "GPU backend must be dropped on Standby");
    assert_eq!(ctrl.status().state.ipc_status(), "standby:gigaam-v3:Intel GPU");

    // Switching from Batch -> RealTime while in Standby must immediately reload and stay hot.
    let mut rt_cfg = cfg.clone();
    rt_cfg.transcription_mode = TranscriptionMode::RealTime;
    ctrl.send(ControllerCommand::UpdateConfig(rt_cfg));
    wait_until(Duration::from_secs(3), "Reloaded Ready on RealTime", || {
        matches!(ctrl.status().state, EngineState::Ready { .. })
    });
    thread::sleep(Duration::from_millis(300));
    assert!(
        matches!(ctrl.status().state, EngineState::Ready { .. }),
        "Real-Time mode must NEVER idle-unload VRAM"
    );
    assert_eq!(loads.load(Ordering::SeqCst), 2);

    // Switching to CPU TinyASR in Batch mode must also never idle-unload.
    let mut cpu_cfg = cfg.clone();
    cpu_cfg.idle_unload_minutes = 1;
    ctrl.send(ControllerCommand::UpdateConfig(cpu_cfg));
    ctrl.send(ControllerCommand::SwitchModel("tinyasr:en-ru-uk".to_string()));
    wait_until(Duration::from_secs(3), "TinyASR Ready", || {
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "tinyasr:en-ru-uk")
    });
    thread::sleep(Duration::from_millis(300));
    assert!(
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "tinyasr:en-ru-uk"),
        "CPU TinyASR must not idle-unload"
    );

    // idle_unload_minutes = 0 disables unload even for GPU Batch.
    let mut disabled_cfg = cfg;
    disabled_cfg.idle_unload_minutes = 0;
    ctrl.send(ControllerCommand::UpdateConfig(disabled_cfg));
    ctrl.send(ControllerCommand::SwitchModel("gigaam-v3".to_string()));
    wait_until(Duration::from_secs(3), "GigaAM Ready (unload disabled)", || {
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "gigaam-v3")
    });
    thread::sleep(Duration::from_millis(300));
    assert!(
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "gigaam-v3"),
        "idle_unload_minutes=0 must disable VRAM unload"
    );

    ctrl.shutdown();
}

#[test]
fn controller_parallel_load_while_recording_zero_cutoff() {
    let dir = tempdir().unwrap();
    let xdg = prepare_xdg(dir.path());
    let drops = Arc::new(AtomicUsize::new(0));
    let loads = Arc::new(AtomicUsize::new(0));
    let batch_lens = Arc::new(Mutex::new(Vec::<usize>::new()));
    let capture_starts = Arc::new(Mutex::new(Vec::<Instant>::new()));
    let sink_log = Arc::new(Mutex::new(SinkLog::default()));

    let drops_c = Arc::clone(&drops);
    let loads_c = Arc::clone(&loads);
    let batch_c = Arc::clone(&batch_lens);

    let cfg = AppConfig {
        active_model: "gigaam-v3".to_string(),
        transcription_mode: TranscriptionMode::Batch,
        idle_unload_minutes: 1,
        paste_mode: PasteMode::CopyOnly,
        vad_trim_silence: false,
        ..Default::default()
    };

    let mut ctrl = Controller::spawn_with_all_hooks(
        xdg,
        cfg,
        Dictionary::default(),
        Box::new(move |kind, _, _, _| {
            let n = loads_c.fetch_add(1, Ordering::SeqCst);
            if n >= 1 {
                // Simulate 250 ms OpenVINO warm reload from cache.
                thread::sleep(Duration::from_millis(250));
            }
            Ok(Box::new(DropCountingBackend {
                kind: kind.clone(),
                drops: Arc::clone(&drops_c),
                stream_events_per_push: Vec::new(),
                finish_events: Vec::new(),
                batch_texts: Arc::clone(&batch_c),
                fixed_batch: "параллельно".to_string(),
                push_idx: 0,
                finish_called: Arc::new(AtomicBool::new(false)),
            }))
        }),
        Box::new(RecordingSink {
            log: Arc::clone(&sink_log),
            label: "parallel".to_string(),
        }),
        mock_capture_factory(
            vec![vec![0.1f32; 1600]; 5], // 8000 samples total
            Duration::from_millis(20),
            Arc::clone(&capture_starts),
        ),
        false,
        Some(Duration::from_millis(100)),
        |_| {},
    );

    wait_until(Duration::from_secs(3), "Standby before record", || {
        matches!(ctrl.status().state, EngineState::Standby { .. })
    });

    let t_trigger = Instant::now();
    ctrl.send(ControllerCommand::Start);
    wait_until(Duration::from_secs(1), "capture started immediately", || {
        !capture_starts.lock().unwrap().is_empty()
    });
    let capture_latency = capture_starts.lock().unwrap()[0].duration_since(t_trigger);
    assert!(
        capture_latency < Duration::from_millis(100),
        "capture must start immediately in parallel with 250 ms model load, took {capture_latency:?}"
    );

    // Wait briefly so all 5 chunks are captured while model is still reloading, then Stop.
    thread::sleep(Duration::from_millis(140));
    ctrl.send(ControllerCommand::Stop);
    wait_until(Duration::from_secs(3), "parallel transcript completed", || {
        ctrl.status().history_len == 1
    });

    assert_eq!(batch_lens.lock().unwrap()[0], 8_000, "zero samples lost during parallel load");
    assert_eq!(sink_log.lock().unwrap().copies, vec!["параллельно".to_string()]);

    // Also test Cancel mid-parallel-load.
    wait_until(Duration::from_secs(3), "Standby again", || {
        matches!(ctrl.status().state, EngineState::Standby { .. })
    });
    ctrl.send(ControllerCommand::Start);
    thread::sleep(Duration::from_millis(30));
    ctrl.send(ControllerCommand::Cancel);
    wait_until(Duration::from_secs(3), "Ready after Cancel mid-load", || {
        matches!(ctrl.status().state, EngineState::Ready { .. })
    });

    ctrl.shutdown();
}

#[test]
fn live_chunk_spacing_and_punctuation_rules() {
    let dict = Dictionary::default();
    assert_eq!(
        format_live_chunk("Привет", &dict, false, false, false),
        Some(("Привет".to_string(), "Привет".to_string()))
    );
    assert_eq!(
        format_live_chunk("мир", &dict, false, true, false),
        Some(("мир".to_string(), " мир".to_string()))
    );
    assert_eq!(
        format_live_chunk(",", &dict, false, true, false),
        Some((",".to_string(), ",".to_string()))
    );
    assert_eq!(
        format_live_chunk("мир", &dict, true, true, true),
        Some(("мир".to_string(), "мир ".to_string()))
    );
    assert_eq!(format_live_chunk("   ", &dict, false, false, false), None);
}

#[test]
fn gigaam_live_drift_never_repeats_committed_sentence() {
    // Reproduce exact user feedback scenario: GigaAM revises the opening word ("3bo" -> "турбо")
    // while extending the utterance across multiple live decode passes.
    let committed: Vec<String> = vec!["При", "попытке", "включить", "потоковое", "реальное", "время", "3bo"]
        .into_iter()
        .map(String::from)
        .collect();
    let shifted: Vec<String> = vec![
        "При", "попытке", "включить", "потоковый", "режим", "турбо", "можно", "говорить",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let start = align_uncommitted_start(&committed, &shifted);
    assert!(
        start >= 6,
        "alignment must stay monotonic and never rewind to 0 when words shift (got {start})"
    );

    // End-to-end SlidingWindowStream with mutating opening words: ZERO sentence repetition!
    let hyps = vec![
        "При попытке включить 3bo можно",
        "При попытке включить 3bo можно говорить",
        "Попытке включить турбо можно говорить спокойно",
        "Попытке включить турбо можно говорить спокойно и чисто",
    ];
    let idx = Arc::new(AtomicUsize::new(0));
    let idx_c = Arc::clone(&idx);
    let mut cfg = LiveWindowConfig::gigaam_default();
    cfg.min_decode_sec = 0.2;
    cfg.decode_step_sec = 0.2;
    cfg.pause_commit_ms = 250;
    let mut stream = SlidingWindowStream::new(cfg, None, move |_| {
        let i = idx_c.fetch_add(1, Ordering::SeqCst);
        Ok(hyps[i.min(hyps.len() - 1)].to_string())
    });

    let speech = vec![0.15f32; 4_096];
    let mut commits = Vec::new();
    for _ in 0..5 {
        for ev in stream.push(&speech).unwrap() {
            if let StreamEvent::Commit(t) = ev {
                commits.push(t);
            }
        }
    }
    for ev in stream.finish().unwrap() {
        if let StreamEvent::Commit(t) = ev {
            commits.push(t);
        }
    }
    let joined = commits.join(" ").to_lowercase();
    assert!(
        joined.matches("включить").count() == 1,
        "repeated committed phrase detected: {joined:?}"
    );
}

#[test]
fn delayed_gpu_unload_on_tinyasr_switch_and_instant_reuse() {
    let dir = tempdir().unwrap();
    let xdg = prepare_xdg(dir.path());
    let giga_loads = Arc::new(AtomicUsize::new(0));
    let giga_drops = Arc::new(AtomicUsize::new(0));
    let turbo_drops = Arc::new(AtomicUsize::new(0));
    let gl = Arc::clone(&giga_loads);
    let gd = Arc::clone(&giga_drops);
    let td = Arc::clone(&turbo_drops);

    let whisper_dir = xdg.models_dir.join("whisper-large-v3-turbo-fp16-ov");
    fs::create_dir_all(&whisper_dir).unwrap();
    fs::write(whisper_dir.join("config.json"), b"{}").unwrap();
    fs::write(whisper_dir.join("openvino_encoder_model.xml"), b"<n/>").unwrap();

    let cfg = AppConfig {
        active_model: "gigaam-v3".to_string(),
        idle_unload_minutes: 0,
        ..Default::default()
    };

    let mut ctrl = Controller::spawn_with_timing_hooks(
        xdg,
        cfg,
        Dictionary::default(),
        Box::new(move |kind, _, _, _| {
            let drops = match kind {
                ModelKind::GigaAmV3E2eRnnt => {
                    gl.fetch_add(1, Ordering::SeqCst);
                    Arc::clone(&gd)
                }
                ModelKind::WhisperLargeV3Turbo => Arc::clone(&td),
                _ => Arc::new(AtomicUsize::new(0)),
            };
            Ok(Box::new(DropCountingBackend {
                kind: kind.clone(),
                drops,
                stream_events_per_push: Vec::new(),
                finish_events: Vec::new(),
                batch_texts: Arc::new(Mutex::new(Vec::new())),
                fixed_batch: "ok".to_string(),
                push_idx: 0,
                finish_called: Arc::new(AtomicBool::new(false)),
            }))
        }),
        Box::new(RecordingSink {
            log: Arc::new(Mutex::new(SinkLog::default())),
            label: "grace".to_string(),
        }),
        mock_capture_factory(Vec::new(), Duration::ZERO, Arc::new(Mutex::new(Vec::new()))),
        false,
        None,
        Some(Duration::from_millis(250)),
        |_| {},
    );

    wait_until(Duration::from_secs(3), "GigaAM Ready", || {
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "gigaam-v3")
    });

    // Switch GPU -> TinyASR: GPU stays retired (not dropped yet).
    ctrl.send(ControllerCommand::SwitchModel("tinyasr:en-ru-uk".to_string()));
    wait_until(Duration::from_secs(3), "TinyASR Ready", || {
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "tinyasr:en-ru-uk")
    });
    assert_eq!(giga_drops.load(Ordering::SeqCst), 0, "GPU worker must stay alive during grace window");

    // Switch back within grace -> reused with ZERO extra load!
    ctrl.send(ControllerCommand::SwitchModel("gigaam-v3".to_string()));
    wait_until(Duration::from_secs(3), "GigaAM reused", || {
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "gigaam-v3")
    });
    assert_eq!(giga_loads.load(Ordering::SeqCst), 1, "retired GPU worker must be reused");

    // Switch GPU -> TinyASR and let grace expire -> GPU worker dropped!
    ctrl.send(ControllerCommand::SwitchModel("tinyasr:en-ru-uk".to_string()));
    wait_until(Duration::from_secs(3), "TinyASR Ready 2", || {
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "tinyasr:en-ru-uk")
    });
    wait_until(Duration::from_secs(2), "retired GPU dropped after grace", || {
        giga_drops.load(Ordering::SeqCst) == 1
    });

    // Switch GPU -> TinyASR -> DIFFERENT GPU: first GPU dropped IMMEDIATELY.
    ctrl.send(ControllerCommand::SwitchModel("whisper-turbo".to_string()));
    wait_until(Duration::from_secs(3), "Whisper Ready", || {
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "whisper-turbo")
    });
    ctrl.send(ControllerCommand::SwitchModel("tinyasr:en-ru-uk".to_string()));
    wait_until(Duration::from_secs(3), "TinyASR Ready 3", || {
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "tinyasr:en-ru-uk")
    });
    ctrl.send(ControllerCommand::SwitchModel("gigaam-v3".to_string()));
    wait_until(Duration::from_secs(3), "GigaAM replaces retired Whisper", || {
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "gigaam-v3")
    });
    assert_eq!(turbo_drops.load(Ordering::SeqCst), 1, "different GPU must drop previous immediately");

    ctrl.shutdown();
}

#[test]
fn preloaded_tinyasr_instant_cpu_fallback_on_gpu_failure() {
    use arc_voice::controller::FallbackNotice;

    struct FailingGpuBackend {
        kind: ModelKind,
    }
    impl AsrBackend for FailingGpuBackend {
        fn kind(&self) -> ModelKind {
            self.kind.clone()
        }
        fn capabilities(&self) -> BackendCapabilities {
            capabilities_for(&self.kind)
        }
        fn transcribe_batch(
            &mut self,
            _pcm_16k: &[f32],
            _req: &TranscribeRequest,
        ) -> anyhow::Result<TranscribeResult> {
            anyhow::bail!("simulated GPU worker crash")
        }
    }

    let dir = tempdir().unwrap();
    let xdg = prepare_xdg(dir.path());
    let sink_log = Arc::new(Mutex::new(SinkLog::default()));
    let events = Arc::new(Mutex::new(Vec::<ControllerEvent>::new()));
    let ev_c = Arc::clone(&events);
    let cpu_drops = Arc::new(AtomicUsize::new(0));
    let cd = Arc::clone(&cpu_drops);

    let cfg = AppConfig {
        active_model: "gigaam-v3".to_string(),
        keep_tinyasr_preloaded: true,
        idle_unload_minutes: 0,
        paste_mode: PasteMode::CopyOnly,
        vad_trim_silence: false,
        ..Default::default()
    };

    let mut ctrl = Controller::spawn_with_all_hooks(
        xdg,
        cfg.clone(),
        Dictionary::default(),
        Box::new(move |kind, _, _, _| match kind {
            ModelKind::TinyAsr { .. } => Ok(Box::new(DropCountingBackend {
                kind: kind.clone(),
                drops: Arc::clone(&cd),
                stream_events_per_push: Vec::new(),
                finish_events: Vec::new(),
                batch_texts: Arc::new(Mutex::new(Vec::new())),
                fixed_batch: "резерв cpu".to_string(),
                push_idx: 0,
                finish_called: Arc::new(AtomicBool::new(false)),
            })),
            _ => Ok(Box::new(FailingGpuBackend { kind: kind.clone() })),
        }),
        Box::new(RecordingSink {
            log: Arc::clone(&sink_log),
            label: "fallback".to_string(),
        }),
        mock_capture_factory(
            vec![vec![0.1f32; 3200]],
            Duration::ZERO,
            Arc::new(Mutex::new(Vec::new())),
        ),
        false,
        None,
        move |ev| ev_c.lock().unwrap().push(ev),
    );

    wait_until(Duration::from_secs(3), "GigaAM Ready", || {
        matches!(&ctrl.status().state, EngineState::Ready { model_id, .. } if model_id == "gigaam-v3")
    });

    ctrl.send(ControllerCommand::Start);
    thread::sleep(Duration::from_millis(40));
    ctrl.send(ControllerCommand::Stop);
    wait_until(Duration::from_secs(3), "CPU fallback transcript delivered", || {
        ctrl.status().history_len == 1
    });

    assert_eq!(sink_log.lock().unwrap().copies, vec!["резерв cpu".to_string()]);
    assert!(events.lock().unwrap().iter().any(|e| matches!(
        e,
        ControllerEvent::FallbackNotice(FallbackNotice::GpuRuntimeErrorCpuFallback { .. })
    )));

    // Turning keep_tinyasr_preloaded off releases the preloaded CPU backend.
    let mut off_cfg = cfg;
    off_cfg.keep_tinyasr_preloaded = false;
    ctrl.send(ControllerCommand::UpdateConfig(off_cfg));
    wait_until(Duration::from_secs(2), "standby CPU dropped", || {
        cpu_drops.load(Ordering::SeqCst) == 1
    });

    ctrl.shutdown();
}

#[test]
fn languages_catalog_99_whisper_native_and_cross_lang_search() {
    use arc_voice::languages::{
        WHISPER_LANGUAGES, display_subtitle, display_title, languages_for_model,
        matches_language_query,
    };
    use arc_voice::ui::i18n::UiLang;

    assert_eq!(WHISPER_LANGUAGES.len(), 100, "Whisper v3/Turbo catalog must have all 100 official languages (99 + yue)");
    let mut codes = std::collections::BTreeSet::new();
    for entry in WHISPER_LANGUAGES {
        assert!(codes.insert(entry.code), "duplicate language code: {}", entry.code);
    }

    let whisper_spec = languages_for_model(&ModelKind::WhisperLargeV3Turbo, None);
    assert!(whisper_spec.allow_auto);
    assert!(!whisper_spec.locked_single);
    assert_eq!(whisper_spec.entries.len(), 100);

    let arabic = whisper_spec
        .entries
        .iter()
        .find(|e| e.code == "ar")
        .expect("Arabic must exist");
    assert_eq!(display_title(arabic), "العربية");
    assert!(display_subtitle(arabic, UiLang::En).contains("Arabic"));
    assert!(display_subtitle(arabic, UiLang::Ru).contains("Арабский"));
    for query in ["arabic", "ARAB", "араб", "ar", "العربية"] {
        assert!(
            matches_language_query(arabic, query),
            "query {query:?} must match Arabic"
        );
    }

    let giga_spec = languages_for_model(&ModelKind::GigaAmV3E2eRnnt, None);
    assert!(!giga_spec.allow_auto);
    assert!(giga_spec.locked_single);
    assert_eq!(giga_spec.entries.len(), 1);
    assert_eq!(giga_spec.entries[0].code, "ru");

    let tiny_spec = languages_for_model(
        &ModelKind::TinyAsr {
            pack_id: "fr-de".to_string(),
        },
        None,
    );
    assert!(tiny_spec.allow_auto);
    assert!(!tiny_spec.locked_single);
    assert_eq!(tiny_spec.entries.len(), 2);

    // Config defaults updated to 6.0 s (6000 ms) for gentler VAD auto-stop.
    let def = AppConfig::default();
    assert_eq!(def.vad_auto_stop_pause_ms, 6000);
    assert!(!def.keep_tinyasr_preloaded);
    assert!(!def.gigaam_live_warning_dismissed);
    assert!(!def.realtime_autostop_warning_dismissed);
}
