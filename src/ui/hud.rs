// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Non-focusable Wayland floating HUD pill backed by `gtk4-layer-shell`.
//!
//! On compositors without `wlr-layer-shell` (e.g., GNOME Mutter) or builds compiled with
//! `--no-default-features`, this cleanly degrades to a no-op (tray icon + chimes only).

use crate::config::HudPosition;
use crate::ui::i18n::Strings;
#[cfg(feature = "layer-shell")]
use gtk4::prelude::*;

/// Format elapsed seconds as `MM:SS`.
pub fn format_elapsed(elapsed_sec: f32) -> String {
    let total = elapsed_sec.max(0.0).floor() as u32;
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins:02}:{secs:02}")
}

/// Return whether `gtk4-layer-shell` is available on the active Wayland compositor.
pub fn is_layer_shell_supported() -> bool {
    #[cfg(feature = "layer-shell")]
    {
        gtk4_layer_shell::is_supported()
    }
    #[cfg(not(feature = "layer-shell"))]
    {
        false
    }
}

/// Floating pill overlay displayed while recording or transcribing.
pub struct HudOverlay {
    #[cfg(feature = "layer-shell")]
    inner: Option<LayerShellHud>,
}

#[cfg(feature = "layer-shell")]
struct LayerShellHud {
    window: gtk4::Window,
    dot: gtk4::Box,
    spinner: gtk4::Spinner,
    status_label: gtk4::Label,
    timer_label: gtk4::Label,
    level_bar: gtk4::LevelBar,
    partial_label: gtk4::Label,
}

impl HudOverlay {
    /// Construct the HUD overlay if `wlr-layer-shell` is supported; otherwise returns a no-op handle.
    pub fn new(position: HudPosition) -> Self {
        #[cfg(feature = "layer-shell")]
        {
            if !is_layer_shell_supported() {
                log::info!("wlr-layer-shell not supported; HUD falling back to tray + chimes");
                return Self { inner: None };
            }

            use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

            install_hud_css();

            let window = gtk4::Window::builder()
                .decorated(false)
                .resizable(false)
                .focusable(false)
                .focus_on_click(false)
                .can_focus(false)
                .css_classes(["arcvoice-hud-window"])
                .build();

            // Must initialize layer-shell BEFORE realizing/presenting the window.
            window.init_layer_shell();
            window.set_namespace(Some("arcvoice-hud"));
            window.set_layer(Layer::Overlay);
            window.set_keyboard_mode(KeyboardMode::None);
            window.set_exclusive_zone(-1);
            window.set_margin(Edge::Bottom, 24);
            window.set_margin(Edge::Top, 24);
            window.set_margin(Edge::Left, 24);
            window.set_margin(Edge::Right, 24);
            apply_anchor(&window, position);

            let pill = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .spacing(4)
                .css_classes(["arcvoice-hud-pill"])
                .build();

            let top_row = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Horizontal)
                .spacing(10)
                .halign(gtk4::Align::Center)
                .valign(gtk4::Align::Center)
                .build();

            let dot = gtk4::Box::builder()
                .width_request(10)
                .height_request(10)
                .valign(gtk4::Align::Center)
                .css_classes(["arcvoice-hud-dot"])
                .build();

            let spinner = gtk4::Spinner::builder()
                .visible(false)
                .valign(gtk4::Align::Center)
                .build();

            let status_label = gtk4::Label::builder()
                .css_classes(["arcvoice-hud-status"])
                .build();

            let timer_label = gtk4::Label::builder()
                .label("00:00")
                .css_classes(["arcvoice-hud-timer"])
                .build();

            let level_bar = gtk4::LevelBar::builder()
                .min_value(0.0)
                .max_value(1.0)
                .value(0.0)
                .width_request(76)
                .valign(gtk4::Align::Center)
                .css_classes(["arcvoice-hud-level"])
                .build();

            top_row.append(&dot);
            top_row.append(&spinner);
            top_row.append(&status_label);
            top_row.append(&timer_label);
            top_row.append(&level_bar);

            let partial_label = gtk4::Label::builder()
                .visible(false)
                .ellipsize(gtk4::pango::EllipsizeMode::Start)
                .max_width_chars(52)
                .css_classes(["arcvoice-hud-partial"])
                .build();

            pill.append(&top_row);
            pill.append(&partial_label);
            window.set_child(Some(&pill));

            Self {
                inner: Some(LayerShellHud {
                    window,
                    dot,
                    spinner,
                    status_label,
                    timer_label,
                    level_bar,
                    partial_label,
                }),
            }
        }
        #[cfg(not(feature = "layer-shell"))]
        {
            let _ = position;
            Self {}
        }
    }

    pub fn is_active(&self) -> bool {
        #[cfg(feature = "layer-shell")]
        {
            self.inner.is_some()
        }
        #[cfg(not(feature = "layer-shell"))]
        {
            false
        }
    }

    pub fn set_position(&self, position: HudPosition) {
        #[cfg(feature = "layer-shell")]
        if let Some(hud) = &self.inner {
            apply_anchor(&hud.window, position);
        }
        #[cfg(not(feature = "layer-shell"))]
        let _ = position;
    }

    pub fn update_recording(&self, strings: &Strings, elapsed_sec: f32, rms: f32, partial: &str) {
        #[cfg(feature = "layer-shell")]
        if let Some(hud) = &self.inner {
            hud.dot.set_visible(true);
            hud.spinner.set_visible(false);
            hud.spinner.stop();
            hud.status_label.set_text(strings.hud_listening);
            hud.timer_label.set_visible(true);
            hud.timer_label.set_text(&format_elapsed(elapsed_sec));
            hud.level_bar.set_visible(true);
            let scaled = (f64::from(rms) * 8.0).clamp(0.0, 1.0);
            hud.level_bar.set_value(scaled);
            let trimmed = partial.trim();
            if trimmed.is_empty() {
                hud.partial_label.set_visible(false);
            } else {
                hud.partial_label.set_text(trimmed);
                hud.partial_label.set_visible(true);
            }
            if !hud.window.is_visible() {
                hud.window.set_visible(true);
            }
        }
        #[cfg(not(feature = "layer-shell"))]
        let _ = (strings, elapsed_sec, rms, partial);
    }

    /// Update only the live partial preview text without waiting for the next timer/RMS tick.
    pub fn update_partial(&self, partial: &str) {
        #[cfg(feature = "layer-shell")]
        if let Some(hud) = &self.inner {
            let trimmed = partial.trim();
            if trimmed.is_empty() {
                hud.partial_label.set_visible(false);
            } else {
                hud.partial_label.set_text(trimmed);
                hud.partial_label.set_visible(true);
            }
        }
        #[cfg(not(feature = "layer-shell"))]
        let _ = partial;
    }

    pub fn update_transcribing(&self, strings: &Strings) {
        #[cfg(feature = "layer-shell")]
        if let Some(hud) = &self.inner {
            hud.dot.set_visible(false);
            hud.spinner.set_visible(true);
            hud.spinner.start();
            hud.status_label.set_text(strings.hud_transcribing);
            hud.timer_label.set_visible(false);
            hud.level_bar.set_visible(false);
            hud.partial_label.set_visible(false);
            if !hud.window.is_visible() {
                hud.window.set_visible(true);
            }
        }
        #[cfg(not(feature = "layer-shell"))]
        let _ = strings;
    }

    pub fn hide(&self) {
        #[cfg(feature = "layer-shell")]
        if let Some(hud) = &self.inner {
            hud.spinner.stop();
            hud.partial_label.set_visible(false);
            hud.window.set_visible(false);
        }
    }
}

#[cfg(feature = "layer-shell")]
fn apply_anchor(window: &gtk4::Window, position: HudPosition) {
    use gtk4_layer_shell::{Edge, LayerShell};
    let (top, bottom, left, right) = match position {
        HudPosition::Bottom => (false, true, false, false),
        HudPosition::BottomLeft => (false, true, true, false),
        HudPosition::BottomRight => (false, true, false, true),
        HudPosition::Top => (true, false, false, false),
        HudPosition::TopLeft => (true, false, true, false),
        HudPosition::TopRight => (true, false, false, true),
        HudPosition::Left => (false, false, true, false),
        HudPosition::Right => (false, false, false, true),
        HudPosition::Center => (false, false, false, false),
    };
    window.set_anchor(Edge::Top, top);
    window.set_anchor(Edge::Bottom, bottom);
    window.set_anchor(Edge::Left, left);
    window.set_anchor(Edge::Right, right);
}

#[cfg(feature = "layer-shell")]
fn install_hud_css() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(
            "window.arcvoice-hud-window {
                background: transparent;
            }
            .arcvoice-hud-pill {
                background: rgba(24, 24, 28, 0.90);
                color: #f4f4f6;
                border: 1px solid rgba(255, 255, 255, 0.14);
                border-radius: 999px;
                padding: 8px 18px;
                box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
            }
            .arcvoice-hud-dot {
                background: #ff453a;
                border-radius: 999px;
            }
            .arcvoice-hud-status {
                font-weight: 600;
                font-size: 13px;
            }
            .arcvoice-hud-timer {
                font-family: monospace;
                font-size: 13px;
                color: rgba(244, 244, 246, 0.80);
            }
            .arcvoice-hud-partial {
                font-size: 12px;
                color: rgba(244, 244, 246, 0.88);
            }",
        );
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });
}
