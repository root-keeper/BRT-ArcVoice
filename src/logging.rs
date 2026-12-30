// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Size-capped rotating file logger.

use chrono::Local;
use log::{LevelFilter, Log, Metadata, Record};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DEFAULT_MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
pub const DEFAULT_MAX_BACKUPS: usize = 2;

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
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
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
            self.file = Some(OpenOptions::new().create(true).append(true).open(&self.path)?);
            self.current_size = self.file.as_ref().map_or(0, |f| f.metadata().map(|m| m.len()).unwrap_or(0));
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

        let file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&self.path)?;
        self.file = Some(file);
        self.current_size = 0;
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
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let ts = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        let line = format!("[{ts}] [{}] {}: {}", record.level(), record.target(), record.args());
        if let Ok(mut w) = self.writer.lock() {
            let _ = w.write_line(&line);
        }
    }

    fn flush(&self) {}
}
