// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Single-instance flock and per-user Unix domain socket IPC.

use anyhow::{Context, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Commands accepted over the ArcVoice control socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcCommand {
    Toggle,
    Start,
    Stop,
    Cancel,
    Show,
    Status,
    Quit,
}

impl IpcCommand {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Cancel => "cancel",
            Self::Show => "show",
            Self::Status => "status",
            Self::Quit => "quit",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "toggle" => Some(Self::Toggle),
            "start" => Some(Self::Start),
            "stop" => Some(Self::Stop),
            "cancel" => Some(Self::Cancel),
            "show" => Some(Self::Show),
            "status" => Some(Self::Status),
            "quit" => Some(Self::Quit),
            _ => None,
        }
    }
}

/// Exclusive non-blocking flock guard ensuring a single ArcVoice instance per user.
pub struct SingleInstanceLock {
    _file: File,
    path: PathBuf,
}

impl SingleInstanceLock {
    /// Attempt to acquire the lock file. Returns `Ok(None)` if another instance already holds it.
    pub fn try_acquire(path: impl Into<PathBuf>) -> Result<Option<Self>> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create lock dir {}", parent.display()))?;
        }

        let mut file = OpenOptions::new()
            .create(true)
            .mode(0o600)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .read(true)
            .write(true)
            .open(&path)
            .with_context(|| format!("open lock file {}", path.display()))?;

        let meta = file.metadata()?;
        anyhow::ensure!(meta.is_file() && meta.nlink() == 1, "invalid instance lock");
        // SAFETY: valid open file descriptor passed to flock.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                || err.raw_os_error() == Some(libc::EAGAIN)
            {
                return Ok(None);
            }
            return Err(err).with_context(|| format!("flock {}", path.display()));
        }

        let _ = file.set_len(0);
        let _ = write!(file, "{}", std::process::id());
        let _ = file.flush();
        Ok(Some(Self { _file: file, path }))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SingleInstanceLock {
    fn drop(&mut self) {
        // A concurrently spawned child may still hold the descriptor before exec.
        // SAFETY: the lock file remains open until this method returns.
        unsafe {
            libc::flock(self._file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Unix domain socket IPC server (`0o600` permissions) running on a dedicated accept thread.
pub struct IpcServer {
    sock_path: PathBuf,
    identity: (u64, u64),
    running: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl IpcServer {
    /// Bind the control socket at `sock_path` and spawn the listener thread.
    ///
    /// Removes a stale socket file if present before binding.
    pub fn bind<F>(sock_path: impl Into<PathBuf>, handler: F) -> Result<Self>
    where
        F: Fn(IpcCommand) -> String + Send + Sync + 'static,
    {
        let sock_path = sock_path.into();
        if let Some(parent) = sock_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create socket dir {}", parent.display()))?;
        }
        if let Ok(meta) = sock_path.symlink_metadata() {
            anyhow::ensure!(
                meta.file_type().is_socket(),
                "IPC path occupied by a non-socket"
            );
            match UnixStream::connect(&sock_path) {
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                    fs::remove_file(&sock_path)?;
                }
                Ok(_) => anyhow::bail!("IPC server already running"),
                Err(e) => return Err(e.into()),
            }
        }

        // Bind inside a private directory. Publish without replacing a racing
        // listener and without changing the process-wide umask.
        let parent = sock_path.parent().context("missing IPC parent directory")?;
        let stage = tempfile::Builder::new()
            .prefix(".ipc-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(parent)?;
        let tmp = stage.path().join("s");
        let listener = UnixListener::bind(&tmp).context("bind private IPC socket")?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        let meta = tmp.symlink_metadata()?;
        let identity = (meta.dev(), meta.ino());
        fs::hard_link(&tmp, &sock_path).context("publish IPC socket")?;
        drop(stage);
        listener
            .set_nonblocking(true)
            .context("set IPC socket nonblocking")?;

        let running = Arc::new(AtomicBool::new(true));
        let running_thr = Arc::clone(&running);
        let path_thr = sock_path.clone();

        let handle = thread::Builder::new()
            .name("arcvoice-ipc".to_string())
            .spawn(move || {
                while running_thr.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                            let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                            let mut buf = [0u8; 256];
                            if let Ok(n) = stream.read(&mut buf) {
                                if n > 0 {
                                    let raw = String::from_utf8_lossy(&buf[..n]);
                                    let reply = match IpcCommand::parse(&raw) {
                                        Some(cmd) => handler(cmd),
                                        None => "error:unknown_command".to_string(),
                                    };
                                    let mut line = reply;
                                    if !line.ends_with('\n') {
                                        line.push('\n');
                                    }
                                    let _ = stream.write_all(line.as_bytes());
                                    let _ = stream.flush();
                                }
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(25));
                        }
                        Err(err) => {
                            if running_thr.load(Ordering::Acquire) {
                                log::warn!("IPC accept error on {}: {err}", path_thr.display());
                            }
                            break;
                        }
                    }
                }
            })
            .context("spawn IPC listener thread")?;

        Ok(Self {
            sock_path,
            identity,
            running,
            handle: Some(handle),
        })
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        if self
            .sock_path
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket() && (m.dev(), m.ino()) == self.identity)
        {
            let _ = fs::remove_file(&self.sock_path);
        }
    }

    pub fn sock_path(&self) -> &Path {
        &self.sock_path
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Send a single command over the Unix IPC socket and return the trimmed reply line.
pub fn send_command(sock_path: &Path, cmd: IpcCommand, timeout: Duration) -> Result<String> {
    let mut stream = UnixStream::connect(sock_path)
        .with_context(|| format!("connect IPC socket {}", sock_path.display()))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(format!("{}\n", cmd.as_str()).as_bytes())?;
    stream.flush()?;

    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    Ok(reply.trim().to_string())
}
