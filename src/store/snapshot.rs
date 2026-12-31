// SPDX-License-Identifier: GPL-3.0-or-later

//! Pinned model snapshots. Validate the entire transaction before changing
//! installed files. A cancelled transfer can resume in the same sibling folder.

use super::{
    MARKER_NAME, OpLock, SnapshotManifest, check_cancel,
    downloader::{DownloadProgress, available_disk_bytes, download_file_resumable},
    ensure_inside_dir, managed_dir, managed_folder, partial_dir, validate_member_name,
    verify_cancellable,
};
use anyhow::{Context, Result, ensure};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

fn validate(manifest: &SnapshotManifest) -> Result<u64> {
    let mut names = HashSet::new();
    let mut total = 0u64;
    for spec in &manifest.files {
        validate_member_name(&spec.name)?;
        ensure!(
            names.insert(&spec.name) && spec.size > 0,
            "invalid or duplicate model file"
        );
        ensure!(
            matches!(spec.digest.len(), 40 | 64)
                && spec.digest.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid file digest"
        );
        total = total.checked_add(spec.size).context("snapshot too large")?;
    }
    ensure!(total > 0, "empty model snapshot");
    Ok(total)
}

/// Reject links, devices and FIFOs, including a dangling symlink for which
/// Path::exists() would return false.
fn regular(path: &Path) -> Result<Option<u64>> {
    match path.symlink_metadata() {
        Ok(meta) => {
            ensure!(
                meta.is_file() && meta.nlink() == 1,
                "invalid or linked model file"
            );
            Ok(Some(meta.len()))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn matches_marker(dir: &Path, revision: &str) -> bool {
    let marker = dir.join(MARKER_NAME);
    regular(&marker).is_ok_and(|len| len.is_some_and(|n| n <= 256))
        && fs::read_to_string(marker).is_ok_and(|s| s.trim() == revision)
}

pub fn is_owned(root: &Path, manifest: &SnapshotManifest) -> bool {
    let dest = managed_dir(root, manifest);
    validate_member_name(&manifest.key).is_ok()
        && validate_member_name(&manifest.revision).is_ok()
        && dest.symlink_metadata().is_ok_and(|m| m.is_dir())
        && matches_marker(&dest, &manifest.revision)
}

fn check_stage(stage: &Path, manifest: &SnapshotManifest) -> Result<()> {
    for entry in fs::read_dir(stage)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == MARKER_NAME {
            ensure!(
                matches_marker(stage, &manifest.revision),
                "invalid staging marker"
            );
        } else {
            ensure!(
                manifest.files.iter().any(|f| name == f.name.as_str()),
                "unexpected file in model staging directory"
            );
            regular(&entry.path())?.context("missing staged file")?;
        }
    }
    Ok(())
}

fn publish(stage: &Path, dest: &Path, manifest: &SnapshotManifest) -> Result<()> {
    check_stage(stage, manifest)?;
    let marker = stage.join(MARKER_NAME);
    if !matches_marker(stage, &manifest.revision) {
        let mut tmp = tempfile::NamedTempFile::new_in(stage)?;
        tmp.write_all(manifest.revision.as_bytes())?;
        tmp.persist_noclobber(marker)?;
    }
    fs::rename(stage, dest)?;
    Ok(())
}

pub fn download_or_repair_snapshot(
    root: &Path,
    manifest: &SnapshotManifest,
    cancel: &AtomicBool,
    mut progress: impl FnMut(DownloadProgress),
) -> Result<PathBuf> {
    check_cancel(cancel)?;
    let total = validate(manifest)?;
    let _lock = OpLock::acquire(root, manifest)?;
    let dest = managed_dir(root, manifest);
    let stage = partial_dir(root, manifest);
    ensure_inside_dir(root, &dest)?;
    ensure_inside_dir(root, &stage)?;
    let repair = dest.try_exists()? && fs::read_dir(&dest)?.next().is_some();
    ensure!(
        !repair || is_owned(root, manifest),
        "unmanaged directory already exists"
    );
    managed_folder(&stage)?;
    check_stage(&stage, manifest)?;
    let mut pending = Vec::new();
    let mut required = 0u64;
    let mut done = 0;
    log::info!(
        "Model transaction started: files={} bytes={total} repair={repair}",
        manifest.files.len()
    );
    for spec in &manifest.files {
        check_cancel(cancel)?;
        let existing = dest.join(&spec.name);
        let target = stage.join(&spec.name);
        if repair && regular(&existing)? == Some(spec.size) {
            match verify_cancellable(&existing, spec.size, &spec.digest, cancel) {
                Ok(()) => {
                    done += spec.size;
                    progress(DownloadProgress {
                        bytes_done: done.min(total - 1),
                        total_bytes: total,
                        speed_mib_s: 0.0,
                    });
                    continue;
                }
                Err(error) if error.is::<io::Error>() => return Err(error),
                Err(_) => {}
            }
        }
        check_cancel(cancel)?;
        let offset = regular(&target)?
            .filter(|n| *n <= spec.size)
            .unwrap_or_default();
        required += spec.size - offset;
        pending.push(spec);
    }
    let available = available_disk_bytes(&stage)?;
    ensure!(
        required <= available,
        "insufficient disk space for model: need {} MiB, available {} MiB",
        required.div_ceil(1 << 20),
        available >> 20
    );
    for spec in &pending {
        check_cancel(cancel)?;
        let target = stage.join(&spec.name);
        for attempt in 0..=1 {
            download_file_resumable(
                &manifest.file_url(&spec.name),
                &target,
                spec.size,
                cancel,
                |p| {
                    progress(DownloadProgress {
                        bytes_done: (done + p.bytes_done).min(total - 1),
                        total_bytes: total,
                        speed_mib_s: p.speed_mib_s,
                    });
                },
            )?;
            match verify_cancellable(&target, spec.size, &spec.digest, cancel) {
                Ok(()) => break,
                Err(err) => {
                    check_cancel(cancel)?;
                    if err.is::<io::Error>() {
                        return Err(err);
                    }
                    regular(&target)?.context("missing model download")?;
                    fs::remove_file(&target)?;
                    if attempt != 0 {
                        return Err(err);
                    }
                    log::warn!("Model digest mismatch, retrying one file");
                }
            }
        }
        done += spec.size;
    }
    check_cancel(cancel)?;
    log::info!(
        "All model digests verified, publishing {} files",
        pending.len()
    );
    if repair {
        // Only replace damaged files of this exact revision. Each rename
        // repairs one file atomically and is safe to repeat after interruption.
        check_stage(&stage, manifest)?;
        ensure!(
            is_owned(root, manifest),
            "model ownership changed during repair"
        );
        for spec in pending {
            fs::rename(stage.join(&spec.name), dest.join(&spec.name))?;
        }
        cleanup(&stage, manifest)?;
    } else {
        publish(&stage, &dest, manifest)?;
    }
    progress(DownloadProgress {
        bytes_done: total,
        total_bytes: total,
        speed_mib_s: 0.0,
    });
    Ok(dest)
}

pub fn remove_managed(root: &Path, manifest: &SnapshotManifest) -> Result<()> {
    remove_cancellable(root, manifest, &AtomicBool::new(false))
}

/// An ownership marker alone is insufficient to delete modified files.
pub fn remove_cancellable(
    root: &Path,
    manifest: &SnapshotManifest,
    cancel: &AtomicBool,
) -> Result<()> {
    validate(manifest)?;
    let _lock = OpLock::acquire(root, manifest)?;
    let dest = managed_dir(root, manifest);
    ensure!(
        is_owned(root, manifest),
        "refusing to remove unmanaged directory"
    );
    for spec in &manifest.files {
        let path = dest.join(&spec.name);
        if regular(&path)?.is_some() {
            verify_cancellable(&path, spec.size, &spec.digest, cancel)
                .context("model file changed since installation")?;
        }
    }
    check_cancel(cancel)?;
    cleanup(&dest, manifest)?;
    log::info!("Verified model snapshot removed");
    Ok(())
}

fn cleanup(dir: &Path, manifest: &SnapshotManifest) -> Result<()> {
    for spec in &manifest.files {
        let path = dir.join(&spec.name);
        if regular(&path)?.is_some() {
            fs::remove_file(path)?;
        }
    }
    if matches_marker(dir, &manifest.revision) {
        fs::remove_file(dir.join(MARKER_NAME))?;
    }
    if fs::read_dir(dir)?.next().is_none() {
        fs::remove_dir(dir)?;
    }
    Ok(())
}

pub fn remove_partial(root: &Path, manifest: &SnapshotManifest) -> Result<()> {
    if !root.try_exists()? {
        return Ok(());
    }
    validate(manifest)?;
    let _lock = OpLock::acquire(root, manifest)?;
    let stage = partial_dir(root, manifest);
    ensure_inside_dir(root, &stage)?;
    if stage.try_exists()? {
        check_stage(&stage, manifest)?;
        cleanup(&stage, manifest)?;
    }
    Ok(())
}

/// Keep inactive compiled graphs in sync with their managed model.
pub fn remove_gpu_model(
    root: &Path,
    manifest: &SnapshotManifest,
    cache: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    let kind = crate::asr::ModelKind::from_id(&manifest.key)?;
    ensure!(
        crate::asr::gpu_cache::clear_with(cache, &kind, || remove_cancellable(
            root, manifest, cancel
        ))?,
        "model still in use, retry after GPU unload"
    );
    Ok(())
}
