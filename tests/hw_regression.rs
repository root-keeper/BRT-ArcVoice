// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Hardware & real-model regression suite.
//!
//! Run with `LD_LIBRARY_PATH` unset to prove self-contained OpenVINO `dlopen` preloading:
//! ```sh
//! env -u LD_LIBRARY_PATH \
//!   CARGO_HOME=/home/fqu/.cache/arcvoice-v4-spike/cargo-home \
//!   CARGO_TARGET_DIR=/home/fqu/.cache/arcvoice-v4-spike/v4-target \
//!   cargo test --release --test hw_regression -- --ignored --test-threads=1 --nocapture
//! ```

use arc_voice::asr::gigaam_backend::{GigaAmOpenVinoBackend, SpmVocab, extract_log_mel_htk};
use arc_voice::asr::openvino_rt::{resolve_runtime_layout, run_precompile_subprocess};
use arc_voice::asr::tinyasr_backend::TinyAsrBackend;
use arc_voice::asr::whisper_backend::WhisperOpenVinoBackend;
use arc_voice::asr::{AsrBackend, ModelKind, StreamEvent, TranscribeRequest};
use arc_voice::audio::file_decode::decode_audio_file;
use arc_voice::audio::vad::{DEFAULT_VAD_THRESHOLD, SileroVad};
use arc_voice::config::LanguageChoice;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const TINY_DIR: &str = "/home/fqu/AI-Models/speech/tinyasr";
const WHISPER_TURBO_DIR: &str = "/home/fqu/AI-Models/speech/whisper-large-v3-turbo-fp16-ov";
const GIGAAM_DIR: &str = "/home/fqu/AI-Models/speech/gigaam-v3-e2e-rnnt-ov";
const OV_RUNTIME_DIR: &str =
    "/home/fqu/.cache/arcvoice-v4-spike/openvino/openvino_genai_ubuntu24_2026.5.1.0_x86_64";
const OV_CACHE_BASE: &str = "/home/fqu/.cache/arcvoice-v4-spike/ov_cache/phase1_hw";
const RU_WAV: &str = "/home/fqu/.cache/arcvoice-v4-spike/audio/ru_sample.wav";
const EN_WAV: &str = "/home/fqu/.cache/arcvoice-v4-spike/audio/en_sample.wav";
const REF_TEXT_RU: &str = "Ничьих не требуя похвал, Счастлив уж я надеждой сладкой, Что дева с трепетом любви Посмотрит, может быть, украдкой На песни грешные мои. У лукоморья дуб зелёный.";

fn read_npy_f32(path: &Path) -> Vec<f32> {
    let bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[..6], b"\x93NUMPY");
    let hdr_len = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
    let raw = &bytes[10 + hdr_len..];
    raw.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

#[test]
#[ignore]
fn hw_gigaam_mel_matches_torchaudio() {
    let pcm = decode_audio_file(Path::new(RU_WAV)).unwrap();
    let (rust_feats, frames) = extract_log_mel_htk(&pcm);
    let ref_path = Path::new("/home/fqu/.cache/arcvoice-v4-spike/gigaam-export/ru_feats.npy");
    let py_feats = read_npy_f32(ref_path);
    assert_eq!(rust_feats.len(), py_feats.len(), "frame count mismatch (frames={frames})");

    let mut max_diff = 0.0f32;
    for (&a, &b) in rust_feats.iter().zip(py_feats.iter()) {
        max_diff = max_diff.max((a - b).abs());
    }
    println!("GigaAM HTK log-mel max_abs_diff vs torchaudio = {max_diff:.6} (frames={frames})");
    assert!(
        max_diff < 1e-2,
        "mel divergence too high: max_abs_diff={max_diff}"
    );
}

#[test]
#[ignore]
fn hw_gigaam_sentencepiece_real_model() {
    let vocab = SpmVocab::from_file(&Path::new(GIGAAM_DIR).join("tokenizer.model")).unwrap();
    assert_eq!(vocab.len(), 1024);
    let toks_raw =
        fs::read_to_string("/home/fqu/.cache/arcvoice-v4-spike/gigaam-export/rust_tokens.txt")
            .unwrap();
    let toks: Vec<i64> = toks_raw
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let decoded = vocab.decode(&toks);
    println!("SentencePiece decoded: {decoded:?}");
    assert_eq!(decoded, REF_TEXT_RU);
}

#[test]
#[ignore]
fn hw_silero_vad_trim_autostop_and_chunking() {
    let vad = SileroVad::from_file(&Path::new(TINY_DIR).join("silero_vad.onnx")).unwrap();
    let ru = decode_audio_file(Path::new(RU_WAV)).unwrap();

    // Pad 2 s silence before and after.
    let mut padded = vec![0.0f32; 32_000];
    padded.extend_from_slice(&ru);
    padded.extend(std::iter::repeat_n(0.0f32, 32_000));

    let trimmed = vad.trim_silence(&padded, DEFAULT_VAD_THRESHOLD, 120);
    assert!(!trimmed.is_empty());
    assert!(
        trimmed.len() < padded.len() - 40_000,
        "expected silence trimming (trimmed={} vs padded={})",
        trimmed.len(),
        padded.len()
    );

    // Pure silence trims to empty.
    assert!(vad.trim_silence(&vec![0.0f32; 32_000], DEFAULT_VAD_THRESHOLD, 100).is_empty());

    // AutoStopTracker arms on speech and triggers after trailing silence.
    let mut tracker = vad.auto_stop_tracker(DEFAULT_VAD_THRESHOLD, 1000);
    let mut stopped = false;
    for chunk in padded.chunks(1600) {
        if tracker.push(chunk) {
            stopped = true;
            break;
        }
    }
    assert!(tracker.armed(), "VAD auto-stop tracker must arm on speech");
    assert!(stopped, "VAD auto-stop tracker must trigger on trailing silence");

    // Long-audio segmentation (34 s -> every chunk <= 25 s).
    let mut long_pcm = ru.clone();
    long_pcm.extend(std::iter::repeat_n(0.0f32, 16_000));
    long_pcm.extend_from_slice(&ru);
    long_pcm.extend(std::iter::repeat_n(0.0f32, 16_000));
    long_pcm.extend_from_slice(&ru);
    let segs = vad.segment_long_audio(&long_pcm, 25.0, DEFAULT_VAD_THRESHOLD);
    println!("VAD 35.9s segmentation ranges: {segs:?}");
    assert!(segs.len() >= 2);
    for (s, e) in segs {
        assert!(e > s && (e - s) <= 25 * 16_000);
    }
}

#[test]
#[ignore]
fn hw_tinyasr_batch_live_and_tinylid() {
    let dir = Path::new(TINY_DIR);
    let mut backend = TinyAsrBackend::load(
        "en-ru-uk",
        &dir.join("en-ru-uk.tzf"),
        &dir.join("silero_vad.onnx"),
        Some(&dir.join("tinylid.bin")),
        Some(&dir.join("tinypar.tpar")),
        4,
    )
    .unwrap();

    let ru = decode_audio_file(Path::new(RU_WAV)).unwrap();
    let en = decode_audio_file(Path::new(EN_WAV)).unwrap();

    let ru_res = backend
        .transcribe_batch(
            &ru,
            &TranscribeRequest {
                language: LanguageChoice::Auto,
                context_phrases: vec!["лукоморье".into()],
            },
        )
        .unwrap();
    println!("TinyASR RU auto={:?} ({:.3}s): {:?}", ru_res.detected_language, ru_res.elapsed_sec, ru_res.text);
    assert_eq!(ru_res.detected_language.as_deref(), Some("ru"));
    assert!(ru_res.text.contains("похвал"));

    let en_res = backend
        .transcribe_batch(&en, &TranscribeRequest::default())
        .unwrap();
    println!("TinyASR EN auto={:?} ({:.3}s): {:?}", en_res.detected_language, en_res.elapsed_sec, en_res.text);
    assert_eq!(en_res.detected_language.as_deref(), Some("en"));
    assert!(en_res.text.contains("Americans"));

    let mut stream = backend
        .start_stream(&TranscribeRequest {
            language: LanguageChoice::Russian,
            context_phrases: Vec::new(),
        })
        .unwrap();
    let mut commits = Vec::new();
    let mut partials = 0usize;
    for chunk in ru.chunks(1600) {
        for ev in stream.push(chunk).unwrap() {
            match ev {
                StreamEvent::Commit(t) => commits.push(t),
                StreamEvent::Partial(_) => partials += 1,
            }
        }
    }
    for ev in stream.finish().unwrap() {
        if let StreamEvent::Commit(t) = ev {
            commits.push(t);
        }
    }
    println!("TinyASR LIVE commits={} partials={} text={:?}", commits.len(), partials, commits.join(" "));
    assert!(!commits.is_empty());
    assert!(partials > 0);
}

#[test]
#[ignore]
fn hw_openvino_dlopen_without_ld_library_path() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_arc-voice"));
    let out = std::process::Command::new(&exe)
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("OPENVINO_INSTALL_DIR")
        .env("XDG_CACHE_HOME", "/home/fqu/.cache/arcvoice-v4-spike/cli_cache")
        .args([
            "--transcribe",
            "whisper-turbo",
            RU_WAV,
            "--lang",
            "ru",
            "--model-dir",
            WHISPER_TURBO_DIR,
            "--runtime-dir",
            OV_RUNTIME_DIR,
        ])
        .output()
        .expect("spawn arc-voice --transcribe whisper-turbo");

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    println!("Whisper subprocess (no LD_LIBRARY_PATH) status={} stderr={} stdout={}", out.status, stderr.trim(), stdout.trim());
    assert!(out.status.success(), "whisper-turbo failed without LD_LIBRARY_PATH: {stderr}");
    assert!(stdout.contains("похвал"), "unexpected transcript: {stdout}");

    // Also test in-process WhisperOpenVinoBackend directly with EN clip.
    let rt = resolve_runtime_layout(Path::new(OV_RUNTIME_DIR)).expect("resolve OV runtime");
    let t0 = Instant::now();
    let mut whisper = WhisperOpenVinoBackend::load(
        ModelKind::WhisperLargeV3Turbo,
        Path::new(WHISPER_TURBO_DIR),
        &PathBuf::from(OV_CACHE_BASE).join("whisper-turbo"),
        &rt,
    )
    .unwrap();
    println!("Whisper loaded in-process in {:.2}s", t0.elapsed().as_secs_f64());

    let en = decode_audio_file(Path::new(EN_WAV)).unwrap();
    let en_res = whisper
        .transcribe_batch(
            &en,
            &TranscribeRequest {
                language: LanguageChoice::English,
                context_phrases: Vec::new(),
            },
        )
        .unwrap();
    println!("Whisper EN ({:.3}s): {:?}", en_res.elapsed_sec, en_res.text);
    assert!(en_res.text.contains("Americans"));
}

#[test]
#[ignore]
fn hw_gigaam_multi_length_and_silence() {
    let rt = resolve_runtime_layout(Path::new(OV_RUNTIME_DIR)).expect("resolve OV runtime");
    let vad = Arc::new(SileroVad::from_file(&Path::new(TINY_DIR).join("silero_vad.onnx")).unwrap());
    let mut giga = GigaAmOpenVinoBackend::load(
        Path::new(GIGAAM_DIR),
        &PathBuf::from(OV_CACHE_BASE).join("gigaam-v3"),
        Some(vad),
        &rt,
    )
    .unwrap();

    let ru = decode_audio_file(Path::new(RU_WAV)).unwrap();
    let req = TranscribeRequest::default();

    // 1 s, 5 s, 11.29 s (full exact match), 20 s, >30 s (VAD chunked), 2 s silence.
    let s1 = &ru[..16_000];
    let r1 = giga.transcribe_batch(s1, &req).unwrap();
    println!("GigaAM 1s ({:.3}s): {:?}", r1.elapsed_sec, r1.text);
    assert!(!r1.text.is_empty());

    let s5 = &ru[..80_000];
    let r5 = giga.transcribe_batch(s5, &req).unwrap();
    println!("GigaAM 5s ({:.3}s): {:?}", r5.elapsed_sec, r5.text);
    assert!(!r5.text.is_empty());

    let r11 = giga.transcribe_batch(&ru, &req).unwrap();
    println!("GigaAM 11.29s ({:.3}s): {:?}", r11.elapsed_sec, r11.text);
    assert_eq!(r11.text, REF_TEXT_RU);

    let mut s20 = ru.clone();
    s20.extend_from_slice(&ru[..ru.len().min(139_360)]);
    let r20 = giga.transcribe_batch(&s20, &req).unwrap();
    println!("GigaAM 20s ({:.3}s): len={}", r20.elapsed_sec, r20.text.len());
    assert!(r20.text.contains("лукоморья"));

    let mut s35 = ru.clone();
    s35.extend(std::iter::repeat_n(0.0f32, 16_000));
    s35.extend_from_slice(&ru);
    s35.extend(std::iter::repeat_n(0.0f32, 16_000));
    s35.extend_from_slice(&ru);
    let r35 = giga.transcribe_batch(&s35, &req).unwrap();
    println!("GigaAM 35.9s chunked ({:.3}s): len={}", r35.elapsed_sec, r35.text.len());
    assert!(r35.text.matches("похвал").count() >= 3);

    let silence = vec![0.0f32; 32_000];
    let rs = giga.transcribe_batch(&silence, &req).unwrap();
    println!("GigaAM silence: {:?}", rs.text);
    assert!(rs.text.is_empty());
}

#[test]
#[ignore]
fn hw_gpu_switch_stress_test() {
    let rt = resolve_runtime_layout(Path::new(OV_RUNTIME_DIR)).expect("resolve OV runtime");
    let ru = decode_audio_file(Path::new(RU_WAV)).unwrap();
    let w_cache = PathBuf::from(OV_CACHE_BASE).join("whisper-turbo");
    let g_cache = PathBuf::from(OV_CACHE_BASE).join("gigaam-v3");

    // Verify isolated --precompile subprocess helper on GigaAM cache.
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_arc-voice"));
    run_precompile_subprocess(
        &exe,
        "gigaam-v3",
        Path::new(GIGAAM_DIR),
        &g_cache,
        Path::new(OV_RUNTIME_DIR),
    )
    .unwrap();

    // 6 full round-trips (12 GPU model loads/switches).
    for round in 1..=6 {
        let mut w = WhisperOpenVinoBackend::load(
            ModelKind::WhisperLargeV3Turbo,
            Path::new(WHISPER_TURBO_DIR),
            &w_cache,
            &rt,
        )
        .unwrap();
        let rw = w
            .transcribe_batch(
                &ru,
                &TranscribeRequest {
                    language: LanguageChoice::Russian,
                    context_phrases: Vec::new(),
                },
            )
            .unwrap();
        assert!(rw.text.contains("похвал"));
        drop(w);

        let mut g = GigaAmOpenVinoBackend::load(Path::new(GIGAAM_DIR), &g_cache, None, &rt).unwrap();
        let rg = g.transcribe_batch(&ru, &TranscribeRequest::default()).unwrap();
        assert_eq!(rg.text, REF_TEXT_RU);
        drop(g);

        println!("Switch round {round}/6 OK (whisper={:.3}s, gigaam={:.3}s)", rw.elapsed_sec, rg.elapsed_sec);
    }
}

#[test]
#[ignore]
fn hw_cli_transcribe_all_engines_and_list_mics() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_arc-voice"));

    let mics = std::process::Command::new(&exe)
        .env_remove("LD_LIBRARY_PATH")
        .arg("--list-mics")
        .output()
        .expect("run --list-mics");
    assert!(mics.status.success(), "stderr={}", String::from_utf8_lossy(&mics.stderr));
    let mics_stdout = String::from_utf8_lossy(&mics.stdout);
    println!("--list-mics:\n{}", mics_stdout.trim());
    assert!(
        mics_stdout.lines().any(|line| {
            let mut parts = line.splitn(2, '\t');
            let (Some(name), Some(desc)) = (parts.next(), parts.next()) else {
                return false;
            };
            !desc.trim().is_empty() && desc.trim() != name.trim() && desc.trim() != "(null)"
        }),
        "expected at least one human-readable microphone description, got:\n{mics_stdout}"
    );

    let tiny = std::process::Command::new(&exe)
        .env_remove("LD_LIBRARY_PATH")
        .env("ARCVOICE_MODELS_DIR", "/home/fqu/AI-Models/speech")
        .args(["--transcribe", "tinyasr:en-ru-uk", RU_WAV, "--lang", "ru"])
        .output()
        .expect("run --transcribe tinyasr:en-ru-uk");
    let tiny_out = String::from_utf8_lossy(&tiny.stdout);
    assert!(tiny.status.success(), "stderr={}", String::from_utf8_lossy(&tiny.stderr));
    assert!(tiny_out.contains("похвал"), "unexpected tinyasr out: {tiny_out}");
    println!("CLI tinyasr OK: {}", tiny_out.trim());

    let giga = std::process::Command::new(&exe)
        .env_remove("LD_LIBRARY_PATH")
        .env("XDG_CACHE_HOME", "/home/fqu/.cache/arcvoice-v4-spike/cli_cache")
        .args([
            "--transcribe",
            "gigaam-v3",
            RU_WAV,
            "--model-dir",
            GIGAAM_DIR,
            "--runtime-dir",
            OV_RUNTIME_DIR,
        ])
        .output()
        .expect("run --transcribe gigaam-v3");
    let giga_out = String::from_utf8_lossy(&giga.stdout);
    assert!(giga.status.success(), "stderr={}", String::from_utf8_lossy(&giga.stderr));
    assert_eq!(giga_out.trim(), REF_TEXT_RU);
    println!("CLI gigaam-v3 OK: {}", giga_out.trim());
}

fn link_host_wayland_socket(run_dir: &Path) {
    let wayland_disp = match std::env::var("WAYLAND_DISPLAY") {
        Ok(v) if !v.is_empty() => v,
        _ => return,
    };
    if Path::new(&wayland_disp).is_absolute() {
        return;
    }
    if let Ok(orig_run) = std::env::var("XDG_RUNTIME_DIR") {
        let src = Path::new(&orig_run).join(&wayland_disp);
        let dst = run_dir.join(&wayland_disp);
        if src.exists() && !dst.exists() {
            let _ = std::os::unix::fs::symlink(src, dst);
        }
    }
}

#[test]
#[ignore]
fn hw_phase2_wayland_gui_hud_ipc_and_cpu_fallback_smoke() {
    use arc_voice::ipc::{IpcCommand, send_command};
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::time::Duration;

    let exe = PathBuf::from(env!("CARGO_BIN_EXE_arc-voice"));

    // Run 1: Without OpenVINO runtime -> clean GUI launch, automatic CPU fallback to TinyASR,
    // layer-shell HUD supported on KDE Plasma 6 Wayland, IPC --status & --quit.
    {
        let tmp = tempfile::tempdir().unwrap();
        let cfg_dir = tmp.path().join("cfg");
        let run_dir = tmp.path().join("run");
        let cache_dir = tmp.path().join("cache");
        fs::create_dir_all(&cfg_dir).unwrap();
        fs::create_dir_all(&run_dir).unwrap();
        fs::create_dir_all(&cache_dir).unwrap();
        link_host_wayland_socket(&run_dir);
        fs::create_dir_all(cfg_dir.join("arcvoice")).unwrap();
        fs::write(
            cfg_dir.join("arcvoice/config_v4.json"),
            r#"{"active_model":"whisper-turbo","chimes_muted":true}"#,
        )
        .unwrap();

        let mut child = std::process::Command::new(&exe)
            .env_remove("LD_LIBRARY_PATH")
            .env("XDG_CONFIG_HOME", &cfg_dir)
            .env("XDG_RUNTIME_DIR", &run_dir)
            .env("XDG_CACHE_HOME", &cache_dir)
            .env("ARCVOICE_MODELS_DIR", "/home/fqu/AI-Models/speech")
            .env("ARCVOICE_RUNTIME_DIR", "/nonexistent/openvino-runtime")
            .arg("--smoke-gui")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn --smoke-gui (fallback)");

        let stdout = child.stdout.take().unwrap();
        let line = BufReader::new(stdout)
            .lines()
            .next()
            .expect("expected smoke-gui output line")
            .expect("read smoke-gui output");
        println!("GUI smoke (no OpenVINO): {line}");
        assert!(line.starts_with("smoke-gui-ok:"), "bad line: {line}");
        assert!(line.contains("fallback=true"), "expected fallback=true: {line}");
        assert!(line.contains("model=tinyasr:en-ru-uk"), "expected tinyasr fallback: {line}");
        assert!(line.contains("layer_shell=true"), "expected layer_shell=true on KDE Wayland: {line}");

        let sock = run_dir.join("arc_voice.sock");
        let status = send_command(&sock, IpcCommand::Status, Duration::from_secs(2)).unwrap();
        println!("IPC --status (CPU fallback): {status}");
        assert!(status.starts_with("ready:tinyasr:"), "unexpected status: {status}");

        let quit = send_command(&sock, IpcCommand::Quit, Duration::from_secs(2)).unwrap();
        assert_eq!(quit, "ok:quit");
        let exit = child.wait().expect("wait gui child");
        assert!(exit.success(), "gui exited with {exit}");
    }

    // Run 2: With OpenVINO runtime -> GPU model ready directly, no fallback banner.
    {
        let tmp = tempfile::tempdir().unwrap();
        let cfg_dir = tmp.path().join("cfg");
        let run_dir = tmp.path().join("run");
        let cache_dir = PathBuf::from("/home/fqu/.cache/arcvoice-v4-spike/gui_smoke_cache");
        fs::create_dir_all(&cfg_dir).unwrap();
        fs::create_dir_all(&run_dir).unwrap();
        fs::create_dir_all(&cache_dir).unwrap();
        link_host_wayland_socket(&run_dir);
        fs::create_dir_all(cfg_dir.join("arcvoice")).unwrap();
        fs::write(
            cfg_dir.join("arcvoice/config_v4.json"),
            r#"{"active_model":"gigaam-v3","chimes_muted":true}"#,
        )
        .unwrap();

        let mut child = std::process::Command::new(&exe)
            .env_remove("LD_LIBRARY_PATH")
            .env("XDG_CONFIG_HOME", &cfg_dir)
            .env("XDG_RUNTIME_DIR", &run_dir)
            .env("XDG_CACHE_HOME", &cache_dir)
            .env("ARCVOICE_MODELS_DIR", "/home/fqu/AI-Models/speech")
            .env("ARCVOICE_RUNTIME_DIR", OV_RUNTIME_DIR)
            .arg("--smoke-gui")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn --smoke-gui (GPU)");

        let stdout = child.stdout.take().unwrap();
        let line = BufReader::new(stdout)
            .lines()
            .filter_map(Result::ok)
            .find(|l| l.starts_with("smoke-gui-ok:"))
            .expect("expected smoke-gui-ok line");
        println!("GUI smoke (GPU GigaAM): {line}");
        assert!(line.contains("fallback=false"), "expected fallback=false: {line}");
        assert!(line.contains("model=gigaam-v3"), "expected gigaam-v3: {line}");
        assert!(line.contains("layer_shell=true"), "expected layer_shell=true on KDE Wayland: {line}");

        let sock = run_dir.join("arc_voice.sock");
        let status = send_command(&sock, IpcCommand::Status, Duration::from_secs(2)).unwrap();
        println!("IPC --status (GPU): {status}");
        assert_eq!(status, "ready:gigaam-v3:Intel GPU");

        let quit = send_command(&sock, IpcCommand::Quit, Duration::from_secs(2)).unwrap();
        assert_eq!(quit, "ok:quit");
        let exit = child.wait().expect("wait gui gpu child");
        assert!(exit.success(), "gui gpu exited with {exit}");
    }
}

#[test]
#[ignore]
fn hw_phase2_controller_e2e_file_transcription_and_dictionary() {
    use arc_voice::config::{AppConfig, PasteMode, XdgPaths};
    use arc_voice::controller::{Controller, ControllerCommand, EngineState, OutputSink};
    use arc_voice::postprocess::dictionary::{Dictionary, ReplacementRule};
    use arc_voice::wayland::clipboard::ClipboardSnapshot;
    use std::sync::Mutex;
    use std::time::Duration;

    struct CaptureSink(Arc<Mutex<Vec<String>>>);
    impl OutputSink for CaptureSink {
        fn save_clipboard(&mut self) -> Option<ClipboardSnapshot> { None }
        fn copy_text(&mut self, text: &str) -> anyhow::Result<()> {
            self.0.lock().unwrap().push(text.to_string());
            Ok(())
        }
        fn restore_clipboard(&mut self, _snapshot: &ClipboardSnapshot) -> anyhow::Result<()> { Ok(()) }
        fn send_paste(&mut self, _with_shift: bool) -> anyhow::Result<bool> { Ok(true) }
    }

    let tmp = tempfile::tempdir().unwrap();
    let mut xdg = XdgPaths::discover();
    xdg.models_dir = PathBuf::from("/home/fqu/AI-Models/speech");
    xdg.runtime_dir_managed = PathBuf::from(OV_RUNTIME_DIR);
    xdg.ov_cache_dir = PathBuf::from(OV_CACHE_BASE);
    xdg.config_dir = tmp.path().join("cfg");

    let cfg = AppConfig {
        active_model: "tinyasr:en-ru-uk".to_string(),
        paste_mode: PasteMode::CopyOnly,
        trailing_space: false,
        chimes_muted: true,
        ..Default::default()
    };
    let mut dict = Dictionary::default();
    dict.add_rule(ReplacementRule::literal("r1", "похвал", "ПОХВАЛ"))
        .unwrap();

    let copied = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut ctrl = Controller::spawn_with_hooks(
        xdg,
        cfg,
        dict,
        arc_voice::controller::default_backend_factory(),
        Box::new(CaptureSink(Arc::clone(&copied))),
        false,
        |_| {},
    );

    let wait_ready = |c: &Controller, expected: &str| {
        let dl = Instant::now() + Duration::from_secs(30);
        while Instant::now() < dl {
            if matches!(&c.status().state, EngineState::Ready { model_id, .. } if model_id == expected) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("timeout waiting for {expected}, last state={:?}", c.status().state);
    };
    let wait_hist = |c: &Controller, expected_len: usize| {
        let dl = Instant::now() + Duration::from_secs(30);
        while Instant::now() < dl {
            if c.status().history_len >= expected_len {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("timeout waiting for history_len={expected_len}, got {}", c.status().history_len);
    };

    wait_ready(&ctrl, "tinyasr:en-ru-uk");
    ctrl.send(ControllerCommand::TranscribeFile(PathBuf::from(RU_WAV)));
    wait_hist(&ctrl, 1);

    ctrl.send(ControllerCommand::SwitchModel("gigaam-v3".to_string()));
    wait_ready(&ctrl, "gigaam-v3");
    ctrl.send(ControllerCommand::TranscribeFile(PathBuf::from(RU_WAV)));
    wait_hist(&ctrl, 2);

    ctrl.send(ControllerCommand::SwitchModel("whisper-turbo".to_string()));
    wait_ready(&ctrl, "whisper-turbo");
    ctrl.send(ControllerCommand::TranscribeFile(PathBuf::from(RU_WAV)));
    wait_hist(&ctrl, 3);

    ctrl.shutdown();
    let results = copied.lock().unwrap().clone();
    assert_eq!(results.len(), 3);
    for (idx, txt) in results.iter().enumerate() {
        println!("Controller E2E [{idx}]: {txt}");
        assert!(txt.contains("ПОХВАЛ"), "dictionary rule missing in [{idx}]: {txt}");
    }
}

#[test]
#[ignore]
fn hw_wayland_wl_copy_does_not_hang() {
    use arc_voice::wayland::clipboard::{
        DEFAULT_MAX_CLIPBOARD_BYTES, copy_text, restore_clipboard, save_clipboard,
    };
    use std::time::Duration;

    let saved = save_clipboard(DEFAULT_MAX_CLIPBOARD_BYTES);
    let t0 = Instant::now();
    copy_text("arcvoice-wl-copy-check").expect("wl-copy must succeed");
    let elapsed = t0.elapsed();
    println!("wl-copy returned in {:.3}s", elapsed.as_secs_f64());
    assert!(
        elapsed < Duration::from_secs(1),
        "wl-copy hung for {:.3}s (piped stderr daemon FD leak?)",
        elapsed.as_secs_f64()
    );
    if let Some(snap) = saved {
        let _ = restore_clipboard(&snap);
    }
}

#[test]
#[ignore]
fn hw_phase3_tinyasr_live_streaming_autolang_and_no_replace_dup() {
    let dir = Path::new(TINY_DIR);
    let mut backend = TinyAsrBackend::load(
        "en-ru-uk",
        &dir.join("en-ru-uk.tzf"),
        &dir.join("silero_vad.onnx"),
        Some(&dir.join("tinylid.bin")),
        Some(&dir.join("tinypar.tpar")),
        4,
    )
    .unwrap();

    for (label, wav, expected_word) in [("RU", RU_WAV, "похвал"), ("EN", EN_WAV, "Americans")] {
        let pcm = decode_audio_file(Path::new(wav)).unwrap();
        let mut stream = backend
            .start_stream(&TranscribeRequest {
                language: LanguageChoice::Auto,
                context_phrases: Vec::new(),
            })
            .unwrap();
        let mut commits = Vec::new();
        let mut partials = 0usize;
        for chunk in pcm.chunks(1600) {
            for ev in stream.push(chunk).unwrap() {
                match ev {
                    StreamEvent::Commit(t) => commits.push(t),
                    StreamEvent::Partial(_) => partials += 1,
                }
            }
        }
        for ev in stream.finish().unwrap() {
            if let StreamEvent::Commit(t) = ev {
                commits.push(t);
            }
        }
        let joined = commits.join(" ");
        println!(
            "Phase 3 TinyASR AUTO LIVE [{label}]: commits={} partials={partials} text={joined:?}",
            commits.len()
        );
        assert!(joined.contains(expected_word), "missing {expected_word:?} in {joined:?}");
        assert_eq!(
            joined.matches(expected_word).count(),
            1,
            "duplicate text (Event::Replace leak?) in {joined:?}"
        );
    }
}

#[test]
#[ignore]
fn hw_phase3_gigaam_experimental_live_streaming() {
    let rt = resolve_runtime_layout(Path::new(OV_RUNTIME_DIR)).expect("resolve OV runtime");
    let vad = Arc::new(SileroVad::from_file(&Path::new(TINY_DIR).join("silero_vad.onnx")).unwrap());
    let mut giga = GigaAmOpenVinoBackend::load(
        Path::new(GIGAAM_DIR),
        &PathBuf::from(OV_CACHE_BASE).join("gigaam-v3"),
        Some(vad),
        &rt,
    )
    .unwrap();

    // Pure silence must produce zero commits and zero partials.
    let mut sil_stream = giga.start_stream(&TranscribeRequest::default()).unwrap();
    let sil_evs = sil_stream.push(&vec![0.0f32; 32_000]).unwrap();
    let sil_fin = sil_stream.finish().unwrap();
    assert!(sil_evs.is_empty() && sil_fin.is_empty(), "silence hallucinated on GigaAM live");
    drop(sil_stream);

    // Two utterances separated by 1 s pause.
    let ru = decode_audio_file(Path::new(RU_WAV)).unwrap();
    let mut stream = giga.start_stream(&TranscribeRequest::default()).unwrap();
    let mut commits = Vec::new();
    let mut partials = 0usize;
    let mut feed = |slice: &[f32]| {
        for chunk in slice.chunks(1600) {
            for ev in stream.push(chunk).unwrap() {
                match ev {
                    StreamEvent::Partial(t) if !t.is_empty() => partials += 1,
                    StreamEvent::Commit(t) => commits.push(t),
                    _ => {}
                }
            }
        }
    };
    feed(&ru);
    feed(&vec![0.0f32; 16_000]); // 1.0 s pause
    feed(&ru[..64_000]); // ~4 s second utterance
    for ev in stream.finish().unwrap() {
        if let StreamEvent::Commit(t) = ev {
            commits.push(t);
        }
    }
    let joined = commits.join(" ");
    println!(
        "Phase 3 GigaAM LIVE: commits={} partials={partials} text={joined:?}",
        commits.len()
    );
    assert!(partials > 0, "expected live partials from GigaAM");
    assert!(commits.len() >= 2, "expected multiple commits across pause, got {commits:?}");
    assert!(joined.contains("лукоморья"), "missing end of first utterance in {joined:?}");
    assert!(
        joined.matches("похвал").count() == 2,
        "expected exactly 2 occurrences of 'похвал' (no duplication) in {joined:?}"
    );
}

#[test]
#[ignore]
fn hw_phase3_whisper_turbo_experimental_live_streaming() {
    let rt = resolve_runtime_layout(Path::new(OV_RUNTIME_DIR)).expect("resolve OV runtime");
    let vad = Arc::new(SileroVad::from_file(&Path::new(TINY_DIR).join("silero_vad.onnx")).unwrap());
    let mut whisper = WhisperOpenVinoBackend::load(
        ModelKind::WhisperLargeV3Turbo,
        Path::new(WHISPER_TURBO_DIR),
        &PathBuf::from(OV_CACHE_BASE).join("whisper-turbo"),
        &rt,
    )
    .unwrap()
    .with_vad(Some(vad));

    // Pure silence must produce zero hallucinations.
    let mut sil_stream = whisper
        .start_stream(&TranscribeRequest {
            language: LanguageChoice::Russian,
            context_phrases: Vec::new(),
        })
        .unwrap();
    assert!(sil_stream.push(&vec![0.0f32; 32_000]).unwrap().is_empty());
    assert!(sil_stream.finish().unwrap().is_empty());
    drop(sil_stream);

    for (label, wav, lang, expected) in [
        ("RU", RU_WAV, LanguageChoice::Russian, "похвал"),
        ("EN", EN_WAV, LanguageChoice::English, "Americans"),
    ] {
        let pcm = decode_audio_file(Path::new(wav)).unwrap();
        let mut stream = whisper
            .start_stream(&TranscribeRequest {
                language: lang,
                context_phrases: Vec::new(),
            })
            .unwrap();
        let mut commits = Vec::new();
        let mut partials = 0usize;
        for chunk in pcm.chunks(1600) {
            for ev in stream.push(chunk).unwrap() {
                match ev {
                    StreamEvent::Partial(t) if !t.is_empty() => partials += 1,
                    StreamEvent::Commit(t) => commits.push(t),
                    _ => {}
                }
            }
        }
        for ev in stream.finish().unwrap() {
            if let StreamEvent::Commit(t) = ev {
                commits.push(t);
            }
        }
        let joined = commits.join(" ");
        println!(
            "Phase 3 Whisper Turbo LIVE [{label}]: commits={} partials={partials} text={joined:?}",
            commits.len()
        );
        assert!(partials > 0, "expected partials for Whisper Turbo [{label}]");
        assert!(!commits.is_empty(), "expected commits for Whisper Turbo [{label}]");
        assert!(joined.contains(expected), "missing {expected:?} in {joined:?}");
        assert_eq!(
            joined.matches(expected).count(),
            1,
            "duplicate word in Whisper Turbo [{label}]: {joined:?}"
        );
    }
}

#[test]
#[ignore]
fn hw_phase3_controller_idle_unload_parallel_load_and_live_e2e_on_gpu() {
    use arc_voice::audio::capture::AudioCaptureHandle;
    use arc_voice::config::{AppConfig, PasteMode, TranscriptionMode, XdgPaths};
    use arc_voice::controller::{
        CaptureFactory, Controller, ControllerCommand, ControllerEvent, EngineState, OutputSink,
    };
    use arc_voice::postprocess::dictionary::Dictionary;
    use arc_voice::wayland::clipboard::ClipboardSnapshot;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::time::Duration;

    #[derive(Default)]
    struct HwSinkState {
        saves: usize,
        restores: usize,
        copies: Vec<String>,
    }
    struct HwSink(Arc<Mutex<HwSinkState>>);
    impl OutputSink for HwSink {
        fn save_clipboard(&mut self) -> Option<ClipboardSnapshot> {
            self.0.lock().unwrap().saves += 1;
            Some(ClipboardSnapshot {
                mime: "text/plain;charset=utf-8".to_string(),
                bytes: b"ORIG_HW".to_vec(),
            })
        }
        fn copy_text(&mut self, text: &str) -> anyhow::Result<()> {
            self.0.lock().unwrap().copies.push(text.to_string());
            Ok(())
        }
        fn restore_clipboard(&mut self, _snapshot: &ClipboardSnapshot) -> anyhow::Result<()> {
            self.0.lock().unwrap().restores += 1;
            Ok(())
        }
        fn send_paste(&mut self, _with_shift: bool) -> anyhow::Result<bool> {
            Ok(true)
        }
    }

    struct PcmFeedCap {
        pcm: Arc<Mutex<Vec<f32>>>,
        stop: Arc<AtomicBool>,
        join: Option<std::thread::JoinHandle<()>>,
    }
    impl AudioCaptureHandle for PcmFeedCap {
        fn stop(mut self: Box<Self>) -> Vec<f32> {
            self.stop.store(true, Ordering::Release);
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
            std::mem::take(&mut *self.pcm.lock().unwrap())
        }
        fn cancel(mut self: Box<Self>) {
            self.stop.store(true, Ordering::Release);
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
            self.pcm.lock().unwrap().clear();
        }
    }

    let ru = Arc::new(decode_audio_file(Path::new(RU_WAV)).unwrap());
    let ru_cap = Arc::clone(&ru);
    let capture_starts = Arc::new(Mutex::new(Vec::<Instant>::new()));
    let cap_starts_c = Arc::clone(&capture_starts);
    let cap_factory: CaptureFactory = Box::new(move |_, mut on_chunk| {
        cap_starts_c.lock().unwrap().push(Instant::now());
        let pcm = Arc::new(Mutex::new(Vec::<f32>::new()));
        let pcm_thr = Arc::clone(&pcm);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thr = Arc::clone(&stop);
        let data = Arc::clone(&ru_cap);
        let join = std::thread::spawn(move || {
            for chunk in data.chunks(3200) {
                if stop_thr.load(Ordering::Acquire) {
                    break;
                }
                on_chunk(chunk);
                pcm_thr.lock().unwrap().extend_from_slice(chunk);
                std::thread::sleep(Duration::from_millis(12));
            }
        });
        Ok(Box::new(PcmFeedCap {
            pcm,
            stop,
            join: Some(join),
        }))
    });

    let tmp = tempfile::tempdir().unwrap();
    let mut xdg = XdgPaths::discover();
    xdg.models_dir = PathBuf::from("/home/fqu/AI-Models/speech");
    xdg.runtime_dir_managed = PathBuf::from(OV_RUNTIME_DIR);
    xdg.ov_cache_dir = PathBuf::from(OV_CACHE_BASE);
    xdg.config_dir = tmp.path().join("cfg");

    let cfg = AppConfig {
        active_model: "gigaam-v3".to_string(),
        transcription_mode: TranscriptionMode::Batch,
        paste_mode: PasteMode::CtrlV,
        preserve_clipboard: true,
        idle_unload_minutes: 1,
        gigaam_live_experimental: true,
        vad_trim_silence: false,
        ..Default::default()
    };

    let sink_state = Arc::new(Mutex::new(HwSinkState::default()));
    let events = Arc::new(Mutex::new(Vec::<ControllerEvent>::new()));
    let ev_c = Arc::clone(&events);
    let mut ctrl = Controller::spawn_with_all_hooks(
        xdg,
        cfg.clone(),
        Dictionary::default(),
        arc_voice::controller::default_backend_factory(),
        Box::new(HwSink(Arc::clone(&sink_state))),
        cap_factory,
        false,
        Some(Duration::from_millis(250)),
        move |ev| ev_c.lock().unwrap().push(ev),
    );

    let wait_cond = |desc: &str, pred: &dyn Fn() -> bool| {
        let dl = Instant::now() + Duration::from_secs(25);
        while Instant::now() < dl {
            if pred() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timeout waiting for {desc}; state={:?}", ctrl.status().state);
    };

    // 1. Batch GPU unloads to Standby after idle timeout.
    wait_cond("GigaAM Standby", &|| {
        matches!(ctrl.status().state, EngineState::Standby { .. })
    });
    println!("HW GPU Standby OK: {:?}", ctrl.status().state);

    // 2. Recording starts immediately in parallel with OpenVINO warm reload from cache.
    let t_start = Instant::now();
    ctrl.send(ControllerCommand::Start);
    wait_cond("capture started", &|| !capture_starts.lock().unwrap().is_empty());
    let cap_lat = capture_starts.lock().unwrap()[0].duration_since(t_start);
    println!("HW parallel load-on-record capture start latency = {cap_lat:?}");
    assert!(cap_lat < Duration::from_millis(100));

    std::thread::sleep(Duration::from_millis(850));
    ctrl.send(ControllerCommand::Stop);
    wait_cond("batch transcript after wake", &|| ctrl.status().history_len == 1);
    assert_eq!(sink_state.lock().unwrap().copies[0], REF_TEXT_RU);
    println!("HW parallel load-on-record exact transcript match OK");

    // 3. Switch to Real-Time mode -> must stay resident (no idle unload).
    let mut rt_cfg = cfg;
    rt_cfg.transcription_mode = TranscriptionMode::RealTime;
    ctrl.send(ControllerCommand::UpdateConfig(rt_cfg));
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        matches!(ctrl.status().state, EngineState::Ready { .. }),
        "Real-Time GPU model must stay resident, got {:?}",
        ctrl.status().state
    );

    // 4. Live streaming dictation on Intel Arc B580 inside Controller.
    sink_state.lock().unwrap().saves = 0;
    sink_state.lock().unwrap().restores = 0;
    sink_state.lock().unwrap().copies.clear();
    events.lock().unwrap().clear();

    ctrl.send(ControllerCommand::Start);
    std::thread::sleep(Duration::from_millis(900));
    ctrl.send(ControllerCommand::Stop);
    wait_cond("live GPU transcript completed", &|| ctrl.status().history_len == 2);
    ctrl.shutdown();

    let partial_count = events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| matches!(e, ControllerEvent::PartialText(t) if !t.is_empty()))
        .count();
    let st = sink_state.lock().unwrap();
    let live_joined = st.copies.join("");
    println!(
        "HW Controller LIVE GPU: partials={partial_count} saves={} restores={} chunks={} text={live_joined:?}",
        st.saves,
        st.restores,
        st.copies.len()
    );
    assert!(partial_count > 0, "expected live PartialText events on GPU");
    assert_eq!(st.saves, 1, "single clipboard save");
    assert_eq!(st.restores, 1, "single clipboard restore");
    assert!(live_joined.contains("похвал"));
}

#[test]
#[ignore]
fn hw_phase3_cli_live_transcribe_all_engines() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_arc-voice"));
    for (name, args) in [
        (
            "tinyasr:en-ru-uk",
            vec!["--transcribe", "tinyasr:en-ru-uk", RU_WAV, "--live", "--lang", "auto"],
        ),
        (
            "gigaam-v3",
            vec![
                "--transcribe",
                "gigaam-v3",
                RU_WAV,
                "--live",
                "--model-dir",
                GIGAAM_DIR,
                "--runtime-dir",
                OV_RUNTIME_DIR,
            ],
        ),
        (
            "whisper-turbo",
            vec![
                "--transcribe",
                "whisper-turbo",
                RU_WAV,
                "--live",
                "--lang",
                "ru",
                "--model-dir",
                WHISPER_TURBO_DIR,
                "--runtime-dir",
                OV_RUNTIME_DIR,
            ],
        ),
    ] {
        let out = std::process::Command::new(&exe)
            .env_remove("LD_LIBRARY_PATH")
            .env("ARCVOICE_MODELS_DIR", "/home/fqu/AI-Models/speech")
            .env("XDG_CACHE_HOME", "/home/fqu/.cache/arcvoice-v4-spike/cli_cache")
            .args(&args)
            .output()
            .unwrap_or_else(|e| panic!("failed to run --live for {name}: {e}"));
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        println!("CLI --live [{name}] status={} stdout={:?}", out.status, stdout.trim());
        assert!(out.status.success(), "--live failed for {name}: {stderr}");
        assert!(
            stdout.contains("похвал"),
            "unexpected --live output for {name}: {stdout}"
        );
        assert_eq!(
            stdout.matches("похвал").count(),
            1,
            "duplicate word in --live output for {name}: {stdout}"
        );
    }
}

fn read_pid_vram_mib(pid: u32) -> f64 {
    use std::collections::BTreeMap;
    let mut seen: BTreeMap<String, u64> = BTreeMap::new();
    let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fdinfo")) else {
        return 0.0;
    };
    for entry in entries.flatten() {
        let Ok(txt) = fs::read_to_string(entry.path()) else {
            continue;
        };
        if !txt.contains("drm-resident-vram") {
            continue;
        }
        let mut cid = None;
        let mut bytes = 0u64;
        for line in txt.lines() {
            if let Some(rest) = line.strip_prefix("drm-client-id:") {
                cid = Some(rest.trim().to_string());
            } else if let Some(rest) = line.strip_prefix("drm-resident-vram0:") {
                let mut parts = rest.split_whitespace();
                if let Some(num) = parts.next().and_then(|n| n.parse::<u64>().ok()) {
                    let mult = match parts.next() {
                        Some("KiB") => 1024,
                        Some("MiB") => 1024 * 1024,
                        Some("GiB") => 1024 * 1024 * 1024,
                        _ => 1,
                    };
                    bytes = num.saturating_mul(mult);
                }
            }
        }
        if let Some(id) = cid {
            seen.insert(id, bytes);
        }
    }
    seen.values().sum::<u64>() as f64 / (1024.0 * 1024.0)
}

#[test]
#[ignore]
fn hw_phase3_gpu_worker_releases_100_percent_vram() {
    use arc_voice::asr::gpu_worker::GpuWorkerBackend;

    let exe = PathBuf::from(env!("CARGO_BIN_EXE_arc-voice"));
    let vad_path = Path::new(TINY_DIR).join("silero_vad.onnx");
    let ru = decode_audio_file(Path::new(RU_WAV)).unwrap();
    let parent_pid = std::process::id();
    // Measure baseline because earlier in-process OpenVINO tests in the same test-runner binary
    // intentionally demonstrate OpenVINO retaining VRAM in-process after `free()`.
    let baseline_parent_vram = read_pid_vram_mib(parent_pid);
    println!("Parent baseline VRAM before gpu-worker spawn: {baseline_parent_vram:.1} MiB");

    for (kind, model_dir, cache_sub, lang, expected) in [
        (
            ModelKind::WhisperLargeV3Turbo,
            Path::new(WHISPER_TURBO_DIR),
            "whisper-turbo",
            LanguageChoice::Russian,
            "похвал",
        ),
        (
            ModelKind::GigaAmV3E2eRnnt,
            Path::new(GIGAAM_DIR),
            "gigaam-v3",
            LanguageChoice::Auto,
            "лукоморья",
        ),
    ] {
        let mut worker = GpuWorkerBackend::spawn(
            &exe,
            kind.clone(),
            model_dir,
            &PathBuf::from(OV_CACHE_BASE).join(cache_sub),
            Path::new(OV_RUNTIME_DIR),
            Some(&vad_path),
        )
        .unwrap();
        let pid = worker.child_pid().expect("worker child pid");
        let res = worker
            .transcribe_batch(
                &ru,
                &TranscribeRequest {
                    language: lang.clone(),
                    context_phrases: Vec::new(),
                },
            )
            .unwrap();
        assert!(res.text.contains(expected), "bad batch output for {}: {}", kind.id(), res.text);
        let active_vram = read_pid_vram_mib(pid);
        let parent_vram = read_pid_vram_mib(parent_pid);
        let parent_delta = (parent_vram - baseline_parent_vram).abs();
        println!(
            "GPU worker [{}] pid={pid} active_vram={active_vram:.1} MiB parent_delta={parent_delta:.1} MiB",
            kind.id()
        );
        assert!(active_vram > 100.0, "expected real VRAM usage inside worker, got {active_vram:.1}");
        assert!(parent_delta < 1.0, "parent process must gain ZERO GPU VRAM, delta={parent_delta:.1}");

        // Live streaming over the isolated --gpu-worker pipe.
        let mut stream = worker
            .start_stream(&TranscribeRequest {
                language: lang,
                context_phrases: Vec::new(),
            })
            .unwrap();
        let mut commits = Vec::new();
        for chunk in ru.chunks(3200) {
            for ev in stream.push(chunk).unwrap() {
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
        let joined = commits.join(" ");
        assert!(joined.contains(expected), "bad live output for {}: {joined}", kind.id());
        drop(stream);

        // Terminate worker and prove 100% VRAM reclamation (process gone -> parent delta 0.0 MiB).
        drop(worker);
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(
            !Path::new(&format!("/proc/{pid}")).exists(),
            "gpu-worker pid {pid} must exit after drop"
        );
        let after_vram = read_pid_vram_mib(parent_pid);
        let after_delta = (after_vram - baseline_parent_vram).abs();
        println!("After drop [{}]: worker exited, parent_vram={after_vram:.1} MiB (delta={after_delta:.1} MiB)", kind.id());
        assert!(after_delta < 1.0, "VRAM delta must be 0.0 MiB after worker drop, got {after_delta:.1}");
    }
}
