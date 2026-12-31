// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Unified ASR backend abstraction designed for future expansion (including Parakeet TDT 0.6B v3).

pub mod gigaam_backend;
mod gigaam_ir;
pub mod gpu_cache;
pub mod gpu_worker;
pub mod live_window;
pub mod openvino_rt;
pub mod tinyasr_backend;
pub mod whisper_backend;

use crate::config::LanguageChoice;
use anyhow::Result;

/// Target execution hardware reported by a backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionDevice {
    Cpu,
    IntelGpu,
}

/// Supported ASR model architectures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelKind {
    TinyAsr { pack_id: String },
    WhisperLargeV3Turbo,
    WhisperLargeV3,
    GigaAmV3E2eRnnt,
    // Reserved post-v4 extension point (add alongside a TDT decoder implementation):
    // ParakeetTdt06bV3,
}

pub fn valid_pack_id(pack: &str) -> bool {
    pack.len() <= 128 && pack.split('-').all(|part| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

impl ModelKind {
    /// Parse a canonical model identifier (`tinyasr:<pack>`, `whisper-turbo`, `whisper-v3`, `gigaam-v3`).
    pub fn from_id(id: &str) -> Result<Self> {
        let trimmed = id.trim();
        if let Some(pack) = trimmed.strip_prefix("tinyasr:") {
            let pack = pack.trim();
            if !valid_pack_id(pack) {
                anyhow::bail!("invalid TinyASR pack id");
            }
            return Ok(Self::TinyAsr {
                pack_id: pack.to_string(),
            });
        }
        match trimmed {
            "tinyasr" => Ok(Self::TinyAsr {
                pack_id: "en-ru-uk".to_string(),
            }),
            "whisper-turbo" => Ok(Self::WhisperLargeV3Turbo),
            "whisper-v3" => Ok(Self::WhisperLargeV3),
            "gigaam-v3" => Ok(Self::GigaAmV3E2eRnnt),
            _ => anyhow::bail!("unknown model id: {trimmed}"),
        }
    }

    pub fn id(&self) -> String {
        match self {
            Self::TinyAsr { pack_id } => format!("tinyasr:{pack_id}"),
            Self::WhisperLargeV3Turbo => "whisper-turbo".to_string(),
            Self::WhisperLargeV3 => "whisper-v3".to_string(),
            Self::GigaAmV3E2eRnnt => "gigaam-v3".to_string(),
        }
    }
}

/// Static capabilities advertised by an ASR backend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackendCapabilities {
    pub device: ExecutionDevice,
    pub supports_live_native: bool,
    pub supports_live_experimental: bool,
    pub supports_context_biasing: bool,
    pub max_chunk_sec: Option<f32>,
}

/// Compute static backend capabilities for a given `ModelKind`.
pub fn capabilities_for(kind: &ModelKind) -> BackendCapabilities {
    match kind {
        ModelKind::TinyAsr { .. } => BackendCapabilities {
            device: ExecutionDevice::Cpu,
            supports_live_native: true,
            supports_live_experimental: false,
            supports_context_biasing: true,
            max_chunk_sec: None,
        },
        ModelKind::WhisperLargeV3Turbo => BackendCapabilities {
            device: ExecutionDevice::IntelGpu,
            supports_live_native: false,
            supports_live_experimental: true,
            supports_context_biasing: false,
            max_chunk_sec: None,
        },
        ModelKind::WhisperLargeV3 => BackendCapabilities {
            device: ExecutionDevice::IntelGpu,
            supports_live_native: false,
            supports_live_experimental: false,
            supports_context_biasing: false,
            max_chunk_sec: None,
        },
        ModelKind::GigaAmV3E2eRnnt => BackendCapabilities {
            device: ExecutionDevice::IntelGpu,
            supports_live_native: false,
            supports_live_experimental: true,
            supports_context_biasing: false,
            max_chunk_sec: Some(25.0),
        },
    }
}

/// Per-utterance transcription options.
#[derive(Clone, Debug, Default)]
pub struct TranscribeRequest {
    pub language: LanguageChoice,
    pub context_phrases: Vec<String>,
}

/// Completed batch transcription output with timing metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct TranscribeResult {
    pub text: String,
    pub detected_language: Option<String>,
    pub duration_sec: f32,
    pub elapsed_sec: f32,
}

/// Events emitted during real-time streaming dictation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamEvent {
    /// Unstable hypothesis intended for the floating HUD preview only.
    Partial(String),
    /// Finalized text chunk safe to insert into the active application.
    Commit(String),
}

/// Active streaming recognition session.
pub trait AsrStream {
    fn push(&mut self, pcm_16k: &[f32]) -> Result<Vec<StreamEvent>>;
    fn finish(&mut self) -> Result<Vec<StreamEvent>>;
}

/// Unified interface implemented by every ArcVoice recognition engine.
pub trait AsrBackend: Send {
    fn kind(&self) -> ModelKind;
    fn capabilities(&self) -> BackendCapabilities;
    /// Poll process-backed engines without initiating a reload. A disconnected
    /// worker retains its launch parameters for the next recording or file.
    fn is_loaded(&mut self) -> bool {
        true
    }
    /// Return explicit ISO language codes supported by the loaded model (empty means full catalog).
    fn supported_languages(&self) -> Vec<String> {
        Vec::new()
    }
    fn transcribe_batch(
        &mut self,
        pcm_16k: &[f32],
        req: &TranscribeRequest,
    ) -> Result<TranscribeResult>;
    fn start_stream(&mut self, _req: &TranscribeRequest) -> Result<Box<dyn AsrStream + '_>> {
        anyhow::bail!(
            "model {} does not support live streaming",
            self.kind().id()
        )
    }
}
