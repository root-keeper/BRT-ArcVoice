// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Bounded in-memory transcript history (never persisted to disk by default).

use chrono::Local;

/// Default maximum number of recent transcriptions kept in memory.
pub const DEFAULT_HISTORY_LIMIT: usize = 20;

/// Single recognized transcript entry stored in memory.
#[derive(Clone, Debug, PartialEq)]
pub struct TranscriptEntry {
    pub id: u64,
    pub timestamp: String,
    pub model_id: String,
    pub text: String,
    pub duration_sec: f32,
    pub elapsed_sec: f32,
}

/// Bounded FIFO-evicting history keeping the newest transcript at index 0.
#[derive(Clone, Debug)]
pub struct TranscriptHistory {
    max_items: usize,
    next_id: u64,
    items: Vec<TranscriptEntry>,
}

impl Default for TranscriptHistory {
    fn default() -> Self {
        Self::new(DEFAULT_HISTORY_LIMIT)
    }
}

impl TranscriptHistory {
    /// Create a new empty history capped at `max_items` entries.
    pub fn new(max_items: usize) -> Self {
        Self {
            max_items: max_items.max(1),
            next_id: 1,
            items: Vec::new(),
        }
    }

    /// Record a new transcript entry. Returns `None` if `text` is empty or whitespace-only.
    pub fn push(
        &mut self,
        model_id: impl Into<String>,
        text: impl AsRef<str>,
        duration_sec: f32,
        elapsed_sec: f32,
    ) -> Option<TranscriptEntry> {
        let trimmed = text.as_ref().trim();
        if trimmed.is_empty() {
            return None;
        }

        let entry = TranscriptEntry {
            id: self.next_id,
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            model_id: model_id.into(),
            text: trimmed.to_string(),
            duration_sec,
            elapsed_sec,
        };
        self.next_id += 1;

        self.items.insert(0, entry.clone());
        if self.items.len() > self.max_items {
            self.items.truncate(self.max_items);
        }
        Some(entry)
    }

    /// Return all stored entries ordered newest-first.
    pub fn entries(&self) -> &[TranscriptEntry] {
        &self.items
    }

    /// Look up an entry by its monotonic identifier.
    pub fn get(&self, id: u64) -> Option<&TranscriptEntry> {
        self.items.iter().find(|e| e.id == id)
    }

    /// Remove all entries from memory.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn max_items(&self) -> usize {
        self.max_items
    }
}
