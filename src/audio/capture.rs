// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! PipeWire audio capture via `pw-record` and live input source discovery via `pactl`.

use super::SAMPLE_RATE;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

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
    #[serde(default)]
    properties: BTreeMap<String, serde_json::Value>,
}

fn clean_label(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "(null)" {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn prop_label(props: &BTreeMap<String, serde_json::Value>, key: &str) -> Option<String> {
    props
        .get(key)
        .and_then(|v| v.as_str())
        .and_then(clean_label)
}

fn resolve_source_description(source: &PactlSource) -> String {
    if let Some(desc) = source.description.as_deref().and_then(clean_label) {
        return desc;
    }
    if let Some(desc) = prop_label(&source.properties, "node.description") {
        return desc;
    }
    if let Some(desc) = prop_label(&source.properties, "device.description") {
        return desc;
    }
    let card = prop_label(&source.properties, "alsa.card_name");
    let nick = prop_label(&source.properties, "node.nick");
    match (card, nick) {
        (Some(c), Some(n)) if !c.eq_ignore_ascii_case(&n) => return format!("{c} — {n}"),
        (Some(c), _) => return c,
        (_, Some(n)) => return n,
        (None, None) => {}
    }
    if let Some(prod) = prop_label(&source.properties, "device.product.name") {
        return prod;
    }
    if let Some(alsa_name) = prop_label(&source.properties, "alsa.name") {
        return alsa_name;
    }
    source.name.clone()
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
            let description = resolve_source_description(&s);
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

/// Trait abstracting an active audio capture session so tests can inject deterministic PCM streams.
pub trait AudioCaptureHandle: Send {
    fn stop(self: Box<Self>) -> Vec<f32>;
    fn cancel(self: Box<Self>);
}

/// Live sessions deliver each sample once. Only Batch needs a recording to replay.
pub struct CaptureRequest<'a> {
    pub source: Option<&'a str>,
    pub retain_pcm: bool,
    pub interrupted: Box<dyn FnOnce() + Send>,
}

/// Active PipeWire capture session backed by `pw-record`.
pub struct PipeWireCapture {
    child: Option<Child>,
    reader: Option<JoinHandle<Vec<f32>>>,
    stopping: Arc<AtomicBool>,
}

impl AudioCaptureHandle for PipeWireCapture {
    fn stop(self: Box<Self>) -> Vec<f32> {
        (*self).stop()
    }

    fn cancel(self: Box<Self>) {
        (*self).cancel()
    }
}

impl PipeWireCapture {
    /// Capture mono 16 kHz PCM. The callback runs on the reader thread.
    pub fn start<F>(request: CaptureRequest<'_>, on_chunk: F) -> Result<Self>
    where
        F: FnMut(&[f32]) + Send + 'static,
    {
        let mut cmd = Command::new("pw-record");
        cmd.arg("--container=raw")
            .arg(format!("--rate={SAMPLE_RATE}"))
            .arg("--channels=1")
            .arg("--format=f32");
        if let Some(src) = request.source.filter(|s| !s.trim().is_empty()) {
            cmd.arg(format!("--target={src}"));
        }
        cmd.arg("-");
        Self::spawn_capture(cmd, request.retain_pcm, on_chunk, request.interrupted)
    }

    fn spawn_capture<F>(
        mut cmd: Command,
        retain: bool,
        mut on_chunk: F,
        interrupted: Box<dyn FnOnce() + Send>,
    ) -> Result<Self>
    where
        F: FnMut(&[f32]) + Send + 'static,
    {
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("failed to spawn pw-record (is pipewire-bin installed?)")?;
        let mut stdout = child.stdout.take().expect("piped pw-record stdout");
        let stopping = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stopping);
        let reader = thread::Builder::new()
            .name("arcvoice-pw-reader".to_string())
            .spawn(move || {
                let mut samples = Vec::new();
                let mut buf = [0u8; 4096];
                let mut chunk = [0.0; 1024];
                let mut pending = 0;
                let mut poll_fd = libc::pollfd {
                    fd: stdout.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let mut deadline = None;
                loop {
                    // Do not wait indefinitely for an inherited stdout pipe on shutdown.
                    if flag.load(Ordering::Acquire) {
                        let until = deadline
                            .get_or_insert_with(|| Instant::now() + Duration::from_millis(500));
                        if Instant::now() >= *until {
                            break;
                        }
                    }
                    // SAFETY: stdout remains open and poll_fd describes one descriptor.
                    let ready = unsafe { libc::poll(&mut poll_fd, 1, 100) };
                    if ready == 0 {
                        if deadline.is_some() {
                            break;
                        }
                        continue;
                    }
                    if ready < 0 {
                        if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                        {
                            continue;
                        }
                        break;
                    }
                    let n = match stdout.read(&mut buf[pending..]) {
                        Ok(0) => break,
                        Ok(n) => pending + n,
                        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    };
                    let values = &mut chunk[..n / 4];
                    for (dst, bytes) in values.iter_mut().zip(buf[..n].chunks_exact(4)) {
                        *dst = f32::from_le_bytes(bytes.try_into().unwrap());
                    }
                    pending = n % 4;
                    buf.copy_within(n - pending..n, 0);
                    if !values.is_empty() {
                        on_chunk(values);
                        if retain {
                            samples.extend_from_slice(values);
                        }
                    }
                }
                if !flag.load(Ordering::Acquire) {
                    interrupted();
                }
                samples
            })
            .map_err(|err| {
                let _ = child.kill();
                let _ = child.wait();
                err
            })
            .context("spawn pw-record reader thread")?;
        Ok(Self {
            child: Some(child),
            reader: Some(reader),
            stopping,
        })
    }

    fn shutdown(&mut self, graceful: bool) -> Vec<f32> {
        self.stopping.store(true, Ordering::Release);
        if let Some(mut child) = self.child.take() {
            if graceful {
                // SAFETY: this is our unreaped subprocess.
                unsafe {
                    libc::kill(child.id() as libc::pid_t, libc::SIGINT);
                }
                let until = Instant::now() + Duration::from_millis(400);
                while Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
                    thread::sleep(Duration::from_millis(5));
                }
            }
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        self.reader
            .take()
            .and_then(|r| r.join().ok())
            .unwrap_or_default()
    }

    /// Drain the last samples and return buffered PCM for Batch only.
    pub fn stop(mut self) -> Vec<f32> {
        self.shutdown(true)
    }

    /// Abort capture immediately and discard all buffered samples.
    pub fn cancel(mut self) {
        self.shutdown(false);
    }
}

impl Drop for PipeWireCapture {
    fn drop(&mut self) {
        self.shutdown(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn fixture(bytes: usize) -> Command {
        let mut cmd = Command::new("head");
        cmd.args(["-c", &bytes.to_string(), "/dev/zero"])
            .stdout(Stdio::piped());
        cmd
    }

    #[test]
    fn only_batch_retains_pcm_when_capturing_the_same_fixture() {
        let samples = 60 * SAMPLE_RATE as usize;
        for batch in [true, false] {
            let count = Arc::new(AtomicUsize::new(0));
            let reader_count = count.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            let cap = PipeWireCapture::spawn_capture(
                fixture(samples * 4 + 3),
                batch,
                move |pcm| {
                    reader_count.fetch_add(pcm.len(), Ordering::Relaxed);
                },
                Box::new(move || tx.send(()).unwrap()),
            )
            .unwrap();
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(count.load(Ordering::Relaxed), samples);
            assert_eq!(cap.stop().len(), if batch { samples } else { 0 });
        }
    }

    #[test]
    fn stop_reaps_an_unresponsive_recorder_without_reporting_a_disconnect() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "trap '' INT; printf 1234; exec sleep 15"]);
        let (tx, rx) = std::sync::mpsc::channel();
        let problem = Arc::new(AtomicBool::new(false));
        let writer = problem.clone();
        let cap = PipeWireCapture::spawn_capture(
            cmd,
            true,
            move |_| tx.send(()).unwrap(),
            Box::new(move || writer.store(true, Ordering::Release)),
        )
        .unwrap();
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let start = Instant::now();
        assert_eq!(cap.stop(), [f32::from_le_bytes(*b"1234")]);
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(!problem.load(Ordering::Acquire));
    }

    #[test]
    #[ignore = "accelerated 90-minute synthetic capture, measure RSS in an isolated test process"]
    fn long_live_capture_retains_no_pcm_and_rss_plateaus() {
        let samples = 90 * 60 * SAMPLE_RATE as usize;
        let (tx, rx) = std::sync::mpsc::channel();
        let mut total = 0;
        let mut next = 60 * SAMPLE_RATE as usize;
        let cap = PipeWireCapture::spawn_capture(
            fixture(samples * 4),
            false,
            move |pcm| {
                total += pcm.len();
                if total >= next {
                    let stat = std::fs::read_to_string("/proc/self/status").unwrap();
                    let line = stat
                        .lines()
                        .find(|line| line.starts_with("VmRSS:"))
                        .unwrap();
                    let rss: usize = line.split_whitespace().nth(1).unwrap().parse().unwrap();
                    tx.send((total, rss)).unwrap();
                    next += 60 * SAMPLE_RATE as usize;
                }
            },
            Box::new(|| {}),
        )
        .unwrap();
        let readings = rx.into_iter().collect::<Vec<_>>();
        let output = cap.stop();
        assert_eq!(output.capacity(), 0);
        assert_eq!(readings.len(), 90);
        assert_eq!(readings[89].0, samples);
        let max = readings.iter().map(|(_, rss)| *rss).max().unwrap();
        println!(
            "90 minutes, {samples} samples, first {} KiB, peak {max} KiB",
            readings[0].1
        );
        assert!(max < readings[0].1 + 4096);
    }
}
