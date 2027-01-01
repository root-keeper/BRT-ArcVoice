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

#[test]
fn catalog_does_not_offer_unsafe_pack_ids_or_unpinned_download_urls() {
    use arc_voice::store::hf_catalog::{TINYASR_HF_TREE_URL,TINYASR_HF_RESOLVE_BASE};
    let packs=parse_tree_json(r#"[{"path":"models/../bad.tzf.gz","size":32},{"path":"models/a--b.tzf.gz","size":32}]"#).unwrap();
    assert!(packs.is_empty());
    assert!(!TINYASR_HF_TREE_URL.contains("/main/") && !TINYASR_HF_RESOLVE_BASE.contains("/main/"));
}

#[test]
fn gzip_output_does_not_follow_predictable_temporary_links() {
    let tmp=tempdir().unwrap();
    let source=tmp.path().join("pack.gz");
    let mut enc=GzEncoder::new(File::create(&source).unwrap(),Compression::fast());
    enc.write_all(b"correct").unwrap();
    enc.finish().unwrap();
    let other=tmp.path().join("user");
    fs::write(&other,"preserve").unwrap();
    std::os::unix::fs::symlink(&other,tmp.path().join("pack.tmp")).unwrap();
    let out=tmp.path().join("pack.tzf");
    arc_voice::store::decompress_gzip(&source,&out).unwrap();
    assert_eq!(fs::read(other).unwrap(),b"preserve");
    assert_eq!(fs::read(out).unwrap(),b"correct");
}

#[test]
fn tiny_install_is_resumable_verified_and_deletes_only_unchanged_owned_packs() {
    use arc_voice::store::{tinyasr_shared_manifest,tiny::{install,remove,owned,partial_dir},hf_catalog::recommended};
    use std::sync::atomic::Ordering;
    let tmp=tempdir().unwrap();
    let dir=tmp.path().join("tinyasr");
    let gzip=|data:&[u8]| {
        let mut gz=GzEncoder::new(Vec::new(),Compression::fast());
        gz.write_all(data).unwrap();
        gz.finish().unwrap()
    };
    let data=gzip(b"TZF7test");
    let mut pack=recommended();
    assert_eq!(pack.pack_id,"en-ru-uk");
    assert_eq!(pack.size_bytes,33_400_935);
    assert_eq!(pack.sha256_oid.as_deref(),Some("5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53"));
    let mut shared=tinyasr_shared_manifest();
    let mut files=HashMap::from([(pack.filename.clone(),data.clone())]);
    for file in &mut shared.files {
        let payload=gzip(file.name.as_bytes());
        file.size=payload.len() as u64;
        file.digest=sha256_hex(&payload);
        files.insert(file.name.clone(),payload);
    }
    let (url,_server)=spawn_range_server(files,false);
    shared.base_url_override=Some(url);
    pack.size_bytes=data.len() as u64;
    pack.sha256_oid=None;
    let flag=AtomicBool::new(false);
    assert!(install(&dir,&pack,&shared,&flag,|_|{}).is_err());
    assert!(!dir.exists());
    pack.sha256_oid=Some(sha256_hex(&data));
    let stage=partial_dir(&dir,&pack.pack_id).unwrap();
    fs::create_dir_all(&stage).unwrap();
    fs::write(stage.join(&pack.filename), &data[..4]).unwrap();
    let result=install(&dir,&pack,&shared,&flag,|p|{
        if p.bytes_done>0 { flag.store(true,Ordering::Release); }
    });
    assert!(result.is_err());
    assert!(!dir.join("en-ru-uk.tzf").exists());
    flag.store(false,Ordering::Release);
    let mut progress=Vec::new();
    install(&dir,&pack,&shared,&flag,|p|progress.push(p.bytes_done)).unwrap();
    assert!(progress.is_sorted());
    let path=dir.join("en-ru-uk.tzf");
    assert_eq!(fs::read(&path).unwrap(),b"TZF7test");
    assert!(owned(&dir,"en-ru-uk"));
    assert!(!stage.exists());
    let external=tmp.path().join("external");
    fs::create_dir(&external).unwrap();
    fs::write(external.join("en-ru-uk.tzf"),b"keep").unwrap();
    assert!(remove(&external,"en-ru-uk").is_err());
    fs::write(&path,b"modified").unwrap();
    assert!(remove(&dir,"en-ru-uk").is_err());
    fs::write(&path,b"TZF7test").unwrap();
    remove(&dir,"en-ru-uk").unwrap();
    assert!(!path.exists());
    assert!(dir.join("silero_vad.onnx").is_file());
    assert_eq!(fs::read(external.join("en-ru-uk.tzf")).unwrap(),b"keep");
}

#[test]
fn corrupt_gzip_or_checksum_cannot_publish_tiny_models() {
    use arc_voice::store::{tinyasr_shared_manifest,tiny::install,hf_catalog::recommended};
    let tmp=tempdir().unwrap();
    let mut pack=recommended();
    let mut shared=tinyasr_shared_manifest();
    let mut files=HashMap::new();
    for file in &mut shared.files {
        let mut gz=GzEncoder::new(Vec::new(),Compression::fast());
        gz.write_all(b"test").unwrap();
        let data=gz.finish().unwrap();
        file.size=data.len() as u64;
        file.digest=sha256_hex(&data);
        files.insert(file.name.clone(),data);
    }
    let data=b"bad gzip";
    files.insert(pack.filename.clone(),data.to_vec());
    let (url,_server)=spawn_range_server(files,false);
    shared.base_url_override=Some(url);
    pack.size_bytes=data.len() as u64;
    for digest in ["0".repeat(64),sha256_hex(data)] {
        pack.sha256_oid=Some(digest);
        assert!(install(tmp.path(),&pack,&shared,&AtomicBool::new(false),|_|{}).is_err());
        assert!(!tmp.path().join("en-ru-uk.tzf").exists());
        assert!(!tmp.path().join("silero_vad.onnx").exists());
    }
}

#[test]
fn recommended_catalog_survives_offline_and_conflicting_duplicates() {
    use arc_voice::store::hf_catalog::{installable_catalog,recommended};
    let row=recommended();
    assert_eq!(installable_catalog(Vec::new()), vec![row.clone()]);
    let mut untrusted=row.clone();
    untrusted.sha256_oid=Some("f".repeat(64));
    let mut incomplete=row.clone();
    incomplete.pack_id="fr-de".into();
    incomplete.filename="fr-de.tzf.gz".into();
    incomplete.sha256_oid=None;
    assert_eq!(installable_catalog(vec![untrusted,incomplete,row.clone()]),vec![row]);
}

fn staged_fixture(root: &std::path::Path) -> SnapshotManifest {
    let manifest = SnapshotManifest {
        key: "fixture".into(),
        repo: "mock/repo".into(),
        revision: "v1".into(),
        base_url_override: Some("http://127.0.0.1:1".into()),
        files: ["a.bin", "b.bin"]
            .into_iter()
            .map(|name| FileSpec::new(name, 3, sha256_hex(b"abc")))
            .collect(),
    };
    let stage = partial_dir(root, &manifest);
    fs::create_dir_all(&stage).unwrap();
    for spec in &manifest.files {
        fs::write(stage.join(&spec.name), b"abc").unwrap();
    }
    manifest
}

#[test]
fn saved_storage_under_an_unpublished_transfer_refuses_all_writes() {
    let tmp = tempdir().unwrap();
    for parent in ["upload.partial", ".extracting-123", "old.extracting"] {
        let root = tmp.path().join(parent).join("models");
        let manifest = staged_fixture(&root);
        let result = download_or_repair_snapshot(&root, &manifest, &AtomicBool::new(false), |_| {});
        assert!(result.is_err(), "published under {parent}");
        assert!(!managed_dir(&root, &manifest).exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        assert!(partial_dir(&root, &manifest).join("a.bin").exists());
    }
}

#[test]
fn staged_marker_cannot_modify_an_unrelated_hard_link() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let manifest = staged_fixture(root);
    let sibling = root.join("private");
    fs::write(&sibling, b"preserve").unwrap();
    fs::hard_link(&sibling, partial_dir(root, &manifest).join(".arcvoice")).unwrap();
    let result = download_or_repair_snapshot(root, &manifest, &AtomicBool::new(false), |_| {});
    assert_eq!(fs::read(sibling).unwrap(), b"preserve");
    assert!(result.is_err());
    assert!(!managed_dir(root, &manifest).exists());
}

#[test]
fn cancellation_prevents_publication_even_if_all_downloads_are_cached() {
    let dir = tempdir().unwrap();
    let manifest = staged_fixture(dir.path());
    let result = download_or_repair_snapshot(dir.path(), &manifest, &AtomicBool::new(true), |_| {});
    assert!(result.is_err());
    assert!(partial_dir(dir.path(), &manifest).join("a.bin").is_file());
    assert!(!managed_dir(dir.path(), &manifest).exists());
}

#[test]
fn deletion_validates_the_entire_snapshot_before_removing_any_file() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let manifest = staged_fixture(root);
    let dest =
        download_or_repair_snapshot(root, &manifest, &AtomicBool::new(false), |_| {}).unwrap();
    fs::write(dest.join("b.bin"), b"new").unwrap();
    assert!(remove_managed(root, &manifest).is_err());
    assert_eq!(fs::read(dest.join("b.bin")).unwrap(), b"new");
    assert!(dest.join("a.bin").is_file() && is_owned(root, &manifest));
    fs::remove_file(dest.join("b.bin")).unwrap();
    symlink(dest.join("a.bin"), dest.join("b.bin")).unwrap();
    assert!(remove_managed(root, &manifest).is_err());
    assert!(dest.join("a.bin").is_file());
}

#[test]
fn managed_snapshot_rejects_foreign_stage_entries_and_links() {
    for case in 0..3 {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let manifest = staged_fixture(root);
        let stage = partial_dir(root, &manifest);
        let sibling = root.join("neighbor");
        match case {
            0 => fs::write(stage.join("extra"), b"external").unwrap(),
            1 => fs::hard_link(stage.join("b.bin"), &sibling).unwrap(),
            _ => {
                fs::rename(&stage, &sibling).unwrap();
                symlink(&sibling, &stage).unwrap();
            }
        }
        assert!(
            download_or_repair_snapshot(root, &manifest, &AtomicBool::new(false), |_| {}).is_err(),
            "case {case}"
        );
        assert!(!managed_dir(root, &manifest).exists());
        assert_eq!(fs::read(stage.join("b.bin")).unwrap(), b"abc");
    }
}

#[test]
fn gpu_removal_clears_only_the_unloaded_model_cache_after_validation() {
    use arc_voice::store::remove_gpu_model;
    let dir = tempdir().unwrap();
    let root = dir.path();
    let mut manifest = staged_fixture(root);
    let original = partial_dir(root, &manifest);
    manifest.key = "gigaam-v3".to_owned();
    fs::rename(original, partial_dir(root, &manifest)).unwrap();
    let cancel = AtomicBool::new(false);
    let model = download_or_repair_snapshot(root, &manifest, &cancel, |_| {}).unwrap();
    let cache = root.join("cache");
    let path = cache.join("gigaam-v3");
    let sibling = cache.join("whisper-turbo");
    for folder in [&path,&sibling] {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("10.blob"), b"cache").unwrap();
    }
    fs::write(model.join("a.bin"), b"changed").unwrap();
    assert!(remove_gpu_model(root,&manifest,&cache,&cancel).is_err());
    assert!(path.join("10.blob").exists());
    fs::write(model.join("a.bin"),b"abc").unwrap();
    remove_gpu_model(root,&manifest,&cache,&cancel).unwrap();
    assert!(!path.exists() && !model.exists());
    assert_eq!(fs::read(sibling.join("10.blob")).unwrap(), b"cache");
}
