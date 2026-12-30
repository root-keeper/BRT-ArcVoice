// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Wayland clipboard access via `wl-copy` and `wl-paste` with size/MIME-safe save & restore.

use anyhow::{Context, Result};
use std::io::Write;
use std::process::{Command, Stdio};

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
    let types_out = Command::new("wl-paste")
        .arg("--list-types")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !types_out.status.success() {
        return None;
    }

    let types_raw = String::from_utf8_lossy(&types_out.stdout);
    let mime = pick_text_mime(&types_raw)?;

    let content_out = Command::new("wl-paste")
        .args(["--no-newline", "--type", &mime])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !content_out.status.success() {
        return None;
    }
    if content_out.stdout.len() > max_bytes {
        return None;
    }

    Some(ClipboardSnapshot {
        mime,
        bytes: content_out.stdout,
    })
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
    // wl-copy forks a background clipboard daemon that inherits piped stdio FDs;
    // keep stderr directed to /dev/null so `child.wait()` returns immediately.
    let mut child = Command::new("wl-copy")
        .args(["--type", mime])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("failed to spawn wl-copy (is wl-clipboard installed?)")?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(bytes).context("write to wl-copy stdin")?;
    }
    let status = child.wait().context("wait for wl-copy")?;
    if !status.success() {
        anyhow::bail!("wl-copy exited with {status}");
    }
    Ok(())
}
