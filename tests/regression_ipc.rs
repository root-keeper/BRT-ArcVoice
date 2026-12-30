// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

use arc_voice::ipc::{IpcCommand, IpcServer, SingleInstanceLock, send_command};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;
use tempfile::tempdir;

#[test]
fn single_instance_lock_excludes_second_holder() {
    let dir = tempdir().unwrap();
    let lock_path = dir.path().join("arc_voice.lock");

    let first = SingleInstanceLock::try_acquire(&lock_path).unwrap();
    assert!(first.is_some());

    let second = SingleInstanceLock::try_acquire(&lock_path).unwrap();
    assert!(second.is_none());

    drop(first);
    let third = SingleInstanceLock::try_acquire(&lock_path).unwrap();
    assert!(third.is_some());
}

#[test]
fn ipc_server_permissions_all_commands_and_stale_recovery() {
    let dir = tempdir().unwrap();
    let sock = dir.path().join("arc_voice.sock");

    // Create a stale socket file to verify automatic recovery on bind.
    fs::write(&sock, b"stale").unwrap();

    let mut srv = IpcServer::bind(&sock, |cmd| format!("ok:{}", cmd.as_str())).unwrap();
    let mode = fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "IPC socket must be owner-only (0600)");

    for cmd in [
        IpcCommand::Toggle,
        IpcCommand::Start,
        IpcCommand::Stop,
        IpcCommand::Cancel,
        IpcCommand::Show,
        IpcCommand::Status,
        IpcCommand::Quit,
    ] {
        let reply = send_command(&sock, cmd, Duration::from_secs(1)).unwrap();
        assert_eq!(reply, format!("ok:{}", cmd.as_str()));
    }

    srv.stop();
    assert!(!sock.exists(), "socket must be removed after clean stop");
}
