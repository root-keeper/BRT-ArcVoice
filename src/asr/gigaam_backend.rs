// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! GigaAM-v3 E2E (`e2e_rnnt`) backend via core `openvino 0.11.2` (`runtime-linking`) with
//! pure-Rust 64-bin HTK log-mel frontend, cached greedy RNN-T decoding, and SentencePiece decoder.

use super::gigaam_ir;
use super::live_window::{LiveWindowConfig, SlidingWindowStream};
use super::openvino_rt::{OpenVinoRuntimePaths, ensure_runtime_loaded};
use super::{
    AsrBackend, AsrStream, BackendCapabilities, ModelKind, TranscribeRequest, TranscribeResult,
    capabilities_for,
};
use crate::audio::SAMPLE_RATE;
use crate::audio::capture::compute_rms;
use crate::audio::vad::{DEFAULT_VAD_THRESHOLD, SileroVad, energy_min_split};
use anyhow::{Context, Result};
use rustfft::FftPlanner;
use rustfft::num_complex::Complex;
use std::f32::consts::PI;
use std::fs;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

const N_MELS: usize = 64;
const N_FFT: usize = 320;
const WIN_LENGTH: usize = 320;
const HOP_LENGTH: usize = 160;
const N_FREQS: usize = N_FFT / 2 + 1; // 161
const BLANK_ID: i64 = 1024;
const PRED_HIDDEN: usize = 320;
const MAX_SYMBOLS_PER_STEP: usize = 10;
const MAX_CHUNK_SEC: f32 = 25.0;
const MIN_RMS_SILENCE: f32 = 0.0015;

struct MelResources {
    window: [f32; WIN_LENGTH],
    /// Flattened `[N_MELS, N_FREQS]` HTK triangular mel filterbank (norm = None).
    fbanks: Vec<f32>,
}

fn mel_resources() -> &'static MelResources {
    static RES: OnceLock<MelResources> = OnceLock::new();
    RES.get_or_init(|| {
        // Periodic Hann window matching `torch.hann_window(320, periodic=True)`.
        let mut window = [0.0f32; WIN_LENGTH];
        for (i, w) in window.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (2.0 * PI * i as f32 / WIN_LENGTH as f32).cos());
        }

        // Exact HTK mel scale matching `torchaudio.functional.melscale_fbanks(..., norm=None, mel_scale="htk")`.
        let hz_to_mel = |f: f64| 2595.0 * (1.0 + f / 700.0).log10();
        let mel_to_hz = |m: f64| 700.0 * (10.0f64.powf(m / 2595.0) - 1.0);

        let f_min = 0.0f64;
        let f_max = SAMPLE_RATE as f64 / 2.0; // 8000.0
        let m_min = hz_to_mel(f_min);
        let m_max = hz_to_mel(f_max);

        let m_pts: Vec<f64> = (0..=(N_MELS + 1))
            .map(|i| m_min + (m_max - m_min) * (i as f64) / ((N_MELS + 1) as f64))
            .collect();
        let f_pts: Vec<f64> = m_pts.into_iter().map(mel_to_hz).collect();
        let all_freqs: Vec<f64> = (0..N_FREQS)
            .map(|i| f_max * (i as f64) / ((N_FREQS - 1) as f64))
            .collect();

        let mut fbanks = vec![0.0f32; N_MELS * N_FREQS];
        for m in 0..N_MELS {
            let f_left = f_pts[m];
            let f_center = f_pts[m + 1];
            let f_right = f_pts[m + 2];
            let d_left = f_center - f_left;
            let d_right = f_right - f_center;
            for (k, &freq) in all_freqs.iter().enumerate() {
                let down = (freq - f_left) / d_left;
                let up = (f_right - freq) / d_right;
                let val = down.min(up).max(0.0);
                fbanks[m * N_FREQS + k] = val as f32;
            }
        }

        MelResources { window, fbanks }
    })
}

/// Extract C-contiguous `[1, 64, T]` HTK log-mel spectrogram features matching GigaAM-v3 `FeatureExtractor`.
///
/// Returns `(features, num_frames)`. Inputs shorter than `WIN_LENGTH` (320 samples) are zero-padded to one frame.
pub fn extract_log_mel_htk(pcm: &[f32]) -> (Vec<f32>, usize) {
    let res = mel_resources();
    let padded_storage;
    let signal = if pcm.len() < WIN_LENGTH {
        let mut buf = vec![0.0f32; WIN_LENGTH];
        buf[..pcm.len()].copy_from_slice(pcm);
        padded_storage = buf;
        padded_storage.as_slice()
    } else {
        pcm
    };

    let n_frames = (signal.len() - WIN_LENGTH) / HOP_LENGTH + 1;
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N_FFT);
    let mut fft_buf = vec![Complex::new(0.0f32, 0.0f32); N_FFT];
    let mut power = [0.0f32; N_FREQS];

    // C-contiguous [1, N_MELS, n_frames]
    let mut out = vec![0.0f32; N_MELS * n_frames];
    for frame_idx in 0..n_frames {
        let start = frame_idx * HOP_LENGTH;
        for i in 0..WIN_LENGTH {
            fft_buf[i] = Complex::new(signal[start + i] * res.window[i], 0.0);
        }
        fft.process(&mut fft_buf);
        for k in 0..N_FREQS {
            let c = fft_buf[k];
            power[k] = c.re * c.re + c.im * c.im;
        }
        for m in 0..N_MELS {
            let row = &res.fbanks[m * N_FREQS..(m + 1) * N_FREQS];
            let mut acc = 0.0f32;
            for k in 0..N_FREQS {
                acc += row[k] * power[k];
            }
            out[m * n_frames + frame_idx] = acc.clamp(1e-9, 1e9).ln();
        }
    }

    (out, n_frames)
}

/// Piece classification matching `sentencepiece.ModelProto.SentencePiece.Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PieceType {
    Normal = 1,
    Unknown = 2,
    Control = 3,
    UserDefined = 4,
    Unused = 5,
    Byte = 6,
}

#[derive(Clone, Debug)]
struct VocabPiece {
    text: String,
    kind: PieceType,
}

/// Pure-Rust SentencePiece `tokenizer.model` protobuf reader & greedy token decoder.
#[derive(Clone, Debug)]
pub struct SpmVocab {
    pieces: Vec<VocabPiece>,
}

impl SpmVocab {
    pub fn from_file(path: &Path) -> Result<Self> {
        let bytes = fs::read(path)
            .with_context(|| format!("read SentencePiece model {}", path.display()))?;
        Self::from_bytes(&bytes)
    }

    /// Parse `ModelProto` protobuf bytes directly (zero C++ `libsentencepiece` dependency).
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut pieces = Vec::new();
        let mut pos = 0usize;

        while pos < bytes.len() {
            let tag = read_varint(bytes, &mut pos).context("read ModelProto field tag")?;
            let field_num = tag >> 3;
            let wire_type = tag & 0x7;

            if field_num == 1 && wire_type == 2 {
                let len = read_varint(bytes, &mut pos)? as usize;
                anyhow::ensure!(
                    pos + len <= bytes.len(),
                    "truncated SentencePiece submessage"
                );
                let sub = &bytes[pos..pos + len];
                pos += len;
                pieces.push(parse_sentence_piece(sub)?);
            } else {
                skip_field(bytes, &mut pos, wire_type)?;
            }
        }

        anyhow::ensure!(!pieces.is_empty(), "SentencePiece vocabulary is empty");
        Ok(Self { pieces })
    }

    pub fn len(&self) -> usize {
        self.pieces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// Decode a sequence of SentencePiece token IDs into UTF-8 text.
    pub fn decode(&self, ids: &[i64]) -> String {
        let mut raw = String::new();
        for &id in ids {
            if id < 0 {
                continue;
            }
            let Some(piece) = self.pieces.get(id as usize) else {
                continue;
            };
            match piece.kind {
                PieceType::Control | PieceType::Unknown | PieceType::Unused => continue,
                PieceType::Byte => {
                    if let Some(hex_str) = piece
                        .text
                        .strip_prefix("<0x")
                        .and_then(|s| s.strip_suffix('>'))
                    {
                        if let Ok(byte) = u8::from_str_radix(hex_str, 16) {
                            raw.push(byte as char);
                        }
                    }
                }
                PieceType::Normal | PieceType::UserDefined => raw.push_str(&piece.text),
            }
        }
        raw.replace('\u{2581}', " ").trim().to_string()
    }
}

fn parse_sentence_piece(bytes: &[u8]) -> Result<VocabPiece> {
    let mut text = String::new();
    let mut kind = PieceType::Normal;
    let mut pos = 0usize;

    while pos < bytes.len() {
        let tag = read_varint(bytes, &mut pos).context("read SentencePiece tag")?;
        let field_num = tag >> 3;
        let wire_type = tag & 0x7;

        match (field_num, wire_type) {
            (1, 2) => {
                let len = read_varint(bytes, &mut pos)? as usize;
                anyhow::ensure!(pos + len <= bytes.len(), "truncated piece string");
                text = std::str::from_utf8(&bytes[pos..pos + len])
                    .context("invalid UTF-8 in SentencePiece token")?
                    .to_string();
                pos += len;
            }
            (3, 0) => {
                let v = read_varint(bytes, &mut pos)?;
                kind = match v {
                    1 => PieceType::Normal,
                    2 => PieceType::Unknown,
                    3 => PieceType::Control,
                    4 => PieceType::UserDefined,
                    5 => PieceType::Unused,
                    6 => PieceType::Byte,
                    _ => PieceType::Normal,
                };
            }
            _ => skip_field(bytes, &mut pos, wire_type)?,
        }
    }

    Ok(VocabPiece { text, kind })
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Result<u64> {
    let mut value = 0u64;
    let mut shift = 0u32;
    loop {
        anyhow::ensure!(*pos < bytes.len(), "unexpected EOF while reading varint");
        let b = bytes[*pos];
        *pos += 1;
        value |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
        anyhow::ensure!(shift < 70, "varint overflow");
    }
}

fn skip_field(bytes: &[u8], pos: &mut usize, wire_type: u64) -> Result<()> {
    match wire_type {
        0 => {
            let _ = read_varint(bytes, pos)?;
        }
        1 => {
            anyhow::ensure!(*pos + 8 <= bytes.len(), "truncated fixed64");
            *pos += 8;
        }
        2 => {
            let len = read_varint(bytes, pos)? as usize;
            anyhow::ensure!(
                *pos + len <= bytes.len(),
                "truncated length-delimited field"
            );
            *pos += len;
        }
        5 => {
            anyhow::ensure!(*pos + 4 <= bytes.len(), "truncated fixed32");
            *pos += 4;
        }
        other => anyhow::bail!("unsupported protobuf wire type {other}"),
    }
    Ok(())
}

/// GigaAM-v3 `e2e_rnnt` OpenVINO backend running on Intel Arc GPU.
pub struct GigaAmOpenVinoBackend {
    enc: openvino::CompiledModel,
    masked: bool,
    dec: openvino::CompiledModel,
    jnt: openvino::CompiledModel,
    vocab: SpmVocab,
    vad: Option<Arc<SileroVad>>,
    _cache: super::gpu_cache::Lease,
}

impl GigaAmOpenVinoBackend {
    /// Load exported FP16 OpenVINO IR (`encoder`, `decoder`, `joint`) and `tokenizer.model`.
    pub fn load(
        model_dir: &Path,
        cache_dir: &Path,
        vad: Option<Arc<SileroVad>>,
        runtime_paths: &OpenVinoRuntimePaths,
    ) -> Result<Self> {
        ensure_runtime_loaded(runtime_paths)?;
        let cache = super::gpu_cache::Lease::acquire(cache_dir, &ModelKind::GigaAmV3E2eRnnt)?;

        let vocab = SpmVocab::from_file(&model_dir.join("tokenizer.model"))?;
        let mut core = openvino::Core::new().context("openvino::Core::new")?;
        core.set_property(
            &openvino::DeviceType::GPU,
            &openvino::RwPropertyKey::CacheDir,
            &cache_dir.to_string_lossy(),
        )
        .context("set GPU CACHE_DIR")?;

        core.set_property(
            &openvino::DeviceType::GPU,
            &openvino::RwPropertyKey::CacheMode,
            "OPTIMIZE_SIZE",
        )
        .context("set GPU cache mode")?;
        let (enc_m, masked) =
            gigaam_ir::encoder(&mut core, model_dir).context("read GigaAM encoder")?;
        let dec_m = core
            .read_model_from_file(
                &model_dir.join("v3_e2e_rnnt_decoder.xml").to_string_lossy(),
                &model_dir.join("v3_e2e_rnnt_decoder.bin").to_string_lossy(),
            )
            .context("read gigaam decoder")?;
        let jnt_m = core
            .read_model_from_file(
                &model_dir.join("v3_e2e_rnnt_joint.xml").to_string_lossy(),
                &model_dir.join("v3_e2e_rnnt_joint.bin").to_string_lossy(),
            )
            .context("read gigaam joint")?;

        let enc = core
            .compile_model(&enc_m, openvino::DeviceType::GPU)
            .context("compile gigaam encoder on GPU")?;
        let dec = core
            .compile_model(&dec_m, openvino::DeviceType::GPU)
            .context("compile gigaam decoder on GPU")?;
        let jnt = core
            .compile_model(&jnt_m, openvino::DeviceType::GPU)
            .context("compile gigaam joint on GPU")?;

        Ok(Self {
            _cache: cache,
            enc,
            masked,
            dec,
            jnt,
            vocab,
            vad,
        })
    }

    fn decode_chunk(&self, pcm_16k: &[f32]) -> Result<String> {
        if pcm_16k.len() < WIN_LENGTH || compute_rms(pcm_16k) < MIN_RMS_SILENCE {
            return Ok(String::new());
        }

        let (feats, t_frames) = extract_log_mel_htk(pcm_16k);
        let width = if self.masked {
            anyhow::ensure!(
                t_frames <= gigaam_ir::MAX_FRAMES,
                "GigaAM input exceeds 25 seconds"
            );
            if t_frames <= 1280 {
                1280
            } else {
                gigaam_ir::MAX_FRAMES
            }
        } else {
            t_frames
        };
        let mut feat_tensor = openvino::Tensor::new(
            openvino::ElementType::F32,
            &openvino::Shape::new(&[1, N_MELS as i64, width as i64])?,
        )?;
        // Preserve the time stride of each mel bin in the expanded [1,64,T] tensor.
        let input = feat_tensor.get_data_mut::<f32>()?;
        for (src, dst) in feats
            .chunks_exact(t_frames)
            .zip(input.chunks_exact_mut(width))
        {
            dst[..t_frames].copy_from_slice(src);
            dst[t_frames..].fill(0.0);
        }

        let mut len_tensor =
            openvino::Tensor::new(openvino::ElementType::I64, &openvino::Shape::new(&[1])?)?;
        len_tensor.get_data_mut::<i64>()?[0] = t_frames as i64;

        let mut enc_req = self.enc.create_infer_request()?;
        enc_req.set_input_tensor_by_index(0, &feat_tensor)?;
        enc_req.set_input_tensor_by_index(1, &len_tensor)?;
        enc_req.infer().context("gigaam encoder infer")?;

        let enc_out_t = enc_req.get_output_tensor_by_index(0)?;
        let enc_len_t = enc_req.get_output_tensor_by_index(1)?;
        let enc_shape: Vec<i64> = enc_out_t.get_shape()?.get_dimensions().to_vec();
        anyhow::ensure!(
            enc_shape.len() == 3 && enc_shape[0] == 1 && enc_shape[1] == 768 && enc_shape[2] > 0,
            "unexpected GigaAM encoder output"
        );
        let d_model = enc_shape[1] as usize;
        let t_dim = enc_shape[2] as usize;
        let enc_out = enc_out_t.get_data::<f32>()?;
        // Critical Phase 0 finding: GigaAM-v3 IR outputs `encoded_len` as `i32` (not `i64`).
        let enc_len = (enc_len_t.get_data::<i32>()?[0].max(0) as usize).min(t_dim);

        let mut hyp = Vec::new();
        let mut h = vec![0.0f32; PRED_HIDDEN];
        let mut c = vec![0.0f32; PRED_HIDDEN];
        let mut h_new = vec![0.0f32; PRED_HIDDEN];
        let mut c_new = vec![0.0f32; PRED_HIDDEN];
        let mut last_label: i64 = BLANK_ID;
        let mut dec_dirty = true;

        let mut dec_req = self.dec.create_infer_request()?;
        let mut jnt_req = self.jnt.create_infer_request()?;
        let mut lbl_t =
            openvino::Tensor::new(openvino::ElementType::I64, &openvino::Shape::new(&[1, 1])?)?;
        let mut h_t = openvino::Tensor::new(
            openvino::ElementType::F32,
            &openvino::Shape::new(&[1, 1, PRED_HIDDEN as i64])?,
        )?;
        let mut c_t = openvino::Tensor::new(
            openvino::ElementType::F32,
            &openvino::Shape::new(&[1, 1, PRED_HIDDEN as i64])?,
        )?;
        let mut f_t = openvino::Tensor::new(
            openvino::ElementType::F32,
            &openvino::Shape::new(&[1, d_model as i64, 1])?,
        )?;
        let mut g_tr = openvino::Tensor::new(
            openvino::ElementType::F32,
            &openvino::Shape::new(&[1, PRED_HIDDEN as i64, 1])?,
        )?;

        for t in 0..enc_len {
            let f_buf = f_t.get_data_mut::<f32>()?;
            for d in 0..d_model {
                f_buf[d] = enc_out[d * t_dim + t];
            }

            for _ in 0..MAX_SYMBOLS_PER_STEP {
                if dec_dirty {
                    lbl_t.get_data_mut::<i64>()?[0] = last_label;
                    h_t.get_data_mut::<f32>()?.copy_from_slice(&h);
                    c_t.get_data_mut::<f32>()?.copy_from_slice(&c);
                    dec_req.set_input_tensor_by_index(0, &lbl_t)?;
                    dec_req.set_input_tensor_by_index(1, &h_t)?;
                    dec_req.set_input_tensor_by_index(2, &c_t)?;
                    dec_req.infer().context("gigaam decoder infer")?;

                    let g_out = dec_req.get_output_tensor_by_index(0)?;
                    g_tr.get_data_mut::<f32>()?
                        .copy_from_slice(g_out.get_data::<f32>()?);
                    h_new
                        .copy_from_slice(dec_req.get_output_tensor_by_index(1)?.get_data::<f32>()?);
                    c_new
                        .copy_from_slice(dec_req.get_output_tensor_by_index(2)?.get_data::<f32>()?);
                    dec_dirty = false;
                }

                jnt_req.set_input_tensor_by_index(0, &f_t)?;
                jnt_req.set_input_tensor_by_index(1, &g_tr)?;
                jnt_req.infer().context("gigaam joint infer")?;

                let logits_t = jnt_req.get_output_tensor_by_index(0)?;
                let logits = logits_t.get_data::<f32>()?;
                let (best_k, _) = logits
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .context("empty joint logits")?;
                let k = best_k as i64;
                if k == BLANK_ID {
                    break;
                }
                hyp.push(k);
                h.copy_from_slice(&h_new);
                c.copy_from_slice(&c_new);
                last_label = k;
                dec_dirty = true;
            }
        }

        Ok(self.vocab.decode(&hyp))
    }

    fn split_ranges(&self, pcm_16k: &[f32]) -> Vec<(usize, usize)> {
        let max_samples = (MAX_CHUNK_SEC * SAMPLE_RATE as f32) as usize;
        if pcm_16k.len() <= max_samples {
            return vec![(0, pcm_16k.len())];
        }
        if let Some(vad) = &self.vad {
            return vad.segment_long_audio(pcm_16k, MAX_CHUNK_SEC, DEFAULT_VAD_THRESHOLD);
        }
        // Fallback without Silero VAD: split at energy minimum in [16s, 24s].
        let mut ranges = Vec::new();
        let mut start = 0usize;
        let min_win = 16 * SAMPLE_RATE as usize;
        let max_win = 24 * SAMPLE_RATE as usize;
        while start < pcm_16k.len() {
            if pcm_16k.len() - start <= max_samples {
                ranges.push((start, pcm_16k.len()));
                break;
            }
            let end = energy_min_split(
                pcm_16k,
                start + min_win,
                (start + max_win).min(pcm_16k.len()),
            );
            ranges.push((start, end));
            start = end;
        }
        ranges
    }
}

impl AsrBackend for GigaAmOpenVinoBackend {
    fn kind(&self) -> ModelKind {
        ModelKind::GigaAmV3E2eRnnt
    }

    fn capabilities(&self) -> BackendCapabilities {
        capabilities_for(&self.kind())
    }

    fn supported_languages(&self) -> Vec<String> {
        vec!["ru".to_string()]
    }

    fn transcribe_batch(
        &mut self,
        pcm_16k: &[f32],
        _req: &TranscribeRequest,
    ) -> Result<TranscribeResult> {
        let duration_sec = pcm_16k.len() as f32 / SAMPLE_RATE as f32;
        if pcm_16k.is_empty() {
            return Ok(TranscribeResult {
                text: String::new(),
                detected_language: Some("ru".to_string()),
                duration_sec: 0.0,
                elapsed_sec: 0.0,
            });
        }

        let t0 = Instant::now();
        let ranges = self.split_ranges(pcm_16k);
        let mut parts = Vec::with_capacity(ranges.len());
        for (start, end) in ranges {
            let seg = self.decode_chunk(&pcm_16k[start..end])?;
            if !seg.is_empty() {
                parts.push(seg);
            }
        }

        Ok(TranscribeResult {
            text: parts.join(" "),
            detected_language: Some("ru".to_string()),
            duration_sec,
            elapsed_sec: t0.elapsed().as_secs_f32(),
        })
    }

    fn start_stream(&mut self, _req: &TranscribeRequest) -> Result<Box<dyn AsrStream + '_>> {
        let vad = self.vad.clone();
        let backend: &GigaAmOpenVinoBackend = self;
        Ok(Box::new(SlidingWindowStream::new(
            LiveWindowConfig::gigaam_default(),
            vad,
            move |pcm| backend.decode_chunk(pcm),
        )))
    }
}
