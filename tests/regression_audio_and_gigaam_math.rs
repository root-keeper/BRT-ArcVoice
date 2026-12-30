// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

use arc_voice::asr::gigaam_backend::{SpmVocab, extract_log_mel_htk};
use arc_voice::asr::{ExecutionDevice, ModelKind, capabilities_for};
use arc_voice::audio::capture::{compute_rms, parse_pactl_sources_json};
use arc_voice::audio::chimes::synthesize_wav;
use arc_voice::audio::file_decode::decode_audio_file;
use arc_voice::wayland::clipboard::pick_text_mime;
use std::process::Command;
use tempfile::tempdir;

fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let mut byte = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

fn encode_sentence_piece(piece: &str, kind: u64) -> Vec<u8> {
    let mut sub = Vec::new();
    // field 1 (string piece)
    encode_varint((1 << 3) | 2, &mut sub);
    encode_varint(piece.len() as u64, &mut sub);
    sub.extend_from_slice(piece.as_bytes());
    // field 3 (enum type)
    encode_varint((3 << 3) | 0, &mut sub);
    encode_varint(kind, &mut sub);

    let mut wrapped = Vec::new();
    encode_varint((1 << 3) | 2, &mut wrapped);
    encode_varint(sub.len() as u64, &mut wrapped);
    wrapped.extend_from_slice(&sub);
    wrapped
}

#[test]
fn gigaam_log_mel_shape_floor_and_short_padding() {
    // Silence yields log(1e-9) floor everywhere.
    let silence = vec![0.0f32; 16_000];
    let (feats, frames) = extract_log_mel_htk(&silence);
    assert_eq!(frames, (16_000 - 320) / 160 + 1);
    assert_eq!(feats.len(), 64 * frames);
    let expected_floor = 1e-9f32.ln();
    assert!(feats.iter().all(|&v| (v - expected_floor).abs() < 1e-5));

    // Short audio (< 320 samples) pads cleanly to 1 frame.
    let (short_feats, short_frames) = extract_log_mel_htk(&[0.01f32; 50]);
    assert_eq!(short_frames, 1);
    assert_eq!(short_feats.len(), 64);
}

#[test]
fn synthetic_sentencepiece_protobuf_decode() {
    let mut proto = Vec::new();
    proto.extend_from_slice(&encode_sentence_piece("<unk>", 2)); // UNKNOWN
    proto.extend_from_slice(&encode_sentence_piece("<s>", 3)); // CONTROL
    proto.extend_from_slice(&encode_sentence_piece("\u{2581}Привет,", 1)); // NORMAL
    proto.extend_from_slice(&encode_sentence_piece("\u{2581}мир!", 1)); // NORMAL

    let vocab = SpmVocab::from_bytes(&proto).unwrap();
    assert_eq!(vocab.len(), 4);
    assert_eq!(vocab.decode(&[0, 1, 2, 3]), "Привет, мир!");
}

#[test]
fn ffmpeg_decode_roundtrip_wav_and_ogg_opus() {
    let dir = tempdir().unwrap();
    let wav_path = dir.path().join("tone.wav");
    let wav_bytes = synthesize_wav(&[(440.0, 0.5)], 16_000, 0.3);
    assert_eq!(&wav_bytes[0..4], b"RIFF");
    assert_eq!(&wav_bytes[8..12], b"WAVE");
    std::fs::write(&wav_path, &wav_bytes).unwrap();

    let decoded_wav = decode_audio_file(&wav_path).unwrap();
    assert!((decoded_wav.len() as i64 - 8000).abs() <= 16);
    assert!(compute_rms(&decoded_wav) > 0.15);

    // Transcode to OGG/Opus (matching Telegram voice messages) and decode back via ffmpeg.
    let ogg_path = dir.path().join("tone.ogg");
    let status = Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-i"])
        .arg(&wav_path)
        .args(["-c:a", "libopus", "-b:a", "24k"])
        .arg(&ogg_path)
        .status()
        .unwrap();
    if status.success() {
        let decoded_ogg = decode_audio_file(&ogg_path).unwrap();
        assert!(decoded_ogg.len() > 7000);
        assert!(compute_rms(&decoded_ogg) > 0.10);
    }
}

#[test]
fn pactl_parsing_mime_selection_and_capabilities_matrix() {
    let pactl_json = r#"[
      {"name":"alsa_output.pci.monitor","description":"Monitor of Built-in"},
      {"name":"alsa_input.usb-mic","description":"USB Microphone"},
      {"name":"bluez_input.12_34","description":""},
      {"name":"alsa_input.null-desc","description":"(null)"},
      {"name":"alsa_input.fifine","description":"(null)","properties":{"device.description":"fifine Chat","node.nick":"fifine Chat"}},
      {"name":"alsa_input.hda","description":"(null)","properties":{"device.description":"(null)","alsa.card_name":"HDA Intel PCH","node.nick":"ALC897 Analog"}},
      {"name":"alsa_input.prod","description":"(null)","properties":{"device.product.name":"Studio USB"}}
    ]"#;
    let sources = parse_pactl_sources_json(pactl_json).unwrap();
    assert_eq!(sources.len(), 6);
    assert_eq!(sources[0].description, "USB Microphone");
    assert_eq!(sources[1].description, "bluez_input.12_34");
    assert_eq!(sources[2].description, "alsa_input.null-desc");
    assert_eq!(sources[3].description, "fifine Chat");
    assert_eq!(sources[4].description, "HDA Intel PCH — ALC897 Analog");
    assert_eq!(sources[5].description, "Studio USB");

    assert_eq!(
        pick_text_mime("image/png\ntext/plain;charset=utf-8\n"),
        Some("text/plain;charset=utf-8".to_string())
    );
    assert_eq!(pick_text_mime("image/png\n"), None);

    let tiny = capabilities_for(&ModelKind::TinyAsr {
        pack_id: "en-ru-uk".into(),
    });
    assert_eq!(tiny.device, ExecutionDevice::Cpu);
    assert!(tiny.supports_live_native);

    let turbo = capabilities_for(&ModelKind::WhisperLargeV3Turbo);
    assert_eq!(turbo.device, ExecutionDevice::IntelGpu);
    assert!(!turbo.supports_live_native);
    assert!(turbo.supports_live_experimental);

    let large = capabilities_for(&ModelKind::WhisperLargeV3);
    assert!(!large.supports_live_native);
    assert!(!large.supports_live_experimental);

    let giga = capabilities_for(&ModelKind::GigaAmV3E2eRnnt);
    assert_eq!(giga.device, ExecutionDevice::IntelGpu);
    assert!(!giga.supports_live_native);
    assert!(giga.supports_live_experimental);
    assert_eq!(giga.max_chunk_sec, Some(25.0));
}
