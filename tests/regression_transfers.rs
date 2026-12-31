// SPDX-License-Identifier: GPL-3.0-or-later

use arc_voice::store::{downloader::DownloadProgress, transfers::TransferService};
use std::sync::{atomic::Ordering, mpsc};
use std::time::{Duration, Instant};

fn wait(service: &mut TransferService) -> anyhow::Result<()> {
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(result) = service.finish() {
            return result;
        }
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn closing_subscriber_preserves_one_job_and_exactly_one_completion() {
    let mut service = TransferService::default();
    let (ready, rx) = mpsc::channel();
    let (go, wait_go) = mpsc::channel();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("published");
    let target = path.clone();
    assert!(service.start("runtime".into(), move |_, emit| {
        emit(DownloadProgress {
            bytes_done: 42,
            total_bytes: 100,
            speed_mib_s: 1.0,
        });
        ready.send(()).unwrap();
        wait_go.recv_timeout(Duration::from_secs(2)).unwrap();
        std::fs::write(target, b"done")?;
        Ok(())
    }));
    rx.recv_timeout(Duration::from_secs(1)).unwrap();
    let first = service.snapshot().unwrap();
    assert_eq!(first.label, "runtime");
    drop(first);
    assert!(!service.start("duplicate".into(), |_, _| panic!("duplicate install")));
    assert_eq!(service.snapshot().unwrap().progress.bytes_done, 42);
    assert!(service.finish().is_none());
    go.send(()).unwrap();
    wait(&mut service).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"done");
    assert!(service.snapshot().is_none() && service.finish().is_none());
}

#[test]
fn cancellation_stays_busy_until_job_has_exited_then_allows_retry() {
    let mut service = TransferService::default();
    assert!(service.start("pack".into(), |cancel, _| {
        while !cancel.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(2));
        }
        anyhow::bail!("cancelled")
    }));
    service.cancel();
    assert!(!service.start("conflict".into(), |_, _| Ok(())));
    assert!(
        wait(&mut service)
            .unwrap_err()
            .to_string()
            .contains("cancel")
    );
    assert!(service.start("retry".into(), |_, _| Ok(())));
    wait(&mut service).unwrap();
}
