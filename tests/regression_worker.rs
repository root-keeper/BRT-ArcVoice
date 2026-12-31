// SPDX-License-Identifier: GPL-3.0-or-later

use arc_voice::asr::{AsrBackend, ModelKind, TranscribeRequest, gpu_worker::GpuWorkerBackend};
use arc_voice::config::LanguageChoice;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use tempfile::tempdir;

fn request() -> TranscribeRequest {
    TranscribeRequest {
        language: LanguageChoice::Russian,
        context_phrases: Vec::new(),
    }
}

#[test]
fn broken_protocol_retries_once_and_drops_both_dead_children() {
    let dir = tempdir().unwrap();
    let exe = dir.path().join("broken");
    // Handshake succeeds. Every request loses the child before a response.
    fs::write(
        &exe,
        r#"#!/bin/sh
echo "$$" >> "$4/pids"
printf '\000'
dd bs=1 count=1 of=/dev/null 2>/dev/null
"#,
    )
    .unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    let mut worker = GpuWorkerBackend::spawn(
        &exe,
        ModelKind::GigaAmV3E2eRnnt,
        dir.path(),
        dir.path(),
        dir.path(),
        None,
    )
    .unwrap();
    assert!(worker.transcribe_batch(&[0.2; 160], &request()).is_err());
    let pids = fs::read_to_string(dir.path().join("pids")).unwrap();
    assert_eq!(pids.lines().count(), 2);
    assert!(worker.child_pid().is_none());
    for pid in pids.lines() {
        assert!(!PathBuf::from(format!("/proc/{pid}")).exists());
    }
}

#[test]
#[ignore = "requires isolated Intel GPU, GigaAM, a trusted runtime and Russian fixture"]
fn killed_worker_recovers_for_batch_and_live_without_replaying_streams() {
    let path = |key| PathBuf::from(std::env::var_os(key).unwrap());
    let mut worker = GpuWorkerBackend::spawn(
        std::path::Path::new(env!("CARGO_BIN_EXE_arc-voice")),
        ModelKind::GigaAmV3E2eRnnt,
        &path("TEST_GIGA_MODEL"),
        &path("TEST_GIGA_CACHE"),
        &path("TEST_GIGA_RUNTIME"),
        None,
    )
    .unwrap();
    let pcm = arc_voice::audio::file_decode::decode_audio_file(&path("TEST_GIGA_WAV")).unwrap();
    let kill = |pid: u32| {
        // SAFETY: this PID belongs to the unreaped child spawned by this test.
        assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGKILL) }, 0);
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let pid = worker.child_pid().unwrap();
    kill(pid);
    let result = worker.transcribe_batch(&pcm, &request()).unwrap();
    assert!(result.text.contains("похвал") && result.text.contains("лукоморья"));
    assert_ne!(worker.child_pid(), Some(pid));
    let pid = worker.child_pid().unwrap();
    kill(pid);
    let mut stream = worker.start_stream(&request()).unwrap();
    let mut text = String::new();
    for chunk in pcm.chunks(1600) {
        for event in stream.push(chunk).unwrap() {
            if let arc_voice::asr::StreamEvent::Commit(s) = event {
                text.push_str(&s);
            }
        }
    }
    for event in stream.finish().unwrap() {
        if let arc_voice::asr::StreamEvent::Commit(s) = event {
            text.push_str(&s);
        }
    }
    assert!(text.contains("похвал") && text.matches("лукоморья").count() == 1);
    drop(stream);
    let pid = worker.child_pid().unwrap();
    let mut stream = worker.start_stream(&request()).unwrap();
    kill(pid);
    assert!(stream.push(&pcm[..1600]).is_err());
    drop(stream);
    assert!(
        worker
            .transcribe_batch(&pcm, &request())
            .unwrap()
            .text
            .contains("похвал")
    );
}

#[test]
fn application_error_is_not_a_transport_failure() {
    let dir = tempdir().unwrap();
    let exe = dir.path().join("responsive");
    fs::write(
        &exe,
        r#"#!/bin/sh
echo "$$" >> "$4/pids"
printf '\000'
dd bs=1 count=1 of=/dev/null 2>/dev/null
printf '\001\003\000\000\000bad'
cat >/dev/null
"#,
    )
    .unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    let mut worker = GpuWorkerBackend::spawn(
        &exe,
        ModelKind::GigaAmV3E2eRnnt,
        dir.path(),
        dir.path(),
        dir.path(),
        None,
    )
    .unwrap();
    let pid = worker.child_pid();
    let err = worker
        .transcribe_batch(&[0.2; 160], &request())
        .unwrap_err();
    assert!(err.to_string().contains("bad"));
    assert!(worker.is_loaded());
    assert_eq!(worker.child_pid(), pid);
    assert_eq!(
        fs::read_to_string(dir.path().join("pids"))
            .unwrap()
            .lines()
            .count(),
        1
    );
}
