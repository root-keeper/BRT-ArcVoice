// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Size-capped rotating file logger.

use chrono::Local;
use log::{LevelFilter, Log, Metadata, Record};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DEFAULT_MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
pub const DEFAULT_MAX_BACKUPS: usize = 2;

/// Keep untrusted paths, remote messages, URLs and payloads out of persistent logs.
/// UI callers can still display the full error to the person running ArcVoice.
pub fn failure(error: &anyhow::Error) -> &'static str {
    if let Some(io) = error.downcast_ref::<io::Error>() {
        return match io.kind() {
            io::ErrorKind::NotFound => "file or program missing",
            io::ErrorKind::PermissionDenied => "permission denied",
            io::ErrorKind::StorageFull => "storage full",
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "I/O timed out",
            io::ErrorKind::UnexpectedEof
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset => "connection lost",
            _ => "I/O error",
        };
    }
    for cause in error.chain() {
        let message = cause.to_string().to_ascii_lowercase();
        if message.starts_with("ffmpeg failed") {
            return "ffmpeg rejected input, check file format";
        }
        if message.starts_with("ffmpeg not found")
            || message.starts_with("failed to execute ffmpeg")
        {
            return "ffmpeg unavailable, check installation";
        }
        if message.starts_with("audio file does not exist") {
            return "audio file missing";
        }
        for (prefix, reason) in [
            ("cancel", "cancelled"),
            ("insufficient disk", "insufficient disk space"),
            ("checksum", "checksum verification failed"),
            ("sha-256", "invalid digest"),
            ("size mismatch", "unexpected size"),
            ("content-length", "unexpected response size"),
            ("content-range", "unexpected range"),
            (
                "connection failed",
                "connection failed, check proxy and system CA certificates",
            ),
            ("timeout", "timeout"),
            ("proxy", "invalid proxy configuration"),
            ("http error", "HTTP error, see response status"),
            ("download redirect", "redirect rejected"),
            ("linked", "unsafe linked path"),
            ("symlink", "unsafe linked path"),
            ("unmanaged", "unmanaged files present"),
            ("already in progress", "another operation in progress"),
            ("changed since installation", "local files changed"),
            ("archive", "invalid archive"),
            ("runtime layout", "incomplete OpenVINO distribution"),
            (
                "gpu worker",
                "GPU worker failed, check runtime and Intel GPU access",
            ),
            (
                "openvino",
                "check OpenVINO installation and Intel GPU access",
            ),
            ("decode", "decoding failed"),
            ("model", "check model files"),
        ] {
            if message.contains(prefix) {
                return reason;
            }
        }
    }
    "operation failed"
}

fn open_private(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid log destination",
        ));
    }
    if meta.permissions().mode() & 0o777 != 0o600 {
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

/// Thread-safe rotating file writer keeping at most `max_backups` archived files (`.1`, `.2`, ...).
pub struct RotatingWriter {
    path: PathBuf,
    max_bytes: u64,
    max_backups: usize,
    file: Option<File>,
    current_size: u64,
}

impl RotatingWriter {
    /// Open or create a rotating log file at `path`.
    pub fn open(path: impl Into<PathBuf>, max_bytes: u64, max_backups: usize) -> io::Result<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = open_private(&path)?;
        let current_size = file.metadata()?.len();
        Ok(Self {
            path,
            max_bytes: max_bytes.max(1),
            max_backups,
            file: Some(file),
            current_size,
        })
    }

    /// Write a single line (appending `\n` if missing), rotating beforehand when the size cap is exceeded.
    pub fn write_line(&mut self, line: &str) -> io::Result<()> {
        let needs_nl = !line.ends_with('\n');
        let incoming = line.len() as u64 + u64::from(needs_nl);

        if self.current_size > 0 && self.current_size + incoming > self.max_bytes {
            self.rotate()?;
        }

        if self.file.is_none() {
            self.file = Some(open_private(&self.path)?);
            self.current_size = self
                .file
                .as_ref()
                .map_or(0, |f| f.metadata().map(|m| m.len()).unwrap_or(0));
        }

        if let Some(file) = self.file.as_mut() {
            file.write_all(line.as_bytes())?;
            if needs_nl {
                file.write_all(b"\n")?;
            }
            file.flush()?;
            self.current_size += incoming;
        }
        Ok(())
    }

    /// Rotate existing backups and reopen a fresh primary log file.
    pub fn rotate(&mut self) -> io::Result<()> {
        // Drop active file handle before renaming.
        self.file = None;

        if self.max_backups == 0 {
            if self.path.exists() {
                fs::remove_file(&self.path)?;
            }
        } else {
            let oldest = backup_path(&self.path, self.max_backups);
            if oldest.exists() {
                let _ = fs::remove_file(&oldest);
            }
            for idx in (1..self.max_backups).rev() {
                let src = backup_path(&self.path, idx);
                let dst = backup_path(&self.path, idx + 1);
                if src.exists() {
                    fs::rename(&src, &dst)?;
                }
            }
            if self.path.exists() {
                fs::rename(&self.path, backup_path(&self.path, 1))?;
            }
        }

        let file = open_private(&self.path)?;
        self.current_size = file.metadata()?.len();
        self.file = Some(file);
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Compute the rotated backup path (`<path>.<index>`).
pub fn backup_path(path: &Path, index: usize) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{index}"));
    path.with_file_name(name)
}

/// Global `log::Log` implementation backed by `RotatingWriter`.
pub struct RotatingFileLogger {
    writer: Mutex<RotatingWriter>,
    max_level: LevelFilter,
}

impl RotatingFileLogger {
    /// Install the rotating file logger as the global logger.
    pub fn init(path: impl Into<PathBuf>, max_level: LevelFilter) -> io::Result<()> {
        Self::init_with_limits(path, DEFAULT_MAX_LOG_BYTES, DEFAULT_MAX_BACKUPS, max_level)
    }

    /// Install with explicit size and backup limits.
    pub fn init_with_limits(
        path: impl Into<PathBuf>,
        max_bytes: u64,
        max_backups: usize,
        max_level: LevelFilter,
    ) -> io::Result<()> {
        let writer = RotatingWriter::open(path, max_bytes, max_backups)?;
        let logger = Box::new(Self {
            writer: Mutex::new(writer),
            max_level,
        });
        if log::set_boxed_logger(logger).is_ok() {
            log::set_max_level(max_level);
        }
        Ok(())
    }
}

impl Log for RotatingFileLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.max_level
            && (metadata.target() == "arc_voice" || metadata.target().starts_with("arc_voice::"))
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let ts = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        let line = format!(
            "[{ts}] [{}] {}: {}",
            record.level(),
            record.target(),
            record.args()
        )
        .replace(['\r', '\n'], " ");
        if let Ok(mut w) = self.writer.lock() {
            let _ = w.write_line(&line);
        }
    }

    fn flush(&self) {}
}
