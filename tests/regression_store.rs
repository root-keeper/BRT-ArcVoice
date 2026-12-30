// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

use arc_voice::store::downloader::parse_content_range;
use arc_voice::store::hf_catalog::{parse_tree_json, search_packs};
use arc_voice::store::{
    FileSpec, SnapshotManifest, download_or_repair_snapshot, ensure_inside_dir,
    extract_archive_safe, is_owned, managed_dir, partial_dir, remove_managed, remove_partial,
    validate_member_name, verify_snapshot,
};
use flate2::Compression;
use flate2::write::GzEncoder;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use tempfile::tempdir;

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn git_blob_sha1_hex(data: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", data.len()).as_bytes());
    h.update(data);
    hex::encode(h.finalize())
}

fn spawn_range_server(
    files: HashMap<String, Vec<u8>>,
    force_416_once: bool,
) -> (String, thread::JoinHandle<()>) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", server.server_addr());
    let files = Arc::new(files);

    let handle = thread::spawn(move || {
        let mut sent_416 = false;
        while let Ok(Some(req)) = server.recv_timeout(std::time::Duration::from_millis(500)) {
            let name = req.url().trim_start_matches('/').to_string();
            let Some(data) = files.get(&name) else {
                let _ = req.respond(tiny_http::Response::empty(404));
                continue;
            };

            let range_hdr = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("Range"))
                .map(|h| h.value.as_str().to_string());

            if let Some(range) = range_hdr {
                if force_416_once && !sent_416 {
                    sent_416 = true;
                    let _ = req.respond(tiny_http::Response::empty(416));
                    continue;
                }
                if let Some(rest) = range.strip_prefix("bytes=") {
                    if let Some(start_s) = rest.strip_suffix('-') {
                        if let Ok(start) = start_s.parse::<usize>() {
                            if start >= data.len() {
                                let _ = req.respond(tiny_http::Response::empty(416));
                                continue;
                            }
                            let slice = data[start..].to_vec();
                            let end = data.len() - 1;
                            let resp = tiny_http::Response::from_data(slice)
                                .with_status_code(206)
                                .with_header(
                                    tiny_http::Header::from_bytes(
                                        &b"Content-Range"[..],
                                        format!("bytes {start}-{end}/{}", data.len()).as_bytes(),
                                    )
                                    .unwrap(),
                                );
                            let _ = req.respond(resp);
                            continue;
                        }
                    }
                }
            }

            let _ = req.respond(tiny_http::Response::from_data(data.clone()));
        }
    });

    (base_url, handle)
}

#[test]
fn full_download_sha256_and_git_sha1_and_repair_and_remove() {
    let dir = tempdir().unwrap();
    let bin_data = vec![42u8; 64 * 1024];
    let cfg_data = br#"{"model_type":"whisper"}"#.to_vec();

    let mut files = HashMap::new();
    files.insert("weights.bin".to_string(), bin_data.clone());
    files.insert("config.json".to_string(), cfg_data.clone());

    let (base_url, _srv) = spawn_range_server(files, false);
    let manifest = SnapshotManifest {
        key: "test-model".to_string(),
        repo: "mock/repo".to_string(),
        revision: "rev1".to_string(),
        base_url_override: Some(base_url),
        files: vec![
            FileSpec::new("weights.bin", bin_data.len() as u64, sha256_hex(&bin_data)),
            FileSpec::new("config.json", cfg_data.len() as u64, git_blob_sha1_hex(&cfg_data)),
        ],
    };

    let cancel = AtomicBool::new(false);
    let dest = download_or_repair_snapshot(dir.path(), &manifest, &cancel, |_| {}).unwrap();
    assert!(is_owned(dir.path(), &manifest));
    verify_snapshot(&manifest, &dest).unwrap();

    // Add unrelated user file and corrupt config.json -> repair must fix config.json and preserve user file.
    let user_note = dest.join("notes.txt");
    fs::write(&user_note, b"keep-me").unwrap();
    fs::write(dest.join("config.json"), b"corrupted").unwrap();

    download_or_repair_snapshot(dir.path(), &manifest, &cancel, |_| {}).unwrap();
    verify_snapshot(&manifest, &dest).unwrap();
    assert_eq!(fs::read_to_string(&user_note).unwrap(), "keep-me");

    // remove_managed only removes manifest files + .arcvoice, preserving notes.txt.
    remove_managed(dir.path(), &manifest).unwrap();
    assert!(!dest.join("weights.bin").exists());
    assert!(!dest.join(".arcvoice").exists());
    assert!(user_note.exists());
}

#[test]
fn range_resume_and_416_and_oversized_partial_recovery() {
    let dir = tempdir().unwrap();
    let payload: Vec<u8> = (0..10_000).map(|i| (i % 251) as u8).collect();
    let mut files = HashMap::new();
    files.insert("pack.bin".to_string(), payload.clone());

    let (base_url, _srv) = spawn_range_server(files, true);
    let manifest = SnapshotManifest {
        key: "resume-model".to_string(),
        repo: "mock/repo".to_string(),
        revision: "rev2".to_string(),
        base_url_override: Some(base_url),
        files: vec![FileSpec::new(
            "pack.bin",
            payload.len() as u64,
            sha256_hex(&payload),
        )],
    };

    // Pre-seed valid partial prefix (triggers HTTP 416 once -> auto retry from 0 -> succeeds).
    let stage = partial_dir(dir.path(), &manifest);
    fs::create_dir_all(&stage).unwrap();
    fs::write(stage.join("pack.bin"), &payload[..2048]).unwrap();

    let cancel = AtomicBool::new(false);
    let dest = download_or_repair_snapshot(dir.path(), &manifest, &cancel, |_| {}).unwrap();
    verify_snapshot(&manifest, &dest).unwrap();

    // Test oversized partial cleanup via remove_partial.
    fs::create_dir_all(&stage).unwrap();
    fs::write(stage.join("pack.bin"), vec![0u8; payload.len() + 50]).unwrap();
    remove_partial(dir.path(), &manifest).unwrap();
    assert!(!stage.exists());
    assert!(managed_dir(dir.path(), &manifest).exists());
}

#[test]
fn cancellation_stops_transfer_without_publishing() {
    let dir = tempdir().unwrap();
    let payload = vec![7u8; 4096];
    let mut files = HashMap::new();
    files.insert("f.bin".to_string(), payload.clone());
    let (base_url, _srv) = spawn_range_server(files, false);
    let manifest = SnapshotManifest {
        key: "cancel-model".to_string(),
        repo: "mock/repo".to_string(),
        revision: "rev3".to_string(),
        base_url_override: Some(base_url),
        files: vec![FileSpec::new("f.bin", payload.len() as u64, sha256_hex(&payload))],
    };

    let cancel = AtomicBool::new(true);
    let err = download_or_repair_snapshot(dir.path(), &manifest, &cancel, |_| {});
    assert!(err.is_err());
    assert!(!managed_dir(dir.path(), &manifest).exists());
}

#[test]
fn path_traversal_and_symlink_guards() {
    assert!(validate_member_name("../evil").is_err());
    assert!(validate_member_name("sub/file").is_err());
    assert!(validate_member_name(".arcvoice").is_err());
    assert!(validate_member_name("").is_err());
    assert!(validate_member_name("model.bin").is_ok());

    let dir = tempdir().unwrap();
    let link = dir.path().join("link");
    symlink("/etc/passwd", &link).unwrap();
    assert!(ensure_inside_dir(dir.path(), &link).is_err());
    assert_eq!(parse_content_range("bytes 10-99/100"), Some((10, 99, Some(100))));
    assert_eq!(parse_content_range("invalid"), None);
}

#[test]
fn hf_tinyasr_catalog_parse_and_bilingual_search() {
    let sample = r#"[
      {"path":"models/en-ru-uk.tzf.gz","size":33400935,"lfs":{"oid":"5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53","size":33400935}},
      {"path":"models/fr-de.tzf.gz","size":31000000},
      {"path":"models/silero_vad.onnx.gz","size":1936861}
    ]"#;

    let packs = parse_tree_json(sample).unwrap();
    assert_eq!(packs.len(), 2, "non-.tzf.gz files must be excluded");
    assert_eq!(search_packs(&packs, "fr").len(), 1);
    assert_eq!(search_packs(&packs, "French")[0].pack_id, "fr-de");
    assert_eq!(search_packs(&packs, "французский")[0].pack_id, "fr-de");
    assert_eq!(search_packs(&packs, "немецкий")[0].pack_id, "fr-de");
    assert_eq!(search_packs(&packs, "русский")[0].pack_id, "en-ru-uk");
}

#[test]
fn safe_archive_extraction_supports_gz_and_zst_and_blocks_traversal() {
    let dir = tempdir().unwrap();

    // Valid .tar.gz
    let tgz_path = dir.path().join("ok.tar.gz");
    {
        let f = File::create(&tgz_path).unwrap();
        let enc = GzEncoder::new(f, Compression::default());
        let mut tar = tar::Builder::new(enc);
        let data = b"hello-gz";
        let mut hdr = tar::Header::new_gnu();
        hdr.set_size(data.len() as u64);
        hdr.set_mode(0o644);
        hdr.set_cksum();
        tar.append_data(&mut hdr, "lib/hello.txt", &data[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
    }
    let out_gz = dir.path().join("out_gz");
    extract_archive_safe(&tgz_path, &out_gz).unwrap();
    assert_eq!(fs::read_to_string(out_gz.join("lib/hello.txt")).unwrap(), "hello-gz");

    // Valid .tar.zst
    let zst_path = dir.path().join("ok.tar.zst");
    {
        let f = File::create(&zst_path).unwrap();
        let mut enc = zstd::stream::Encoder::new(f, 3).unwrap();
        {
            let mut tar = tar::Builder::new(&mut enc);
            let data = b"hello-zst";
            let mut hdr = tar::Header::new_gnu();
            hdr.set_size(data.len() as u64);
            hdr.set_mode(0o644);
            hdr.set_cksum();
            tar.append_data(&mut hdr, "lib/hello.txt", &data[..]).unwrap();
            tar.finish().unwrap();
        }
        enc.finish().unwrap().flush().unwrap();
    }
    let out_zst = dir.path().join("out_zst");
    extract_archive_safe(&zst_path, &out_zst).unwrap();
    assert_eq!(fs::read_to_string(out_zst.join("lib/hello.txt")).unwrap(), "hello-zst");

    // Malicious traversal tar.gz must be rejected (write raw header name bytes directly).
    let bad_tgz = dir.path().join("bad.tar.gz");
    {
        let f = File::create(&bad_tgz).unwrap();
        let enc = GzEncoder::new(f, Compression::default());
        let mut tar = tar::Builder::new(enc);
        let data = b"evil";
        let mut hdr = tar::Header::new_gnu();
        let raw_hdr = hdr.as_mut_bytes();
        let name = b"../escape.txt";
        raw_hdr[..name.len()].copy_from_slice(name);
        hdr.set_size(data.len() as u64);
        hdr.set_mode(0o644);
        hdr.set_entry_type(tar::EntryType::Regular);
        hdr.set_cksum();
        tar.append(&hdr, &data[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
    }
    assert!(extract_archive_safe(&bad_tgz, &dir.path().join("out_bad")).is_err());
}
