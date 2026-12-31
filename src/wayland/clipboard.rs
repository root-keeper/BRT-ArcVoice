// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Wayland clipboard access via `wl-copy` and `wl-paste` with size/MIME-safe save & restore.

use crate::helper_process;
use anyhow::{Context, Result};
use std::process::Command;
use std::time::Duration;

const HELPER_TIMEOUT: Duration = Duration::from_secs(2);

/// Default maximum clipboard text size saved/restored (1 MiB).
pub const DEFAULT_MAX_CLIPBOARD_BYTES: usize = 1024 * 1024;

/// Saved plain-text clipboard snapshot for post-paste restoration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardSnapshot {
    pub mime: String,
    pub bytes: Vec<u8>,
}

/// Save the current UTF-8 text clipboard contents if present and within `max_bytes`.
///
/// Returns `None` if clipboard is empty, holds binary/non-text data, exceeds `max_bytes`, or `wl-paste` is unavailable.
pub fn save_clipboard(max_bytes: usize) -> Option<ClipboardSnapshot> {
    if max_bytes == 0 {
        return None;
    }
    let types = helper_process::read(
        Command::new("wl-paste").arg("--list-types"),
        HELPER_TIMEOUT,
        32 * 1024,
    )
    .ok()?;
    let mime = pick_text_mime(&String::from_utf8_lossy(&types))?;
    let bytes = helper_process::read(
        Command::new("wl-paste").args(["--no-newline", "--type", &mime]),
        HELPER_TIMEOUT,
        max_bytes,
    )
    .ok()?;
    std::str::from_utf8(&bytes).ok()?;
    Some(ClipboardSnapshot { mime, bytes })
}

/// Select the preferred plain-text MIME type from `wl-paste --list-types` output.
pub fn pick_text_mime(list_types_output: &str) -> Option<String> {
    let lines: Vec<&str> = list_types_output
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    for preferred in ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"] {
        if lines.iter().any(|l| l.eq_ignore_ascii_case(preferred)) {
            return Some(preferred.to_string());
        }
    }
    None
}

/// Copy UTF-8 text into the Wayland clipboard using `wl-copy`.
pub fn copy_text(text: &str) -> Result<()> {
    copy_bytes("text/plain;charset=utf-8", text.as_bytes())
}

/// Restore a previously saved clipboard snapshot via `wl-copy`.
pub fn restore_clipboard(snapshot: &ClipboardSnapshot) -> Result<()> {
    copy_bytes(&snapshot.mime, &snapshot.bytes)
}

fn copy_bytes(mime: &str, bytes: &[u8]) -> Result<()> {
    helper_process::write(
        Command::new("wl-copy").args(["--type", mime]),
        HELPER_TIMEOUT,
        bytes,
    )
    .context("copy to Wayland clipboard via wl-copy")
}

/// Check a known UTF-8 selection immediately before paste or restoration.
/// A read failure, a different MIME type or any changed byte loses ownership.
pub fn clipboard_matches(expected: &str) -> bool {
    helper_process::read(
        Command::new("wl-paste").args(["--no-newline", "--type", "text/plain;charset=utf-8"]),
        HELPER_TIMEOUT,
        expected.len().max(1),
    )
    .is_ok_and(|bytes| bytes == expected.as_bytes())
}
