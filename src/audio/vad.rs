// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Pure-Rust Silero VAD wrapper for silence trimming, auto-stop on pause, and long-audio segmentation.

use super::SAMPLE_RATE;
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;
use tinyasr::{Vad, VadState};

/// Silero VAD window size at 16 kHz (512 samples = 32 ms).
pub const VAD_CHUNK_SAMPLES: usize = 512;
pub const VAD_CHUNK_MS: u32 = (VAD_CHUNK_SAMPLES as u32 * 1000) / SAMPLE_RATE;
pub const DEFAULT_VAD_THRESHOLD: f32 = 0.5;

/// Reusable Silero VAD model backed by vendored `tinyasr::Vad`.
pub struct SileroVad {
    inner: Vad,
}

impl SileroVad {
    /// Load Silero VAD v5 or v6 ONNX model from disk.
    pub fn from_file(path: &Path) -> Result<Self> {
        let bytes = fs::read(path)
            .with_context(|| format!("read Silero VAD model {}", path.display()))?;
        Self::from_bytes(&bytes)
    }

    /// Load Silero VAD v5 or v6 ONNX model from memory.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let inner = Vad::from_onnx(bytes).map_err(|e| anyhow::anyhow!("Silero VAD load: {e}"))?;
        Ok(Self { inner })
    }

    /// Compute speech probability for a single 512-sample (`32 ms`) frame using caller-owned state.
    pub fn chunk_probability(&self, state: &mut VadState, frame_512: &[f32]) -> f32 {
        self.inner.chunk(state, frame_512)
    }

    /// Compute per-chunk speech probabilities (one value per `VAD_CHUNK_SAMPLES` samples).
    pub fn speech_probabilities(&self, pcm: &[f32]) -> Vec<f32> {
        let mut state = VadState::new();
        let mut probs = Vec::with_capacity(pcm.len() / VAD_CHUNK_SAMPLES + 1);
        for chunk in pcm.chunks_exact(VAD_CHUNK_SAMPLES) {
            probs.push(self.inner.chunk(&mut state, chunk));
        }
        probs
    }

    /// Trim leading and trailing silence while retaining `pad_ms` of padding around detected speech.
    ///
    /// Returns an empty slice when no speech exceeds `threshold`.
    pub fn trim_silence<'a>(&self, pcm: &'a [f32], threshold: f32, pad_ms: u32) -> &'a [f32] {
        if pcm.len() < VAD_CHUNK_SAMPLES {
            return &[];
        }
        let probs = self.speech_probabilities(pcm);
        let first = probs.iter().position(|&p| p >= threshold);
        let last = probs.iter().rposition(|&p| p >= threshold);
        let (Some(first_idx), Some(last_idx)) = (first, last) else {
            return &[];
        };

        let pad_samples = ((u64::from(pad_ms) * u64::from(SAMPLE_RATE)) / 1000) as usize;
        let start = (first_idx * VAD_CHUNK_SAMPLES).saturating_sub(pad_samples);
        let end = (((last_idx + 1) * VAD_CHUNK_SAMPLES) + pad_samples).min(pcm.len());
        &pcm[start..end]
    }

    /// Create a stateful per-chunk tracker for hands-free auto-stop on pause.
    pub fn auto_stop_tracker(&self, threshold: f32, pause_ms: u32) -> AutoStopTracker<'_> {
        let required_silence_chunks =
            (pause_ms.div_ceil(VAD_CHUNK_MS)).max(1) as usize;
        AutoStopTracker {
            vad: &self.inner,
            state: VadState::new(),
            threshold,
            min_speech_chunks: 2,
            speech_chunks_seen: 0,
            consecutive_silence_chunks: 0,
            required_silence_chunks,
            pending: Vec::with_capacity(VAD_CHUNK_SAMPLES),
        }
    }

    /// Segment long audio into `(start_sample, end_sample)` ranges each at most `max_chunk_sec` long,
    /// preferring pauses (lowest speech probability) in `[0.65 * max, max]`.
    pub fn segment_long_audio(
        &self,
        pcm: &[f32],
        max_chunk_sec: f32,
        threshold: f32,
    ) -> Vec<(usize, usize)> {
        let max_samples = (max_chunk_sec * SAMPLE_RATE as f32).max(SAMPLE_RATE as f32) as usize;
        if pcm.is_empty() {
            return Vec::new();
        }
        if pcm.len() <= max_samples {
            return vec![(0, pcm.len())];
        }

        let probs = self.speech_probabilities(pcm);
        let max_chunks = (max_samples / VAD_CHUNK_SAMPLES).max(1);
        let min_window_chunks = ((max_chunks as f32) * 0.65) as usize;

        let mut segments = Vec::new();
        let mut cursor_sample = 0usize;

        while cursor_sample < pcm.len() {
            let remaining = pcm.len() - cursor_sample;
            if remaining <= max_samples {
                segments.push((cursor_sample, pcm.len()));
                break;
            }

            let cursor_chunk = cursor_sample / VAD_CHUNK_SAMPLES;
            let search_start = (cursor_chunk + min_window_chunks).min(probs.len());
            let search_end = (cursor_chunk + max_chunks).min(probs.len());

            let split_sample = if search_start < search_end {
                let mut best_chunk = search_end - 1;
                let mut best_prob = f32::INFINITY;
                for idx in search_start..search_end {
                    let p = probs[idx];
                    if p < best_prob {
                        best_prob = p;
                        best_chunk = idx;
                    }
                }
                if best_prob < threshold {
                    (best_chunk + 1) * VAD_CHUNK_SAMPLES
                } else {
                    energy_min_split(
                        pcm,
                        cursor_sample + (min_window_chunks * VAD_CHUNK_SAMPLES),
                        (cursor_sample + max_samples).min(pcm.len()),
                    )
                }
            } else {
                (cursor_sample + max_samples).min(pcm.len())
            };

            let end = split_sample.clamp(cursor_sample + VAD_CHUNK_SAMPLES, cursor_sample + max_samples);
            segments.push((cursor_sample, end.min(pcm.len())));
            cursor_sample = end;
        }

        segments
    }
}

/// Split range using minimum short-window energy as a fallback when no silence pause is detected.
pub fn energy_min_split(pcm: &[f32], search_start: usize, search_end: usize) -> usize {
    let win = VAD_CHUNK_SAMPLES;
    if search_end <= search_start + win {
        return search_end;
    }
    let mut best_pos = search_end;
    let mut best_energy = f64::INFINITY;
    let mut pos = search_start;
    while pos + win <= search_end {
        let energy: f64 = pcm[pos..pos + win]
            .iter()
            .map(|&s| f64::from(s) * f64::from(s))
            .sum();
        if energy < best_energy {
            best_energy = energy;
            best_pos = pos + win / 2;
        }
        pos += win / 2;
    }
    best_pos
}

/// Stateful auto-stop detector fed arbitrary-sized PCM chunks during live capture.
pub struct AutoStopTracker<'a> {
    vad: &'a Vad,
    state: VadState,
    threshold: f32,
    min_speech_chunks: usize,
    speech_chunks_seen: usize,
    consecutive_silence_chunks: usize,
    required_silence_chunks: usize,
    pending: Vec<f32>,
}

impl AutoStopTracker<'_> {
    /// Push newly captured audio samples; returns `true` once a trailing pause warrants stopping.
    pub fn push(&mut self, samples: &[f32]) -> bool {
        self.pending.extend_from_slice(samples);
        let mut should_stop = false;

        while self.pending.len() >= VAD_CHUNK_SAMPLES {
            let chunk: Vec<f32> = self.pending.drain(..VAD_CHUNK_SAMPLES).collect();
            let prob = self.vad.chunk(&mut self.state, &chunk);
            if prob >= self.threshold {
                self.speech_chunks_seen += 1;
                self.consecutive_silence_chunks = 0;
            } else if self.speech_chunks_seen >= self.min_speech_chunks {
                self.consecutive_silence_chunks += 1;
                if self.consecutive_silence_chunks >= self.required_silence_chunks {
                    should_stop = true;
                }
            }
        }

        should_stop
    }

    pub fn armed(&self) -> bool {
        self.speech_chunks_seen >= self.min_speech_chunks
    }
}
