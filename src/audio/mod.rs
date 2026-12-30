// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Audio capture, VAD, synthesized chimes, and file decoding.

pub mod capture;
pub mod chimes;
pub mod file_decode;
pub mod vad;

/// Standard ASR sample rate used across all backends.
pub const SAMPLE_RATE: u32 = 16_000;
