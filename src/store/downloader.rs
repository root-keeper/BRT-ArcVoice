// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Resumable HTTPS file downloader with HTTP 200/206/416 handling, pre-flight disk check, and cancellation.

use anyhow::{Context, Result};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB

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

/// Download `url` into `target` with resume support (`Range: bytes=<offset>-`).
///
/// Handles:
/// - HTTP `200 OK` (full restart, validates `Content-Length` if provided and uncompressed)
/// - HTTP `206 Partial Content` (validates `Content-Range` start/end/total)
/// - HTTP `416 Range Not Satisfiable` (auto-deletes partial file and retries from byte 0)
/// - Oversized partials (auto-truncated to 0 and restarted)
/// - Cooperative cancellation via `cancel`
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
    if cancel.load(Ordering::Acquire) {
        anyhow::bail!("download cancelled");
    }

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create download parent {}", parent.display()))?;
    }

    let mut offset = if target.is_file() && !target.is_symlink() {
        let len = target.metadata()?.len();
        if len > expected_size {
            let _ = fs::remove_file(target);
            0
        } else {
            len
        }
    } else if target.exists() {
        anyhow::bail!("unsafe download target: {}", target.display());
    } else {
        0
    };

    if offset == expected_size && expected_size > 0 {
        on_progress(DownloadProgress {
            bytes_done: expected_size,
            total_bytes: expected_size,
            speed_mib_s: 0.0,
        });
        return Ok(());
    }

    let remaining = expected_size.saturating_sub(offset);
    let free = available_disk_bytes(target.parent().unwrap_or_else(|| Path::new("/")))?;
    let required = remaining.saturating_add(4096);
    if free < required {
        anyhow::bail!(
            "insufficient disk space: need {:.1} MiB, available {:.1} MiB",
            required as f64 / 1_048_576.0,
            free as f64 / 1_048_576.0
        );
    }

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(30))
        .build();

    let mut retried_416 = false;
    let started = Instant::now();
    let mut received_this_call = 0u64;

    loop {
        if cancel.load(Ordering::Acquire) {
            anyhow::bail!("download cancelled");
        }

        let mut req = agent.get(url);
        if offset > 0 {
            req = req.set("Range", &format!("bytes={offset}-"));
        }

        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(416, _)) if offset > 0 && !retried_416 => {
                retried_416 = true;
                let _ = fs::remove_file(target);
                offset = 0;
                continue;
            }
            Err(ureq::Error::Status(code, _)) => {
                anyhow::bail!("HTTP error {code} while downloading {url}");
            }
            Err(ureq::Error::Transport(t)) => {
                anyhow::bail!("network error while downloading {url}: {t}");
            }
        };

        let status = resp.status();
        match status {
            200 => {
                check_content_length(&resp, expected_size)?;
                offset = 0;
            }
            206 => {
                let cr = resp
                    .header("Content-Range")
                    .context("HTTP 206 response missing Content-Range")?;
                validate_content_range(cr, offset, expected_size)?;
                if let Some(cl) = content_length_identity(&resp)? {
                    // Content-Range already validated; Content-Length must cover the slice.
                    if let Some((start, end, _)) = parse_content_range(cr) {
                        anyhow::ensure!(
                            cl == end - start + 1,
                            "Content-Length mismatch for 206 slice: {cl} != {}",
                            end - start + 1
                        );
                    }
                }
            }
            other => anyhow::bail!("unexpected HTTP status {other} for {url}"),
        }

        let mut file = if offset > 0 {
            OpenOptions::new().create(true).append(true).open(target)?
        } else {
            OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(target)?
        };

        let mut reader = resp.into_reader();
        let mut buf = vec![0u8; CHUNK_SIZE];
        loop {
            if cancel.load(Ordering::Acquire) {
                anyhow::bail!("download cancelled");
            }
            let n = reader.read(&mut buf).context("read response chunk")?;
            if n == 0 {
                break;
            }
            if cancel.load(Ordering::Acquire) {
                anyhow::bail!("download cancelled");
            }
            offset = offset.saturating_add(n as u64);
            if expected_size > 0 && offset > expected_size {
                drop(file);
                let _ = fs::remove_file(target);
                anyhow::bail!("download exceeded expected size ({offset} > {expected_size})");
            }
            file.write_all(&buf[..n]).context("write download chunk")?;
            received_this_call = received_this_call.saturating_add(n as u64);
            let elapsed = started.elapsed().as_secs_f64().max(1e-6);
            let speed_mib_s = (received_this_call as f64 / 1_048_576.0) / elapsed;
            on_progress(DownloadProgress {
                bytes_done: offset,
                total_bytes: expected_size,
                speed_mib_s,
            });
        }
        file.flush()?;

        if expected_size > 0 && offset < expected_size {
            anyhow::bail!("incomplete download ({offset}/{expected_size} bytes)");
        }
        return Ok(());
    }
}

fn content_length_identity(resp: &ureq::Response) -> Result<Option<u64>> {
    if let Some(enc) = resp.header("Content-Encoding") {
        let lower = enc.trim().to_ascii_lowercase();
        if !lower.is_empty() && lower != "identity" {
            return Ok(None);
        }
    }
    let Some(raw) = resp.header("Content-Length") else {
        return Ok(None);
    };
    let parsed = raw
        .trim()
        .parse::<u64>()
        .with_context(|| format!("invalid Content-Length: {raw:?}"))?;
    Ok(Some(parsed))
}

fn check_content_length(resp: &ureq::Response, expected_size: u64) -> Result<()> {
    if expected_size == 0 {
        return Ok(());
    }
    if let Some(len) = content_length_identity(resp)? {
        anyhow::ensure!(
            len == expected_size,
            "unexpected Content-Length: {len} != {expected_size}"
        );
    }
    Ok(())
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

fn validate_content_range(raw: &str, offset: u64, expected_size: u64) -> Result<()> {
    let (start, end, total) =
        parse_content_range(raw).with_context(|| format!("invalid Content-Range: {raw:?}"))?;
    anyhow::ensure!(start == offset && end >= start, "invalid Content-Range bounds: {raw}");
    if expected_size > 0 {
        anyhow::ensure!(end < expected_size, "Content-Range end out of bounds: {raw}");
        if let Some(t) = total {
            anyhow::ensure!(t == expected_size, "Content-Range total mismatch: {raw}");
        }
    }
    Ok(())
}
