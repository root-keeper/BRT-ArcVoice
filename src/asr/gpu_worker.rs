// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Isolated OpenVINO GPU worker subprocess (`arc-voice --gpu-worker`).
//!
//! Dropping the child releases its process-owned GPU allocations. Other
//! applications and the driver can retain independent device allocations.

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
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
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
    let count = u32::try_from(pcm.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "PCM request too large"))?;
    write_u32(w, count)?;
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
    if len > 16 * 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized worker message",
        ));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn read_pcm(r: &mut impl Read) -> io::Result<Vec<f32>> {
    let count = read_u32(r)? as usize;
    let mut pcm = Vec::with_capacity(count.min(16_000 * 60));
    let mut raw = [0u8; 65536];
    while pcm.len() < count {
        let n = (count - pcm.len()).min(raw.len() / 4) * 4;
        r.read_exact(&mut raw[..n])?;
        pcm.extend(
            raw[..n]
                .chunks_exact(4)
                .map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]])),
        );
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
    anyhow::ensure!(count <= 4096, "too many GPU stream events");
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

/// The launch spec is retained independently of the connection. A failed
/// restart leaves no child or stale file descriptors behind.
pub struct GpuWorkerBackend {
    kind: ModelKind,
    command: Command,
    connection: Option<WorkerConnection>,
}

struct WorkerConnection {
    child: Child,
    input: BufWriter<UnixStream>,
    output: BufReader<UnixStream>,
}

impl WorkerConnection {
    fn open(command: &mut Command) -> Result<Self> {
        // A private socket pair supports timeouts on both directions. The
        // worker continues to use the same stdin/stdout protocol as the CLI.
        let (local, remote) = UnixStream::pair()?;
        local.set_read_timeout(Some(Duration::from_secs(180)))?;
        local.set_write_timeout(Some(Duration::from_secs(30)))?;
        let input = BufWriter::new(local.try_clone()?);
        let output = BufReader::new(local);
        command
            .stdin(OwnedFd::from(remote.try_clone()?))
            .stdout(OwnedFd::from(remote));
        let result = command.spawn();
        // Command owns its stdio configuration even after spawn. Keeping it
        // alive would mask EOF from an unexpectedly terminated worker.
        command.stdin(Stdio::null()).stdout(Stdio::null());
        let child = result.context("spawn GPU worker")?;
        let mut connection = Self {
            child,
            input,
            output,
        };
        connection.status().context("GPU worker initialization")?;
        log::info!("GPU worker ready, PID {}", connection.child.id());
        Ok(connection)
    }

    fn status(&mut self) -> Result<()> {
        self.input.flush()?;
        match read_u8(&mut self.output)? {
            STATUS_OK => Ok(()),
            STATUS_ERR => anyhow::bail!("GPU worker: {}", read_str(&mut self.output)?),
            _ => Err(
                io::Error::new(io::ErrorKind::InvalidData, "invalid GPU worker response").into(),
            ),
        }
    }

    fn batch(&mut self, pcm: &[f32], req: &TranscribeRequest) -> Result<TranscribeResult> {
        write_u8(&mut self.input, OP_TRANSCRIBE_BATCH)?;
        write_str(&mut self.input, &lang_to_token(&req.language))?;
        write_pcm(&mut self.input, pcm)?;
        self.status()?;
        let text = read_str(&mut self.output)?;
        let lang = read_str(&mut self.output)?;
        Ok(TranscribeResult {
            text,
            detected_language: (!lang.is_empty()).then_some(lang),
            duration_sec: read_f32(&mut self.output)?,
            elapsed_sec: read_f32(&mut self.output)?,
        })
    }

    fn stream(&mut self, chunk: Option<&[f32]>) -> Result<Vec<StreamEvent>> {
        if let Some(pcm) = chunk {
            write_u8(&mut self.input, OP_PUSH_STREAM)?;
            write_pcm(&mut self.input, pcm)?;
        } else {
            write_u8(&mut self.input, OP_FINISH_STREAM)?;
        }
        self.input.flush()?;
        read_events(&mut self.output)
    }
}

impl Drop for WorkerConnection {
    fn drop(&mut self) {
        let _ = self
            .input
            .get_mut()
            .set_write_timeout(Some(Duration::from_millis(100)));
        let _ = write_u8(&mut self.input, OP_SHUTDOWN);
        let _ = self.input.flush();
        let _ = self.input.get_ref().shutdown(std::net::Shutdown::Both);
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => thread::sleep(Duration::from_millis(15)),
                Err(_) => break,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl GpuWorkerBackend {
    pub fn spawn(
        exe: &Path,
        kind: ModelKind,
        model_dir: &Path,
        cache_dir: &Path,
        runtime_dir: &Path,
        vad_path: Option<&Path>,
    ) -> Result<Self> {
        let mut command = Command::new(exe);
        command
            .args(["--gpu-worker", &kind.id(), "--model-dir"])
            .arg(model_dir)
            .arg("--cache-dir")
            .arg(cache_dir)
            .arg("--runtime-dir")
            .arg(runtime_dir)
            .stderr(Stdio::inherit());
        if let Some(path) = vad_path.filter(|p| p.is_file()) {
            command.arg("--vad-path").arg(path);
        }
        let connection = Some(WorkerConnection::open(&mut command)?);
        Ok(Self {
            kind,
            command,
            connection,
        })
    }

    pub fn child_pid(&self) -> Option<u32> {
        self.connection.as_ref().map(|c| c.child.id())
    }

    pub fn is_alive(&mut self) -> bool {
        let Some(connection) = &mut self.connection else {
            return false;
        };
        if matches!(connection.child.try_wait(), Ok(None)) {
            return true;
        }
        log::warn!(
            "GPU worker exited unexpectedly, PID {}",
            connection.child.id()
        );
        self.connection = None;
        false
    }

    /// Replay only before producing any externally visible result. Inference
    /// errors are distinct from transport errors and must not trigger a restart.
    fn request<T>(
        &mut self,
        mut send: impl FnMut(&mut WorkerConnection) -> Result<T>,
    ) -> Result<T> {
        if self.is_alive() {
            let result = send(self.connection.as_mut().context("missing GPU connection")?);
            if !result.as_ref().is_err_and(|e| e.is::<io::Error>()) {
                return result;
            }
        }
        self.connection = None;
        log::warn!(
            "GPU worker disconnected for {}, restarting once",
            self.kind.id()
        );
        let mut connection =
            WorkerConnection::open(&mut self.command).context("GPU worker restart failed")?;
        let result = send(&mut connection);
        if !result.as_ref().is_err_and(|e| e.is::<io::Error>()) {
            self.connection = Some(connection);
        }
        result.context("GPU worker retry failed")
    }
}

impl AsrBackend for GpuWorkerBackend {
    fn kind(&self) -> ModelKind {
        self.kind.clone()
    }
    fn capabilities(&self) -> BackendCapabilities {
        capabilities_for(&self.kind)
    }
    fn is_loaded(&mut self) -> bool {
        self.is_alive()
    }
    fn supported_languages(&self) -> Vec<String> {
        match self.kind {
            ModelKind::GigaAmV3E2eRnnt => vec!["ru".to_owned()],
            _ => Vec::new(),
        }
    }
    fn transcribe_batch(
        &mut self,
        pcm: &[f32],
        req: &TranscribeRequest,
    ) -> Result<TranscribeResult> {
        self.request(|c| c.batch(pcm, req))
    }
    fn start_stream(&mut self, req: &TranscribeRequest) -> Result<Box<dyn AsrStream + '_>> {
        if self.kind == ModelKind::WhisperLargeV3 {
            anyhow::bail!("model whisper-v3 does not support live streaming (Batch only)");
        }
        self.request(|c| {
            write_u8(&mut c.input, OP_START_STREAM)?;
            write_str(&mut c.input, &lang_to_token(&req.language))?;
            c.status()
        })?;
        Ok(Box::new(GpuWorkerStream {
            backend: self,
            finished: false,
        }))
    }
}

struct GpuWorkerStream<'a> {
    backend: &'a mut GpuWorkerBackend,
    finished: bool,
}

impl GpuWorkerStream<'_> {
    fn exchange(&mut self, pcm: Option<&[f32]>) -> Result<Vec<StreamEvent>> {
        if self.finished {
            return Ok(Vec::new());
        }
        let result = self
            .backend
            .connection
            .as_mut()
            .context("GPU stream disconnected")?
            .stream(pcm);
        self.finished = pcm.is_none() || result.is_err();
        if result.is_err() {
            // The caller may already have pasted commits. Never replay a
            // partially delivered utterance on a new worker.
            self.backend.connection = None;
        }
        result
    }
}

impl AsrStream for GpuWorkerStream<'_> {
    fn push(&mut self, pcm: &[f32]) -> Result<Vec<StreamEvent>> {
        if pcm.is_empty() {
            return Ok(Vec::new());
        }
        self.exchange(Some(pcm))
    }
    fn finish(&mut self) -> Result<Vec<StreamEvent>> {
        self.exchange(None)
    }
}

impl Drop for GpuWorkerStream<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.finish();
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
        let proto_fd = libc::fcntl(1, libc::F_DUPFD_CLOEXEC, 3);
        if proto_fd < 0 {
            anyhow::bail!("duplicating stdout failed for gpu-worker protocol pipe");
        }
        if libc::dup2(2, 1) < 0 {
            libc::close(proto_fd);
            anyhow::bail!("dup2(2, 1) failed for gpu-worker stdout redirect");
        }
        BufWriter::new(File::from_raw_fd(proto_fd))
    };

    let init_res: Result<Box<dyn AsrBackend>> = (|| {
        let xdg = XdgPaths::discover();
        let kind = ModelKind::from_id(model_id)?;
        let model_dir = crate::model_paths::validate_model_dir(&kind, model_dir)
            .context("Invalid --model-dir")?;
        let runtime = discover_runtime(runtime_dir, &xdg).context("OpenVINO runtime not found")?;
        let vad = vad_path
            .filter(|p| p.is_file() && !crate::store::is_staging_path(p))
            .and_then(|p| SileroVad::from_file(p).ok().map(Arc::new));

        match kind {
            ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3 => {
                let backend = WhisperOpenVinoBackend::load(kind, &model_dir, cache_dir, &runtime)?
                    .with_vad(vad);
                Ok(Box::new(backend) as Box<dyn AsrBackend>)
            }
            ModelKind::GigaAmV3E2eRnnt => {
                let backend = GigaAmOpenVinoBackend::load(&model_dir, cache_dir, vad, &runtime)?;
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
