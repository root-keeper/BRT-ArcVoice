// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! D-Bus `StatusNotifierItem` system tray integration via `ksni 0.4`.

use crate::config::PasteMode;
use crate::ui::i18n::{Strings, UiLang};
use anyhow::{Context, Result};
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, RadioGroup, RadioItem, StandardItem, Submenu};
use std::io::Cursor;
use std::sync::{Arc, OnceLock};

pub const ICON_READY_PNG: &[u8] = include_bytes!("../../assets/icon_ready.png");
pub const ICON_REC_PNG: &[u8] = include_bytes!("../../assets/icon_rec.png");

/// Actions triggered by clicking the tray icon or selecting context menu items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Toggle,
    Cancel,
    SelectModel(String),
    SelectPasteMode(PasteMode),
    ToggleMuteChimes(bool),
    ShowWindow,
    Quit,
}

/// Snapshot of application state displayed in the tray icon and menu.
#[derive(Clone, Debug)]
pub struct TraySnapshot {
    pub lang: UiLang,
    pub recording: bool,
    pub can_record: bool,
    pub status_text: String,
    pub active_model: String,
    pub installed_models: Vec<(String, String)>,
    pub paste_mode: PasteMode,
    pub chimes_muted: bool,
}

impl Default for TraySnapshot {
    fn default() -> Self {
        Self {
            lang: UiLang::En,
            recording: false,
            can_record: false,
            status_text: "Idle".to_string(),
            active_model: "tinyasr:en-ru-uk".to_string(),
            installed_models: Vec::new(),
            paste_mode: PasteMode::CtrlV,
            chimes_muted: false,
        }
    }
}

/// Decode an embedded RGBA/RGB PNG into a `ksni::Icon` (ARGB32 big-endian network byte order).
pub fn decode_png_to_ksni_icon(png_bytes: &[u8]) -> Result<ksni::Icon> {
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().context("read PNG header")?;
    let mut buf = vec![0u8; reader.output_buffer_size().context("PNG buffer size")?];
    let info = reader.next_frame(&mut buf).context("decode PNG frame")?;
    let bytes = &buf[..info.buffer_size()];

    let px_count = (info.width as usize) * (info.height as usize);
    let mut argb = Vec::with_capacity(px_count * 4);
    match info.color_type {
        png::ColorType::Rgba => {
            for px in bytes.chunks_exact(4) {
                argb.push(px[3]);
                argb.push(px[0]);
                argb.push(px[1]);
                argb.push(px[2]);
            }
        }
        png::ColorType::Rgb => {
            for px in bytes.chunks_exact(3) {
                argb.push(255);
                argb.push(px[0]);
                argb.push(px[1]);
                argb.push(px[2]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for px in bytes.chunks_exact(2) {
                argb.push(px[1]);
                argb.push(px[0]);
                argb.push(px[0]);
                argb.push(px[0]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in bytes {
                argb.push(255);
                argb.push(g);
                argb.push(g);
                argb.push(g);
            }
        }
        other => anyhow::bail!("unsupported PNG color type: {other:?}"),
    }

    Ok(ksni::Icon {
        width: info.width as i32,
        height: info.height as i32,
        data: argb,
    })
}

fn ready_icon() -> Vec<ksni::Icon> {
    static ICON: OnceLock<Option<ksni::Icon>> = OnceLock::new();
    ICON.get_or_init(|| decode_png_to_ksni_icon(ICON_READY_PNG).ok())
        .iter()
        .cloned()
        .collect()
}

fn rec_icon() -> Vec<ksni::Icon> {
    static ICON: OnceLock<Option<ksni::Icon>> = OnceLock::new();
    ICON.get_or_init(|| decode_png_to_ksni_icon(ICON_REC_PNG).ok())
        .iter()
        .cloned()
        .collect()
}

pub struct ArcVoiceTray {
    snapshot: TraySnapshot,
    on_action: Arc<dyn Fn(TrayAction) + Send + Sync>,
}

impl ksni::Tray for ArcVoiceTray {
    fn id(&self) -> String {
        "brt-arcvoice".to_string()
    }

    fn title(&self) -> String {
        "BRT ArcVoice".to_string()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        if self.snapshot.recording {
            rec_icon()
        } else {
            ready_icon()
        }
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "BRT ArcVoice".to_string(),
            description: self.snapshot.status_text.clone(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32, _xdg_token: Option<String>) {
        (self.on_action)(TrayAction::ShowWindow);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let s = Strings::for_lang(self.snapshot.lang);
        let toggle_label = if self.snapshot.recording {
            s.btn_stop
        } else {
            s.btn_record
        };

        let models = self.snapshot.installed_models.clone();
        let selected_model = models
            .iter()
            .position(|(id, _)| id == &self.snapshot.active_model)
            .unwrap_or(0);

        let model_options: Vec<RadioItem> = models
            .iter()
            .map(|(_, label)| RadioItem {
                label: label.clone(),
                ..Default::default()
            })
            .collect();

        let paste_selected = match self.snapshot.paste_mode {
            PasteMode::CtrlV => 0,
            PasteMode::CtrlShiftV => 1,
            PasteMode::CopyOnly => 2,
        };

        let mut items: Vec<MenuItem<Self>> = vec![
            StandardItem {
                label: format!("● {}", self.snapshot.status_text),
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: toggle_label.to_string(),
                enabled: self.snapshot.can_record || self.snapshot.recording,
                activate: Box::new(|this: &mut Self, _| {
                    (this.on_action)(TrayAction::Toggle);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: s.btn_cancel.to_string(),
                enabled: self.snapshot.recording,
                activate: Box::new(|this: &mut Self, _| {
                    (this.on_action)(TrayAction::Cancel);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
        ];

        if !model_options.is_empty() {
            items.push(
                Submenu {
                    label: s.tray_menu_model.to_string(),
                    submenu: vec![
                        RadioGroup {
                            selected: selected_model,
                            select: Box::new(move |this: &mut Self, idx: usize, _| {
                                if let Some((id, _)) = this.snapshot.installed_models.get(idx) {
                                    this.snapshot.active_model = id.clone();
                                    (this.on_action)(TrayAction::SelectModel(id.clone()));
                                }
                            }),
                            options: model_options,
                        }
                        .into(),
                    ],
                    ..Default::default()
                }
                .into(),
            );
        }

        items.push(
            Submenu {
                label: s.tray_menu_paste.to_string(),
                submenu: vec![
                    RadioGroup {
                        selected: paste_selected,
                        select: Box::new(|this: &mut Self, idx: usize, _| {
                            let mode = match idx {
                                0 => PasteMode::CtrlV,
                                1 => PasteMode::CtrlShiftV,
                                _ => PasteMode::CopyOnly,
                            };
                            this.snapshot.paste_mode = mode;
                            (this.on_action)(TrayAction::SelectPasteMode(mode));
                        }),
                        options: vec![
                            RadioItem {
                                label: s.lbl_paste_ctrl_v.to_string(),
                                ..Default::default()
                            },
                            RadioItem {
                                label: s.lbl_paste_ctrl_shift_v.to_string(),
                                ..Default::default()
                            },
                            RadioItem {
                                label: s.lbl_paste_copy_only.to_string(),
                                ..Default::default()
                            },
                        ],
                    }
                    .into(),
                ],
                ..Default::default()
            }
            .into(),
        );

        items.push(
            CheckmarkItem {
                label: s.lbl_mute_chimes.to_string(),
                checked: self.snapshot.chimes_muted,
                activate: Box::new(|this: &mut Self, _| {
                    let next = !this.snapshot.chimes_muted;
                    this.snapshot.chimes_muted = next;
                    (this.on_action)(TrayAction::ToggleMuteChimes(next));
                }),
                ..Default::default()
            }
            .into(),
        );

        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: s.btn_open_window.to_string(),
                activate: Box::new(|this: &mut Self, _| {
                    (this.on_action)(TrayAction::ShowWindow);
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: s.btn_quit.to_string(),
                activate: Box::new(|this: &mut Self, _| {
                    (this.on_action)(TrayAction::Quit);
                }),
                ..Default::default()
            }
            .into(),
        );

        items
    }
}

/// Optional handle to the live `ksni` system tray service.
#[derive(Default)]
pub struct TrayController {
    handle: Option<ksni::blocking::Handle<ArcVoiceTray>>,
}

impl TrayController {
    /// Attempt to spawn the tray icon. Returns a no-op handle if no StatusNotifierWatcher exists.
    pub fn spawn<F>(initial: TraySnapshot, on_action: F) -> Self
    where
        F: Fn(TrayAction) + Send + Sync + 'static,
    {
        let tray = ArcVoiceTray {
            snapshot: initial,
            on_action: Arc::new(on_action),
        };
        match tray.spawn() {
            Ok(handle) => Self {
                handle: Some(handle),
            },
            Err(_) => {
                log::info!("System tray unavailable, check StatusNotifierWatcher");
                Self { handle: None }
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.handle.is_some()
    }

    pub fn update(&self, snapshot: TraySnapshot) {
        if let Some(handle) = &self.handle {
            handle.update(move |tray| {
                tray.snapshot = snapshot;
            });
        }
    }

    pub fn shutdown(&self) {
        if let Some(handle) = &self.handle {
            handle.shutdown();
        }
    }
}
