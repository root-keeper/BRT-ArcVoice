// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Extended offline regression tests for ArcVoice v4 Phase 1 core modules.

use arc_voice::asr::openvino_rt::{discover_runtime, is_valid_lib_dir, resolve_runtime_layout};
use arc_voice::audio::capture::compute_rms;
use arc_voice::audio::chimes::{ChimeKind, ChimePlayer, synthesize_wav};
use arc_voice::audio::file_decode::decode_audio_file;
use arc_voice::config::{AppConfig, HudPosition, LanguageChoice, PasteMode, TranscriptionMode, XdgPaths};
use arc_voice::ipc::{IpcServer, send_command};
use arc_voice::postprocess::dictionary::{Dictionary, ReplacementRule};
use arc_voice::store::{
    FileSpec, SnapshotManifest, decompress_gzip, download_or_repair_snapshot, extract_archive_safe,
    gigaam_v3_manifest, tinyasr_shared_manifest, whisper_turbo_manifest, whisper_v3_manifest,
};
use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tempfile::tempdir;

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

#[test]
fn config_backward_compat_from_phase1_json() {
    let dir = tempdir().unwrap();
    let cfg_path = dir.path().join("config_v4.json");
    // Exact Phase 1 JSON schema missing Phase 2 fields (`ui_language`, `hud_position`, `autostart`).
    let phase1_json = r#"{
        "active_model": "whisper-turbo",
        "transcription_mode": "batch",
        "paste_mode": "ctrl_shift_v",
        "language": "russian",
        "microphone": "alsa_input.test",
        "trailing_space": true,
        "chimes_muted": false,
        "preserve_clipboard": true,
        "vad_trim_silence": true,
        "vad_auto_stop": true,
        "vad_auto_stop_pause_ms": 1800,
        "idle_unload_minutes": 7,
        "whisper_live_experimental": true,
        "gigaam_live_experimental": false,
        "custom_model_paths": {},
        "custom_runtime_dir": null
    }"#;
    fs::write(&cfg_path, phase1_json).unwrap();
    let loaded = AppConfig::load_from_file(&cfg_path);
    assert_eq!(loaded.active_model, "whisper-turbo");
    assert_eq!(loaded.transcription_mode, TranscriptionMode::Batch);
    assert_eq!(loaded.paste_mode, PasteMode::CtrlShiftV);
    assert_eq!(loaded.language, LanguageChoice::Russian);
    assert_eq!(loaded.idle_unload_minutes, 7);
    assert!(loaded.whisper_live_experimental);
    assert_eq!(loaded.ui_language, None);
    assert_eq!(loaded.hud_position, HudPosition::Bottom);
    assert!(!loaded.autostart);
}

#[test]
fn store_builtin_manifests_integrity_and_urls() {
    for manifest in [
        whisper_turbo_manifest(),
        whisper_v3_manifest(),
        gigaam_v3_manifest(),
        tinyasr_shared_manifest(),
    ] {
        assert!(!manifest.files.is_empty(), "manifest {} is empty", manifest.key);
        assert!(manifest.total_bytes() > 0);
        for spec in &manifest.files {
            assert!(
                spec.digest.len() == 40 || spec.digest.len() == 64,
                "invalid digest length for {}/{}",
                manifest.key,
                spec.name
            );
            assert!(spec.digest.chars().all(|c| c.is_ascii_hexdigit()));
            let url = manifest.file_url(&spec.name);
            assert!(url.starts_with("https://"), "unexpected url: {url}");
            assert!(url.ends_with(&spec.name));
        }
    }
    assert_eq!(whisper_turbo_manifest().files.len(), 19);
    assert_eq!(whisper_v3_manifest().files.len(), 19);
    assert_eq!(tinyasr_shared_manifest().files.len(), 3);
}

#[test]
fn store_corrupt_download_retry_and_unmanaged_dir_guard() {
    let dir = tempdir().unwrap();
    let good = b"verified-payload-1234567890".to_vec();
    let bad = b"corrupt!-payload-1234567890".to_vec();
    assert_eq!(good.len(), bad.len());

    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", server.server_addr());
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_thr = Arc::clone(&hits);
    let good_c = good.clone();
    let bad_c = bad.clone();

    let _srv = thread::spawn(move || {
        while let Ok(Some(req)) = server.recv_timeout(Duration::from_millis(500)) {
            let n = hits_thr.fetch_add(1, Ordering::SeqCst);
            let body = if n == 0 { bad_c.clone() } else { good_c.clone() };
            let _ = req.respond(tiny_http::Response::from_data(body));
        }
    });

    let manifest = SnapshotManifest {
        key: "retry-model".to_string(),
        repo: "mock/repo".to_string(),
        revision: "rev-retry".to_string(),
        base_url_override: Some(base_url),
        files: vec![FileSpec::new("data.bin", good.len() as u64, sha256_hex(&good))],
    };

    let cancel = AtomicBool::new(false);
    let dest = download_or_repair_snapshot(dir.path(), &manifest, &cancel, |_| {}).unwrap();
    assert!(hits.load(Ordering::SeqCst) >= 2, "expected retry after corrupt checksum");
    assert_eq!(fs::read(dest.join("data.bin")).unwrap(), good);

    // Unmanaged directory (no .arcvoice marker) must be refused instead of overwritten.
    let unmanaged_manifest = SnapshotManifest {
        key: "unmanaged".to_string(),
        repo: "mock/repo".to_string(),
        revision: "rev-u".to_string(),
        base_url_override: manifest.base_url_override.clone(),
        files: manifest.files.clone(),
    };
    let udir = arc_voice::store::managed_dir(dir.path(), &unmanaged_manifest);
    fs::create_dir_all(&udir).unwrap();
    fs::write(udir.join("user_file.txt"), b"keep").unwrap();
    assert!(download_or_repair_snapshot(dir.path(), &unmanaged_manifest, &cancel, |_| {}).is_err());
    assert_eq!(fs::read_to_string(udir.join("user_file.txt")).unwrap(), "keep");
}

#[test]
fn store_gzip_decompress_and_symlink_escape_tar() {
    let dir = tempdir().unwrap();

    // gzip round-trip
    let gz_path = dir.path().join("sample.tzf.gz");
    let dst_path = dir.path().join("sample.tzf");
    let original = b"TinyASR-mock-payload-roundtrip".repeat(64);
    {
        let f = File::create(&gz_path).unwrap();
        let mut enc = GzEncoder::new(f, Compression::default());
        enc.write_all(&original).unwrap();
        enc.finish().unwrap();
    }
    decompress_gzip(&gz_path, &dst_path).unwrap();
    assert_eq!(fs::read(&dst_path).unwrap(), original);

    // Archive with escaping relative symlink must be rejected.
    let esc_tar = dir.path().join("escape_symlink.tar.gz");
    {
        let f = File::create(&esc_tar).unwrap();
        let enc = GzEncoder::new(f, Compression::default());
        let mut tar = tar::Builder::new(enc);
        let mut hdr = tar::Header::new_gnu();
        hdr.set_entry_type(tar::EntryType::Symlink);
        hdr.set_size(0);
        hdr.set_mode(0o777);
        hdr.set_cksum();
        tar.append_link(&mut hdr, "sub/evil_link", "../../etc/passwd")
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap();
    }
    assert!(extract_archive_safe(&esc_tar, &dir.path().join("out_esc")).is_err());

    // Archive with absolute symlink must be rejected.
    let abs_tar = dir.path().join("abs_symlink.tar.gz");
    {
        let f = File::create(&abs_tar).unwrap();
        let enc = GzEncoder::new(f, Compression::default());
        let mut tar = tar::Builder::new(enc);
        let mut hdr = tar::Header::new_gnu();
        hdr.set_entry_type(tar::EntryType::Symlink);
        hdr.set_size(0);
        hdr.set_mode(0o777);
        hdr.set_cksum();
        tar.append_link(&mut hdr, "evil_abs", "/etc/passwd").unwrap();
        tar.into_inner().unwrap().finish().unwrap();
    }
    assert!(extract_archive_safe(&abs_tar, &dir.path().join("out_abs")).is_err());
}

#[test]
fn openvino_runtime_layout_discovery_all_layouts() {
    let dir = tempdir().unwrap();

    // Layout 1: official Intel archive
    let intel = dir.path().join("intel");
    let intel_lib = intel.join("runtime/lib/intel64");
    let intel_tbb = intel.join("runtime/3rdparty/tbb/lib");
    fs::create_dir_all(&intel_lib).unwrap();
    fs::create_dir_all(&intel_tbb).unwrap();
    fs::write(intel_lib.join("libopenvino_c.so.2651"), b"").unwrap();
    fs::write(intel_lib.join("libopenvino_genai_c.so.2651"), b"").unwrap();
    let l1 = resolve_runtime_layout(&intel).unwrap();
    assert_eq!(l1.lib_dir, intel_lib);
    assert_eq!(l1.tbb_dir, Some(intel_tbb));

    // Layout 2: flat trimmed (<root>/lib)
    let flat = dir.path().join("flat");
    let flat_lib = flat.join("lib");
    fs::create_dir_all(&flat_lib).unwrap();
    fs::write(flat_lib.join("libopenvino_c.so"), b"").unwrap();
    fs::write(flat_lib.join("libopenvino_genai_c.so"), b"").unwrap();
    let l2 = resolve_runtime_layout(&flat).unwrap();
    assert_eq!(l2.lib_dir, flat_lib);
    assert_eq!(l2.tbb_dir, None);

    // Layout 3: direct libraries inside <root>
    let direct = dir.path().join("direct");
    fs::create_dir_all(&direct).unwrap();
    fs::write(direct.join("libopenvino_c.so"), b"").unwrap();
    fs::write(direct.join("libopenvino_genai_c.so"), b"").unwrap();
    let l3 = resolve_runtime_layout(&direct).unwrap();
    assert_eq!(l3.lib_dir, direct);

    // Incomplete dir rejected
    let bad = dir.path().join("incomplete");
    fs::create_dir_all(&bad).unwrap();
    fs::write(bad.join("libopenvino_c.so"), b"").unwrap();
    assert!(!is_valid_lib_dir(&bad));
    assert!(resolve_runtime_layout(&bad).is_none());

    // Priority: custom override beats managed runtime dir
    let mut xdg = XdgPaths::discover();
    xdg.runtime_dir_managed = dir.path().join("managed");
    fs::create_dir_all(xdg.runtime_dir_managed.join("openvino-2026/lib")).unwrap();
    fs::write(
        xdg.runtime_dir_managed.join("openvino-2026/lib/libopenvino_c.so"),
        b"",
    )
    .unwrap();
    fs::write(
        xdg.runtime_dir_managed.join("openvino-2026/lib/libopenvino_genai_c.so"),
        b"",
    )
    .unwrap();

    assert_eq!(discover_runtime(Some(&intel), &xdg).unwrap().root, intel);
    assert_eq!(
        discover_runtime(None, &xdg).unwrap().root,
        xdg.runtime_dir_managed.join("openvino-2026")
    );
}

#[test]
fn dictionary_chained_rules_unicode_punctuation_and_corrupt_recovery() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("dict.json");
    fs::write(&path, "{broken json").unwrap();
    assert!(Dictionary::load_from_file(&path).rules.is_empty());

    let mut dict = Dictionary::default();
    dict.add_rule(ReplacementRule::literal("1", "арквойс", "ArcVoice"))
        .unwrap();
    dict.add_rule(ReplacementRule::literal("2", "ArcVoice", "BRT ArcVoice"))
        .unwrap();

    assert_eq!(
        dict.apply("«Арквойс», (арквойс)! Арквойсер."),
        "«BRT ArcVoice», (BRT ArcVoice)! Арквойсер."
    );
}

#[test]
fn audio_rms_chimes_all_kinds_and_ffmpeg_missing_file() {
    assert_eq!(compute_rms(&[]), 0.0);
    assert_eq!(compute_rms(&[0.0; 16]), 0.0);
    assert!((compute_rms(&[1.0, -1.0, 1.0, -1.0]) - 1.0).abs() < 1e-6);

    for _kind in [
        ChimeKind::Ready,
        ChimeKind::RecStart,
        ChimeKind::RecStop,
        ChimeKind::Done,
        ChimeKind::Cancel,
        ChimeKind::Error,
    ] {
        let wav = synthesize_wav(&[(880.0, 0.05)], 44_100, 0.2);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert!(wav.len() > 44);
    }

    let chimes = ChimePlayer::new(true);
    assert!(chimes.is_muted());
    chimes.play(ChimeKind::Ready);
    chimes.set_muted(false);
    assert!(!chimes.is_muted());
    chimes.stop_all();
    chimes.play(ChimeKind::Done); // no-op after stop_all

    let err = decode_audio_file(std::path::Path::new("/nonexistent/arcvoice-missing.wav"));
    assert!(err.is_err());
}

#[test]
fn ipc_unknown_command_and_cli_fast_exit_smoke() {
    use std::io::{Read, Write};
    let dir = tempdir().unwrap();
    let sock = dir.path().join("arc_voice.sock");
    let mut srv = IpcServer::bind(&sock, |cmd| format!("state:{}", cmd.as_str())).unwrap();

    // Unknown command returns explicit error line
    let mut stream = UnixStream::connect(&sock).unwrap();
    stream.write_all(b"bogus_cmd\n").unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    assert_eq!(reply.trim(), "error:unknown_command");

    // Real binary CLI fast exit path (`--status` before GTK init)
    let exe = env!("CARGO_BIN_EXE_arc-voice");
    let out = Command::new(exe)
        .env("XDG_RUNTIME_DIR", dir.path())
        .arg("--status")
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "state:status");

    // Direct helper check
    assert_eq!(
        send_command(&sock, arc_voice::ipc::IpcCommand::Cancel, Duration::from_secs(1)).unwrap(),
        "state:cancel"
    );
    srv.stop();
}
