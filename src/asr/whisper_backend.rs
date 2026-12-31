// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Whisper Large-v3 Turbo and Whisper Large-v3 backend via `openvino-genai 0.11.2` (`runtime-linking`).

use super::live_window::{LiveWindowConfig, SlidingWindowStream};
use super::openvino_rt::{OpenVinoRuntimePaths, ensure_runtime_loaded};
use super::{
    AsrBackend, AsrStream, BackendCapabilities, ModelKind, TranscribeRequest, TranscribeResult,
    capabilities_for,
};
use crate::audio::SAMPLE_RATE;
use crate::audio::vad::SileroVad;
use crate::config::LanguageChoice;
use anyhow::{Context, Result};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

/// Reject digital silence, including quantization noise, even without VAD.
/// Test short frames so a quiet word in a long silent file is not averaged out.
fn has_signal(pcm: &[f32]) -> bool {
    pcm.chunks(crate::audio::vad::VAD_CHUNK_SAMPLES)
        .any(|frame| crate::audio::capture::compute_rms(frame) > 0.0001)
}

/// Whisper OpenVINO GenAI backend running on Intel Arc GPU.
pub struct WhisperOpenVinoBackend {
    kind: ModelKind,
    pipe: openvino_genai::WhisperPipeline,
    vad: Option<Arc<SileroVad>>,
    _cache: super::gpu_cache::Lease,
}

impl WhisperOpenVinoBackend {
    /// Load a Whisper OpenVINO IR directory onto `"GPU"` with a dedicated `CACHE_DIR`.
    pub fn load(
        kind: ModelKind,
        model_dir: &Path,
        cache_dir: &Path,
        runtime_paths: &OpenVinoRuntimePaths,
    ) -> Result<Self> {
        anyhow::ensure!(
            matches!(
                kind,
                ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3
            ),
            "WhisperOpenVinoBackend does not support model {:?}",
            kind
        );
        ensure_runtime_loaded(runtime_paths)?;
        let cache = super::gpu_cache::Lease::acquire(cache_dir, &kind)?;

        let model_str = model_dir.to_string_lossy();
        let cache_str = cache_dir.to_string_lossy();
        let pipe = openvino_genai::WhisperPipeline::with_properties(
            &model_str,
            "GPU",
            &[
                ("CACHE_DIR", cache_str.as_ref()),
                ("CACHE_MODE", "OPTIMIZE_SIZE"),
            ],
        )
        .with_context(|| format!("load WhisperPipeline from {}", model_dir.display()))?;

        Ok(Self {
            _cache: cache,
            kind,
            pipe,
            vad: None,
        })
    }

    /// Attach or clear the shared Silero VAD instance used for experimental live streaming.
    pub fn set_vad(&mut self, vad: Option<Arc<SileroVad>>) {
        self.vad = vad;
    }

    /// Builder-style helper to attach a shared Silero VAD instance.
    pub fn with_vad(mut self, vad: Option<Arc<SileroVad>>) -> Self {
        self.vad = vad;
        self
    }

    fn decode_pcm(&mut self, pcm_16k: &[f32], language: &LanguageChoice) -> Result<String> {
        if !has_signal(pcm_16k) {
            return Ok(String::new());
        }

        let mut cfg = self
            .pipe
            .get_generation_config()
            .context("get WhisperGenerationConfig")?;
        if let Some(tok) = Self::map_language_token(language) {
            cfg.set_language(&tok).context("set whisper language")?;
        }
        cfg.set_task("transcribe").context("set whisper task")?;
        cfg.set_return_timestamps(false)
            .context("set whisper return_timestamps")?;

        let res = self
            .pipe
            .generate(pcm_16k, Some(&cfg))
            .context("WhisperPipeline::generate")?;
        let text = res
            .get_string()
            .context("WhisperDecodedResults::get_string")?
            .trim()
            .to_string();
        Ok(text)
    }

    /// Map a `LanguageChoice` to a Whisper language token (`<|ru|>`, `<|en|>`, etc.).
    pub fn map_language_token(choice: &LanguageChoice) -> Option<String> {
        match choice {
            LanguageChoice::Auto => None,
            LanguageChoice::Russian => Some("<|ru|>".to_string()),
            LanguageChoice::English => Some("<|en|>".to_string()),
            LanguageChoice::Code(c) => {
                let c = c.trim();
                if c.is_empty() {
                    None
                } else if c.starts_with("<|") && c.ends_with("|>") {
                    Some(c.to_string())
                } else {
                    Some(format!("<|{c}|>"))
                }
            }
        }
    }
}

impl AsrBackend for WhisperOpenVinoBackend {
    fn kind(&self) -> ModelKind {
        self.kind.clone()
    }

    fn capabilities(&self) -> BackendCapabilities {
        capabilities_for(&self.kind)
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
        let text = self.decode_pcm(pcm_16k, &req.language)?;
        let elapsed_sec = t0.elapsed().as_secs_f32();

        Ok(TranscribeResult {
            text,
            detected_language: Self::map_language_token(&req.language),
            duration_sec,
            elapsed_sec,
        })
    }

    fn start_stream(&mut self, req: &TranscribeRequest) -> Result<Box<dyn AsrStream + '_>> {
        if self.kind == ModelKind::WhisperLargeV3 {
            anyhow::bail!("model whisper-v3 does not support live streaming (Batch only)");
        }
        let vad = self.vad.clone();
        let lang = req.language.clone();
        Ok(Box::new(SlidingWindowStream::new(
            LiveWindowConfig::whisper_turbo_default(),
            vad,
            move |pcm| self.decode_pcm(pcm, &lang),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::has_signal;

    #[test]
    fn digital_silence_is_filtered_per_frame() {
        assert!(!has_signal(&[]));
        assert!(!has_signal(&[0.0; 32000]));
        assert!(!has_signal(&[1.0 / 32768.0; 1024]));
        let mut quiet = vec![0.0; 480000];
        quiet[1234..1746].fill(0.0004);
        assert!(has_signal(&quiet));
    }
}
