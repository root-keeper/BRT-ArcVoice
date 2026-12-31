// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded transport from the audio reader to the inference worker.

use super::ControllerCommand;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};

const FRAME: usize = 1024;
const MAX_FRAMES: usize = 128; // 8.192 seconds at 16 kHz, 512 KiB of PCM
const HISTORY_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureFailure {
    InputLost,
    Overloaded,
}

#[derive(Clone)]
pub(super) struct Session {
    tx: Sender<ControllerCommand>,
    pub token: Arc<()>,
    pub cancelled: Arc<AtomicBool>,
    failure: Arc<OnceLock<CaptureFailure>>,
}

impl Session {
    pub fn new(tx: Sender<ControllerCommand>) -> Self {
        Self {
            tx,
            token: Arc::new(()),
            cancelled: Arc::new(AtomicBool::new(false)),
            failure: Arc::new(OnceLock::new()),
        }
    }

    pub fn finish(&self) {
        let _ = self
            .tx
            .send(ControllerCommand::EndCapture(self.token.clone()));
    }

    pub fn fail(&self, reason: CaptureFailure) {
        if self.failure.set(reason).is_ok() {
            self.cancelled.store(true, Ordering::Release);
            self.finish();
        }
    }

    pub fn failure(&self) -> Option<CaptureFailure> {
        self.failure.get().copied()
    }
}

/// A slow decoder cannot stall the recorder or silently omit part of a phrase.
/// Coalescing tiny PipeWire fragments also bounds the channel overhead.
pub(super) struct LiveInput {
    tx: SyncSender<Vec<f32>>,
    session: Session,
    pending: Vec<f32>,
}

impl LiveInput {
    pub fn new(session: Session) -> (Self, Receiver<Vec<f32>>) {
        let (tx, rx) = mpsc::sync_channel(MAX_FRAMES);
        (
            Self {
                tx,
                session,
                pending: Vec::new(),
            },
            rx,
        )
    }

    pub fn push(&mut self, mut chunk: &[f32]) {
        while !chunk.is_empty() && !self.session.cancelled.load(Ordering::Acquire) {
            let n = chunk.len().min(FRAME - self.pending.len());
            self.pending.extend_from_slice(&chunk[..n]);
            chunk = &chunk[n..];
            if self.pending.len() == FRAME && !self.flush() {
                break;
            }
        }
    }

    fn flush(&mut self) -> bool {
        match self.tx.try_send(std::mem::take(&mut self.pending)) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.session.fail(CaptureFailure::Overloaded);
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }
}

impl Drop for LiveInput {
    fn drop(&mut self) {
        if !self.pending.is_empty() && !self.session.cancelled.load(Ordering::Acquire) {
            self.flush();
        }
    }
}

/// Only history is truncated. Every committed chunk goes to the output sink.
#[derive(Default)]
pub(super) struct LiveHistory {
    words: VecDeque<String>,
    bytes: usize,
    truncated: bool,
}

impl LiveHistory {
    pub fn push(&mut self, mut text: String) {
        if text.len() > HISTORY_BYTES {
            let mut start = text.len() - HISTORY_BYTES;
            while !text.is_char_boundary(start) {
                start += 1;
            }
            text = text[start..].to_string();
            self.truncated = true;
        }
        while self.bytes + text.len() > HISTORY_BYTES {
            let dropped = self.words.pop_front().unwrap();
            self.bytes -= dropped.len() + 1;
            self.truncated = true;
        }
        self.bytes += text.len() + 1;
        self.words.push_back(text);
    }

    pub fn text(self) -> String {
        let mut out = String::with_capacity(self.bytes + 4);
        if self.truncated {
            out.push('…');
        }
        for word in self.words {
            if !out.is_empty() && !super::starts_with_no_space_punct(&word) {
                out.push(' ');
            }
            out.push_str(&word);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_fragments_and_final_partial_frame_are_lossless() {
        let (ctrl, events) = mpsc::channel();
        let (mut input, rx) = LiveInput::new(Session::new(ctrl));
        let samples = (0..FRAME * 3 + 54).map(|v| v as f32).collect::<Vec<_>>();
        for chunk in samples.chunks(31) {
            input.push(chunk);
        }
        drop(input);
        assert_eq!(rx.into_iter().flatten().collect::<Vec<_>>(), samples);
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn stalled_decoder_has_a_fixed_pcm_limit_and_one_explicit_failure() {
        let (ctrl, events) = mpsc::channel();
        let session = Session::new(ctrl);
        let (mut input, rx) = LiveInput::new(session.clone());
        for _ in 0..100_000 {
            input.push(&[0.0; FRAME]);
        }
        drop(input);
        assert_eq!(session.failure(), Some(CaptureFailure::Overloaded));
        assert_eq!(
            rx.into_iter().map(|chunk| chunk.len()).sum::<usize>(),
            MAX_FRAMES * FRAME
        );
        assert_eq!(events.try_iter().count(), 1);
    }

    #[test]
    fn copied_session_text_respects_punctuation_from_late_commits() {
        let mut history = LiveHistory::default();
        for token in ["Привет", ",", "мир", "!"] {
            history.push(token.to_string());
        }
        assert_eq!(history.text(), "Привет, мир!");
    }

    #[test]
    fn a_long_session_keeps_only_recent_complete_utf8_history() {
        let mut history = LiveHistory::default();
        for n in 0..100_000 {
            history.push(format!("диктовка {n}"));
        }
        let text = history.text();
        assert!(text.len() <= HISTORY_BYTES + 4);
        assert!(text.starts_with("… диктовка "));
        assert!(text.ends_with("диктовка 99999"));
        let mut oversized = LiveHistory::default();
        oversized.push("語".repeat(HISTORY_BYTES));
        assert!(oversized.text().len() <= HISTORY_BYTES + 4);
    }
}
