// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! XDG path resolution and atomic JSON configuration persistence.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};

/// Application directories honoring XDG Base Directory specification and
/// optional ArcVoice-specific environment overrides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XdgPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub models_dir: PathBuf,
    pub runtime_dir_managed: PathBuf,
    pub cache_dir: PathBuf,
    pub ov_cache_dir: PathBuf,
    pub runtime_ipc_dir: PathBuf,
}

impl XdgPaths {
    /// Discover paths from the current process environment.
    pub fn discover() -> Self {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| PathBuf::from("/tmp"));

        let xdg_dir = |var: &str, fallback_rel: &str| -> PathBuf {
            env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(fallback_rel))
        };

        let config_dir = xdg_dir("XDG_CONFIG_HOME", ".config").join("arcvoice");
        let data_dir = xdg_dir("XDG_DATA_HOME", ".local/share").join("arcvoice");
        let cache_dir = xdg_dir("XDG_CACHE_HOME", ".cache").join("arcvoice");

        let models_dir = env::var_os("ARCVOICE_MODELS_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| data_dir.join("models"));

        let runtime_dir_managed = env::var_os("ARCVOICE_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| data_dir.join("runtime"));

        let ov_cache_dir = cache_dir.join("ov_cache");

        let runtime_ipc_dir = env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| {
                // SAFETY: getuid has no preconditions and cannot fail.
                let uid = unsafe { libc::getuid() };
                PathBuf::from(format!("/run/user/{uid}"))
            });

        Self {
            config_dir,
            data_dir,
            models_dir,
            runtime_dir_managed,
            cache_dir,
            ov_cache_dir,
            runtime_ipc_dir,
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config_v4.json")
    }

    pub fn dictionary_file(&self) -> PathBuf {
        self.config_dir.join("dictionary.json")
    }

    pub fn log_file(&self) -> PathBuf {
        self.cache_dir.join("arcvoice.log")
    }

    pub fn ipc_socket(&self) -> PathBuf {
        self.runtime_ipc_dir.join("arc_voice.sock")
    }

    pub fn instance_lock(&self) -> PathBuf {
        self.runtime_ipc_dir.join("arc_voice.lock")
    }

    pub fn model_ov_cache(&self, model_id: &str) -> PathBuf {
        self.ov_cache_dir.join(model_id)
    }
}

/// Transcription workflow mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptionMode {
    #[default]
    Batch,
    RealTime,
}

/// Clipboard / auto-paste insertion behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteMode {
    #[default]
    CtrlV,
    CtrlShiftV,
    CopyOnly,
}

/// Recognition language preference.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageChoice {
    #[default]
    Auto,
    #[serde(alias = "ru")]
    Russian,
    #[serde(alias = "en")]
    English,
    Code(String),
}

impl LanguageChoice {
    /// Parse a CLI or UI language token (`auto`, `ru`, `en`, or ISO code).
    pub fn from_token(token: &str) -> Self {
        let trimmed = token.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "" | "auto" => Self::Auto,
            "ru" | "russian" => Self::Russian,
            "en" | "english" => Self::English,
            _ => Self::Code(trimmed.to_string()),
        }
    }

    /// Return the ISO-like language code if explicitly chosen, or `None` for auto-detect.
    pub fn as_iso_code(&self) -> Option<&str> {
        match self {
            Self::Auto => None,
            Self::Russian => Some("ru"),
            Self::English => Some("en"),
            Self::Code(code) if !code.trim().is_empty() => Some(code.trim()),
            Self::Code(_) => None,
        }
    }
}

/// Screen anchor position for the floating Wayland HUD pill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudPosition {
    #[default]
    Bottom,
    BottomLeft,
    BottomRight,
    Top,
    TopLeft,
    TopRight,
    Left,
    Right,
    Center,
}

impl HudPosition {
    /// Ordered list of all HUD anchor positions matching the settings dropdown.
    pub const ALL: [Self; 9] = [
        Self::Bottom,
        Self::BottomLeft,
        Self::BottomRight,
        Self::Top,
        Self::TopLeft,
        Self::TopRight,
        Self::Left,
        Self::Right,
        Self::Center,
    ];

    pub fn from_index(idx: u32) -> Self {
        Self::ALL
            .get(idx as usize)
            .copied()
            .unwrap_or(Self::Bottom)
    }

    pub fn to_index(self) -> u32 {
        Self::ALL
            .iter()
            .position(|&p| p == self)
            .unwrap_or(0) as u32
    }
}

/// Persistent ArcVoice v4 application settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub active_model: String,
    pub transcription_mode: TranscriptionMode,
    pub paste_mode: PasteMode,
    pub language: LanguageChoice,
    pub microphone: Option<String>,
    pub trailing_space: bool,
    pub chimes_muted: bool,
    pub preserve_clipboard: bool,
    pub vad_trim_silence: bool,
    pub vad_auto_stop: bool,
    pub vad_auto_stop_pause_ms: u32,
    /// Idle VRAM unload timeout in minutes (Batch mode only; 0 disables).
    pub idle_unload_minutes: u32,
    pub whisper_live_experimental: bool,
    pub gigaam_live_experimental: bool,
    /// Keep TinyASR preloaded in RAM (~75–130 MiB) for instant CPU fallback if GPU fails.
    pub keep_tinyasr_preloaded: bool,
    /// Suppress the experimental GigaAM-v3 live streaming warning dialog.
    pub gigaam_live_warning_dismissed: bool,
    /// Suppress the notice that VAD auto-stop is disabled in Real-Time streaming mode.
    pub realtime_autostop_warning_dismissed: bool,
    pub custom_model_paths: BTreeMap<String, PathBuf>,
    /// Optional user-selected directory where downloaded models are stored.
    pub custom_models_dir: Option<PathBuf>,
    pub custom_runtime_dir: Option<PathBuf>,
    /// Optional UI locale override (`None` = system default, `Some("en")` or `Some("ru")`).
    pub ui_language: Option<String>,
    /// Floating HUD anchor position on compositors supporting `wlr-layer-shell`.
    pub hud_position: HudPosition,
    /// Whether login autostart desktop entry is enabled.
    pub autostart: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            active_model: "tinyasr:en-ru-uk".to_string(),
            transcription_mode: TranscriptionMode::Batch,
            paste_mode: PasteMode::CtrlV,
            language: LanguageChoice::Auto,
            microphone: None,
            trailing_space: false,
            chimes_muted: false,
            preserve_clipboard: true,
            vad_trim_silence: true,
            vad_auto_stop: false,
            vad_auto_stop_pause_ms: 6000,
            idle_unload_minutes: 5,
            whisper_live_experimental: false,
            gigaam_live_experimental: false,
            keep_tinyasr_preloaded: false,
            gigaam_live_warning_dismissed: false,
            realtime_autostop_warning_dismissed: false,
            custom_model_paths: BTreeMap::new(),
            custom_models_dir: None,
            custom_runtime_dir: None,
            ui_language: None,
            hud_position: HudPosition::Bottom,
            autostart: false,
        }
    }
}

impl AppConfig {
    /// Load configuration from `path`, falling back gracefully to defaults if missing or invalid.
    pub fn load_from_file(path: &Path) -> Self {
        let raw = match crate::persist::read_settings(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(err) => {
                log::warn!("Failed to read config: {:?}, using defaults", err.kind());
                return Self::default();
            }
        };

        match serde_json::from_str::<Self>(&raw) {
            Ok(cfg) => cfg,
            Err(err) => {
                log::warn!("Invalid config at line {}, column {}, recovering valid fields", err.line(), err.column());
                Self::recover_fields(&raw).unwrap_or_default()
            }
        }
    }

    /// One incompatible value in an otherwise valid object should not reset
    /// storage, microphone, output or locale preferences. Keep keys out of logs.
    fn recover_fields(raw: &str) -> Option<Self> {
        use serde_json::Value;
        let Value::Object(mut fields) = serde_json::from_str(raw).ok()? else {
            return None;
        };
        if let Some(Value::Object(paths)) = fields.get_mut("custom_model_paths") {
            paths.retain(|_, value| value.is_string());
        }
        let mut valid = serde_json::Map::new();
        for (key, value) in fields {
            // Validate each field with the regular schema so new settings need
            // no second list of defaults or manual per-type conversions.
            let single = Value::Object([(key.clone(), value)].into_iter().collect());
            if Self::deserialize(&single).is_ok() {
                if let Value::Object(pair) = single {
                    valid.extend(pair);
                }
            } else if key == "paste_mode" {
                // Unexpected paste settings must not enable keystroke injection.
                valid.insert(key, Value::String("copy_only".into()));
            }
        }
        serde_json::from_value(Value::Object(valid)).ok()
    }

    /// Persist configuration atomically via temporary file + rename.
    pub fn save_to_file(&self, path: &Path) -> Result<()> {
        crate::persist::json(path, self)
    }

    /// Select the default active model based on availability.
    pub fn default_active_model(whisper_turbo_available: bool) -> String {
        if whisper_turbo_available {
            "whisper-turbo".to_string()
        } else {
            "tinyasr:en-ru-uk".to_string()
        }
    }

    /// Return whether idle VRAM auto-unload is currently active for the configured mode.
    pub fn effective_idle_unload_minutes(&self) -> Option<u32> {
        match self.transcription_mode {
            TranscriptionMode::RealTime => None,
            TranscriptionMode::Batch if self.idle_unload_minutes > 0 => {
                Some(self.idle_unload_minutes)
            }
            TranscriptionMode::Batch => None,
        }
    }
}
