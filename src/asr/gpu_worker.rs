// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Isolated OpenVINO GPU worker subprocess (`arc-voice --gpu-worker`).
//!
//! Running OpenVINO GPU backends in a dedicated child process guarantees that dropping
//! [`GpuWorkerBackend`] reclaims **100% of GPU VRAM (`0.0 MiB`)** when the OS reaps the
//! process—avoiding OpenVINO GenAI / Intel compute-runtime retaining ~1 GiB inside the
//! main UI process after `ov_genai_whisper_pipeline_free()`.

use super::gigaam_backend::GigaAmOpenVinoBackend;
use super::openvino_rt::discover_runtime;
use super::whisper_backend::WhisperOpenVinoBackend;
use super::{
    AsrBackend, AsrStream, BackendCapabilities, ModelKind, StreamEvent, TranscribeRequest,
    TranscribeResult, capabilities_for,
};
use crate::audio::vad::SileroVad;
use crate::config::{LanguageChoice, XdgPaths};
use anyhow::{Context, Result};
use std::env;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::os::unix::io::FromRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const OP_TRANSCRIBE_BATCH: u8 = 1;
const OP_START_STREAM: u8 = 2;
const OP_PUSH_STREAM: u8 = 3;
const OP_FINISH_STREAM: u8 = 4;
const OP_SHUTDOWN: u8 = 5;

const STATUS_OK: u8 = 0;
const STATUS_ERR: u8 = 1;

const EV_PARTIAL: u8 = 0;
const EV_COMMIT: u8 = 1;

const SHUTDOWN_GRACE: Duration = Duration::from_millis(500);

/// Resolve the `arc-voice` binary used to spawn `--gpu-worker` subprocesses.
///
/// Checks `ARCVOICE_WORKER_EXE` first (used by integration/hardware tests), then
/// `std::env::current_exe()` when running the actual `arc-voice` binary.
pub fn resolve_worker_exe() -> Option<PathBuf> {
    if let Some(p) = env::var_os("ARCVOICE_WORKER_EXE") {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    let exe = env::current_exe().ok()?;
    let is_arc_voice = exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "arc-voice");
    is_arc_voice.then_some(exe)
}

fn write_u8(w: &mut impl Write, v: u8) -> io::Result<()> {
    w.write_all(&[v])
}

fn write_u32(w: &mut impl Write, v: u32) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

fn write_f32(w: &mut impl Write, v: f32) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

fn write_str(w: &mut impl Write, s: &str) -> io::Result<()> {
    let bytes = s.as_bytes();
    write_u32(w, bytes.len() as u32)?;
    w.write_all(bytes)
}

fn write_pcm(w: &mut impl Write, pcm: &[f32]) -> io::Result<()> {
    write_u32(w, pcm.len() as u32)?;
    let byte_slice =
        // SAFETY: `f32` has no invalid bit patterns and we read exactly `pcm.len() * 4` bytes.
        unsafe { std::slice::from_raw_parts(pcm.as_ptr().cast::<u8>(), std::mem::size_of_val(pcm)) };
    w.write_all(byte_slice)
}

fn read_u8(r: &mut impl Read) -> io::Result<u8> {
    let mut buf = [0u8; 1];
    r.read_exact(&mut buf)?;
    Ok(buf[0])
}

fn read_u32(r: &mut impl Read) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_f32(r: &mut impl Read) -> io::Result<f32> {
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf)?;
    Ok(f32::from_le_bytes(buf))
}

fn read_str(r: &mut impl Read) -> io::Result<String> {
    let len = read_u32(r)? as usize;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn read_pcm(r: &mut impl Read) -> io::Result<Vec<f32>> {
    let count = read_u32(r)? as usize;
    let mut raw = vec![0u8; count.saturating_mul(4)];
    r.read_exact(&mut raw)?;
    let mut pcm = Vec::with_capacity(count);
    for chunk in raw.chunks_exact(4) {
        pcm.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(pcm)
}

fn lang_to_token(lang: &LanguageChoice) -> String {
    match lang {
        LanguageChoice::Auto => "auto".to_string(),
        LanguageChoice::Russian => "ru".to_string(),
        LanguageChoice::English => "en".to_string(),
        LanguageChoice::Code(c) => c.trim().to_string(),
    }
}

fn send_err(w: &mut impl Write, msg: &str) -> io::Result<()> {
    write_u8(w, STATUS_ERR)?;
    write_str(w, msg)?;
    w.flush()
}

fn send_events(w: &mut impl Write, events: &[StreamEvent]) -> io::Result<()> {
    write_u8(w, STATUS_OK)?;
    write_u32(w, events.len() as u32)?;
    for ev in events {
        match ev {
            StreamEvent::Partial(t) => {
                write_u8(w, EV_PARTIAL)?;
                write_str(w, t)?;
            }
            StreamEvent::Commit(t) => {
                write_u8(w, EV_COMMIT)?;
                write_str(w, t)?;
            }
        }
    }
    w.flush()
}

fn read_events(r: &mut impl Read) -> Result<Vec<StreamEvent>> {
    let status = read_u8(r).context("read gpu-worker stream status")?;
    if status != STATUS_OK {
        let msg = read_str(r).unwrap_or_else(|_| "unknown gpu-worker error".to_string());
        anyhow::bail!("gpu-worker stream error: {msg}");
    }
    let count = read_u32(r)? as usize;
    let mut events = Vec::with_capacity(count);
    for _ in 0..count {
        let kind = read_u8(r)?;
        let text = read_str(r)?;
        match kind {
            EV_PARTIAL => events.push(StreamEvent::Partial(text)),
            EV_COMMIT => events.push(StreamEvent::Commit(text)),
            other => anyhow::bail!("unknown gpu-worker stream event kind {other}"),
        }
    }
    Ok(events)
}

/// Parent-side proxy backend communicating with an isolated `arc-voice --gpu-worker` process.
pub struct GpuWorkerBackend {
    kind: ModelKind,
    child: Option<Child>,
    stdin: Option<BufWriter<ChildStdin>>,
    stdout: Option<BufReader<ChildStdout>>,
    supported_langs: Vec<String>,
}

impl GpuWorkerBackend {
    /// Spawn an isolated `--gpu-worker` subprocess and wait for model load handshake.
    pub fn spawn(
        exe: &Path,
        kind: ModelKind,
        model_dir: &Path,
        cache_dir: &Path,
        runtime_dir: &Path,
        vad_path: Option<&Path>,
    ) -> Result<Self> {
        let mut cmd = Command::new(exe);
        cmd.args(["--gpu-worker", &kind.id(), "--model-dir"])
            .arg(model_dir)
            .arg("--cache-dir")
            .arg(cache_dir)
            .arg("--runtime-dir")
            .arg(runtime_dir);
        if let Some(vad) = vad_path.filter(|p| p.is_file()) {
            cmd.arg("--vad-path").arg(vad);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());

        let mut child = cmd
            .spawn()
            .with_context(|| format!("spawn gpu-worker {}", exe.display()))?;
        let stdin = BufWriter::new(child.stdin.take().context("missing gpu-worker stdin")?);
        let mut stdout =
            BufReader::new(child.stdout.take().context("missing gpu-worker stdout")?);

        // Wait for startup handshake (model loaded onto GPU).
        let status = match read_u8(&mut stdout) {
            Ok(st) => st,
            Err(err) => {
                let _ = child.kill();
                let exit = child.wait().ok();
                anyhow::bail!(
                    "gpu-worker ({}) exited before ready handshake ({exit:?}): {err}",
                    kind.id()
                );
            }
        };
        if status != STATUS_OK {
            let msg = read_str(&mut stdout).unwrap_or_else(|_| "worker init failed".to_string());
            let _ = child.wait();
            anyhow::bail!("gpu-worker ({}) failed to load: {msg}", kind.id());
        }

        let supported_langs = match &kind {
            ModelKind::GigaAmV3E2eRnnt => vec!["ru".to_string()],
            _ => Vec::new(),
        };

        Ok(Self {
            kind,
            child: Some(child),
            stdin: Some(stdin),
            stdout: Some(stdout),
            supported_langs,
        })
    }

    /// Return the OS PID of the active worker process (if still running).
    pub fn child_pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    fn shutdown(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = write_u8(&mut stdin, OP_SHUTDOWN);
            let _ = stdin.flush();
            drop(stdin);
        }
        self.stdout.take();

        if let Some(mut child) = self.child.take() {
            let dl = Instant::now() + SHUTDOWN_GRACE;
            while Instant::now() < dl {
                match child.try_wait() {
                    Ok(Some(_)) => return,
                    Ok(None) => thread::sleep(Duration::from_millis(15)),
                    Err(_) => break,
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for GpuWorkerBackend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl AsrBackend for GpuWorkerBackend {
    fn kind(&self) -> ModelKind {
        self.kind.clone()
    }

    fn capabilities(&self) -> BackendCapabilities {
        capabilities_for(&self.kind)
    }

    fn supported_languages(&self) -> Vec<String> {
        self.supported_langs.clone()
    }

    fn transcribe_batch(
        &mut self,
        pcm_16k: &[f32],
        req: &TranscribeRequest,
    ) -> Result<TranscribeResult> {
        let stdin = self.stdin.as_mut().context("gpu-worker stdin closed")?;
        let stdout = self.stdout.as_mut().context("gpu-worker stdout closed")?;

        write_u8(stdin, OP_TRANSCRIBE_BATCH)?;
        write_str(stdin, &lang_to_token(&req.language))?;
        write_pcm(stdin, pcm_16k)?;
        stdin.flush()?;

        let status = read_u8(stdout).context("read gpu-worker batch status")?;
        if status != STATUS_OK {
            let msg = read_str(stdout).unwrap_or_else(|_| "unknown worker error".to_string());
            anyhow::bail!("gpu-worker batch failed: {msg}");
        }
        let text = read_str(stdout)?;
        let det = read_str(stdout)?;
        let duration_sec = read_f32(stdout)?;
        let elapsed_sec = read_f32(stdout)?;
        Ok(TranscribeResult {
            text,
            detected_language: (!det.is_empty()).then_some(det),
            duration_sec,
            elapsed_sec,
        })
    }

    fn start_stream(&mut self, req: &TranscribeRequest) -> Result<Box<dyn AsrStream + '_>> {
        if self.kind == ModelKind::WhisperLargeV3 {
            anyhow::bail!("model whisper-v3 does not support live streaming (Batch only)");
        }
        let stdin = self.stdin.as_mut().context("gpu-worker stdin closed")?;
        let stdout = self.stdout.as_mut().context("gpu-worker stdout closed")?;

        write_u8(stdin, OP_START_STREAM)?;
        write_str(stdin, &lang_to_token(&req.language))?;
        stdin.flush()?;

        let status = read_u8(stdout).context("read gpu-worker start_stream status")?;
        if status != STATUS_OK {
            let msg = read_str(stdout).unwrap_or_else(|_| "unknown worker error".to_string());
            anyhow::bail!("gpu-worker start_stream failed: {msg}");
        }

        Ok(Box::new(GpuWorkerStream {
            stdin,
            stdout,
            finished: false,
        }))
    }
}

struct GpuWorkerStream<'a> {
    stdin: &'a mut BufWriter<ChildStdin>,
    stdout: &'a mut BufReader<ChildStdout>,
    finished: bool,
}

impl AsrStream for GpuWorkerStream<'_> {
    fn push(&mut self, pcm_16k: &[f32]) -> Result<Vec<StreamEvent>> {
        if self.finished || pcm_16k.is_empty() {
            return Ok(Vec::new());
        }
        write_u8(self.stdin, OP_PUSH_STREAM)?;
        write_pcm(self.stdin, pcm_16k)?;
        self.stdin.flush()?;
        read_events(self.stdout)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>> {
        if self.finished {
            return Ok(Vec::new());
        }
        self.finished = true;
        write_u8(self.stdin, OP_FINISH_STREAM)?;
        self.stdin.flush()?;
        read_events(self.stdout)
    }
}

impl Drop for GpuWorkerStream<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.finished = true;
            // Send OP_FINISH_STREAM so the worker leaves its stream loop cleanly on cancel.
            if write_u8(self.stdin, OP_FINISH_STREAM).is_ok() && self.stdin.flush().is_ok() {
                let _ = read_events(self.stdout);
            }
        }
    }
}

/// Entry point executed inside the isolated `arc-voice --gpu-worker` child process.
pub fn run_gpu_worker_main(
    model_id: &str,
    model_dir: &Path,
    cache_dir: &Path,
    runtime_dir: Option<&Path>,
    vad_path: Option<&Path>,
) -> Result<()> {
    // Duplicate FD 1 (binary protocol pipe) and redirect FD 1 -> FD 2 (stderr) BEFORE loading
    // OpenVINO so stray C/C++ stdout prints from drivers can never corrupt protocol framing.
    // SAFETY: FD 1 and FD 2 are valid standard descriptors at process startup.
    let mut proto_out = unsafe {
        let proto_fd = libc::dup(1);
        if proto_fd < 0 {
            anyhow::bail!("dup(1) failed for gpu-worker protocol pipe");
        }
        if libc::dup2(2, 1) < 0 {
            libc::close(proto_fd);
            anyhow::bail!("dup2(2, 1) failed for gpu-worker stdout redirect");
        }
        BufWriter::new(File::from_raw_fd(proto_fd))
    };

    let init_res: Result<Box<dyn AsrBackend>> = (|| {
        let xdg = XdgPaths::discover();
        let runtime = discover_runtime(runtime_dir, &xdg)
            .context("OpenVINO runtime not found")?;
        let kind = ModelKind::from_id(model_id)?;
        let vad = vad_path
            .filter(|p| p.is_file())
            .and_then(|p| SileroVad::from_file(p).ok().map(Arc::new));

        match kind {
            ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3 => {
                let backend =
                    WhisperOpenVinoBackend::load(kind, model_dir, cache_dir, &runtime)?
                        .with_vad(vad);
                Ok(Box::new(backend) as Box<dyn AsrBackend>)
            }
            ModelKind::GigaAmV3E2eRnnt => {
                let backend = GigaAmOpenVinoBackend::load(model_dir, cache_dir, vad, &runtime)?;
                Ok(Box::new(backend) as Box<dyn AsrBackend>)
            }
            ModelKind::TinyAsr { .. } => {
                anyhow::bail!("TinyASR runs on CPU and does not use --gpu-worker")
            }
        }
    })();

    let mut backend = match init_res {
        Ok(b) => {
            write_u8(&mut proto_out, STATUS_OK)?;
            proto_out.flush()?;
            b
        }
        Err(err) => {
            let _ = send_err(&mut proto_out, &format!("{err:#}"));
            return Err(err);
        }
    };

    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());

    loop {
        let op = match read_u8(&mut reader) {
            Ok(op) => op,
            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(err) => return Err(err.into()),
        };

        match op {
            OP_SHUTDOWN => break,
            OP_TRANSCRIBE_BATCH => {
                let lang = read_str(&mut reader)?;
                let pcm = read_pcm(&mut reader)?;
                let req = TranscribeRequest {
                    language: LanguageChoice::from_token(&lang),
                    context_phrases: Vec::new(),
                };
                match backend.transcribe_batch(&pcm, &req) {
                    Ok(res) => {
                        write_u8(&mut proto_out, STATUS_OK)?;
                        write_str(&mut proto_out, &res.text)?;
                        write_str(
                            &mut proto_out,
                            res.detected_language.as_deref().unwrap_or(""),
                        )?;
                        write_f32(&mut proto_out, res.duration_sec)?;
                        write_f32(&mut proto_out, res.elapsed_sec)?;
                        proto_out.flush()?;
                    }
                    Err(err) => {
                        send_err(&mut proto_out, &format!("{err:#}"))?;
                    }
                }
            }
            OP_START_STREAM => {
                let lang = read_str(&mut reader)?;
                let req = TranscribeRequest {
                    language: LanguageChoice::from_token(&lang),
                    context_phrases: Vec::new(),
                };
                let mut stream = match backend.start_stream(&req) {
                    Ok(s) => {
                        write_u8(&mut proto_out, STATUS_OK)?;
                        proto_out.flush()?;
                        s
                    }
                    Err(err) => {
                        send_err(&mut proto_out, &format!("{err:#}"))?;
                        continue;
                    }
                };

                let mut should_exit = false;
                loop {
                    let sub_op = match read_u8(&mut reader) {
                        Ok(v) => v,
                        Err(_) => {
                            should_exit = true;
                            break;
                        }
                    };
                    match sub_op {
                        OP_PUSH_STREAM => {
                            let pcm = read_pcm(&mut reader)?;
                            match stream.push(&pcm) {
                                Ok(evs) => send_events(&mut proto_out, &evs)?,
                                Err(err) => send_err(&mut proto_out, &format!("{err:#}"))?,
                            }
                        }
                        OP_FINISH_STREAM => {
                            match stream.finish() {
                                Ok(evs) => send_events(&mut proto_out, &evs)?,
                                Err(err) => send_err(&mut proto_out, &format!("{err:#}"))?,
                            }
                            break;
                        }
                        OP_SHUTDOWN => {
                            should_exit = true;
                            break;
                        }
                        other => {
                            send_err(
                                &mut proto_out,
                                &format!("unexpected op {other} during active stream"),
                            )?;
                            break;
                        }
                    }
                }
                drop(stream);
                if should_exit {
                    break;
                }
            }
            other => {
                send_err(&mut proto_out, &format!("unknown gpu-worker op {other}"))?;
            }
        }
    }

    Ok(())
}
