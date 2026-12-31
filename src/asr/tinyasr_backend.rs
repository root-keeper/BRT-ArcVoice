// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Native pure-Rust Telegram TinyASR backend (CPU SIMD, batch + live streaming + `tinylid`).

use super::{
    AsrBackend, AsrStream, BackendCapabilities, ModelKind, StreamEvent, TranscribeRequest,
    TranscribeResult, capabilities_for,
};
use crate::audio::SAMPLE_RATE;
use crate::audio::capture::compute_rms;
use crate::config::LanguageChoice;
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;
use std::time::Instant;

/// Pure-Rust TinyASR recognition backend (no OpenVINO dependency).
pub struct TinyAsrBackend {
    pack_id: String,
    models: tinyasr::Models,
    lid: Option<tinyasr::lid::Model>,
}

impl TinyAsrBackend {
    /// Load a TinyASR `.tzf` language pack with Silero VAD and optional `tinylid` / `tinypar`.
    pub fn load(
        pack_id: impl Into<String>,
        tzf_path: &Path,
        vad_path: &Path,
        lid_path: Option<&Path>,
        para_path: Option<&Path>,
        threads: usize,
    ) -> Result<Self> {
        let pack_id = pack_id.into();
        let mut models = tinyasr::Models::load_file(tzf_path, vad_path)
            .map_err(|e| anyhow::anyhow!("tinyasr load_file ({}): {e}", tzf_path.display()))?;
        models.set_threads(threads.max(1));

        if let Some(p) = para_path {
            if p.is_file() {
                models
                    .set_para_file(Some(p))
                    .map_err(|e| anyhow::anyhow!("tinyasr set_para_file: {e}"))?;
            }
        }

        let lid = if let Some(lp) = lid_path {
            if lp.is_file() {
                let lid_bytes =
                    fs::read(lp).with_context(|| format!("read tinylid {}", lp.display()))?;
                let vad_bytes =
                    fs::read(vad_path).with_context(|| format!("read vad {}", vad_path.display()))?;
                let mut m = tinyasr::lid::Model::from_bytes(&lid_bytes)
                    .map_err(|e| anyhow::anyhow!("tinylid load: {e}"))?;
                m.set_vad(&vad_bytes)
                    .map_err(|e| anyhow::anyhow!("tinylid set_vad: {e}"))?;
                Some(m)
            } else {
                None
            }
        } else {
            None
        };

        Ok(Self {
            pack_id,
            models,
            lid,
        })
    }

    /// Return the language codes bundled inside the loaded `.tzf` pack.
    pub fn langs(&self) -> Vec<String> {
        self.models.langs().into_iter().map(str::to_string).collect()
    }

    /// Resolve a single language code required by TinyASR API v10.
    pub fn resolve_language(&mut self, choice: &LanguageChoice, pcm: Option<&[f32]>) -> (String, Option<String>) {
        let available = self.models.langs();
        if let Some(explicit) = choice.as_iso_code() {
            if let Some(found) = available
                .iter()
                .find(|c| c.eq_ignore_ascii_case(explicit) || c.to_ascii_lowercase().starts_with(&explicit.to_ascii_lowercase()))
            {
                return ((*found).to_string(), None);
            }
            return (explicit.to_string(), None);
        }

        if let (Some(lid), Some(audio)) = (self.lid.as_mut(), pcm) {
            if !audio.is_empty() {
                if let Some((lang, _prob)) = lid.detect(audio, &available) {
                    return (lang.clone(), Some(lang));
                }
            }
        }

        let fallback = available.first().copied().unwrap_or("en").to_string();
        (fallback, None)
    }

    /// Run `tinylid` directly on `pcm` restricted to the model's languages.
    pub fn detect_language(&mut self, pcm: &[f32]) -> Option<(String, f32)> {
        let available = self.models.langs();
        self.lid.as_mut()?.detect(pcm, &available)
    }
}

impl AsrBackend for TinyAsrBackend {
    fn kind(&self) -> ModelKind {
        ModelKind::TinyAsr {
            pack_id: self.pack_id.clone(),
        }
    }

    fn capabilities(&self) -> BackendCapabilities {
        capabilities_for(&self.kind())
    }

    fn supported_languages(&self) -> Vec<String> {
        self.langs()
    }

    fn transcribe_batch(
        &mut self,
        pcm_16k: &[f32],
        req: &TranscribeRequest,
    ) -> Result<TranscribeResult> {
        let duration_sec = pcm_16k.len() as f32 / SAMPLE_RATE as f32;
        if pcm_16k.is_empty() {
            return Ok(TranscribeResult {
                text: String::new(),
                detected_language: None,
                duration_sec: 0.0,
                elapsed_sec: 0.0,
            });
        }

        let t0 = Instant::now();
        let (lang, detected) = self.resolve_language(&req.language, Some(pcm_16k));

        let mut tr = tinyasr::Transcription::new(&self.models, &lang, tinyasr::DEFAULT_BEAM)
            .map_err(|e| anyhow::anyhow!("tinyasr Transcription::new({lang}): {e}"))?;
        if !req.context_phrases.is_empty() {
            let refs: Vec<&str> = req.context_phrases.iter().map(String::as_str).collect();
            tr.set_context_phrases(&refs, tinyasr::DEFAULT_CONTEXT_SCORE);
        }
        tr.push(pcm_16k);
        tr.finish();

        let mut words = Vec::new();
        for piece in tr {
            words.extend(piece);
        }

        Ok(TranscribeResult {
            text: join_words(&words),
            detected_language: detected.or(Some(lang)),
            duration_sec,
            elapsed_sec: t0.elapsed().as_secs_f32(),
        })
    }

    fn start_stream(&mut self, req: &TranscribeRequest) -> Result<Box<dyn AsrStream + '_>> {
        let multi_lang = self.models.langs().len() > 1;
        if req.language == LanguageChoice::Auto && self.lid.is_some() && multi_lang {
            let lid = self.lid.as_mut().expect("checked is_some");
            return Ok(Box::new(TinyAsrStream {
                state: StreamState::Detecting {
                    models: &self.models,
                    lid,
                    context_phrases: req.context_phrases.clone(),
                    buffer: Vec::new(),
                    voiced_samples: 0,
                },
            }));
        }

        let (lang, _detected) = self.resolve_language(&req.language, None);
        let session = create_session(&self.models, &lang, &req.context_phrases)?;
        Ok(Box::new(TinyAsrStream {
            state: StreamState::Active { session },
        }))
    }
}

const LID_MIN_BUFFER_SAMPLES: usize = 16_000; // 1.0 s
const LID_MIN_VOICED_SAMPLES: usize = 4_800; // 0.3 s
const LID_MAX_BUFFER_SAMPLES: usize = 32_000; // 2.0 s
const LID_VOICE_RMS: f32 = 0.008;

fn create_session<'m>(
    models: &'m tinyasr::Models,
    lang: &str,
    context_phrases: &[String],
) -> Result<tinyasr::Session<'m>> {
    let mut session = tinyasr::Session::new(models, lang, tinyasr::Options::default())
        .map_err(|e| anyhow::anyhow!("tinyasr Session::new({lang}): {e}"))?;
    session.set_append_only();
    if !context_phrases.is_empty() {
        let refs: Vec<&str> = context_phrases.iter().map(String::as_str).collect();
        session.set_context_phrases(&refs, tinyasr::DEFAULT_CONTEXT_SCORE);
    }
    Ok(session)
}

enum StreamState<'m> {
    Detecting {
        models: &'m tinyasr::Models,
        lid: &'m mut tinyasr::lid::Model,
        context_phrases: Vec<String>,
        buffer: Vec<f32>,
        voiced_samples: usize,
    },
    Active {
        session: tinyasr::Session<'m>,
    },
    Done,
}

struct TinyAsrStream<'m> {
    state: StreamState<'m>,
}

impl<'m> TinyAsrStream<'m> {
    fn finalize_detection(
        models: &'m tinyasr::Models,
        lid: &'m mut tinyasr::lid::Model,
        context_phrases: &[String],
        buffer: &[f32],
    ) -> Result<(tinyasr::Session<'m>, Vec<StreamEvent>)> {
        let available = models.langs();
        let lang = lid
            .detect(buffer, &available)
            .map(|(code, _prob)| code)
            .unwrap_or_else(|| available.first().copied().unwrap_or("en").to_string());
        log::debug!("tinyasr live tinylid selected language '{lang}' ({} samples)", buffer.len());
        let mut session = create_session(models, &lang, context_phrases)?;
        let mut events = Vec::new();
        for chunk in buffer.chunks(1600) {
            events.extend(map_events(session.push(chunk)));
        }
        Ok((session, events))
    }
}

impl AsrStream for TinyAsrStream<'_> {
    fn push(&mut self, pcm_16k: &[f32]) -> Result<Vec<StreamEvent>> {
        if pcm_16k.is_empty() {
            return Ok(Vec::new());
        }

        let current = std::mem::replace(&mut self.state, StreamState::Done);
        match current {
            StreamState::Detecting {
                models,
                lid,
                context_phrases,
                mut buffer,
                mut voiced_samples,
            } => {
                buffer.extend_from_slice(pcm_16k);
                if compute_rms(pcm_16k) >= LID_VOICE_RMS {
                    voiced_samples += pcm_16k.len();
                }

                let ready = (buffer.len() >= LID_MIN_BUFFER_SAMPLES
                    && voiced_samples >= LID_MIN_VOICED_SAMPLES)
                    || buffer.len() >= LID_MAX_BUFFER_SAMPLES;
                if !ready {
                    self.state = StreamState::Detecting {
                        models,
                        lid,
                        context_phrases,
                        buffer,
                        voiced_samples,
                    };
                    return Ok(Vec::new());
                }

                let (session, events) =
                    Self::finalize_detection(models, lid, &context_phrases, &buffer)?;
                self.state = StreamState::Active { session };
                Ok(events)
            }
            StreamState::Active { mut session } => {
                let events = map_events(session.push(pcm_16k));
                self.state = StreamState::Active { session };
                Ok(events)
            }
            StreamState::Done => Ok(Vec::new()),
        }
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>> {
        let current = std::mem::replace(&mut self.state, StreamState::Done);
        match current {
            StreamState::Detecting {
                models,
                lid,
                context_phrases,
                buffer,
                ..
            } => {
                if buffer.is_empty() {
                    return Ok(Vec::new());
                }
                let (mut session, mut events) =
                    Self::finalize_detection(models, lid, &context_phrases, &buffer)?;
                events.extend(map_events(session.finish()));
                Ok(events)
            }
            StreamState::Active { mut session } => Ok(map_events(session.finish())),
            StreamState::Done => Ok(Vec::new()),
        }
    }
}

fn map_events(events: Vec<tinyasr::Event>) -> Vec<StreamEvent> {
    let mut out = Vec::with_capacity(events.len());
    for ev in events {
        match ev {
            tinyasr::Event::Commit(words) => {
                let text = join_words(&words);
                if !text.is_empty() {
                    out.push(StreamEvent::Commit(text));
                }
            }
            // `tinypar` emits `Event::Replace` at `finish()` containing ALL previously committed
            // words formatted into paragraphs; ignoring it prevents duplicate pastes in live mode.
            tinyasr::Event::Replace(_) => {}
            tinyasr::Event::Partial { open, tail } => {
                let mut combined = join_words(&open);
                let tail_text = join_words(&tail);
                if !combined.is_empty() && !tail_text.is_empty() {
                    combined.push(' ');
                }
                combined.push_str(&tail_text);
                out.push(StreamEvent::Partial(combined));
            }
            tinyasr::Event::Eou { .. } => {}
        }
    }
    out
}

fn join_words(words: &[tinyasr::Word]) -> String {
    let mut out = String::new();
    for w in words {
        if !out.is_empty() && !w.join {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out.trim().to_string()
}
