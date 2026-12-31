// SPDX-License-Identifier: GPL-3.0-or-later

//! A clipboard transaction spans one Batch result or one Live session.
//! The clipboard is shared with the desktop. Never paste or restore a
//! selection after observing another writer.

use super::{LiveHistory, OutputSink, format_live_chunk};
use crate::config::{AppConfig, PasteMode};
use crate::logging::failure;
use crate::postprocess::dictionary::Dictionary;
use crate::wayland::clipboard::ClipboardSnapshot;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFailure {
    Copy,
    Changed,
    Restore,
}

#[derive(Default, Debug)]
pub(super) struct OutputStatus {
    pub keyboard_missing: bool,
    pub failure: Option<OutputFailure>,
}

impl OutputStatus {
    pub fn success(&self) -> bool {
        !self.keyboard_missing && self.failure.is_none()
    }
}

pub(super) struct ClipboardSession<'a> {
    sink: &'a mut dyn OutputSink,
    mode: PasteMode,
    preserve: bool,
    saved: Option<ClipboardSnapshot>,
    last_copy: Option<String>,
    last_paste: Option<Instant>,
    copies: usize,
    status: OutputStatus,
}

impl<'a> ClipboardSession<'a> {
    pub fn new(sink: &'a mut dyn OutputSink, cfg: &AppConfig, auto_paste: bool) -> Self {
        let mode = if auto_paste {
            cfg.paste_mode
        } else {
            PasteMode::CopyOnly
        };
        Self {
            sink,
            mode,
            preserve: cfg.preserve_clipboard && mode != PasteMode::CopyOnly,
            saved: None,
            last_copy: None,
            last_paste: None,
            copies: 0,
            status: OutputStatus::default(),
        }
    }

    fn owns_selection(&mut self) -> bool {
        self.last_copy
            .as_deref()
            .is_some_and(|text| self.sink.clipboard_matches(text))
    }

    fn copy(&mut self, text: &str) -> bool {
        if let Err(err) = self.sink.copy_text(text) {
            log::warn!("Copy failed: {}", failure(&err));
            self.status.failure = Some(OutputFailure::Copy);
            return false;
        }
        self.copies += 1;
        self.last_copy = Some(text.to_owned());
        true
    }

    pub fn write(&mut self, text: &str, cancel: Option<&AtomicBool>) {
        let cancelled = || cancel.is_some_and(|flag| flag.load(Ordering::Acquire));
        if cancelled() || self.status.failure == Some(OutputFailure::Copy) {
            return;
        }

        if self.mode != PasteMode::CopyOnly && !self.sink.paste_available() {
            self.fallback();
        }
        if self.preserve && !self.owns_selection() {
            // Delay the snapshot until the first actual commit. A later
            // selection change starts a fresh preservation interval.
            let initial = self
                .saved
                .as_ref()
                .and_then(|s| std::str::from_utf8(&s.bytes).ok());
            if self.copies != 0 || !initial.is_some_and(|text| self.sink.clipboard_matches(text)) {
                self.saved = self.sink.save_clipboard();
            }
        }
        if cancelled() || !self.copy(text) || self.mode == PasteMode::CopyOnly {
            return;
        }

        thread::sleep(Duration::from_millis(70));
        if !self.owns_selection() {
            self.last_copy = None;
            self.saved = None;
            self.status.failure = Some(OutputFailure::Changed);
            return;
        }
        if cancelled() {
            return;
        }

        match self.sink.send_paste(self.mode == PasteMode::CtrlShiftV) {
            Ok(true) => {
                self.last_paste = Some(Instant::now());
                log::info!("Auto-paste sent");
            }
            Ok(false) => self.fallback(),
            Err(err) => {
                log::warn!("Auto-paste failed: {}", failure(&err));
                self.fallback();
            }
        }
    }

    fn fallback(&mut self) {
        self.status.keyboard_missing = true;
        self.mode = PasteMode::CopyOnly;
        self.preserve = false;
        self.saved = None;
    }

    pub fn finish(mut self, combined: Option<&str>) -> OutputStatus {
        if self.mode == PasteMode::CopyOnly {
            // A copy-only session should leave usable text, not just its last
            // fragment. Respect anything the user copied after that fragment.
            if let Some(full) = combined {
                if self.copies > 1 && self.last_paste.is_none() && self.owns_selection() {
                    self.copy(full);
                }
            }
        } else if let Some(snapshot) = self.saved.take() {
            if let Some(at) = self.last_paste {
                thread::sleep(Duration::from_millis(300).saturating_sub(at.elapsed()));
            }
            if self.owns_selection() && self.sink.restore_clipboard(&snapshot).is_err() {
                self.status.failure.get_or_insert(OutputFailure::Restore);
            }
        }
        self.status
    }
}

pub(super) struct LiveOutput<'a> {
    clipboard: ClipboardSession<'a>,
    dict: &'a Dictionary,
    trailing_space: bool,
    started: bool,
    ends_in_space: bool,
    history: LiveHistory,
}

impl<'a> LiveOutput<'a> {
    pub fn new(
        sink: &'a mut dyn OutputSink,
        cfg: &AppConfig,
        dict: &'a Dictionary,
        saved: Option<ClipboardSnapshot>,
    ) -> Self {
        let mut clipboard = ClipboardSession::new(sink, cfg, true);
        if clipboard.preserve {
            clipboard.saved = saved;
        }
        Self {
            clipboard,
            dict,
            trailing_space: cfg.trailing_space,
            started: false,
            ends_in_space: false,
            history: LiveHistory::default(),
        }
    }

    pub fn commit(&mut self, raw: &str, cancel: Option<&AtomicBool>) -> bool {
        let Some((trimmed, text)) = format_live_chunk(
            raw,
            self.dict,
            self.trailing_space,
            self.started,
            self.ends_in_space,
        ) else {
            return false;
        };
        self.history.push(trimmed);
        self.started = true;
        self.ends_in_space = text.ends_with(char::is_whitespace);
        self.clipboard.write(&text, cancel);
        true
    }

    pub fn finish(self, completed: bool) -> (String, OutputStatus) {
        let mut text = self.history.text();
        let size = text.len();
        if self.trailing_space && self.clipboard.mode == PasteMode::CopyOnly {
            text.push(' ');
        }
        let status = self.clipboard.finish(completed.then_some(text.as_str()));
        text.truncate(size);
        (text, status)
    }
}
