// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Hardened checksum-verified model and runtime store with atomic publish, in-place repair,
//! safe archive extraction, and cross-process locking.

pub mod downloader;
pub mod hf_catalog;

use anyhow::{Context, Result};
use downloader::{DownloadProgress, download_file_resumable};
use flate2::read::GzDecoder;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use tar::Archive;

const MARKER_NAME: &str = ".arcvoice";
const HASH_BUF_SIZE: usize = 1024 * 1024;

/// A single pinned file entry inside a model manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSpec {
    pub name: String,
    pub size: u64,
    /// Either a 64-character hex SHA-256 digest or a 40-character Git blob SHA-1 digest.
    pub digest: String,
}

impl FileSpec {
    pub fn new(name: impl Into<String>, size: u64, digest: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            size,
            digest: digest.into(),
        }
    }
}

/// Pinned snapshot manifest for a managed Hugging Face model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotManifest {
    pub key: String,
    pub repo: String,
    pub revision: String,
    pub files: Vec<FileSpec>,
    /// Optional base URL override (primarily for local mock-server tests).
    pub base_url_override: Option<String>,
}

impl SnapshotManifest {
    pub fn file_url(&self, name: &str) -> String {
        if let Some(base) = &self.base_url_override {
            format!("{}/{name}", base.trim_end_matches('/'))
        } else {
            format!(
                "https://huggingface.co/{}/resolve/{}/{name}",
                self.repo, self.revision
            )
        }
    }

    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Pinned official Intel OpenVINO GenAI C/C++ runtime archive metadata.
pub const OPENVINO_RUNTIME_VERSION: &str = "2026.5.1.0";
pub const OPENVINO_RUNTIME_URL: &str = "https://storage.openvinotoolkit.org/repositories/openvino_genai/packages/2026.5.1/linux/openvino_genai_ubuntu24_2026.5.1.0_x86_64.tar.gz";
pub const OPENVINO_RUNTIME_SHA256: &str =
    "82448ac2dd1f89af7e69eb53885ef176ca3aae59e2c23d875fa23271116577b3";

/// Validate that `name` is a single safe regular filename (no traversal, separators, NUL, or marker).
pub fn validate_member_name(name: &str) -> Result<&str> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name == MARKER_NAME
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || Path::new(name).is_absolute()
    {
        anyhow::bail!("invalid manifest filename: {name:?}");
    }
    Ok(name)
}

/// Verify that `target` is not a symlink and stays strictly inside `base`.
pub fn ensure_inside_dir(base: &Path, target: &Path) -> Result<()> {
    if target.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        anyhow::bail!("refusing symlink: {}", target.display());
    }
    let rel = target
        .strip_prefix(base)
        .with_context(|| format!("path escapes managed root: {}", target.display()))?;
    if rel.as_os_str().is_empty() {
        anyhow::bail!("target must be a child of managed root: {}", target.display());
    }
    for comp in rel.components() {
        if !matches!(comp, Component::Normal(_)) {
            anyhow::bail!("unsafe path component in {}", target.display());
        }
    }
    Ok(())
}

/// Verify a regular file's byte length and SHA-256 (64-hex) or Git-blob SHA-1 (40-hex) digest.
pub fn verify_file(path: &Path, expected_size: u64, expected_digest: &str) -> Result<()> {
    let meta = path
        .symlink_metadata()
        .with_context(|| format!("stat {}", path.display()))?;
    anyhow::ensure!(meta.file_type().is_file(), "not a regular file: {}", path.display());
    anyhow::ensure!(
        meta.len() == expected_size,
        "size mismatch for {}: {} != {}",
        path.display(),
        meta.len(),
        expected_size
    );

    let mut file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut buf = vec![0u8; HASH_BUF_SIZE];

    let actual = if expected_digest.len() == 64 {
        let mut hasher = Sha256::new();
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        hex::encode(hasher.finalize())
    } else if expected_digest.len() == 40 {
        let mut hasher = Sha1::new();
        hasher.update(format!("blob {expected_size}\0").as_bytes());
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        hex::encode(hasher.finalize())
    } else {
        anyhow::bail!(
            "unsupported digest length ({}) for {}",
            expected_digest.len(),
            path.display()
        );
    };

    anyhow::ensure!(
        actual.eq_ignore_ascii_case(expected_digest),
        "checksum mismatch for {}: got {actual}, expected {expected_digest}",
        path.display()
    );
    Ok(())
}

/// Verify all files listed in `manifest` inside `dir` (skipping optional `README.md`).
pub fn verify_snapshot(manifest: &SnapshotManifest, dir: &Path) -> Result<()> {
    for spec in &manifest.files {
        if spec.name == "README.md" {
            continue;
        }
        validate_member_name(&spec.name)?;
        verify_file(&dir.join(&spec.name), spec.size, &spec.digest)?;
    }
    Ok(())
}

pub fn managed_dir(root: &Path, manifest: &SnapshotManifest) -> PathBuf {
    root.join(format!("{}-{}", manifest.key, manifest.revision))
}

pub fn partial_dir(root: &Path, manifest: &SnapshotManifest) -> PathBuf {
    root.join(format!("{}-{}.partial", manifest.key, manifest.revision))
}

fn lock_file_path(root: &Path, manifest: &SnapshotManifest) -> PathBuf {
    root.join(format!(".{}-{}.lock", manifest.key, manifest.revision))
}

struct OpLock(File);

impl OpLock {
    fn acquire(root: &Path, manifest: &SnapshotManifest) -> Result<Self> {
        fs::create_dir_all(root)?;
        let path = lock_file_path(root, manifest);
        ensure_inside_dir(root, &path)?;
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&path)?;
        // SAFETY: valid file descriptor passed to flock.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            anyhow::bail!("model operation already in progress for {}", manifest.key);
        }
        Ok(Self(file))
    }
}

impl Drop for OpLock {
    fn drop(&mut self) {
        // SAFETY: release flock before closing descriptor.
        unsafe {
            let _ = libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Return whether the managed snapshot directory carries a matching `.arcvoice` ownership marker.
pub fn is_owned(root: &Path, manifest: &SnapshotManifest) -> bool {
    let dest = managed_dir(root, manifest);
    if ensure_inside_dir(root, &dest).is_err() || !dest.is_dir() {
        return false;
    }
    let marker = dest.join(MARKER_NAME);
    if ensure_inside_dir(&dest, &marker).is_err() {
        return false;
    }
    fs::read_to_string(marker)
        .map(|s| s.trim() == manifest.revision)
        .unwrap_or(false)
}

fn write_marker(dir: &Path, revision: &str) -> Result<()> {
    let marker = dir.join(MARKER_NAME);
    ensure_inside_dir(dir, &marker)?;
    fs::write(&marker, revision).with_context(|| format!("write marker {}", marker.display()))?;
    Ok(())
}

/// Download, resume, verify, repair (preserving unrelated files), and atomically publish a model snapshot.
pub fn download_or_repair_snapshot<F>(
    root: &Path,
    manifest: &SnapshotManifest,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(DownloadProgress),
{
    for spec in &manifest.files {
        validate_member_name(&spec.name)?;
    }

    let _lock = OpLock::acquire(root, manifest)?;
    let dest = managed_dir(root, manifest);
    let stage = partial_dir(root, manifest);
    ensure_inside_dir(root, &dest)?;
    ensure_inside_dir(root, &stage)?;

    let mut repair_mode = false;
    let mut intact = HashSet::<String>::new();

    if dest.exists() {
        if !dest.is_dir() {
            anyhow::bail!("destination is not a directory: {}", dest.display());
        }
        if fs::read_dir(&dest)?.next().is_none() {
            fs::remove_dir(&dest)?;
        } else if is_owned(root, manifest) {
            if verify_snapshot(manifest, &dest).is_ok() {
                return Ok(dest);
            }
            repair_mode = true;
            for spec in &manifest.files {
                let candidate = dest.join(&spec.name);
                if verify_file(&candidate, spec.size, &spec.digest).is_ok() {
                    intact.insert(spec.name.clone());
                }
            }
        } else {
            anyhow::bail!("unmanaged directory already exists at {}", dest.display());
        }
    }

    fs::create_dir_all(&stage)?;
    ensure_inside_dir(root, &stage)?;

    let total_bytes = manifest.total_bytes().max(1);
    let mut done_bytes = 0u64;
    let mut staged = Vec::<String>::new();

    for spec in &manifest.files {
        if intact.contains(&spec.name) {
            let stale_partial = stage.join(&spec.name);
            if stale_partial.is_file() && !stale_partial.is_symlink() {
                let _ = fs::remove_file(stale_partial);
            }
            done_bytes += spec.size;
            continue;
        }

        let target = stage.join(&spec.name);
        ensure_inside_dir(&stage, &target)?;

        let mut verified = false;
        if target.is_file() && target.metadata()?.len() == spec.size {
            if verify_file(&target, spec.size, &spec.digest).is_ok() {
                verified = true;
            } else {
                let _ = fs::remove_file(&target);
            }
        }

        if !verified {
            let url = manifest.file_url(&spec.name);
            let mut retried_corrupt = false;
            loop {
                let base_done = done_bytes;
                download_file_resumable(&url, &target, spec.size, cancel, |p| {
                    on_progress(DownloadProgress {
                        bytes_done: base_done + p.bytes_done,
                        total_bytes,
                        speed_mib_s: p.speed_mib_s,
                    });
                })?;

                match verify_file(&target, spec.size, &spec.digest) {
                    Ok(()) => break,
                    Err(err) => {
                        let _ = fs::remove_file(&target);
                        if !retried_corrupt {
                            retried_corrupt = true;
                            continue;
                        }
                        return Err(err);
                    }
                }
            }
        }

        staged.push(spec.name.clone());
        done_bytes += spec.size;
    }

    if repair_mode {
        for name in staged {
            let src = stage.join(&name);
            let dst = dest.join(&name);
            ensure_inside_dir(&dest, &dst)?;
            fs::rename(&src, &dst)?;
        }
        write_marker(&dest, &manifest.revision)?;
        if fs::read_dir(&stage)?.next().is_none() {
            let _ = fs::remove_dir(&stage);
        }
        return Ok(dest);
    }

    write_marker(&stage, &manifest.revision)?;
    fs::rename(&stage, &dest)?;
    Ok(dest)
}

/// Remove only manifest-owned files and the `.arcvoice` marker from a managed model directory.
pub fn remove_managed(root: &Path, manifest: &SnapshotManifest) -> Result<()> {
    let _lock = OpLock::acquire(root, manifest)?;
    let dest = managed_dir(root, manifest);
    if !is_owned(root, manifest) {
        anyhow::bail!("refusing to remove unmanaged directory: {}", dest.display());
    }
    for spec in &manifest.files {
        validate_member_name(&spec.name)?;
        let p = dest.join(&spec.name);
        if p.exists() {
            ensure_inside_dir(&dest, &p)?;
            fs::remove_file(&p)?;
        }
    }
    let marker = dest.join(MARKER_NAME);
    if marker.exists() {
        ensure_inside_dir(&dest, &marker)?;
        fs::remove_file(&marker)?;
    }
    if fs::read_dir(&dest)?.next().is_none() {
        let _ = fs::remove_dir(&dest);
    }
    Ok(())
}

/// Remove incomplete `.partial` transfer directory entries for `manifest`.
pub fn remove_partial(root: &Path, manifest: &SnapshotManifest) -> Result<()> {
    if !root.exists() {
        return Ok(());
    }
    let _lock = OpLock::acquire(root, manifest)?;
    let stage = partial_dir(root, manifest);
    if !stage.exists() {
        return Ok(());
    }
    ensure_inside_dir(root, &stage)?;
    for spec in &manifest.files {
        validate_member_name(&spec.name)?;
        let p = stage.join(&spec.name);
        if p.exists() {
            ensure_inside_dir(&stage, &p)?;
            fs::remove_file(&p)?;
        }
    }
    let marker = stage.join(MARKER_NAME);
    if marker.exists() {
        ensure_inside_dir(&stage, &marker)?;
        fs::remove_file(&marker)?;
    }
    if fs::read_dir(&stage)?.next().is_none() {
        let _ = fs::remove_dir(&stage);
    }
    Ok(())
}

/// Decompress a `.gz` file to `dst` atomically via `.tmp`.
pub fn decompress_gzip(src: &Path, dst: &Path) -> Result<()> {
    let input = File::open(src).with_context(|| format!("open gzip {}", src.display()))?;
    let mut decoder = GzDecoder::new(input);
    let tmp = dst.with_extension("tmp");
    let mut out = File::create(&tmp).with_context(|| format!("create {}", tmp.display()))?;
    io::copy(&mut decoder, &mut out).with_context(|| format!("decompress {}", src.display()))?;
    drop(out);
    fs::rename(&tmp, dst)?;
    Ok(())
}

/// Safely extract a `.tar.gz` or `.tar.zst` archive into `dest`, rejecting path traversal and unsafe symlinks.
pub fn extract_archive_safe(archive_path: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    let canon_dest = dest.canonicalize()?;
    let file = File::open(archive_path)
        .with_context(|| format!("open archive {}", archive_path.display()))?;
    let name = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
        let decoder = zstd::stream::Decoder::new(file)?;
        unpack_tar_safe(Archive::new(decoder), &canon_dest)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        let decoder = GzDecoder::new(file);
        unpack_tar_safe(Archive::new(decoder), &canon_dest)
    } else {
        anyhow::bail!("unsupported archive format: {}", archive_path.display());
    }
}

fn unpack_tar_safe<R: Read>(mut archive: Archive<R>, dest: &Path) -> Result<()> {
    for entry_res in archive.entries().context("iterate tar entries")? {
        let mut entry = entry_res.context("read tar entry")?;
        let rel = entry.path().context("read entry path")?.into_owned();
        if rel.is_absolute() {
            anyhow::bail!("archive contains absolute path: {}", rel.display());
        }
        for comp in rel.components() {
            if matches!(comp, Component::ParentDir | Component::RootDir | Component::Prefix(_)) {
                anyhow::bail!("archive contains unsafe path traversal: {}", rel.display());
            }
        }
        let target = dest.join(&rel);
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            let link_target = entry
                .link_name()?
                .context("link entry missing target")?
                .into_owned();
            if link_target.is_absolute() {
                anyhow::bail!(
                    "archive symlink targets absolute path: {}",
                    link_target.display()
                );
            }
            let parent = target.parent().unwrap_or(dest);
            let resolved_check = normalize_lexical(&parent.join(&link_target));
            if !resolved_check.starts_with(dest) {
                anyhow::bail!(
                    "archive symlink escapes destination: {} -> {}",
                    rel.display(),
                    link_target.display()
                );
            }
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        entry
            .unpack(&target)
            .with_context(|| format!("unpack {}", rel.display()))?;
    }
    Ok(())
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Built-in pinned manifest for Whisper Large-v3 Turbo FP16 (from v3 `snapshots.json`).
pub fn whisper_turbo_manifest() -> SnapshotManifest {
    SnapshotManifest {
        key: "whisper-turbo".to_string(),
        repo: "OpenVINO/whisper-large-v3-turbo-fp16-ov".to_string(),
        revision: "0250c28d68c7c10d6b5cb39707e876c0c66ab6f8".to_string(),
        base_url_override: None,
        files: vec![
            FileSpec::new("README.md", 6523, "ccffabc2461911368f089604a8580db12e2e6cdc"),
            FileSpec::new("added_tokens.json", 34648, "1b33526d33aaa60d79f78ae8651dae50b730185a"),
            FileSpec::new("config.json", 1192, "0079af9ec2f9c4db4825894aa84d11a58384986e"),
            FileSpec::new("generation_config.json", 3767, "62d0c663b790efd48dcc55e6d6816579bfb35fea"),
            FileSpec::new("merges.txt", 493869, "6038932a2a1f09a66991b1c2adae0d14066fa29e"),
            FileSpec::new("normalizer.json", 52666, "dd6ae819ad738ac1a546e9f9282ef325c33b9ea0"),
            FileSpec::new("openvino_decoder_model.bin", 343818396, "58fbe879d2e028fc7792036ba660fde0e6c8dd85b71d596cd1a144672a807b73"),
            FileSpec::new("openvino_decoder_model.xml", 344388, "aa02eae9539da8a510e578496a7f7547ea3109e2"),
            FileSpec::new("openvino_detokenizer.bin", 736198, "f2b3c47825a1089525ff65c0c8e49271e1dee69a401a04fc827ac2de5b7766e4"),
            FileSpec::new("openvino_detokenizer.xml", 9779, "fb8da2a73340d91467b59efb69ea65e021f99963"),
            FileSpec::new("openvino_encoder_model.bin", 1273938026, "d36aff56fa2215fd93ffe4e4eb17be8a97fbad16f97f6c96126d79161b5e9b83"),
            FileSpec::new("openvino_encoder_model.xml", 1239274, "cf13e1462c34077bec3d54ace9bfc6146f121cd5"),
            FileSpec::new("openvino_tokenizer.bin", 1898973, "adfa3d9a2920d0f314121270a960ab331ec0f05838544bb8ecaaa422282a6fd4"),
            FileSpec::new("openvino_tokenizer.xml", 27091, "af201f0ab3c90b964ad5ed12b0c2a825371b60f6"),
            FileSpec::new("preprocessor_config.json", 357, "3f567c1115178e9fd2e1ef818dca934e22ca0c85"),
            FileSpec::new("special_tokens_map.json", 2186, "312bc106291bb51bf2cc1648df070bef963a0639"),
            FileSpec::new("tokenizer.json", 3930645, "33c8354828689f5daef89956ad477df739eccd16"),
            FileSpec::new("tokenizer_config.json", 282873, "5bff1ae6346582c59a1999bb0e1784b6642540b4"),
            FileSpec::new("vocab.json", 835528, "b45bc0e97a5511c917c112c42231cdbf455e200d"),
        ],
    }
}

/// Built-in pinned manifest for Whisper Large-v3 FP16 (non-turbo).
pub fn whisper_v3_manifest() -> SnapshotManifest {
    SnapshotManifest {
        key: "whisper-v3".to_string(),
        repo: "OpenVINO/whisper-large-v3-fp16-ov".to_string(),
        revision: "220761e60602a5ca694c409d5f424563b75d6820".to_string(),
        base_url_override: None,
        files: vec![
            FileSpec::new("README.md", 4378, "f666f033e0052e2aa672ccb360bd21e1c189027a"),
            FileSpec::new("added_tokens.json", 34648, "1b33526d33aaa60d79f78ae8651dae50b730185a"),
            FileSpec::new("config.json", 1195, "3b38d15eb9341bf99bbee6a80e91640e35d7111c"),
            FileSpec::new("generation_config.json", 3898, "d0d1e95a4f61de68611469bbf02cf7409be3fe85"),
            FileSpec::new("merges.txt", 493869, "6038932a2a1f09a66991b1c2adae0d14066fa29e"),
            FileSpec::new("normalizer.json", 52666, "dd6ae819ad738ac1a546e9f9282ef325c33b9ea0"),
            FileSpec::new("openvino_decoder_model.bin", 1813043356, "13542f8948ac82e3ffa1bacb54e38de784f35383bb2cda495ddd53e9f864577e"),
            FileSpec::new("openvino_decoder_model.xml", 2514921, "2bc9a297b27b1266583eeb24b0b06eab4acce326"),
            FileSpec::new("openvino_detokenizer.bin", 736198, "f2b3c47825a1089525ff65c0c8e49271e1dee69a401a04fc827ac2de5b7766e4"),
            FileSpec::new("openvino_detokenizer.xml", 9699, "46cd6eb4258ad9aa44803ee3f1f904a4e5652152"),
            FileSpec::new("openvino_encoder_model.bin", 1273938026, "76de5b22435747d7f0d7f74b003acd23ab5c10b7e1198d36373cdf0f6975b630"),
            FileSpec::new("openvino_encoder_model.xml", 1239276, "7ce70f43772dc684acf844a5b0eb765d5b1bb10b"),
            FileSpec::new("openvino_tokenizer.bin", 1898973, "adfa3d9a2920d0f314121270a960ab331ec0f05838544bb8ecaaa422282a6fd4"),
            FileSpec::new("openvino_tokenizer.xml", 27011, "d53e2673288eb9fe36be1187491a8f80a769f3c1"),
            FileSpec::new("preprocessor_config.json", 357, "3f567c1115178e9fd2e1ef818dca934e22ca0c85"),
            FileSpec::new("special_tokens_map.json", 2186, "312bc106291bb51bf2cc1648df070bef963a0639"),
            FileSpec::new("tokenizer.json", 3930645, "33c8354828689f5daef89956ad477df739eccd16"),
            FileSpec::new("tokenizer_config.json", 282873, "5bff1ae6346582c59a1999bb0e1784b6642540b4"),
            FileSpec::new("vocab.json", 835528, "b45bc0e97a5511c917c112c42231cdbf455e200d"),
        ],
    }
}

/// Built-in pinned manifest for GigaAM-v3 `e2e_rnnt` FP16 OpenVINO IR.
pub fn gigaam_v3_manifest() -> SnapshotManifest {
    SnapshotManifest {
        key: "gigaam-v3".to_string(),
        repo: "FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16".to_string(),
        revision: "6391ced2edf81573ea7c79c30769865632e35f37".to_string(),
        base_url_override: None,
        files: vec![
            FileSpec::new("LICENSE", 299, "a3b7fb7fd2170320b9e989963108bbe3ea759bded4dbf61a32ff6ff64068aa74"),
            FileSpec::new("config.json", 1867, "02361ba9cafd6c3ec66fcdd73494c3b562a60eb2a2d1b13f3cb04ae440d93e52"),
            FileSpec::new("export_metadata.json", 604, "79d362237b868a9b4b6bc4c5037a2facc68f579a2591f20987efd96f310ba6ba"),
            FileSpec::new("tokenizer.model", 255336, "828c12c991019eef952a960661f25a92d6ad279591e2ea466b4aeddf1d20a18a"),
            FileSpec::new("v3_e2e_rnnt_decoder.bin", 2297032, "2c2ba6cc1e7e1263ed220a98151ea3f1c9423be776d8b3a63e59284112746a07"),
            FileSpec::new("v3_e2e_rnnt_decoder.xml", 17418, "6de81f5fc214a17ceae9d39dc6aabe73f2970de5501b5c2ac3f91f00ea6803c5"),
            FileSpec::new("v3_e2e_rnnt_encoder.bin", 442323792, "461578cdcd74caacd743a53976fa38e275f0c3f76c77c0c998b042645222a12f"),
            FileSpec::new("v3_e2e_rnnt_encoder.xml", 1796206, "21906355b4cac67c42ed15e48639ef1bd99db7e3bf5046f1e3aae21b5b1f9a9f"),
            FileSpec::new("v3_e2e_rnnt_joint.bin", 1355672, "e1e8ed5408c4f9f0de5d61de3dce423119a414b6c326d4d635590a5e8c762776"),
            FileSpec::new("v3_e2e_rnnt_joint.xml", 13325, "9b9e4846d6a721f3eb98ffbca89f4f6d6ba8c15aa1373078ee850bb3ee9fdd59"),
        ],
    }
}

/// Shared TinyASR support files (`silero_vad.onnx.gz`, `tinylid.bin.gz`, `tinypar.tpar.gz`).
pub fn tinyasr_shared_manifest() -> SnapshotManifest {
    SnapshotManifest {
        key: "tinyasr-shared".to_string(),
        repo: "TelegramMessenger/TinyASR".to_string(),
        revision: "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239".to_string(),
        base_url_override: Some(hf_catalog::TINYASR_HF_RESOLVE_BASE.to_string()),
        files: vec![
            FileSpec::new("silero_vad.onnx.gz", 1_936_861, "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13"),
            FileSpec::new("tinylid.bin.gz", 3_877_996, "40237963d6012b31ac8a62a3efe887f0a1a1a07ed6dd99bf0b3e48b739029876"),
            FileSpec::new("tinypar.tpar.gz", 714_826, "cc84c450dd4e4fd84932e09f1e4154cced22ce2026a2e949d26ceeca072a4d50"),
        ],
    }
}
