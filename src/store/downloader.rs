// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Resumable HTTPS file downloader with HTTP 200/206/416 handling, pre-flight disk check, and cancellation.

use anyhow::{Context, Result};
use std::fs::{self, OpenOptions};
use std::io::{self, Seek, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

#[derive(Debug, thiserror::Error)]
#[error("HTTP error {0} while downloading")]
pub(super) struct Unavailable(pub u16);

/// Live transfer progress update.
#[derive(Clone, Copy, Debug)]
pub struct DownloadProgress {
    pub bytes_done: u64,
    pub total_bytes: u64,
    pub speed_mib_s: f64,
}

/// Check available disk space at `dir` using `statvfs`.
pub fn available_disk_bytes(dir: &Path) -> Result<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let probe = if dir.exists() {
        dir
    } else {
        dir.parent().unwrap_or_else(|| Path::new("/"))
    };
    let c_path = CString::new(probe.as_os_str().as_bytes())
        .with_context(|| format!("invalid path {}", probe.display()))?;
    // SAFETY: zero-initialized statvfs filled by POSIX statvfs().
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return Err(io::Error::last_os_error())
            .with_context(|| format!("statvfs {}", probe.display()));
    }
    Ok(stat.f_bavail * stat.f_frsize)
}

/// Download a pinned file. The caller verifies the digest before publication.
pub fn download_file_resumable<F>(
    url: &str,
    target: &Path,
    expected_size: u64,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<()>
where
    F: FnMut(DownloadProgress),
{
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    anyhow::ensure!(expected_size > 0, "missing expected download size");
    anyhow::ensure!(!cancel.load(Ordering::Acquire), "download cancelled");
    let parent = target.parent().context("missing download directory")?;
    fs::create_dir_all(parent)?;
    let len = match target.symlink_metadata() {
        Ok(meta) => {
            anyhow::ensure!(
                meta.is_file() && meta.nlink() == 1,
                "unsafe download target"
            );
            meta.len()
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e.into()),
    };
    let mut offset = if len <= expected_size { len } else { 0 };
    if offset == expected_size {
        on_progress(DownloadProgress {
            bytes_done: offset,
            total_bytes: expected_size,
            speed_mib_s: 0.0,
        });
        anyhow::ensure!(!cancel.load(Ordering::Acquire), "download cancelled");
        return Ok(());
    }

    let free = available_disk_bytes(parent)?;
    let required = (expected_size - offset).saturating_add(4096);
    anyhow::ensure!(
        free >= required,
        "insufficient disk space: need {:.1} MiB, available {:.1} MiB",
        required as f64 / 1_048_576.0,
        free as f64 / 1_048_576.0
    );

    super::http::run(cancel, async {
        let started = Instant::now();
        let mut resp = super::http::get(url, offset).await?;
        if resp.status().as_u16() == 416 && offset > 0 {
            offset = 0;
            anyhow::ensure!(!cancel.load(Ordering::Acquire), "download cancelled");
            resp = super::http::get(url, 0).await?;
        }
        match resp.status().as_u16() {
            200 => offset = 0,
            206 => {
                let cr = resp
                    .headers()
                    .get("Content-Range")
                    .context("missing Content-Range")?
                    .to_str()?;
                let (start, end, total) =
                    parse_content_range(cr).context("invalid Content-Range")?;
                anyhow::ensure!(
                    start == offset && end == expected_size - 1 && total == Some(expected_size),
                    "Content-Range differs from the requested pinned range"
                );
            }
            status @ (404 | 410 | 429 | 500 | 502 | 503 | 504) => return Err(Unavailable(status).into()),
            status => anyhow::bail!("HTTP error {status} while downloading"),
        }
        if let Some(encoding) = resp.headers().get("Content-Encoding") {
            anyhow::ensure!(
                encoding.to_str()?.eq_ignore_ascii_case("identity"),
                "unexpected content encoding"
            );
        }
        if let Some(length) = resp.headers().get("Content-Length") {
            anyhow::ensure!(
                length.to_str()?.parse::<u64>()? == expected_size - offset,
                "unexpected Content-Length"
            );
        }

        anyhow::ensure!(!cancel.load(Ordering::Acquire), "download cancelled");
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(target)?;
        let meta = file.metadata()?;
        anyhow::ensure!(
            meta.is_file() && meta.nlink() == 1 && meta.len() == len,
            "download target changed"
        );
        if offset == 0 {
            file.set_len(0)?;
        } else {
            file.seek(io::SeekFrom::Start(offset))?;
        }
        let start = offset;
        while let Some(bytes) = resp
            .chunk()
            .await
            .map_err(|e| e.without_url())
            .context("read response chunk")?
        {
            anyhow::ensure!(!cancel.load(Ordering::Acquire), "download cancelled");
            anyhow::ensure!(
                bytes.len() as u64 <= expected_size - offset,
                "download exceeded expected size"
            );
            file.write_all(&bytes).context("write download chunk")?;
            offset += bytes.len() as u64;
            on_progress(DownloadProgress {
                bytes_done: offset,
                total_bytes: expected_size,
                speed_mib_s: (offset - start) as f64
                    / 1_048_576.0
                    / started.elapsed().as_secs_f64().max(1e-6),
            });
        }
        file.flush()?;
        anyhow::ensure!(
            offset == expected_size,
            "incomplete download ({offset}/{expected_size} bytes)"
        );
        Ok(())
    })
}

/// Parse `bytes <start>-<end>/<total|*>`.
pub fn parse_content_range(raw: &str) -> Option<(u64, u64, Option<u64>)> {
    let rest = raw.trim().strip_prefix("bytes ")?;
    let (range_part, total_part) = rest.split_once('/')?;
    let (start_s, end_s) = range_part.split_once('-')?;
    let start = start_s.parse::<u64>().ok()?;
    let end = end_s.parse::<u64>().ok()?;
    let total = if total_part == "*" {
        None
    } else {
        Some(total_part.parse::<u64>().ok()?)
    };
    Some((start, end, total))
}
