// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded extraction of the two supported OpenVINO archive formats.

use anyhow::{Context, Result, ensure};
use flate2::read::GzDecoder;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::symlink;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tar::Archive;

const MAX_MEMBERS: usize = 4096;
const MAX_PAYLOAD: u64 = 512 * 1024 * 1024;
const MAX_OVERHEAD: u64 = 16 * 1024 * 1024;

pub fn extract_archive_safe(archive: &Path, dest: &Path) -> Result<()> {
    extract_staged(
        archive,
        dest,
        MAX_PAYLOAD,
        &AtomicBool::new(false),
        |_| {},
        |root| Ok(root.to_owned()),
    )
}

/// The validator can select a single top-level directory to remove a wrapper.
/// A failed validation or cancelled transfer never changes an existing install.
pub(super) fn extract_staged(
    archive: &Path,
    dest: &Path,
    limit: u64,
    cancel: &AtomicBool,
    progress: impl FnMut(u64),
    validate: impl FnOnce(&Path) -> Result<PathBuf>,
) -> Result<()> {
    let parent = dest
        .parent()
        .context("missing archive destination parent")?;
    fs::create_dir_all(parent)?;
    ensure!(
        !dest.is_symlink(),
        "refusing a linked extraction destination"
    );
    let stage = tempfile::Builder::new()
        .prefix(".extracting-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)?;
    let file = File::open(archive).context("open runtime archive")?;
    let name = archive
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let reader: Box<dyn Read> = if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
        let mut decoder = zstd::stream::Decoder::new(file)?;
        decoder.window_log_max(27)?;
        Box::new(decoder)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Box::new(GzDecoder::new(file))
    } else {
        anyhow::bail!("unsupported archive format");
    };
    unpack(
        reader,
        stage.path(),
        limit.min(MAX_PAYLOAD),
        cancel,
        progress,
    )?;
    let src = validate(stage.path())?;
    ensure!(
        src.is_dir()
            && !src.is_symlink()
            && (src == stage.path() || src.parent() == Some(stage.path())),
        "unexpected archive root"
    );
    ensure!(!cancel.load(Ordering::Acquire), "installation cancelled");
    if dest.is_dir() && fs::read_dir(dest)?.next().is_some() {
        // Idempotent re-extraction is safe. Never replace unrelated user files.
        return verify_existing(&src, dest);
    }
    fs::rename(&src, dest).context("publish extracted archive")
}

fn verify_existing(stage: &Path, dest: &Path) -> Result<()> {
    use sha2::{Digest, Sha256};
    let hash = |path: &Path| -> Result<_> {
        let mut h = Sha256::new();
        io::copy(&mut File::open(path)?, &mut h)?;
        Ok(h.finalize())
    };
    for file in fs::read_dir(stage)? {
        let file = file?;
        let src = file.path();
        let dst = dest.join(file.file_name());
        let meta = dst
            .symlink_metadata()
            .context("incomplete existing installation")?;
        ensure!(
            file.file_type()? == meta.file_type(),
            "conflicting existing file"
        );
        if meta.is_dir() {
            verify_existing(&src, &dst)?;
        } else if meta.is_symlink() {
            ensure!(
                fs::read_link(src)? == fs::read_link(dst)?,
                "conflicting link"
            );
        } else {
            ensure!(
                meta.len() == src.metadata()?.len() && hash(&src)? == hash(&dst)?,
                "conflicting file"
            );
        }
    }
    Ok(())
}

fn member_path(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.as_os_str().len() <= 4096 && path.components().count() <= 32,
        "archive path too long"
    );
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => clean.push(name),
            Component::CurDir => {}
            _ => anyhow::bail!("unsafe archive path: {}", path.display()),
        }
    }
    Ok(clean)
}

fn unpack(
    reader: impl Read,
    dest: &Path,
    limit: u64,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let mut archive = Archive::new(reader.take(limit + MAX_OVERHEAD));
    let mut remaining = limit;
    let mut seen = HashSet::new();
    let mut links = Vec::new();
    let mut buffer = vec![0; 128 * 1024];
    for (index, entry) in archive.entries()?.enumerate() {
        ensure!(index < MAX_MEMBERS, "too many archive entries");
        ensure!(!cancel.load(Ordering::Acquire), "extraction cancelled");
        let mut entry = entry?;
        let path = member_path(&entry.path()?)?;
        let kind = entry.header().entry_type();
        if path.as_os_str().is_empty() && kind.is_dir() {
            continue;
        }
        ensure!(
            !path.as_os_str().is_empty() && seen.insert(path.clone()),
            "duplicate or empty archive member"
        );
        let target = dest.join(&path);
        if kind.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        fs::create_dir_all(target.parent().context("missing archive parent")?)?;
        if kind.is_symlink() || kind.is_hard_link() {
            let name = member_path(&entry.link_name()?.context("missing link target")?)?;
            ensure!(!name.as_os_str().is_empty(), "empty link target");
            // Intel's SONAMEs refer to siblings. Hard links use the archive root.
            ensure!(
                kind.is_hard_link() || name.components().count() == 1,
                "unsupported cross-directory symlink"
            );
            links.push((target, name, kind));
            continue;
        }
        ensure!(kind.is_file(), "unsupported archive member type");
        let size = entry.size();
        remaining = remaining
            .checked_sub(size)
            .context("archive exceeds size limit")?;
        let mut out = File::create_new(target)?;
        let mut written = 0;
        loop {
            ensure!(!cancel.load(Ordering::Acquire), "extraction cancelled");
            let n = entry.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            out.write_all(&buffer[..n])?;
            written += n as u64;
            progress(limit - remaining - size + written);
        }
        ensure!(written == size, "truncated archive member");
    }
    // Consume the compression trailer too. tar stops at its first zero block.
    let mut tail = archive.into_inner();
    loop {
        let n = tail.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        ensure!(
            buffer[..n].iter().all(|&b| b == 0),
            "unexpected data after tar end"
        );
    }
    ensure!(
        tail.limit() > 0 && !seen.is_empty(),
        "empty or oversized archive"
    );
    // All regular files and directories exist before creating *any* links.
    for (target, name, kind) in &links {
        if kind.is_hard_link() {
            let src = dest.join(name);
            ensure!(
                src.symlink_metadata()?.is_file(),
                "invalid archive hard link"
            );
            fs::hard_link(src, target)?;
        }
    }
    for (target, name, kind) in &links {
        if kind.is_symlink() {
            symlink(name, target)?;
        }
    }
    for (target, _, _) in links {
        ensure!(target.is_file(), "dangling or non-file archive link");
    }
    Ok(())
}
