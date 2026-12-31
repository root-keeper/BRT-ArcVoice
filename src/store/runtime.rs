// SPDX-License-Identifier: GPL-3.0-or-later

//! Install a pinned runtime without publishing a partial or unvalidated tree.

use super::downloader::DownloadProgress;
use super::{
    OPENVINO_RUNTIME_SHA256, OPENVINO_RUNTIME_SIZE, OPENVINO_RUNTIME_URL, OPENVINO_RUNTIME_VERSION,
};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy)]
pub struct RuntimeArtifact<'a> {
    pub url: &'a str,
    pub sha256: &'a str,
    pub bytes: u64,
    pub payload: u64,
    pub zstd: bool,
}

pub const COMPACT: RuntimeArtifact<'static> = RuntimeArtifact {
    url: "https://github.com/root-keeper/BRT-ArcVoice/releases/download/v4.0.0/openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar.zst",
    sha256: "10d23780063520276a7e3a68c99d1b53a0482743f7f7ad1c3c09ed05e60b3c6b",
    bytes: 35_013_106,
    payload: 151_102_119,
    zstd: true,
};

pub const INTEL: RuntimeArtifact<'static> = RuntimeArtifact {
    url: OPENVINO_RUNTIME_URL,
    sha256: OPENVINO_RUNTIME_SHA256,
    bytes: OPENVINO_RUNTIME_SIZE,
    payload: 409_256_297,
    zstd: false,
};

impl RuntimeArtifact<'_> {
    pub fn partial_path(&self, root: &Path) -> PathBuf {
        root.join(format!(".openvino-{OPENVINO_RUNTIME_VERSION}.partial"))
            .join(if self.zstd {
                "runtime.tar.zst"
            } else {
                "runtime.tar.gz"
            })
    }
}

use super::downloader::{Unavailable, available_disk_bytes, download_file_resumable};
use super::{OpLock, archive::extract_staged, managed_folder, verify_file};
use crate::asr::openvino_rt::resolve_runtime_layout;
use anyhow::{Context, ensure};
use std::fs;
use std::sync::atomic::Ordering;

fn unwrapped(stage: &Path) -> Result<PathBuf> {
    let mut files = fs::read_dir(stage)?;
    let dir = files.next().context("missing archive root")??;
    ensure!(
        dir.file_type()?.is_dir() && files.next().is_none(),
        "expected one runtime folder"
    );
    let path = dir.path();
    ensure!(
        resolve_runtime_layout(&path).is_some_and(|rt| rt.root == path),
        "invalid OpenVINO runtime layout"
    );
    Ok(path)
}

/// Only explicit source unavailability allows another artifact. A local I/O,
/// range, checksum, extraction or TLS failure must surface to the caller.
pub fn install_from(
    root: &Path,
    sources: &[RuntimeArtifact<'_>],
    cancel: &AtomicBool,
    mut progress: impl FnMut(DownloadProgress),
) -> Result<PathBuf> {
    let check = || {
        ensure!(!cancel.load(Ordering::Acquire), "installation cancelled");
        Ok::<(), anyhow::Error>(())
    };
    check()?;
    let key = format!("openvino-{OPENVINO_RUNTIME_VERSION}");
    let _lock = OpLock::named(root, &key)?;
    let dest = root.join(format!("{key}-managed"));
    ensure!(!dest.is_symlink(), "linked runtime destination");
    let mut last = None;
    let mut report = |percent: u64, speed| {
        if last.is_none_or(|value| percent > value) {
            last = Some(percent);
            progress(DownloadProgress {
                bytes_done: percent,
                total_bytes: 100,
                speed_mib_s: speed,
            });
        }
    };
    report(0, 0.0);
    for (index, source) in sources.iter().enumerate() {
        check()?;
        let path = source.partial_path(root);
        let stage = path.parent().context("missing transfer folder")?;
        managed_folder(stage)?;
        ensure!(
            source.sha256.len() == 64 && source.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid runtime SHA-256"
        );
        let offset = path
            .symlink_metadata()
            .ok()
            .filter(|m| m.is_file() && m.len() <= source.bytes)
            .map_or(0, |m| m.len());
        let required = source
            .payload
            .saturating_add(source.bytes - offset)
            .saturating_add(16 * 1024 * 1024);
        let free = available_disk_bytes(stage)?;
        ensure!(
            free >= required,
            "insufficient disk space for runtime: need {} MiB, available {} MiB",
            required.div_ceil(1 << 20),
            free >> 20
        );
        log::info!(
            "OpenVINO transfer source={} bytes={} offset={offset}",
            index + 1,
            source.bytes
        );
        let result = download_file_resumable(source.url, &path, source.bytes, cancel, |p| {
            report(80 * p.bytes_done / p.total_bytes, p.speed_mib_s);
        });
        check()?;
        if let Err(err) = result {
            if err.is::<Unavailable>() && index + 1 < sources.len() {
                log::warn!("Runtime source unavailable ({err}), trying next pinned archive");
                continue;
            }
            return Err(err);
        }
        if let Err(err) = verify_file(&path, source.bytes, source.sha256) {
            if !err.is::<std::io::Error>() {
                fs::remove_file(&path).context("discard corrupt runtime transfer")?;
            }
            return Err(err);
        }
        check()?;
        log::info!("OpenVINO SHA-256 verified, extracting runtime");
        report(85, 0.0);
        extract_staged(
            &path,
            &dest,
            source.payload,
            cancel,
            |done| {
                report(85 + 14 * done / source.payload.max(1), 0.0);
            },
            unwrapped,
        )?;
        log::info!("OpenVINO runtime layout validated and published");
        if let Err(err) = fs::remove_file(&path) {
            log::warn!("Cannot remove verified archive after installation: {:?}", err.kind());
        }
        let _ = fs::remove_dir(stage);
        report(100, 0.0);
        return Ok(dest);
    }
    anyhow::bail!("no runtime sources configured")
}
