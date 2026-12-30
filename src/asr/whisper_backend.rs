// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Whisper Large-v3 Turbo and Whisper Large-v3 backend via `openvino-genai 0.11.2` (`runtime-linking`).

use super::openvino_rt::{OpenVinoRuntimePaths, ensure_runtime_loaded};
use super::{
    AsrBackend, BackendCapabilities, ModelKind, TranscribeRequest, TranscribeResult,
    capabilities_for,
};
use crate::audio::SAMPLE_RATE;
use crate::config::LanguageChoice;
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;
use std::time::Instant;

/// Whisper OpenVINO GenAI backend running on Intel Arc GPU.
pub struct WhisperOpenVinoBackend {
    kind: ModelKind,
    pipe: openvino_genai::WhisperPipeline,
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
            matches!(kind, ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3),
            "WhisperOpenVinoBackend does not support model {:?}",
            kind
        );
        ensure_runtime_loaded(runtime_paths)?;
        fs::create_dir_all(cache_dir)
            .with_context(|| format!("create whisper cache dir {}", cache_dir.display()))?;

        let model_str = model_dir.to_string_lossy();
        let cache_str = cache_dir.to_string_lossy();
        let pipe = openvino_genai::WhisperPipeline::with_properties(
            &model_str,
            "GPU",
            &[("CACHE_DIR", cache_str.as_ref())],
        )
        .with_context(|| format!("load WhisperPipeline from {}", model_dir.display()))?;

        Ok(Self { kind, pipe })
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

        let mut cfg = self
            .pipe
            .get_generation_config()
            .context("get WhisperGenerationConfig")?;
        if let Some(tok) = Self::map_language_token(&req.language) {
            cfg.set_language(&tok).context("set whisper language")?;
        }
        cfg.set_task("transcribe").context("set whisper task")?;
        cfg.set_return_timestamps(false)
            .context("set whisper return_timestamps")?;

        let t0 = Instant::now();
        let res = self
            .pipe
            .generate(pcm_16k, Some(&cfg))
            .context("WhisperPipeline::generate")?;
        let elapsed_sec = t0.elapsed().as_secs_f32();
        let text = res
            .get_string()
            .context("WhisperDecodedResults::get_string")?
            .trim()
            .to_string();

        Ok(TranscribeResult {
            text,
            detected_language: Self::map_language_token(&req.language),
            duration_sec,
            elapsed_sec,
        })
    }
}
