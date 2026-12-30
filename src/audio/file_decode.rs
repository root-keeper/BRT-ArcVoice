// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Audio file decoding to 16 kHz mono `f32` PCM via system `ffmpeg`.

use super::SAMPLE_RATE;
use anyhow::Result;
use std::path::Path;
use std::process::{Command, Stdio};

/// Decode any audio/video file supported by system `ffmpeg` into 16 kHz mono `f32` samples in `[-1.0, 1.0]`.
pub fn decode_audio_file(path: &Path) -> Result<Vec<f32>> {
    if !path.is_file() {
        anyhow::bail!("audio file does not exist: {}", path.display());
    }

    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-vn",
            "-ac",
            "1",
            "-ar",
            &SAMPLE_RATE.to_string(),
            "-f",
            "f32le",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                anyhow::anyhow!("ffmpeg not found on PATH; please install ffmpeg to transcribe audio files")
            } else {
                anyhow::anyhow!("failed to execute ffmpeg: {err}")
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!(
            "ffmpeg failed on {} (status {}): {}",
            path.display(),
            output.status,
            stderr.trim()
        );
    }

    let raw = &output.stdout;
    let usable = raw.len() - (raw.len() % 4);
    let mut samples = Vec::with_capacity(usable / 4);
    for chunk in raw[..usable].chunks_exact(4) {
        samples.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(samples)
}
