// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Backend-agnostic VAD + sliding-window LocalAgreement streaming adapter for batch-oriented
//! GPU ASR engines (`Whisper Large-v3 Turbo` and `GigaAM-v3 E2E`).

use super::{AsrStream, StreamEvent};
use crate::audio::SAMPLE_RATE;
use crate::audio::capture::compute_rms;
use crate::audio::vad::{DEFAULT_VAD_THRESHOLD, SileroVad, VAD_CHUNK_SAMPLES};
use anyhow::Result;
use std::collections::VecDeque;
use std::sync::Arc;
use tinyasr::VadState;

const MIN_FINAL_SAMPLES: usize = 1600; // 100 ms
const MIN_FINAL_RMS: f32 = 0.0015;
const SPEECH_ONSET_FRAMES: usize = 2;

/// Tuning parameters for [`SlidingWindowStream`].
#[derive(Clone, Debug)]
pub struct LiveWindowConfig {
    /// Minimum accumulated speech audio before invoking the first decode.
    pub min_decode_sec: f32,
    /// Minimum newly arrived audio between periodic re-decodes.
    pub decode_step_sec: f32,
    /// Trailing silence duration that flushes and resets the active utterance segment.
    pub pause_commit_ms: u32,
    /// Hard ceiling on the active segment buffer before forced flush and reset.
    pub max_window_sec: f32,
    /// Audio retained before speech onset so initial consonants are not clipped.
    pub pre_roll_ms: u32,
    /// Silero VAD speech probability threshold.
    pub vad_threshold: f32,
    /// RMS energy fallback threshold when `SileroVad` is unavailable.
    pub energy_threshold: f32,
    /// Minimum stable new words required before emitting a mid-utterance LocalAgreement commit.
    pub min_commit_words: usize,
}

impl LiveWindowConfig {
    /// Defaults tuned for fast `GigaAM-v3 E2E` GPU inference (~78 ms per utterance on Arc B580).
    pub fn gigaam_default() -> Self {
        Self {
            min_decode_sec: 0.8,
            decode_step_sec: 0.6,
            pause_commit_ms: 700,
            max_window_sec: 18.0,
            pre_roll_ms: 250,
            vad_threshold: DEFAULT_VAD_THRESHOLD,
            energy_threshold: 0.010,
            min_commit_words: 3,
        }
    }

    /// Defaults tuned for `Whisper Large-v3 Turbo` GPU inference (~155–244 ms on Arc B580).
    pub fn whisper_turbo_default() -> Self {
        Self {
            min_decode_sec: 1.0,
            decode_step_sec: 0.9,
            pause_commit_ms: 700,
            max_window_sec: 22.0,
            pre_roll_ms: 250,
            vad_threshold: DEFAULT_VAD_THRESHOLD,
            // Quiet speech can stay below -40 dBFS throughout a recording.
            energy_threshold: 0.0015,
            min_commit_words: 2,
        }
    }

    fn sec_to_samples(sec: f32) -> usize {
        (sec.max(0.0) * SAMPLE_RATE as f32).round() as usize
    }

    fn ms_to_samples(ms: u32) -> usize {
        ((u64::from(ms) * u64::from(SAMPLE_RATE)) / 1000) as usize
    }
}

/// Normalize a single token for LocalAgreement and commit alignment.
///
/// Lowercases Unicode characters and strips leading/trailing punctuation characters.
pub fn normalize_word(word: &str) -> String {
    let trimmed = word.trim_matches(|c: char| {
        matches!(
            c,
            '.' | ',' | '!' | '?' | ';' | ':' | '«' | '»' | '"' | '\'' | '(' | ')' | '[' | ']'
                | '—' | '-' | '–' | '…'
        )
    });
    trimmed.to_lowercase()
}

/// Return the number of leading words whose normalized forms match across `a` and `b`.
pub fn common_normalized_prefix_len(a: &[String], b: &[String]) -> usize {
    let mut count = 0usize;
    for (wa, wb) in a.iter().zip(b.iter()) {
        let na = normalize_word(wa);
        let nb = normalize_word(wb);
        if na.is_empty() || nb.is_empty() || na != nb {
            break;
        }
        count += 1;
    }
    count
}

/// Find the index in `current` immediately following the already-committed prefix `committed`.
///
/// Handles exact prefix matches as well as drift/revisions near the tail of `committed`
/// by checking normalized suffix anchors of length 3, 2, then 1. When no anchor matches,
/// enforces monotonicity by clamping to `committed.len().min(current.len())` so earlier
/// words can never be re-committed in a loop.
pub fn align_uncommitted_start(committed: &[String], current: &[String]) -> usize {
    if committed.is_empty() || current.is_empty() {
        return 0;
    }

    let exact = common_normalized_prefix_len(committed, current);
    if exact == committed.len() {
        return exact;
    }

    let norm_committed: Vec<String> = committed.iter().map(|w| normalize_word(w)).collect();
    let norm_current: Vec<String> = current.iter().map(|w| normalize_word(w)).collect();

    let expected_end = committed.len();
    for anchor_len in [3usize, 2, 1] {
        if norm_committed.len() < anchor_len || norm_current.len() < anchor_len {
            continue;
        }
        let anchor = &norm_committed[norm_committed.len() - anchor_len..];
        if anchor.iter().any(|w| w.is_empty()) {
            continue;
        }
        // Search around the expected boundary allowing up to +/- 6 word drift.
        let search_lo = expected_end.saturating_sub(anchor_len + 6);
        let search_hi = (expected_end + 6).min(norm_current.len());
        let mut best_end = None;
        let mut best_dist = usize::MAX;
        if search_hi >= search_lo + anchor_len {
            for start in search_lo..=(search_hi - anchor_len) {
                if &norm_current[start..start + anchor_len] == anchor {
                    let end = start + anchor_len;
                    let dist = end.abs_diff(expected_end);
                    if dist < best_dist {
                        best_dist = dist;
                        best_end = Some(end);
                    }
                }
            }
        }
        if let Some(end) = best_end {
            return end;
        }
    }

    // CRITICAL monotonicity guard: never rewind to `exact` (which can be 0 when the opening
    // word changes), otherwise the same utterance would be re-committed repeatedly.
    committed.len().min(current.len())
}

fn split_words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

/// VAD-gated sliding-window streaming decoder with LocalAgreement commit stability.
pub struct SlidingWindowStream<F>
where
    F: FnMut(&[f32]) -> Result<String>,
{
    cfg: LiveWindowConfig,
    vad: Option<Arc<SileroVad>>,
    vad_state: VadState,
    decoder: F,

    frame_pending: Vec<f32>,
    pre_roll: VecDeque<f32>,
    pre_roll_cap: usize,
    audio_buf: Vec<f32>,

    speech_detected: bool,
    consecutive_speech_frames: usize,
    consecutive_silence_samples: usize,
    samples_since_decode: usize,
    total_decoded_samples: usize,

    committed_words: Vec<String>,
    prev_hyp_words: Vec<String>,
    last_emitted_partial: String,
    finished: bool,

    min_decode_samples: usize,
    decode_step_samples: usize,
    pause_commit_samples: usize,
    max_window_samples: usize,
}

impl<F> SlidingWindowStream<F>
where
    F: FnMut(&[f32]) -> Result<String>,
{
    pub fn new(cfg: LiveWindowConfig, vad: Option<Arc<SileroVad>>, decoder: F) -> Self {
        let min_decode_samples = LiveWindowConfig::sec_to_samples(cfg.min_decode_sec).max(VAD_CHUNK_SAMPLES);
        let decode_step_samples = LiveWindowConfig::sec_to_samples(cfg.decode_step_sec).max(VAD_CHUNK_SAMPLES);
        let pause_commit_samples = LiveWindowConfig::ms_to_samples(cfg.pause_commit_ms).max(VAD_CHUNK_SAMPLES);
        let max_window_samples = LiveWindowConfig::sec_to_samples(cfg.max_window_sec).max(min_decode_samples);
        let pre_roll_cap = LiveWindowConfig::ms_to_samples(cfg.pre_roll_ms);

        Self {
            cfg,
            vad,
            vad_state: VadState::new(),
            decoder,
            frame_pending: Vec::with_capacity(VAD_CHUNK_SAMPLES),
            pre_roll: VecDeque::with_capacity(pre_roll_cap),
            pre_roll_cap,
            audio_buf: Vec::new(),
            speech_detected: false,
            consecutive_speech_frames: 0,
            consecutive_silence_samples: 0,
            samples_since_decode: 0,
            total_decoded_samples: 0,
            committed_words: Vec::new(),
            prev_hyp_words: Vec::new(),
            last_emitted_partial: String::new(),
            finished: false,
            min_decode_samples,
            decode_step_samples,
            pause_commit_samples,
            max_window_samples,
        }
    }

    fn is_speech_frame(&mut self, frame_512: &[f32]) -> bool {
        if let Some(vad) = &self.vad {
            vad.chunk_probability(&mut self.vad_state, frame_512) >= self.cfg.vad_threshold
        } else {
            compute_rms(frame_512) >= self.cfg.energy_threshold
        }
    }

    fn push_pre_roll(&mut self, frame: &[f32]) {
        if self.pre_roll_cap == 0 {
            return;
        }
        self.pre_roll.extend(frame.iter().copied());
        while self.pre_roll.len() > self.pre_roll_cap {
            self.pre_roll.pop_front();
        }
    }

    fn reset_segment(&mut self) {
        self.audio_buf.clear();
        self.pre_roll.clear();
        self.speech_detected = false;
        self.consecutive_speech_frames = 0;
        self.consecutive_silence_samples = 0;
        self.samples_since_decode = 0;
        self.total_decoded_samples = 0;
        self.committed_words.clear();
        self.prev_hyp_words.clear();
        self.last_emitted_partial.clear();
    }

    fn clear_partial(&mut self, events: &mut Vec<StreamEvent>) {
        if !self.last_emitted_partial.is_empty() {
            self.last_emitted_partial.clear();
            events.push(StreamEvent::Partial(String::new()));
        }
    }

    fn decode_and_update(&mut self, events: &mut Vec<StreamEvent>) -> Result<()> {
        let text = (self.decoder)(&self.audio_buf)?;
        self.total_decoded_samples = self.audio_buf.len();
        self.samples_since_decode = 0;

        let curr_words = split_words(&text);
        let mut committed_start = align_uncommitted_start(&self.committed_words, &curr_words);
        let lcp_len = common_normalized_prefix_len(&self.prev_hyp_words, &curr_words);
        // Hold back at least one trailing word so an unfinished boundary token stays unstable.
        let stable_end = lcp_len.min(curr_words.len().saturating_sub(1));

        if stable_end >= committed_start + self.cfg.min_commit_words {
            let chunk_words = &curr_words[committed_start..stable_end];
            let commit_text = chunk_words.join(" ");
            if !commit_text.is_empty() {
                events.push(StreamEvent::Commit(commit_text));
                self.committed_words.extend(chunk_words.iter().cloned());
                committed_start = stable_end;
            }
        }

        let tail = if committed_start < curr_words.len() {
            curr_words[committed_start..].join(" ")
        } else {
            String::new()
        };

        if tail != self.last_emitted_partial {
            self.last_emitted_partial = tail.clone();
            events.push(StreamEvent::Partial(tail));
        }

        self.prev_hyp_words = curr_words;
        Ok(())
    }

    fn flush_segment(&mut self, events: &mut Vec<StreamEvent>) -> Result<()> {
        if self.speech_detected
            && self.audio_buf.len() >= MIN_FINAL_SAMPLES
            && compute_rms(&self.audio_buf) >= MIN_FINAL_RMS
        {
            let curr_words = if self.audio_buf.len() > self.total_decoded_samples
                || self.prev_hyp_words.is_empty()
            {
                let text = (self.decoder)(&self.audio_buf)?;
                self.total_decoded_samples = self.audio_buf.len();
                split_words(&text)
            } else {
                self.prev_hyp_words.clone()
            };

            let committed_start = align_uncommitted_start(&self.committed_words, &curr_words);
            if committed_start < curr_words.len() {
                let tail = curr_words[committed_start..].join(" ");
                if !tail.is_empty() {
                    events.push(StreamEvent::Commit(tail));
                }
            }
        }

        self.clear_partial(events);
        self.reset_segment();
        Ok(())
    }
}

impl<F> AsrStream for SlidingWindowStream<F>
where
    F: FnMut(&[f32]) -> Result<String>,
{
    fn push(&mut self, pcm_16k: &[f32]) -> Result<Vec<StreamEvent>> {
        if self.finished || pcm_16k.is_empty() {
            return Ok(Vec::new());
        }

        let mut events = Vec::new();
        self.frame_pending.extend_from_slice(pcm_16k);

        let mut offset = 0usize;
        while offset + VAD_CHUNK_SAMPLES <= self.frame_pending.len() {
            let frame: [f32; VAD_CHUNK_SAMPLES] = self.frame_pending
                [offset..offset + VAD_CHUNK_SAMPLES]
                .try_into()
                .expect("exact VAD frame slice");
            offset += VAD_CHUNK_SAMPLES;

            let is_speech = self.is_speech_frame(&frame);
            if !self.speech_detected {
                if is_speech {
                    self.consecutive_speech_frames += 1;
                    if self.consecutive_speech_frames >= SPEECH_ONSET_FRAMES {
                        self.speech_detected = true;
                        self.consecutive_silence_samples = 0;
                        self.audio_buf.extend(self.pre_roll.drain(..));
                        self.audio_buf.extend_from_slice(&frame);
                        self.samples_since_decode += self.audio_buf.len();
                    } else {
                        self.push_pre_roll(&frame);
                    }
                } else {
                    self.consecutive_speech_frames = 0;
                    self.push_pre_roll(&frame);
                }
                continue;
            }

            // Active utterance segment.
            self.audio_buf.extend_from_slice(&frame);
            self.samples_since_decode += VAD_CHUNK_SAMPLES;

            if is_speech {
                self.consecutive_silence_samples = 0;
            } else {
                self.consecutive_silence_samples += VAD_CHUNK_SAMPLES;
            }

            if self.audio_buf.len() >= self.max_window_samples {
                self.flush_segment(&mut events)?;
                continue;
            }

            if self.consecutive_silence_samples >= self.pause_commit_samples {
                self.flush_segment(&mut events)?;
                continue;
            }

            if self.audio_buf.len() >= self.min_decode_samples
                && self.samples_since_decode >= self.decode_step_samples
            {
                self.decode_and_update(&mut events)?;
            }
        }

        if offset > 0 {
            self.frame_pending.drain(..offset);
        }

        Ok(events)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>> {
        if self.finished {
            return Ok(Vec::new());
        }
        self.finished = true;

        let mut events = Vec::new();
        if self.speech_detected && !self.frame_pending.is_empty() {
            let tail = std::mem::take(&mut self.frame_pending);
            self.audio_buf.extend_from_slice(&tail);
        } else {
            self.frame_pending.clear();
        }

        self.flush_segment(&mut events)?;
        Ok(events)
    }
}
