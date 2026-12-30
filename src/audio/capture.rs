// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! PipeWire audio capture via `pw-record` and live input source discovery via `pactl`.

use super::SAMPLE_RATE;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

/// PipeWire / PulseAudio non-monitor microphone input source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioSource {
    pub name: String,
    pub description: String,
}

#[derive(Deserialize)]
struct PactlSource {
    name: String,
    #[serde(default)]
    description: Option<String>,
}

/// Enumerate available microphone sources via `pactl -f json list sources`, excluding `.monitor` devices.
pub fn list_sources() -> Result<Vec<AudioSource>> {
    let output = Command::new("pactl")
        .args(["-f", "json", "list", "sources"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .context("failed to execute pactl (is pipewire-pulse / pulseaudio-utils installed?)")?;

    if !output.status.success() {
        anyhow::bail!("pactl exited with status {}", output.status);
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    parse_pactl_sources_json(&raw)
}

/// Parse JSON output from `pactl -f json list sources` (separated for unit testing).
pub fn parse_pactl_sources_json(json: &str) -> Result<Vec<AudioSource>> {
    let parsed: Vec<PactlSource> = serde_json::from_str(json).context("parse pactl JSON")?;
    let sources = parsed
        .into_iter()
        .filter(|s| !s.name.ends_with(".monitor"))
        .map(|s| {
            let description = s
                .description
                .filter(|d| {
                    let t = d.trim();
                    !t.is_empty() && t != "(null)"
                })
                .unwrap_or_else(|| s.name.clone());
            AudioSource {
                name: s.name,
                description,
            }
        })
        .collect();
    Ok(sources)
}

/// Compute root-mean-square energy of PCM samples in `[-1.0, 1.0]`.
pub fn compute_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (sum_sq / samples.len() as f64).sqrt() as f32
}

/// Active PipeWire capture session backed by `pw-record`.
pub struct PipeWireCapture {
    child: Option<Child>,
    reader: Option<JoinHandle<()>>,
    samples: Arc<Mutex<Vec<f32>>>,
}

impl PipeWireCapture {
    /// Start capturing mono 16 kHz `f32` PCM from PipeWire.
    ///
    /// `on_chunk` is invoked on the reader thread for each decoded PCM slice (e.g., RMS metering, VAD, streaming).
    pub fn start<F>(target_source: Option<&str>, mut on_chunk: F) -> Result<Self>
    where
        F: FnMut(&[f32]) + Send + 'static,
    {
        let mut cmd = Command::new("pw-record");
        cmd.arg("--container=raw")
            .arg(format!("--rate={SAMPLE_RATE}"))
            .arg("--channels=1")
            .arg("--format=f32");
        if let Some(src) = target_source.filter(|s| !s.trim().is_empty()) {
            cmd.arg(format!("--target={src}"));
        }
        cmd.arg("-")
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        let mut child = cmd
            .spawn()
            .context("failed to spawn pw-record (is pipewire-bin installed?)")?;
        let mut stdout = child.stdout.take().context("missing pw-record stdout pipe")?;

        let samples = Arc::new(Mutex::new(Vec::<f32>::new()));
        let samples_thr = Arc::clone(&samples);

        let reader = thread::Builder::new()
            .name("arcvoice-pw-reader".to_string())
            .spawn(move || {
                let mut buf = [0u8; 4096];
                let mut leftover = Vec::<u8>::with_capacity(4);
                let mut chunk_f32 = Vec::<f32>::with_capacity(1024);

                loop {
                    match stdout.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let bytes = if leftover.is_empty() {
                                &buf[..n]
                            } else {
                                leftover.extend_from_slice(&buf[..n]);
                                leftover.as_slice()
                            };

                            let usable = bytes.len() - (bytes.len() % 4);
                            chunk_f32.clear();
                            for frame in bytes[..usable].chunks_exact(4) {
                                chunk_f32.push(f32::from_le_bytes([
                                    frame[0], frame[1], frame[2], frame[3],
                                ]));
                            }

                            let rem = bytes[usable..].to_vec();
                            if !leftover.is_empty() {
                                leftover.clear();
                            }
                            leftover.extend_from_slice(&rem);

                            if !chunk_f32.is_empty() {
                                on_chunk(&chunk_f32);
                                if let Ok(mut guard) = samples_thr.lock() {
                                    guard.extend_from_slice(&chunk_f32);
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
            })
            .context("spawn pw-record reader thread")?;

        Ok(Self {
            child: Some(child),
            reader: Some(reader),
            samples,
        })
    }

    /// Gracefully stop capture via `SIGINT`, wait for remaining samples, and return buffered PCM.
    pub fn stop(mut self) -> Vec<f32> {
        if let Some(mut child) = self.child.take() {
            // SAFETY: child.id() is a live subprocess spawned by this struct.
            unsafe {
                libc::kill(child.id() as libc::pid_t, libc::SIGINT);
            }
            let _ = child.wait();
        }
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
        let mut guard = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    }

    /// Abort capture immediately and discard all buffered samples.
    pub fn cancel(mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
        if let Ok(mut guard) = self.samples.lock() {
            guard.clear();
        }
    }
}

impl Drop for PipeWireCapture {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
    }
}
