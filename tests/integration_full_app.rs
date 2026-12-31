// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Whole-application cross-subsystem integration tests for BRT ArcVoice v4.

#[path = "support/models.rs"]
#[allow(dead_code)]
mod models;

#[path = "support/runtime.rs"]
mod runtime;

use arc_voice::asr::{
    AsrBackend, BackendCapabilities, ModelKind, TranscribeRequest, TranscribeResult, capabilities_for,
};
use arc_voice::audio::capture::AudioCaptureHandle;
use arc_voice::audio::chimes::synthesize_wav;
use arc_voice::config::{AppConfig, PasteMode, TranscriptionMode, XdgPaths};
use arc_voice::controller::{
    CaptureFactory, Controller, ControllerCommand, ControllerEvent, EngineState, OutputSink,
};
use arc_voice::ipc::{IpcCommand, IpcServer, SingleInstanceLock, send_command};
use arc_voice::logging::RotatingWriter;
use arc_voice::postprocess::dictionary::{Dictionary, ReplacementRule};
use arc_voice::ui::i18n::{STRINGS_EN, STRINGS_RU};
use arc_voice::wayland::clipboard::ClipboardSnapshot;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

#[derive(Default)]
struct FullSinkState {
    copies: Vec<String>,
    pastes: Vec<bool>,
}

struct FullSink(Arc<Mutex<FullSinkState>>);

impl OutputSink for FullSink {
    fn save_clipboard(&mut self) -> Option<ClipboardSnapshot> {
        Some(ClipboardSnapshot {
            mime: "text/plain;charset=utf-8".to_string(),
            bytes: b"ORIG".to_vec(),
        })
    }
    fn copy_text(&mut self, text: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().copies.push(text.to_string());
        Ok(())
    }
    fn restore_clipboard(&mut self, _snapshot: &ClipboardSnapshot) -> anyhow::Result<()> {
        Ok(())
    }
    fn send_paste(&mut self, with_shift: bool) -> anyhow::Result<bool> {
        self.0.lock().unwrap().pastes.push(with_shift);
        Ok(true)
    }
}

struct DummyCap;
impl AudioCaptureHandle for DummyCap {
    fn stop(self: Box<Self>) -> Vec<f32> {
        vec![0.1f32; 16_000]
    }
    fn cancel(self: Box<Self>) {}
}

struct DummyBackend(ModelKind);
impl AsrBackend for DummyBackend {
    fn kind(&self) -> ModelKind {
        self.0.clone()
    }
    fn capabilities(&self) -> BackendCapabilities {
        capabilities_for(&self.0)
    }
    fn transcribe_batch(
        &mut self,
        pcm_16k: &[f32],
        _req: &TranscribeRequest,
    ) -> anyhow::Result<TranscribeResult> {
        Ok(TranscribeResult {
            text: format!("{} арквойс", self.0.id()),
            detected_language: Some("ru".to_string()),
            duration_sec: pcm_16k.len() as f32 / 16_000.0,
            elapsed_sec: 0.01,
        })
    }
}

fn setup_sandbox(dir: &std::path::Path) -> XdgPaths {
    let mut xdg = XdgPaths::discover();
    xdg.config_dir = dir.join("cfg");
    xdg.data_dir = dir.join("data");
    xdg.models_dir = dir.join("models");
    xdg.runtime_dir_managed = dir.join("runtime");
    xdg.cache_dir = dir.join("cache");
    xdg.ov_cache_dir = dir.join("ov_cache");
    xdg.runtime_ipc_dir = dir.join("run");
    fs::create_dir_all(&xdg.config_dir).unwrap();
    fs::create_dir_all(&xdg.cache_dir).unwrap();
    fs::create_dir_all(&xdg.runtime_ipc_dir).unwrap();

    let tiny = xdg.models_dir.join("tinyasr");
    fs::create_dir_all(&tiny).unwrap();
    fs::write(tiny.join("en-ru-uk.tzf"), b"x").unwrap();
    fs::write(tiny.join("silero_vad.onnx"), b"x").unwrap();

    let giga = xdg.models_dir.join("gigaam-v3-e2e-rnnt-ov");
    models::gigaam(&giga);

    let rt = xdg.runtime_dir_managed.join("runtime/lib/intel64");
    fs::create_dir_all(&rt).unwrap();
    runtime::write_runtime(&rt, &xdg.runtime_dir_managed.join("runtime/3rdparty/tbb/lib"));
    xdg
}

fn wait_for<F: Fn() -> bool>(timeout: Duration, pred: F) {
    let dl = Instant::now() + timeout;
    while Instant::now() < dl {
        if pred() {
            return;
        }
        thread::sleep(Duration::from_millis(15));
    }
    panic!("timeout waiting for condition");
}

#[test]
fn full_app_ipc_lock_controller_config_dict_hotreload_and_standby_cycle() {
    let dir = tempdir().unwrap();
    let xdg = setup_sandbox(dir.path());
    let _lock = SingleInstanceLock::try_acquire(xdg.instance_lock())
        .unwrap()
        .expect("primary instance lock");
    assert!(
        SingleInstanceLock::try_acquire(xdg.instance_lock())
            .unwrap()
            .is_none(),
        "second instance lock must be denied"
    );

    let cfg = AppConfig {
        active_model: "gigaam-v3".to_string(),
        transcription_mode: TranscriptionMode::Batch,
        paste_mode: PasteMode::CtrlV,
        idle_unload_minutes: 1,
        vad_trim_silence: false,
        ..Default::default()
    };
    let sink_state = Arc::new(Mutex::new(FullSinkState::default()));
    let cap_factory: CaptureFactory = Box::new(|_, _| Ok(Box::new(DummyCap)));
    let events = Arc::new(Mutex::new(Vec::<ControllerEvent>::new()));
    let ev_c = Arc::clone(&events);

    let ctrl = Arc::new(Mutex::new(Some(Controller::spawn_with_all_hooks(
        xdg.clone(),
        cfg.clone(),
        Dictionary::default(),
        Box::new(|kind, _, _, _| Ok(Box::new(DummyBackend(kind.clone())))),
        Box::new(FullSink(Arc::clone(&sink_state))),
        cap_factory,
        false,
        Some(Duration::from_millis(150)),
        move |ev| ev_c.lock().unwrap().push(ev),
    ))));

    let ctrl_ipc = Arc::clone(&ctrl);
    let mut ipc = IpcServer::bind(xdg.ipc_socket(), move |cmd| {
        let g = ctrl_ipc.lock().unwrap();
        let Some(c) = g.as_ref() else {
            return "stopped".to_string();
        };
        match cmd {
            IpcCommand::Toggle => {
                c.send(ControllerCommand::Toggle);
                "ok:toggle".to_string()
            }
            IpcCommand::Start => {
                c.send(ControllerCommand::Start);
                "ok:start".to_string()
            }
            IpcCommand::Stop => {
                c.send(ControllerCommand::Stop);
                "ok:stop".to_string()
            }
            IpcCommand::Cancel => {
                c.send(ControllerCommand::Cancel);
                "ok:cancel".to_string()
            }
            IpcCommand::Show => "ok:show".to_string(),
            IpcCommand::Status => c.status().state.ipc_status(),
            IpcCommand::Quit => "ok:quit".to_string(),
        }
    })
    .unwrap();

    let sock = xdg.ipc_socket();
    wait_for(Duration::from_secs(3), || {
        send_command(&sock, IpcCommand::Status, Duration::from_secs(1))
            .is_ok_and(|s| s == "ready:gigaam-v3:Intel GPU")
    });

    // Hot-reload dictionary & switch paste mode to Ctrl+Shift+V.
    let mut dict = Dictionary::default();
    dict.add_rule(ReplacementRule::literal("r1", "арквойс", "ArcVoice"))
        .unwrap();
    let mut next_cfg = cfg.clone();
    next_cfg.paste_mode = PasteMode::CtrlShiftV;
    if let Some(c) = ctrl.lock().unwrap().as_ref() {
        c.send(ControllerCommand::UpdateDictionary(dict));
        c.send(ControllerCommand::UpdateConfig(next_cfg));
    }

    // Wait for idle VRAM unload -> Standby.
    wait_for(Duration::from_secs(3), || {
        send_command(&sock, IpcCommand::Status, Duration::from_secs(1))
            .is_ok_and(|s| s == "standby:gigaam-v3:Intel GPU")
    });

    // Wake from Standby via IPC Start -> Stop.
    assert_eq!(send_command(&sock, IpcCommand::Start, Duration::from_secs(1)).unwrap(), "ok:start");
    wait_for(Duration::from_secs(2), || {
        send_command(&sock, IpcCommand::Status, Duration::from_secs(1))
            .is_ok_and(|s| s.starts_with("recording:"))
    });
    assert_eq!(send_command(&sock, IpcCommand::Stop, Duration::from_secs(1)).unwrap(), "ok:stop");
    wait_for(Duration::from_secs(3), || {
        sink_state.lock().unwrap().copies.len() == 1
    });

    // Toggle -> Cancel leaves history untouched.
    assert_eq!(send_command(&sock, IpcCommand::Toggle, Duration::from_secs(1)).unwrap(), "ok:toggle");
    assert_eq!(send_command(&sock, IpcCommand::Cancel, Duration::from_secs(1)).unwrap(), "ok:cancel");
    assert_eq!(send_command(&sock, IpcCommand::Show, Duration::from_secs(1)).unwrap(), "ok:show");

    // Rapid model switch.
    if let Some(c) = ctrl.lock().unwrap().as_ref() {
        c.send(ControllerCommand::SwitchModel("tinyasr:en-ru-uk".to_string()));
    }
    wait_for(Duration::from_secs(3), || {
        send_command(&sock, IpcCommand::Status, Duration::from_secs(1))
            .is_ok_and(|s| s == "ready:tinyasr:en-ru-uk:CPU")
    });

    assert_eq!(send_command(&sock, IpcCommand::Quit, Duration::from_secs(1)).unwrap(), "ok:quit");
    ipc.stop();
    if let Some(mut c) = ctrl.lock().unwrap().take() {
        c.shutdown();
    }

    let st = sink_state.lock().unwrap();
    assert_eq!(st.copies, vec!["gigaam-v3 ArcVoice".to_string()]);
    assert_eq!(st.pastes, vec![true]); // hot-reloaded Ctrl+Shift+V
}

#[test]
fn full_app_corrupted_state_recovery_and_log_rotation() {
    let dir = tempdir().unwrap();
    let xdg = setup_sandbox(dir.path());
    fs::write(xdg.config_file(), "{ broken json").unwrap();
    fs::write(xdg.dictionary_file(), "[not-a-dict").unwrap();

    let cfg = AppConfig::load_from_file(&xdg.config_file());
    let dict = Dictionary::load_from_file(&xdg.dictionary_file());
    assert_eq!(cfg.active_model, "tinyasr:en-ru-uk");
    assert!(dict.rules.is_empty());

    // Log rotation caps file size cleanly.
    let log_path = xdg.log_file();
    let mut writer = RotatingWriter::open(log_path.clone(), 512, 2).unwrap();
    for i in 0..40 {
        writer
            .write_line(&format!(
                "INFO arc_voice: test log entry #{i} payload_padding_1234567890"
            ))
            .unwrap();
    }
    assert!(log_path.exists());
    assert!(log_path.with_file_name("arcvoice.log.1").exists());
    assert!(fs::metadata(&log_path).unwrap().len() <= 768);

    // Corrupted audio file emits Error without crashing or losing Ready state.
    let bad_audio = dir.path().join("corrupt.ogg");
    fs::write(&bad_audio, b"not valid audio bytes").unwrap();
    let events = Arc::new(Mutex::new(Vec::<ControllerEvent>::new()));
    let ev_c = Arc::clone(&events);
    let mut ctrl = Controller::spawn_with_hooks(
        xdg,
        cfg,
        dict,
        Box::new(|kind, _, _, _| Ok(Box::new(DummyBackend(kind.clone())))),
        Box::new(FullSink(Arc::new(Mutex::new(FullSinkState::default())))),
        false,
        move |ev| ev_c.lock().unwrap().push(ev),
    );
    wait_for(Duration::from_secs(3), || {
        matches!(ctrl.status().state, EngineState::Ready { .. })
    });
    ctrl.send(ControllerCommand::TranscribeFile(bad_audio));
    wait_for(Duration::from_secs(3), || {
        events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, ControllerEvent::Error(_)))
    });
    wait_for(Duration::from_secs(3), || {
        matches!(ctrl.status().state, EngineState::Ready { .. })
    });
    ctrl.shutdown();
}

#[test]
fn full_app_multiformat_audio_file_pipeline_via_ffmpeg() {
    let dir = tempdir().unwrap();
    let xdg = setup_sandbox(dir.path());
    let wav_path = dir.path().join("src.wav");
    let ogg_path = dir.path().join("src.ogg");
    let flac_path = dir.path().join("src.flac");
    fs::write(&wav_path, synthesize_wav(&[(440.0, 0.25)], 16_000, 0.2)).unwrap();

    for (dst, args) in [
        (&ogg_path, vec!["-y", "-i", wav_path.to_str().unwrap(), "-c:a", "libopus", ogg_path.to_str().unwrap()]),
        (&flac_path, vec!["-y", "-i", wav_path.to_str().unwrap(), flac_path.to_str().unwrap()]),
    ] {
        let status = Command::new("ffmpeg")
            .args(["-v", "error"])
            .args(args)
            .status()
            .expect("ffmpeg must be available");
        assert!(status.success(), "ffmpeg failed creating {}", dst.display());
    }

    let mut dict = Dictionary::default();
    dict.add_rule(ReplacementRule::literal("1", "арквойс", "ArcVoice"))
        .unwrap();
    let sink_state = Arc::new(Mutex::new(FullSinkState::default()));
    let mut ctrl = Controller::spawn_with_hooks(
        xdg,
        AppConfig {
            active_model: "tinyasr:en-ru-uk".to_string(),
            vad_trim_silence: false,
            ..Default::default()
        },
        dict,
        Box::new(|kind, _, _, _| Ok(Box::new(DummyBackend(kind.clone())))),
        Box::new(FullSink(Arc::clone(&sink_state))),
        false,
        |_| {},
    );

    wait_for(Duration::from_secs(3), || {
        matches!(ctrl.status().state, EngineState::Ready { .. })
    });
    for p in [wav_path, ogg_path, flac_path] {
        ctrl.send(ControllerCommand::TranscribeFile(p));
    }
    wait_for(Duration::from_secs(5), || ctrl.status().history_len == 3);
    // Verify history cap at 20 items.
    let extra_wav = dir.path().join("extra.wav");
    fs::write(&extra_wav, synthesize_wav(&[(520.0, 0.1)], 16_000, 0.2)).unwrap();
    for _ in 0..22 {
        ctrl.send(ControllerCommand::TranscribeFile(extra_wav.clone()));
    }
    wait_for(Duration::from_secs(8), || ctrl.status().history_len == 20);
    ctrl.shutdown();

    let st = sink_state.lock().unwrap();
    assert_eq!(st.copies.len(), 25);
    assert!(st.copies.iter().all(|c| c.contains("ArcVoice")));
    assert!(st.pastes.is_empty(), "file transcription must never auto-paste");
}

#[test]
fn full_app_cli_surface_and_i18n_phase3_completeness() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_arc-voice"));

    let help = Command::new(&exe).arg("--help").output().unwrap();
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(help_text.contains("--live"), "usage must document --live flag");
    assert!(help_text.contains("--precompile"));

    let bad_flag = Command::new(&exe).arg("--definitely-unknown").output().unwrap();
    assert!(!bad_flag.status.success());

    let bad_pre = Command::new(&exe)
        .args([
            "--precompile",
            "tinyasr:en-ru-uk",
            "--model-dir",
            "/tmp",
            "--cache-dir",
            "/tmp",
            "--runtime-dir",
            "/home/fqu/.cache/arcvoice-v4-spike/openvino/openvino_genai_ubuntu24_2026.5.1.0_x86_64",
        ])
        .output()
        .unwrap();
    assert!(!bad_pre.status.success());

    // Confirm Phase 2 placeholder strings were replaced with real Phase 3 copy.
    for s in [
        STRINGS_EN.lbl_mode_realtime_tiny_desc,
        STRINGS_EN.lbl_mode_realtime_gpu_desc,
        STRINGS_EN.lbl_mode_realtime_gpu_optin_desc,
        STRINGS_EN.lbl_mode_realtime_batch_only_desc,
        STRINGS_EN.lbl_status_standby,
        STRINGS_RU.lbl_mode_realtime_tiny_desc,
        STRINGS_RU.lbl_mode_realtime_gpu_desc,
        STRINGS_RU.lbl_mode_realtime_gpu_optin_desc,
        STRINGS_RU.lbl_mode_realtime_batch_only_desc,
        STRINGS_RU.lbl_status_standby,
    ] {
        assert!(!s.trim().is_empty());
        assert!(!s.contains("Phase 3"), "leftover placeholder in EN: {s}");
        assert!(!s.contains("Фазе 3"), "leftover placeholder in RU: {s}");
    }
}

#[test]
fn fresh_inventory_activates_cpu_or_gpu_in_either_install_order_and_recovers_on_reset() {
    for order in ["cpu", "runtime-first", "model-first", "import"] {
        let tmp = tempdir().unwrap();
        let paths = setup_sandbox(tmp.path());
        let models = tmp.path().join("uninstalled");
        let runtime = tmp.path().join("unpacked");
        fs::rename(&paths.models_dir, &models).unwrap();
        fs::rename(&paths.runtime_dir_managed, &runtime).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut controller = Controller::spawn_with_hooks(
            paths.clone(),
            AppConfig::default(),
            Dictionary::default(),
            Box::new(|kind, _, _, _| Ok(Box::new(DummyBackend(kind.clone())))),
            Box::new(FullSink(Default::default())),
            false,
            move |event| {
                if let ControllerEvent::StateChanged(state) = event {
                    tx.send(state).unwrap();
                }
            },
        );
        let next = || {
            rx.recv_timeout(Duration::from_secs(2))
                .unwrap_or_else(|_| panic!("missing transition for {order}"))
        };
        assert!(matches!(next(), EngineState::NoModel));
        fs::create_dir(&paths.models_dir).unwrap();
        let install_runtime = || {
            fs::rename(&runtime, &paths.runtime_dir_managed).unwrap();
            controller.send(ControllerCommand::RefreshModels);
        };
        let expected = if order == "cpu" || order == "import" {
            if order == "cpu" {
                fs::rename(models.join("tinyasr"), paths.models_dir.join("tinyasr")).unwrap();
                controller.send(ControllerCommand::RefreshModels);
            } else {
                let mut cfg = AppConfig::default();
                cfg.custom_model_paths
                    .insert("tinyasr".into(), models.join("tinyasr"));
                controller.send(ControllerCommand::UpdateConfig(cfg));
            }
            "tinyasr:en-ru-uk"
        } else {
            if order == "runtime-first" {
                install_runtime();
            }
            let name = "gigaam-v3-e2e-rnnt-ov";
            fs::rename(models.join(name), paths.models_dir.join(name)).unwrap();
            controller.send(ControllerCommand::RefreshModels);
            if order == "model-first" {
                install_runtime();
            }
            "gigaam-v3"
        };
        let mut state = next();
        while matches!(state, EngineState::NoModel) {
            state = next();
        }
        assert!(
            matches!(state,EngineState::LoadingModel(ref id) if id==expected),
            "{state:?}"
        );
        assert!(matches!(next(),EngineState::Ready{model_id,..} if model_id==expected));
        if order == "import" {
            controller.send(ControllerCommand::UpdateConfig(AppConfig::default()));
            assert!(matches!(next(), EngineState::NoModel));
            assert_eq!(fs::read(models.join("tinyasr/en-ru-uk.tzf")).unwrap(), b"x");
        }
        controller.shutdown();
    }
}

#[test]
fn disconnected_audio_never_transcribes_incomplete_batch_or_stops_the_next_session() {
    use arc_voice::controller::CaptureFailure;
    let dir = tempdir().unwrap();
    let cfg = AppConfig {
        active_model: "tinyasr:en-ru-uk".into(),
        transcription_mode: TranscriptionMode::Batch,
        paste_mode: PasteMode::CopyOnly,
        chimes_muted: true,
        ..Default::default()
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let (events, received) = std::sync::mpsc::channel();
    let sink = Arc::new(Mutex::new(FullSinkState::default()));
    let mut ctrl = Controller::spawn_with_all_hooks(
        setup_sandbox(dir.path()),
        cfg,
        Dictionary::default(),
        Box::new(|kind, _, _, _| Ok(Box::new(DummyBackend(kind.clone())))),
        Box::new(FullSink(sink.clone())),
        Box::new(move |req, _| {
            assert!(req.retain_pcm);
            tx.send(req.interrupted).unwrap();
            Ok(Box::new(DummyCap))
        }),
        false,
        None,
        move |ev| { events.send(ev).unwrap(); },
    );
    let limit = Duration::from_secs(3);
    ctrl.send(ControllerCommand::Start);
    let stale = rx.recv_timeout(limit).unwrap();
    ctrl.send(ControllerCommand::Cancel);
    ctrl.send(ControllerCommand::Start);
    let current = rx.recv_timeout(limit).unwrap();
    stale();
    ctrl.send(ControllerCommand::ShowWindow);
    while !matches!(received.recv_timeout(limit).unwrap(), ControllerEvent::ShowWindow) {}
    assert!(ctrl.status().state.is_recording());
    current();
    wait_for(limit, || matches!(ctrl.status().state, EngineState::Ready { .. }));
    assert!(received.try_iter().any(|e| matches!(e, ControllerEvent::CaptureFailed(CaptureFailure::InputLost))));
    assert!(sink.lock().unwrap().copies.is_empty());
    assert_eq!(ctrl.status().history_len, 0);
    ctrl.send(ControllerCommand::Start);
    let _next = rx.recv_timeout(limit).unwrap();
    ctrl.send(ControllerCommand::Stop);
    wait_for(limit, || ctrl.status().history_len == 1);
    ctrl.shutdown();
}

#[test]
fn live_overrun_and_decoder_failure_stop_capture_without_waiting_for_user_input() {
    use arc_voice::controller::CaptureFailure;
    for overload in [true, false] {
        let dir = tempdir().unwrap();
        let cfg = AppConfig {
            active_model: "tinyasr:en-ru-uk".into(),
            transcription_mode: TranscriptionMode::RealTime,
            paste_mode: PasteMode::CopyOnly,
            chimes_muted: true,
            ..Default::default()
        };
        let (events, received) = std::sync::mpsc::channel();
        let mut ctrl = Controller::spawn_with_all_hooks(
            setup_sandbox(dir.path()),
            cfg,
            Dictionary::default(),
            Box::new(|kind, _, _, _| Ok(Box::new(DummyBackend(kind.clone())))),
            Box::new(FullSink(Arc::default())),
            Box::new(move |req, mut chunk| {
                assert!(!req.retain_pcm);
                if overload {
                    for _ in 0..200 {
                        chunk(&[0.1; 1024]);
                    }
                }
                Ok(Box::new(DummyCap))
            }),
            false,
            None,
            move |ev| { events.send(ev).unwrap(); },
        );
        ctrl.send(ControllerCommand::Start);
        let limit = Duration::from_secs(3);
        loop {
            match received.recv_timeout(limit).unwrap() {
                ControllerEvent::Error(message) if !overload => {
                    assert!(message.contains("does not support live"));
                    break;
                }
                ControllerEvent::CaptureFailed(CaptureFailure::Overloaded) if overload => break,
                _ => {}
            }
        }
        wait_for(limit, || matches!(ctrl.status().state, EngineState::Ready { .. }));
        assert_eq!(ctrl.status().history_len, 0);
        ctrl.shutdown();
    }
}

#[test]
fn replacing_a_per_pack_vad_source_reloads_the_active_gpu_once_per_change() {
    use arc_voice::controller::find_shared_vad_path;
    let dir = tempdir().unwrap();
    let xdg = setup_sandbox(dir.path());
    let mut cfg = AppConfig {
        active_model: "gigaam-v3".into(),
        chimes_muted: true,
        ..Default::default()
    };
    let default = xdg.models_dir.join("tinyasr/silero_vad.onnx");
    let (tx, rx) = std::sync::mpsc::channel();
    let mut ctrl = Controller::spawn_with_all_hooks(
        xdg,
        cfg.clone(),
        Dictionary::default(),
        Box::new(move |kind, cfg, dirs, _| {
            assert_eq!(kind.id(), "gigaam-v3");
            tx.send(find_shared_vad_path(cfg, dirs)).unwrap();
            Ok(Box::new(DummyBackend(kind.clone())))
        }),
        Box::new(FullSink(Arc::default())),
        Box::new(|_, _| unreachable!()),
        false,
        None,
        |_| {},
    );
    let limit = Duration::from_secs(3);
    assert_eq!(rx.recv_timeout(limit).unwrap(), Some(default.clone()));
    for (name, id) in [("imported", "tinyasr:en-ru-uk"), ("other", "tinyasr")] {
        let custom = dir.path().join(name);
        fs::create_dir(&custom).unwrap();
        fs::write(custom.join("en-ru-uk.tzf"), b"x").unwrap();
        fs::write(custom.join("silero_vad.onnx"), b"y").unwrap();
        cfg.custom_model_paths.clear();
        cfg.custom_model_paths.insert(id.to_owned(), custom.clone());
        ctrl.send(ControllerCommand::UpdateConfig(cfg.clone()));
        ctrl.send(ControllerCommand::RefreshModels);
        assert_eq!(rx.recv_timeout(limit).unwrap(), Some(custom.join("silero_vad.onnx")));
    }
    cfg.custom_model_paths.clear();
    ctrl.send(ControllerCommand::UpdateConfig(cfg));
    assert_eq!(rx.recv_timeout(limit).unwrap(), Some(default));
    ctrl.shutdown();
    assert_eq!(rx.try_iter().count(), 0);
}
