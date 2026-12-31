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
    drop(std::os::unix::net::UnixListener::bind(&sock).unwrap());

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

#[test]
fn ipc_preserves_linked_lock_and_unrelated_socket_path() {
    let dir = tempdir().unwrap();
    let other = dir.path().join("user");
    fs::write(&other, "keep").unwrap();
    let lock = dir.path().join("lock");
    std::os::unix::fs::symlink(&other, &lock).unwrap();
    assert!(SingleInstanceLock::try_acquire(&lock).is_err());
    fs::remove_file(&lock).unwrap();
    fs::hard_link(&other, &lock).unwrap();
    assert!(SingleInstanceLock::try_acquire(&lock).is_err());
    assert!(IpcServer::bind(&other, |_| String::new()).is_err());
    assert_eq!(fs::read(&other).unwrap(), b"keep");
}

#[test]
fn ipc_does_not_replace_live_listeners_or_delete_a_successor_on_drop() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("sock");
    let server = IpcServer::bind(&path, |_| "original".to_owned()).unwrap();
    assert!(IpcServer::bind(&path, |_| "duplicate".to_owned()).is_err());
    assert_eq!(
        send_command(&path, IpcCommand::Status, Duration::from_secs(2)).unwrap(),
        "original"
    );
    fs::remove_file(&path).unwrap();
    fs::write(&path, "keep").unwrap();
    drop(server);
    assert_eq!(fs::read(path).unwrap(), b"keep");
}
