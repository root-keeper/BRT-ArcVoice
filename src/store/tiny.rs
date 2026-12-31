// SPDX-License-Identifier: GPL-3.0-or-later

//! TinyASR pack transactions and receipts for managed deletion.

use super::{SnapshotManifest, downloader::DownloadProgress, hf_catalog::TinyAsrPackInfo};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub fn partial_dir(dir: &Path, id: &str) -> Result<PathBuf> {
    anyhow::ensure!(
        crate::asr::valid_pack_id(id),
        "invalid TinyASR pack identifier"
    );
    Ok(dir.join(format!(".{id}.partial")))
}

use super::{
    FileSpec, OpLock,
    downloader::{available_disk_bytes, download_file_resumable},
    expand_gzip, managed_folder, validate_member_name, verify_file,
};
use anyhow::{Context, ensure};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::Ordering;

fn receipt(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!(".arcvoice-{id}.sha256"))
}

fn regular(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.nlink() == 1)
}

pub fn owned(dir: &Path, id: &str) -> bool {
    crate::asr::valid_pack_id(id)
        && !dir.is_symlink()
        && regular(&dir.join(format!("{id}.tzf")))
        && regular(&receipt(dir, id))
}

/// Never remove imported files, changed weights, other packs or shared support files.
pub fn remove(dir: &Path, id: &str) -> Result<()> {
    ensure!(owned(dir, id), "unmanaged TinyASR pack");
    let _lock = OpLock::named(dir, "tinyasr")?;
    let marker = receipt(dir, id);
    let path = dir.join(format!("{id}.tzf"));
    ensure!(
        owned(dir, id) && marker.metadata()?.len() == 64,
        "invalid TinyASR receipt"
    );
    let expected = fs::read_to_string(&marker)?;
    verify_file(&path, path.metadata()?.len(), &expected)
        .context("pack changed since installation")?;
    fs::remove_file(path)?;
    fs::remove_file(marker)?;
    Ok(())
}

pub fn cleanup(dir: &Path, id: &str) -> Result<()> {
    let stage = partial_dir(dir, id)?;
    let _lock = OpLock::named(dir, "tinyasr")?;
    if !stage.exists() {
        return Ok(());
    }
    managed_folder(&stage)?;
    let specs = super::tinyasr_shared_manifest().files;
    for name in specs
        .into_iter()
        .map(|f| f.name)
        .chain(std::iter::once(format!("{id}.tzf.gz")))
    {
        let path = stage.join(name);
        if regular(&path) {
            fs::remove_file(path)?;
        }
    }
    if fs::read_dir(&stage)?.next().is_none() {
        fs::remove_dir(stage)?;
    }
    Ok(())
}

fn shared_digest(name: &str) -> Option<&'static str> {
    match name {
        "silero_vad.onnx" => {
            Some("f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31")
        }
        "tinylid.bin" => Some("fd4535843d26625a3267b5ca269e145007c62188da718672930bb409653e64bc"),
        "tinypar.tpar" => Some("0a1d94dd4580a67ba3a38946ff66681e2640bf02e411604410a12b6103896ac9"),
        _ => None,
    }
}

/// Validate every component before publication. Shared files are immutable and
/// reusable. Publishing the pack last makes it the inventory commit point.
pub fn install(
    dir: &Path,
    pack: &TinyAsrPackInfo,
    shared: &SnapshotManifest,
    cancel: &AtomicBool,
    mut progress: impl FnMut(DownloadProgress),
) -> Result<()> {
    ensure!(
        pack.installable(),
        "invalid TinyASR metadata or missing SHA-256"
    );
    let check = || {
        ensure!(!cancel.load(Ordering::Acquire), "installation cancelled");
        Ok::<(), anyhow::Error>(())
    };
    check()?;
    let stage = partial_dir(dir, &pack.pack_id)?;
    let _lock = OpLock::named(dir, "tinyasr")?;
    managed_folder(&stage)?;
    let mut specs = Vec::new();
    for spec in &shared.files {
        let name = validate_member_name(&spec.name)?
            .strip_suffix(".gz")
            .context("invalid gzip name")?;
        let expected = shared_digest(name).context("unknown TinyASR component")?;
        let target = dir.join(name);
        if target.try_exists()? {
            ensure!(regular(&target), "invalid shared file");
            verify_file(&target, target.metadata()?.len(), expected).context(
                "existing TinyASR support file differs, choose another storage location",
            )?;
        } else {
            specs.push(spec.clone());
        }
    }
    let marker = receipt(dir, &pack.pack_id);
    let dest = dir.join(format!("{}.tzf", pack.pack_id));
    ensure!(
        !dest.try_exists()? && !dest.is_symlink(),
        "pack already exists"
    );
    specs.push(FileSpec::new(
        &pack.filename,
        pack.size_bytes,
        pack.sha256_oid.as_deref().context("missing SHA-256")?,
    ));
    let total: u64 = specs.iter().map(|f| f.size).sum();
    ensure!(
        available_disk_bytes(dir)? >= total + 256 * 1024 * 1024,
        "insufficient disk space for TinyASR"
    );
    let mut prepared = Vec::new();
    let mut done = 0;
    for spec in &specs {
        check()?;
        let path = stage.join(&spec.name);
        let name = spec.name.strip_suffix(".gz").context("invalid filename")?;
        let target = dir.join(name);
        download_file_resumable(
            &shared.file_url(&spec.name),
            &path,
            spec.size,
            cancel,
            |p| {
                progress(DownloadProgress {
                    bytes_done: done + p.bytes_done,
                    total_bytes: total + total / 10 + 1,
                    speed_mib_s: p.speed_mib_s,
                });
            },
        )?;
        if let Err(err) = verify_file(&path, spec.size, &spec.digest) {
            if !err.is::<std::io::Error>() {
                fs::remove_file(&path)?;
            }
            return Err(err);
        }
        let (tmp, digest) = expand_gzip(&path, &stage, cancel)?;
        if target == dest {
            let mut magic = [0; 4];
            fs::File::open(tmp.path())?.read_exact(&mut magic)?;
            ensure!(
                matches!(magic, [b'T', b'Z', b'F', b'1'..=b'7']),
                "invalid TinyASR model header"
            );
            let mut proof = tempfile::NamedTempFile::new_in(&stage)?;
            proof.write_all(digest.as_bytes())?;
            if marker.try_exists()? {
                ensure!(
                    regular(&marker)
                        && marker.metadata()?.len() == 64
                        && fs::read_to_string(&marker)? == digest,
                    "conflicting pack receipt"
                );
            } else {
                prepared.push((proof, marker.clone()));
            }
        }
        prepared.push((tmp, target));
        done += spec.size;
    }
    check()?;
    for (file, target) in prepared {
        file.persist_noclobber(target)?;
    }
    for spec in specs {
        let _ = fs::remove_file(stage.join(spec.name));
    }
    let _ = fs::remove_dir(stage);
    log::info!("TinyASR pack {} verified and installed", pack.pack_id);
    progress(DownloadProgress {
        bytes_done: total + total / 10 + 1,
        total_bytes: total + total / 10 + 1,
        speed_mib_s: 0.0,
    });
    Ok(())
}
