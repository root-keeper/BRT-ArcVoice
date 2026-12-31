// SPDX-License-Identifier: GPL-3.0-or-later

//! Cooperative per-model leases cover precompile, CLI and the entire worker
//! lifetime, including the grace period when a worker has left the active UI.

use super::ModelKind;
use anyhow::{Context, Result, ensure};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const ENGINES: &[ModelKind] = &[
    ModelKind::WhisperLargeV3Turbo,
    ModelKind::WhisperLargeV3,
    ModelKind::GigaAmV3E2eRnnt,
];

struct Entry {
    path: PathBuf,
    size: u64,
    modified: (i64, i64),
    blob: bool,
}

fn entries(dir: &Path) -> Result<Vec<Entry>> {
    let mut files = Vec::new();
    for child in fs::read_dir(dir)? {
        let path = child?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some((id, suffix)) = name.split_once('.') else {
            continue;
        };
        if !matches!(suffix, "blob" | "cl_cache" | "onednn.cl_cache")
            || id.is_empty()
            || !id.bytes().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_file() && meta.nlink() == 1,
            "invalid GPU cache entry"
        );
        files.push(Entry {
            size: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            blob: suffix == "blob",
            path,
        });
    }
    Ok(files)
}

struct DirectoryLock(File);

impl Drop for DirectoryLock {
    fn drop(&mut self) {
        // A concurrent helper fork can retain a duplicate until exec. Closing
        // our handle alone would leave the next cache operation spuriously busy.
        // SAFETY: this guard still owns the locked descriptor.
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn lock(dir: &File, exclusive: bool) -> io::Result<()> {
    let op = if exclusive {
        libc::LOCK_EX
    } else {
        libc::LOCK_SH
    };
    // SAFETY: the live directory descriptor belongs to this process.
    if unsafe { libc::flock(dir.as_raw_fd(), op | libc::LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn open_dir(path: &Path) -> Result<File> {
    for parent in path.ancestors() {
        ensure!(
            parent.symlink_metadata()?.is_dir(),
            "linked cache directory"
        );
    }
    Ok(OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(path)?)
}

/// A shared lease must be the last field of the engine, after all plugin objects.
pub(super) struct Lease {
    dir: DirectoryLock,
    path: PathBuf,
    limit: Option<(usize, usize)>,
}

impl Lease {
    pub(super) fn acquire(path: &Path, kind: &ModelKind) -> Result<Self> {
        crate::store::managed_folder(path)?;
        let dir = open_dir(path)?;
        lock(&dir, false).context("GPU cache maintenance in progress")?;
        let dir = DirectoryLock(dir);
        ensure!(dir.0.metadata()?.nlink() > 0, "GPU cache directory removed");
        let managed = path.file_name().is_some_and(|n| n == kind.id().as_str());
        // Unknown files always belong to the user. Reject links matching any
        // plugin output name before OpenVINO gets a chance to write to them.
        entries(path)?;
        let limit = managed.then_some(match kind {
            ModelKind::GigaAmV3E2eRnnt => (3, 17),
            _ => (2, 62),
        });
        Ok(Self {
            dir,
            path: path.to_owned(),
            limit,
        })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let Some((blobs, kernels)) = self.limit else {
            return;
        };
        if lock(&self.dir.0, true).is_err() {
            return;
        }
        let Ok(mut files) = entries(&self.path) else {
            return;
        };
        // Keep the compiled graphs and the most recently generated kernels.
        // Old shape specializations and cold compiler scratch are disposable.
        files.sort_unstable_by_key(|file| std::cmp::Reverse((file.modified, file.size)));
        let (mut kept_blobs, mut kept_kernels) = (0, 0);
        let mut removed = 0;
        for file in files {
            let stale = if file.blob {
                kept_blobs += 1;
                kept_blobs > blobs
            } else {
                kept_kernels += 1;
                kept_kernels > kernels
            };
            if stale && fs::remove_file(file.path).is_ok() {
                removed += 1;
            }
        }
        if removed > 0 {
            log::info!("Pruned {removed} old GPU cache entries");
        }
    }
}

/// Return None for a cache which is still in use.
fn idle(path: &Path) -> Result<Option<DirectoryLock>> {
    let dir = open_dir(path)?;
    match lock(&dir, true) {
        Ok(()) => Ok(Some(DirectoryLock(dir))),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Usage {
    pub bytes: u64,
    pub reclaimable: u64,
}

pub fn usage(root: &Path) -> Result<Usage> {
    let mut usage = Usage::default();
    for kind in ENGINES {
        let path = root.join(kind.id());
        if !path.try_exists()? {
            continue;
        }
        let reclaimable = idle(&path)?.is_some();
        let total = entries(&path)?.iter().map(|f| f.size).sum::<u64>();
        usage.bytes += total;
        if reclaimable {
            usage.reclaimable += total;
        }
    }
    Ok(usage)
}

/// Remove only recognized regular files. Leave unrelated entries intact.
pub fn clear(root: &Path, kind: &ModelKind) -> Result<bool> {
    clear_with(root, kind, || Ok(()))
}

/// Run the owning operation under the same exclusive lock as cache cleanup.
pub(crate) fn clear_with(
    root: &Path,
    kind: &ModelKind,
    before: impl FnOnce() -> Result<()>,
) -> Result<bool> {
    ensure!(ENGINES.contains(kind), "not a GPU engine");
    let path = root.join(kind.id());
    if !path.try_exists()? {
        before()?;
        return Ok(true);
    }
    let Some(_guard) = idle(&path)? else {
        return Ok(false);
    };
    let purge = entries(&path)?;
    before()?;
    for file in purge {
        fs::remove_file(file.path)?;
    }
    if fs::read_dir(&path)?.next().is_none() {
        fs::remove_dir(&path)?;
    }
    log::info!("Cleared inactive GPU cache for {}", kind.id());
    Ok(true)
}

pub fn clear_inactive(root: &Path) -> Result<()> {
    for kind in ENGINES {
        clear(root, kind)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn only_the_last_user_prunes_and_an_active_cache_is_never_cleared() {
        let root = tempfile::tempdir().unwrap();
        let kind = ModelKind::GigaAmV3E2eRnnt;
        let dir = root.path().join(kind.id());
        let a = Lease::acquire(&dir, &kind).unwrap();
        let b = Lease::acquire(&dir, &kind).unwrap();
        for n in 0..50 {
            fs::write(dir.join(format!("{n}.cl_cache")), b"1").unwrap();
        }
        for n in 0..3 {
            fs::write(dir.join(format!("{n}.blob")), b"2").unwrap();
        }
        fs::write(dir.join("notes"), b"keep").unwrap();
        assert_eq!(usage(root.path()).unwrap().reclaimable, 0);
        drop(a);
        assert!(!clear(root.path(), &kind).unwrap());
        assert_eq!(entries(&dir).unwrap().len(), 53);
        drop(b);
        assert_eq!(usage(root.path()).unwrap().reclaimable, 20);
        assert_eq!(entries(&dir).unwrap().iter().filter(|f| f.blob).count(), 3);
        clear_inactive(root.path()).unwrap();
        assert!(entries(&dir).unwrap().is_empty());
        assert_eq!(fs::read(dir.join("notes")).unwrap(), b"keep");
    }

    #[test]
    fn dropping_a_cache_lock_releases_it_even_if_a_child_inherited_the_descriptor() {
        let root = tempfile::tempdir().unwrap();
        let kind = ModelKind::GigaAmV3E2eRnnt;
        let path = root.path().join(kind.id());
        let lease = Lease::acquire(&path, &kind).unwrap();
        // dup and fork both retain the same open file description until exec.
        let _child_lease = lease.dir.0.try_clone().unwrap();
        drop(lease);
        let lock = idle(&path).unwrap().expect("lease still held");
        let _child_cleanup = lock.0.try_clone().unwrap();
        drop(lock);
        assert!(clear(root.path(), &kind).unwrap());
    }

    #[test]
    fn reject_links_and_preserve_neighbor_cache() {
        let root = tempfile::tempdir().unwrap();
        let other = root.path().join("whisper-v3");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("1.blob"), b"keep").unwrap();
        let kind = ModelKind::GigaAmV3E2eRnnt;
        let path = root.path().join(kind.id());
        symlink(&other, &path).unwrap();
        assert!(clear(root.path(), &kind).is_err());
        assert!(Lease::acquire(&path, &kind).is_err());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        symlink(other.join("1.blob"), path.join("2.blob")).unwrap();
        assert!(clear(root.path(), &kind).is_err());
        fs::remove_file(path.join("2.blob")).unwrap();
        fs::write(path.join("42.onednn.cl_cache"), b"tmp").unwrap();
        assert!(clear(root.path(), &kind).unwrap());
        assert!(!path.exists());
        assert_eq!(fs::read(other.join("1.blob")).unwrap(), b"keep");
    }
}
