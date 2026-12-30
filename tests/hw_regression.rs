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
