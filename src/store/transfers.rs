// SPDX-License-Identifier: GPL-3.0-or-later

//! One app-owned transfer with a coalesced progress snapshot.

use super::downloader::DownloadProgress;
use anyhow::Result;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug)]
pub struct TransferSnapshot {
    pub label: String,
    pub progress: DownloadProgress,
}

use std::sync::{Arc, Mutex, atomic::Ordering};
use std::thread::JoinHandle;

struct Task {
    cancel: Arc<AtomicBool>,
    snapshot: Arc<Mutex<TransferSnapshot>>,
    worker: JoinHandle<Result<()>>,
}

#[derive(Default)]
pub struct TransferService {
    active: Option<Task>,
}

impl TransferService {
    pub fn start(
        &mut self,
        label: String,
        job: impl FnOnce(&AtomicBool, &mut dyn FnMut(DownloadProgress)) -> Result<()> + Send + 'static,
    ) -> bool {
        if self.active.is_some() {
            return false;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let snapshot = Arc::new(Mutex::new(TransferSnapshot {
            label,
            progress: DownloadProgress {
                bytes_done: 0,
                total_bytes: 0,
                speed_mib_s: 0.0,
            },
        }));
        let state = Arc::clone(&snapshot);
        let flag = Arc::clone(&cancel);
        let worker = std::thread::spawn(move || {
            job(&flag, &mut |progress| {
                if let Ok(mut snapshot) = state.lock() {
                    snapshot.progress = progress;
                }
            })
        });
        self.active = Some(Task {
            cancel,
            snapshot,
            worker,
        });
        true
    }
    pub fn snapshot(&self) -> Option<TransferSnapshot> {
        self.active
            .as_ref()?
            .snapshot
            .lock()
            .ok()
            .map(|s| s.clone())
    }
    pub fn cancel(&self) {
        if let Some(task) = &self.active {
            task.cancel.store(true, Ordering::Release);
        }
    }
    pub fn finish(&mut self) -> Option<Result<()>> {
        if !self.active.as_ref()?.worker.is_finished() {
            return None;
        }
        Some(
            self.active
                .take()?
                .worker
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("transfer worker panicked"))),
        )
    }
    pub fn shutdown(&mut self) {
        self.cancel();
        if let Some(task) = self.active.take() {
            let _ = task.worker.join();
        }
    }
}

impl Drop for TransferService {
    fn drop(&mut self) {
        self.shutdown();
    }
}
