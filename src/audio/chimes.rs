// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Synthesized WAV feedback chimes played via `pw-play` with a simple mute toggle.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

const CHIME_SAMPLE_RATE: u32 = 44_100;
const CHIME_VOLUME: f32 = 0.22;

/// Semantic audio feedback cues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChimeKind {
    Ready,
    RecStart,
    RecStop,
    Done,
    Cancel,
    Error,
}

impl ChimeKind {
    fn tones(self) -> &'static [(f32, f32)] {
        match self {
            Self::Ready => &[(1000.0, 0.065), (1400.0, 0.095)],
            Self::RecStart => &[(1200.0, 0.075)],
            Self::RecStop => &[(800.0, 0.075)],
            Self::Done => &[(1700.0, 0.06)],
            Self::Cancel => &[(900.0, 0.05), (600.0, 0.07)],
            Self::Error => &[(500.0, 0.14)],
        }
    }
}

/// Synthesize a mono PCM16 RIFF/WAVE buffer from `(frequency_hz, duration_sec)` tone segments.
pub fn synthesize_wav(tones: &[(f32, f32)], sample_rate: u32, volume: f32) -> Vec<u8> {
    let mut pcm = Vec::<i16>::new();
    let sr = sample_rate as f32;

    for &(freq, dur) in tones {
        let count = ((sr * dur).round() as usize).max(1);
        let fade = (sr * 0.008) as usize;
        let fade = fade.min(count / 4);
        for i in 0..count {
            let t = i as f32 / sr;
            let mut sample = (2.0 * std::f32::consts::PI * freq * t).sin() * volume;
            if fade > 0 {
                if i < fade {
                    sample *= i as f32 / fade as f32;
                } else if i >= count - fade {
                    sample *= (count - 1 - i) as f32 / fade as f32;
                }
            }
            let clamped = (sample * 32767.0).clamp(-32768.0, 32767.0);
            pcm.push(clamped as i16);
        }
    }

    let data_len = (pcm.len() * 2) as u32;
    let byte_rate = sample_rate * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);

    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Non-blocking chime player backed by `pw-play`.
#[derive(Clone)]
pub struct ChimePlayer {
    muted: Arc<AtomicBool>,
    disabled: Arc<AtomicBool>,
}

impl ChimePlayer {
    pub fn new(muted: bool) -> Self {
        Self {
            muted: Arc::new(AtomicBool::new(muted)),
            disabled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Release);
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Acquire)
    }

    pub fn stop_all(&self) {
        self.disabled.store(true, Ordering::Release);
    }

    /// Play a chime asynchronously on a detached thread; silently no-ops when muted or disabled.
    pub fn play(&self, kind: ChimeKind) {
        if self.muted.load(Ordering::Acquire) || self.disabled.load(Ordering::Acquire) {
            return;
        }
        let wav = synthesize_wav(kind.tones(), CHIME_SAMPLE_RATE, CHIME_VOLUME);
        let disabled = Arc::clone(&self.disabled);
        let _ = thread::Builder::new()
            .name("arcvoice-chime".to_string())
            .spawn(move || {
                if disabled.load(Ordering::Acquire) {
                    return;
                }
                let Ok(mut child) = Command::new("pw-play")
                    .args(["--container=wav", "-"])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                else {
                    return;
                };
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(&wav);
                }
                let _ = child.wait();
            });
    }
}
