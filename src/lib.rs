// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Core engine and desktop UI library for BRT ArcVoice v4 (Linux Wayland).

pub mod asr;
pub mod audio;
pub mod config;
pub mod controller;
mod helper_process;
pub mod history;
pub mod ipc;
pub mod languages;
pub mod logging;
pub mod model_paths;
mod persist;
pub mod postprocess;
pub mod store;
pub mod ui;
pub mod wayland;
