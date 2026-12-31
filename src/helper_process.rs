// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded one-way I/O for short-lived desktop helpers. An application that
//! owns the clipboard or an unresponsive session service can otherwise stall
//! a reader, a writer, or the subsequent wait indefinitely.

use anyhow::{Context, Result, bail, ensure};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn nonblocking(pipe: &impl AsRawFd) -> Result<()> {
    let fd = pipe.as_raw_fd();
    // SAFETY: this descriptor is the parent's private end of a new pipe.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(())
}

pub(crate) fn run(command: &mut Command, timeout: Duration) -> Result<()> {
    execute(command, timeout, None, 0).map(|_| ())
}

pub(crate) fn read(command: &mut Command, timeout: Duration, limit: usize) -> Result<Vec<u8>> {
    execute(command, timeout, None, limit)
}

pub(crate) fn write(command: &mut Command, timeout: Duration, input: &[u8]) -> Result<()> {
    execute(command, timeout, Some(input), 0).map(|_| ())
}

fn execute(
    command: &mut Command,
    timeout: Duration,
    input: Option<&[u8]>,
    limit: usize,
) -> Result<Vec<u8>> {
    let start = Instant::now();
    let mut child = ChildGuard(
        command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(if limit > 0 {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::null())
            .spawn()
            .context("start desktop helper")?,
    );
    let mut out = Vec::new();
    let mut buffer = [0; 8192];
    let mut remaining = input.unwrap_or_default();
    if let Some(pipe) = &child.0.stdout {
        nonblocking(pipe)?;
    }
    if let Some(pipe) = &child.0.stdin {
        nonblocking(pipe)?;
    }
    loop {
        if start.elapsed() >= timeout {
            bail!("desktop helper timed out");
        }
        if remaining.is_empty() {
            child.0.stdin.take();
        }
        if let Some(stdin) = &mut child.0.stdin {
            match stdin.write(remaining) {
                Ok(0) => bail!("desktop helper closed input"),
                Ok(n) => {
                    remaining = &remaining[n..];
                    continue;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
        }
        if let Some(stdout) = &mut child.0.stdout {
            match stdout.read(&mut buffer) {
                Ok(0) => {
                    child.0.stdout.take();
                }
                Ok(n) => {
                    ensure!(out.len() + n <= limit, "desktop helper output too large");
                    out.extend_from_slice(&buffer[..n]);
                    continue;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
        }
        if child.0.stdout.is_none() {
            if let Some(status) = child.0.try_wait()? {
                ensure!(
                    status.success() && remaining.is_empty(),
                    "desktop helper failed ({status})"
                );
                return Ok(out);
            }
        }
        let pipe = if let Some(stdin) = &child.0.stdin {
            Some((stdin.as_raw_fd(), libc::POLLOUT))
        } else {
            child
                .0
                .stdout
                .as_ref()
                .map(|stdout| (stdout.as_raw_fd(), libc::POLLIN))
        };
        let left = timeout.saturating_sub(start.elapsed());
        if let Some((fd, events)) = pipe {
            let mut fds = libc::pollfd {
                fd,
                events,
                revents: 0,
            };
            let ms = left.as_millis().min(i32::MAX as u128) as i32;
            // SAFETY: the single pipe descriptor is held by the child guard.
            if unsafe { libc::poll(&mut fds, 1, ms) } < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() != ErrorKind::Interrupted {
                    return Err(err.into());
                }
            }
        } else {
            std::thread::sleep(left.min(Duration::from_millis(5)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_command_reaps_a_stalled_reader_writer_and_helper() {
        let start = Instant::now();
        let limit = Duration::from_millis(80);
        assert!(read(Command::new("sleep").arg("8"), limit, 32).is_err());
        assert!(write(Command::new("sleep").arg("8"), limit, &vec![1; 1024 * 1024]).is_err());
        assert!(run(Command::new("sleep").arg("8"), limit).is_err());
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn output_is_bounded_and_exit_status_is_checked() {
        let limit = Duration::from_secs(2);
        assert_eq!(
            read(Command::new("printf").arg("text"), limit, 4).unwrap(),
            b"text"
        );
        assert!(read(Command::new("yes").arg("text"), limit, 4).is_err());
        assert!(run(&mut Command::new("false"), limit).is_err());
        write(&mut Command::new("cat"), limit, &vec![0; 1024 * 1024]).unwrap();
        let size = 1024 * 1024;
        assert_eq!(
            read(
                Command::new("head").args(["-c", "1048576", "/dev/zero"]),
                limit,
                size
            )
            .unwrap()
            .len(),
            size
        );
    }
}
