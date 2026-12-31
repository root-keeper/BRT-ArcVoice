// SPDX-License-Identifier: GPL-3.0-or-later

use arc_voice::store::downloader::download_file_resumable;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::symlink;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn reply(response: &'static [u8]) -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/a", server.local_addr().unwrap());
    thread::spawn(move || {
        let (mut client, _) = server.accept().unwrap();
        let _ = BufReader::new(&client)
            .lines()
            .map_while(Result::ok)
            .take_while(|line| !line.is_empty())
            .count();
        let _ = client.write_all(response);
    });
    url
}

#[test]
fn rejects_partial_slice_with_invalid_framing_or_encoding() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("partial");
    for response in [
        &b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 1-3/*\r\nContent-Length: 3\r\n\r\nbcd"[..],
        b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 1-2/4\r\nConnection: close\r\n\r\nbcd",
        b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 1-3/7\r\nContent-Length: 3\r\n\r\nbcd",
        b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-3/4\r\nContent-Length: 4\r\n\r\nabcd",
        b"HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: 4\r\n\r\nabcd",
    ] {
        fs::write(&path, "a").unwrap();
        let result = download_file_resumable(&reply(response), &path, 4, &AtomicBool::new(false), |_| {});
        assert!(result.is_err(), "accepted invalid response {response:?}");
        assert_eq!(fs::read(&path).unwrap(), b"a");
    }
}

#[test]
fn refuses_unknown_size_and_linked_partials_before_writing() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("staging");
    let other = tmp.path().join("user");
    let response = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd";
    let cancel = AtomicBool::new(false);
    assert!(download_file_resumable(&reply(response), &path, 0, &cancel, |_| {}).is_err());
    assert!(!path.exists());
    symlink(&other, &path).unwrap();
    assert!(download_file_resumable(&reply(response), &path, 4, &cancel, |_| {}).is_err());
    assert!(!other.exists());
    fs::remove_file(&path).unwrap();
    fs::write(&other, "keep!").unwrap();
    fs::hard_link(&other, &path).unwrap();
    assert!(download_file_resumable(&reply(response), &path, 4, &cancel, |_| {}).is_err());
    assert_eq!(fs::read(&other).unwrap(), b"keep!");
}

#[test]
fn cancellation_interrupts_a_stalled_network_request() {
    let tmp = tempdir().unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/a", server.local_addr().unwrap());
    let (release, rx) = std::sync::mpsc::channel::<()>();
    let thread = thread::spawn(move || {
        let (_client, _) = server.accept().unwrap();
        flag.store(true, Ordering::Release);
        let _ = rx.recv_timeout(Duration::from_secs(3));
    });
    let started = Instant::now();
    let result = download_file_resumable(&url, &tmp.path().join("p"), 12, &cancel, |_| {});
    let _ = release.send(());
    thread.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(result.unwrap_err().to_string().contains("cancel"));
}

#[test]
fn proxy_env_is_obeyed_without_leaking_credentials_and_no_proxy_bypasses_it() {
    const TEST: &str = "proxy_env_is_obeyed_without_leaking_credentials_and_no_proxy_bypasses_it";
    if let Ok(url) = std::env::var("ARC_TEST_HTTP_URL") {
        let tmp = tempdir().unwrap();
        let path = tmp.path().join("file");
        let res = download_file_resumable(&url, &path, 4, &AtomicBool::new(false), |_| {});
        if std::env::var_os("ARC_TEST_HTTP_SUCCESS").is_some() {
            res.unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"abcd");
        } else {
            let error = format!("{:#}", res.expect_err("the proxy must be used"));
            assert!(!error.contains("secret"));
            assert!(error.to_lowercase().contains("proxy"));
        }
        return;
    }
    for key in [
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
    ] {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.env_remove("ARC_TEST_HTTP_SUCCESS");
        for k in [
            "http_proxy",
            "HTTP_PROXY",
            "all_proxy",
            "ALL_PROXY",
            "NO_PROXY",
            "no_proxy",
        ] {
            cmd.env_remove(k);
        }
        let url = reply(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd");
        if key == "NO_PROXY" {
            cmd.env("NO_PROXY", "127.0.0.1")
                .env("ARC_TEST_HTTP_SUCCESS", "1")
                .env("HTTP_PROXY", "http://127.0.0.1:1");
        } else {
            cmd.env(key, "http://name:secret@127.0.0.1:1");
        }
        let out = cmd
            .env("ARC_TEST_HTTP_URL", url)
            .args(["--exact", TEST])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{key}: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}

#[test]
fn range_resume_preserves_prefix_and_ignored_range_restarts_from_zero() {
    for reply in [
        &b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 2-3/4\r\nContent-Length: 2\r\n\r\ncd"[..],
        b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd",
    ] {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a", server.local_addr().unwrap());
        let th = thread::spawn(move || {
            let (mut client, _) = server.accept().unwrap();
            let headers = BufReader::new(&client).lines().map_while(Result::ok)
                .take_while(|line| !line.is_empty()).collect::<Vec<_>>();
            assert!(headers.iter().any(|line| line.eq_ignore_ascii_case("range: bytes=2-")));
            client.write_all(reply).unwrap();
        });
        let tmp = tempdir().unwrap();
        let path = tmp.path().join("partial");
        fs::write(&path, "ab").unwrap();
        let mut progress = Vec::new();
        download_file_resumable(&url, &path, 4, &AtomicBool::new(false), |p| {
            assert_eq!(p.total_bytes, 4);
            progress.push(p.bytes_done);
        }).unwrap();
        th.join().unwrap();
        assert_eq!(fs::read(path).unwrap(), b"abcd");
        assert!(progress.is_sorted());
        assert_eq!(progress.last(), Some(&4));
    }
}
