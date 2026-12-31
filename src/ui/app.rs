// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Relm4 + `libadwaita 1.5+` main application window for BRT ArcVoice v4.

use crate::asr::ModelKind;
use crate::audio::capture::{AudioSource, list_sources};
use crate::config::{AppConfig, HudPosition, LanguageChoice, PasteMode, TranscriptionMode, XdgPaths};
use crate::controller::{
    Controller, ControllerCommand, ControllerEvent, EngineState, FallbackNotice,
    effective_transcription_mode, ModelInventory,
};
use crate::history::TranscriptEntry;
use crate::ipc::{IpcCommand, IpcServer, SingleInstanceLock};
use crate::languages::{
    LanguageOption, display_subtitle, display_title, languages_for_model, matches_language_query,
    option_from_code,
};
use crate::postprocess::dictionary::Dictionary;
use crate::ui::dict_dialog::show_dict_dialog;
use crate::ui::hud::{HudOverlay, format_elapsed, is_layer_shell_supported};
use crate::ui::i18n::{Strings, UiLang};
use crate::ui::models_dialog::{ModelsDialogEvent, ModelsManager};
use crate::ui::tray::{TrayAction, TrayController, TraySnapshot};
use crate::wayland::clipboard::copy_text;
use crate::wayland::shortcuts::{
    PortalShortcutEvent, PortalShortcutStatus, PortalShortcutsHandle, install_kde_shortcut,
    DESKTOP_ICON, persistent_executable, set_autostart,
};
use adw::prelude::*;
use libadwaita as adw;
use relm4::{Component, ComponentParts, ComponentSender, RelmApp};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Launch options passed from `main.rs` into the GUI runtime.
#[derive(Clone, Debug, Default)]
pub struct AppLaunchOptions {
    pub minimized: bool,
    pub smoke_gui: bool,
}

/// Messages processed on the GTK main thread by `ArcVoiceApp`.
#[derive(Debug)]
pub enum AppMsg {
    ControllerEv(ControllerEvent),
    Tray(TrayAction),
    PortalEvent(PortalShortcutEvent),
    PortalStatus(PortalShortcutStatus),
    ToggleRecord,
    CancelRecord,
    RefreshMics,
    MicsReady { sources: Option<Vec<AudioSource>>, manual: bool },
    OpenModels,
    OpenDictionary,
    TranscribeFilePrompt,
    TranscribeFilePath(PathBuf),
    CopyText(String),
    ClearHistory,
    SelectModelId(String),
    CommitModelSwitch(String),
    SetMode(TranscriptionMode),
    SetLanguage(LanguageChoice),
    SearchLanguage,
    SetPasteMode(PasteMode),
    SetMicrophone(Option<String>),
    SetTrailingSpace(bool),
    SetPreserveClipboard(bool),
    SetMuteChimes(bool),
    SetVadTrim(bool),
    SetVadAutoStop(bool),
    SetVadPauseMs(u32),
    SetIdleUnloadMin(u32),
    SettingsWriteFailed,
    SetKeepTinyAsrPreloaded(bool),
    SetWhisperLiveExp(bool),
    SetGigaAmLiveExp(bool),
    ConfirmGigaAmLive { enable: bool, dont_show_again: bool },
    DismissRtAutoStopWarn { dont_show_again: bool },
    SetHudPosition(HudPosition),
    SetUiLanguage(Option<String>),
    SetAutostart(bool),
    ConfigurePortal,
    InstallKdeShortcut,
    KdeFinished(bool),
    AutostartFinished { enabled: bool, success: bool },
    CopyFinished(bool),
    ModelsDialog(ModelsDialogEvent),
    DictionarySaved(Dictionary),
    HideOrQuit,
    Quit,
    ShowWindow,
}

struct AppWidgets {
    stack: adw::ViewStack,
    toast_overlay: adw::ToastOverlay,
    banner: adw::Banner,
    status_spinner: gtk4::Spinner,
    status_label: gtk4::Label,
    timer_label: gtk4::Label,
    rms_bar: gtk4::LevelBar,
    btn_record: gtk4::Button,
    btn_cancel: gtk4::Button,
    combo_model: adw::ComboRow,
    combo_mode: adw::ComboRow,
    lang_row: adw::ActionRow,
    lang_button: gtk4::MenuButton,
    lang_popover: gtk4::Popover,
    lang_search: gtk4::SearchEntry,
    lang_list: gtk4::ListBox,
    combo_paste: adw::ComboRow,
    combo_mic: adw::ComboRow,
    btn_refresh_mics: gtk4::Button,
    btn_kde: gtk4::Button,
    sw_autostart: adw::SwitchRow,
    sw_mute: adw::SwitchRow,
    sw_whisper_live: adw::SwitchRow,
    sw_gigaam_live: adw::SwitchRow,
    history_list: gtk4::ListBox,
    portal_row: adw::ActionRow,
    btn_configure_portal: gtk4::Button,
    translate_extra: Box<dyn Fn(&Strings)>,
}

fn relabel_combo(row: &adw::ComboRow, choices: &[&str]) {
    let index = row.selected();
    row.set_model(Some(&gtk4::StringList::new(choices)));
    row.set_selected(index);
}

impl AppWidgets {
    fn translate(&self, s: &Strings) {
        (self.translate_extra)(s);
        self.btn_cancel.set_label(s.btn_cancel);
        self.combo_model.set_title(s.lbl_model);
        self.combo_mode.set_title(s.lbl_mode);
        self.lang_row.set_title(s.lbl_language);
        self.lang_search.set_placeholder_text(Some(s.ph_search_language));
        self.combo_paste.set_title(s.lbl_paste_mode);
        self.combo_mic.set_title(s.lbl_microphone);
        self.btn_refresh_mics.set_tooltip_text(Some(s.btn_refresh_mics));
        self.sw_autostart.set_title(s.lbl_autostart);
        self.btn_kde.set_label(if self.btn_kde.is_sensitive() {
            s.btn_install_kde_shortcut
        } else {
            s.lbl_kde_registering
        });
        self.sw_mute.set_title(s.lbl_mute_chimes);
        self.sw_whisper_live.set_title(s.lbl_whisper_live_exp);
        self.sw_gigaam_live.set_title(s.lbl_gigaam_live_exp);
        self.portal_row.set_title(s.lbl_portal_shortcuts);
        self.btn_configure_portal.set_label(s.btn_configure_portal);
        relabel_combo(&self.combo_mode, &[s.lbl_mode_batch, s.lbl_mode_realtime]);
        relabel_combo(&self.combo_paste, &[
            s.lbl_paste_ctrl_v, s.lbl_paste_ctrl_shift_v, s.lbl_paste_copy_only,
        ]);
    }
}

pub struct ArcVoiceApp {
    xdg: XdgPaths,
    cfg: AppConfig,
    dict: Dictionary,
    lang: UiLang,
    strings: &'static Strings,
    engine_state: EngineState,
    inventory: ModelInventory,
    manager: Rc<ModelsManager>,
    model_ids: Rc<RefCell<Vec<String>>>,
    mic_sources: Vec<AudioSource>,
    mic_names: Rc<RefCell<Vec<Option<String>>>>,
    active_model_langs: Vec<String>,
    portal_status: Option<PortalShortcutStatus>,
    uinput_warning: bool,
    pending_save: Rc<RefCell<Option<gtk4::glib::SourceId>>>,
    pending_model_switch: Option<gtk4::glib::SourceId>,
    history_items: Vec<TranscriptEntry>,
    history_dirty: bool,
    copying: bool,
    queued_copy: Option<String>,
    last_partial: String,
    fallback_banner: Option<FallbackNotice>,
    smoke_gui: bool,
    smoke_printed: bool,
    suppress_signals: Rc<RefCell<bool>>,
    controller: Arc<Mutex<Option<Controller>>>,
    tray: TrayController,
    hud: HudOverlay,
    portal: PortalShortcutsHandle,
    _ipc: Option<IpcServer>,
    _lock: Option<SingleInstanceLock>,
    widgets: AppWidgets,
}

/// Start the GTK4 + Relm4 desktop application.
pub fn run_gui(lock: SingleInstanceLock, options: AppLaunchOptions) {
    let app = RelmApp::new("org.byret.ArcVoice").with_args(Vec::new());
    app.run::<ArcVoiceApp>((lock, options));
}

fn friendly_model_label(id: &str, strings: &Strings) -> String {
    match id {
        "whisper-turbo" => format!("Whisper v3 Turbo ★"),
        "whisper-v3" => format!("Whisper Large-v3 ({})", strings.lbl_mode_batch),
        "gigaam-v3" => "GigaAM-v3 E2E (RU)".to_string(),
        other if other.starts_with("tinyasr:") => {
            format!("TinyASR ({})", other.trim_start_matches("tinyasr:"))
        }
        other => other.to_string(),
    }
}

fn attach_combo_tooltip_factory(combo: &adw::ComboRow) {
    let make_factory = |max_chars: i32| {
        let factory = gtk4::SignalListItemFactory::new();
        factory.connect_setup(move |_, item| {
            let Some(list_item) = item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let label = gtk4::Label::builder()
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .max_width_chars(max_chars)
                .build();
            list_item.set_child(Some(&label));
        });
        factory.connect_bind(|_, item| {
            let Some(list_item) = item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let Some(label) = list_item.child().and_downcast::<gtk4::Label>() else {
                return;
            };
            if let Some(obj) = list_item.item().and_downcast::<gtk4::StringObject>() {
                let text = obj.string();
                label.set_text(&text);
                label.set_tooltip_text(Some(&text));
            }
        });
        factory
    };
    // Selected item inside the closed row: wider truncation + hover tooltip.
    combo.set_factory(Some(&make_factory(28)));
    // Popover menu items: full width (up to 56 chars) + hover tooltip.
    combo.set_list_factory(Some(&make_factory(56)));
}

fn format_status_text(state: &EngineState, strings: &Strings) -> String {
    match state {
        EngineState::Idle => strings.lbl_status_idle.to_string(),
        EngineState::LoadingModel(m) => format!("{} ({m})", strings.lbl_status_loading),
        EngineState::Ready { model_id, device } => format!("{model_id} ({device})"),
        EngineState::Standby { model_id, .. } => {
            format!("{model_id} ({})", strings.lbl_status_standby)
        }
        EngineState::Recording { model_id, .. } => {
            format!("{}: {model_id}", strings.lbl_status_recording)
        }
        EngineState::Transcribing { model_id } => {
            format!("{} ({model_id})", strings.lbl_status_transcribing)
        }
        EngineState::NoModel => strings.lbl_status_no_model.to_string(),
        EngineState::Error(msg) => msg.clone(),
    }
}

fn format_fallback_notice(notice: &FallbackNotice, strings: &Strings) -> String {
    match notice {
        FallbackNotice::OpenVinoMissingCpuFallback { active, .. } => {
            format!("{} ({active})", strings.lbl_banner_ov_cpu_fallback)
        }
        FallbackNotice::OpenVinoMissingNoTinyAsr { .. } => {
            strings.lbl_banner_ov_no_tiny.to_string()
        }
        FallbackNotice::ModelMissingFallback { active, .. } => {
            format!("{} ({active})", strings.lbl_banner_model_fallback)
        }
        FallbackNotice::GpuRuntimeErrorCpuFallback { failed_model, active, .. } => {
            format!(
                "{} ({failed_model} → {active})",
                strings.lbl_banner_gpu_runtime_fallback
            )
        }
        FallbackNotice::NoModelInstalled => strings.lbl_banner_no_model.to_string(),
    }
}

fn install_highlight_css() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(
            ".arcvoice-highlight-row {
                background: alpha(@accent_bg_color, 0.22);
                border-radius: 10px;
                box-shadow: inset 0 0 0 2px @accent_bg_color;
                transition: background 250ms ease, box-shadow 250ms ease;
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

fn flash_row_highlight(row: &impl IsA<gtk4::Widget>) {
    row.add_css_class("arcvoice-highlight-row");
    row.grab_focus();
    let row_weak = row.downgrade();
    gtk4::glib::timeout_add_local_once(Duration::from_millis(2500), move || {
        if let Some(w) = row_weak.upgrade() {
            w.remove_css_class("arcvoice-highlight-row");
        }
    });
}

fn show_checkbox_warning_dialog<F>(
    parent: &adw::ApplicationWindow,
    title: &str,
    body: &str,
    checkbox_label: &str,
    cancel_label: Option<&str>,
    confirm_label: &str,
    on_done: F,
) where
    F: Fn(bool, bool) + 'static,
{
    let dialog = adw::MessageDialog::builder()
        .transient_for(parent)
        .modal(true)
        .heading(title)
        .body(body)
        .build();
    let check = gtk4::CheckButton::builder()
        .label(checkbox_label)
        .halign(gtk4::Align::Center)
        .margin_top(6)
        .build();
    dialog.set_extra_child(Some(&check));
    if let Some(cancel) = cancel_label {
        dialog.add_response("cancel", cancel);
    }
    dialog.add_response("confirm", confirm_label);
    dialog.set_default_response(Some("confirm"));
    dialog.set_close_response(if cancel_label.is_some() {
        "cancel"
    } else {
        "confirm"
    });
    if cancel_label.is_some() {
        dialog.set_response_appearance("confirm", adw::ResponseAppearance::Suggested);
    }
    let check_c = check.clone();
    dialog.connect_response(None, move |_, resp| {
        on_done(resp == "confirm", check_c.is_active());
    });
    dialog.present();
}

impl ArcVoiceApp {
    fn toast(&self, msg: &str) {
        let toast = adw::Toast::builder().use_markup(false).title(msg).timeout(3).build();
        self.widgets.toast_overlay.add_toast(toast);
    }

    fn refresh_banner(&self) {
        let title = match &self.fallback_banner {
            Some(notice) => format_fallback_notice(notice, self.strings),
            None if self.uinput_warning => self.strings.lbl_banner_uinput_missing.to_owned(),
            None => String::new(),
        };
        self.widgets.banner.set_title(&title);
        self.widgets.banner.set_revealed(!title.is_empty());
    }

    fn refresh_portal(&self) {
        let (subtitle, enabled, detail) = match &self.portal_status {
            Some(PortalShortcutStatus::Active { toggle_trigger, .. }) => (
                toggle_trigger.as_deref().unwrap_or(self.strings.lbl_status_active), true, None
            ),
            Some(PortalShortcutStatus::Unavailable(reason)) => (
                self.strings.lbl_portal_unavailable, false, Some(reason.as_str())
            ),
            None => (self.strings.lbl_status_loading, false, None),
        };
        self.widgets.portal_row.set_subtitle(subtitle);
        self.widgets.portal_row.set_tooltip_text(detail);
        self.widgets.btn_configure_portal.set_sensitive(enabled);
    }

    fn cancel_pending_save(&self) -> bool {
        if let Some(id) = self.pending_save.take() {
            id.remove();
            true
        } else {
            false
        }
    }

    fn persist_config(&self) {
        self.cancel_pending_save();
        if let Err(err) = self.cfg.save_to_file(&self.xdg.config_file()) {
            log::warn!("Failed to save settings: {}", crate::logging::failure(&err));
            self.toast(self.strings.err_settings_save);
        }
    }

    fn save_and_push_cfg(&self) {
        self.persist_config();
        self.send_cmd(ControllerCommand::UpdateConfig(self.cfg.clone()));
        self.sync_tray();
    }

    // Apply each step immediately. Publish one snapshot after the last step
    // across both spin rows. Any intervening full save supersedes the timer.
    fn apply_spin_change(&self, sender: &ComponentSender<Self>) {
        self.send_cmd(ControllerCommand::UpdateConfig(self.cfg.clone()));
        self.cancel_pending_save();
        let pending = self.pending_save.clone();
        let tx = sender.input_sender().clone();
        let cfg = self.cfg.clone();
        let path = self.xdg.config_file();
        let id = gtk4::glib::timeout_add_local_once(Duration::from_millis(300), move || {
            pending.take();
            if let Err(error) = cfg.save_to_file(&path) {
                log::warn!("Failed to save settings: {}", crate::logging::failure(&error));
                let _ = tx.send(AppMsg::SettingsWriteFailed);
            }
        });
        self.pending_save.replace(Some(id));
    }

    fn send_cmd(&self, cmd: ControllerCommand) {
        if let Ok(guard) = self.controller.lock() {
            if let Some(ctrl) = guard.as_ref() {
                ctrl.send(cmd);
            }
        }
    }

    fn installed_models_list(&self) -> Vec<(String, String)> {
        self.inventory.runnable()
            .map(|m| {
                let lbl = friendly_model_label(&m.id, self.strings);
                (m.id.clone(), lbl)
            })
            .collect()
    }

    fn sync_tray(&self) {
        let snapshot = TraySnapshot {
            lang: self.lang,
            recording: self.engine_state.is_recording(),
            can_record: matches!(self.engine_state, EngineState::Ready { .. } | EngineState::Standby { .. }),
            status_text: format_status_text(&self.engine_state, self.strings),
            active_model: self.cfg.active_model.clone(),
            installed_models: self.installed_models_list(),
            paste_mode: self.cfg.paste_mode,
            chimes_muted: self.cfg.chimes_muted,
        };
        self.tray.update(snapshot);
    }

    fn schedule_model_switch(&mut self, id: String, sender: &ComponentSender<Self>) {
        if let Some(old) = self.pending_model_switch.take() {
            old.remove();
        }
        self.cfg.active_model = id.clone();
        self.active_model_langs.clear();
        self.update_mode_subtitle();
        self.refresh_language_ui(sender);
        self.save_and_push_cfg();

        let tx = sender.input_sender().clone();
        let id_clone = id.clone();
        let source_id = gtk4::glib::timeout_add_local_once(Duration::from_millis(1500), move || {
            let _ = tx.send(AppMsg::CommitModelSwitch(id_clone));
        });
        self.pending_model_switch = Some(source_id);
    }

    fn revert_mode_combo_to_batch(&mut self) {
        self.cfg.transcription_mode = TranscriptionMode::Batch;
        *self.suppress_signals.borrow_mut() = true;
        self.widgets.combo_mode.set_selected(0);
        *self.suppress_signals.borrow_mut() = false;
        self.update_mode_subtitle();
        self.save_and_push_cfg();
    }

    fn refresh_language_ui(&self, sender: &ComponentSender<Self>) {
        let kind = ModelKind::from_id(&self.cfg.active_model).unwrap_or(ModelKind::TinyAsr {
            pack_id: "en-ru-uk".to_string(),
        });
        let tiny_langs = if matches!(kind, ModelKind::TinyAsr { .. })
            && !self.active_model_langs.is_empty()
        {
            Some(self.active_model_langs.as_slice())
        } else {
            None
        };
        let spec = languages_for_model(&kind, tiny_langs);

        let current_label = if spec.locked_single {
            let only = spec.entries.first().cloned().unwrap_or_else(|| option_from_code("ru"));
            format!("{} ({})", display_title(&only), only.code)
        } else {
            match &crate::languages::effective_language(&kind, &self.active_model_langs, &self.cfg.language) {
                LanguageChoice::Auto if spec.allow_auto => self.strings.lbl_lang_auto.to_string(),
                choice => {
                    let code = choice.as_iso_code().unwrap_or("en");
                    let opt = spec
                        .entries
                        .iter()
                        .find(|e| e.code.eq_ignore_ascii_case(code))
                        .cloned()
                        .unwrap_or_else(|| option_from_code(code));
                    format!("{} ({})", display_title(&opt), opt.code)
                }
            }
        };

        self.widgets.lang_button.set_label(&current_label);
        self.widgets.lang_button.set_sensitive(!spec.locked_single);
        self.widgets.lang_row.set_subtitle(if kind == ModelKind::GigaAmV3E2eRnnt {
            self.strings.lbl_lang_gigaam_only
        } else {
            ""
        });

        let query = self.widgets.lang_search.text();
        self.rebuild_language_list(query.as_str(), sender);
    }

    fn rebuild_language_list(&self, query: &str, sender: &ComponentSender<Self>) {
        let list = &self.widgets.lang_list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }

        let kind = ModelKind::from_id(&self.cfg.active_model).unwrap_or(ModelKind::TinyAsr {
            pack_id: "en-ru-uk".to_string(),
        });
        let tiny_langs = if matches!(kind, ModelKind::TinyAsr { .. })
            && !self.active_model_langs.is_empty()
        {
            Some(self.active_model_langs.as_slice())
        } else {
            None
        };
        let spec = languages_for_model(&kind, tiny_langs);
        let q = query.trim().to_lowercase();

        let auto_matches = q.is_empty()
            || "auto auto-detect авто автоопределение".contains(&q);
        if spec.allow_auto && auto_matches {
            let row = adw::ActionRow::builder()
                .title(self.strings.lbl_lang_auto)
                .activatable(true)
                .build();
            let tx = sender.input_sender().clone();
            let pop = self.widgets.lang_popover.clone();
            row.connect_activated(move |_| {
                pop.popdown();
                let _ = tx.send(AppMsg::SetLanguage(LanguageChoice::Auto));
            });
            list.append(&row);
        }

        let filtered: Vec<LanguageOption> = spec
            .entries
            .into_iter()
            .filter(|e| matches_language_query(e, query))
            .collect();

        for opt in filtered {
            let sub = display_subtitle(&opt, self.lang);
            let row = adw::ActionRow::builder()
                .title(display_title(&opt))
                .subtitle(&sub)
                .activatable(true)
                .build();
            let choice = match opt.code.as_str() {
                "ru" => LanguageChoice::Russian,
                "en" => LanguageChoice::English,
                other => LanguageChoice::Code(other.to_string()),
            };
            let tx = sender.input_sender().clone();
            let pop = self.widgets.lang_popover.clone();
            row.connect_activated(move |_| {
                pop.popdown();
                let _ = tx.send(AppMsg::SetLanguage(choice.clone()));
            });
            list.append(&row);
        }
    }

    fn update_mode_subtitle(&self) {
        let desc = match self.cfg.transcription_mode {
            TranscriptionMode::Batch => self.strings.lbl_mode_batch_desc,
            TranscriptionMode::RealTime => match ModelKind::from_id(&self.cfg.active_model) {
                Ok(ModelKind::TinyAsr { .. }) => self.strings.lbl_mode_realtime_tiny_desc,
                Ok(ModelKind::WhisperLargeV3) => self.strings.lbl_mode_realtime_batch_only_desc,
                Ok(kind) if effective_transcription_mode(&kind, &self.cfg) == TranscriptionMode::RealTime => {
                    self.strings.lbl_mode_realtime_gpu_desc
                }
                Ok(_) => self.strings.lbl_mode_realtime_gpu_optin_desc,
                Err(_) => self.strings.lbl_mode_batch_desc,
            },
        };
        self.widgets.combo_mode.set_subtitle(desc);
        self.widgets.combo_mode.set_tooltip_text(Some(desc));
    }

    fn refresh_model_combo(&mut self) {
        *self.suppress_signals.borrow_mut() = true;
        let items: Vec<_> = self.inventory.runnable()
            .collect();
        let mut ids = Vec::new();
        let mut labels = Vec::new();
        for item in items {
            labels.push(friendly_model_label(&item.id, self.strings));
            ids.push(item.id.clone());
        }
        if labels.is_empty() {
            labels.push(self.strings.lbl_status_no_model.to_string());
        }
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let list_model = gtk4::StringList::new(&refs);
        self.widgets.combo_model.set_model(Some(&list_model));
        if let Some(pos) = ids.iter().position(|id| id == &self.cfg.active_model) {
            self.widgets.combo_model.set_selected(pos as u32);
        }
        self.widgets
            .combo_model
            .set_subtitle(self.strings.lbl_model_switch_hint);
        self.widgets
            .combo_model
            .set_tooltip_text(Some(self.strings.lbl_model_switch_hint));
        self.widgets.combo_model.set_sensitive(!ids.is_empty());
        *self.model_ids.borrow_mut() = ids;
        *self.suppress_signals.borrow_mut() = false;
        self.update_mode_subtitle();
    }

    fn scan_mics(&self, sender: &ComponentSender<Self>, manual: bool) {
        if self.smoke_gui || !self.widgets.btn_refresh_mics.is_sensitive() {
            return;
        }
        self.widgets.btn_refresh_mics.set_sensitive(false);
        let tx = sender.input_sender().clone();
        std::thread::spawn(move || {
            let sources = list_sources().ok();
            let _ = tx.send(AppMsg::MicsReady { sources, manual });
        });
    }

    fn refresh_mic_combo(&self) {
        *self.suppress_signals.borrow_mut() = true;
        let mut labels = vec![self.strings.lbl_mic_default.to_string()];
        let mut names = vec![None];
        for source in &self.mic_sources {
            labels.push(source.description.clone());
            names.push(Some(source.name.clone()));
        }
        let selected = names.iter().position(|name| name == &self.cfg.microphone)
            .unwrap_or_else(|| {
                // Preserve an unplugged source instead of displaying the wrong selection.
                let status = if self.widgets.btn_refresh_mics.is_sensitive() {
                    self.strings.lbl_mic_unavailable
                } else {
                    self.strings.lbl_mic_scanning
                };
                labels.push(format!("{} · {status}", self.cfg.microphone.as_deref().unwrap_or_default()));
                names.push(self.cfg.microphone.clone());
                names.len() - 1
            });
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        self.widgets.combo_mic.set_model(Some(&gtk4::StringList::new(&refs)));
        self.widgets.combo_mic.set_selected(selected as u32);
        let tip = match selected.checked_sub(1).and_then(|i| self.mic_sources.get(i)) {
            Some(s) => format!("{} ({})", s.description, s.name),
            None => labels[selected].clone(),
        };
        self.widgets.combo_mic.set_subtitle(&tip);
        self.widgets.combo_mic.set_tooltip_text(Some(&tip));
        *self.mic_names.borrow_mut() = names;
        *self.suppress_signals.borrow_mut() = false;
    }

    fn rebuild_history_list(&self, sender: &ComponentSender<Self>) {
        let list = &self.widgets.history_list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        if self.history_items.is_empty() {
            let row = adw::ActionRow::builder()
                .title(self.strings.lbl_history_empty)
                .sensitive(false)
                .build();
            list.append(&row);
            return;
        }

        for entry in &self.history_items {
            let subtitle = format!(
                "{} · {} · {:.1}s",
                entry.timestamp, entry.model_id, entry.duration_sec
            );
            let row = adw::ActionRow::builder().title_lines(2).build();
            row.set_use_markup(false);
            row.set_title(&entry.text);
            row.set_subtitle(&subtitle);
            let btn_copy = gtk4::Button::builder()
                .icon_name("edit-copy-symbolic")
                .tooltip_text(self.strings.btn_copy)
                .valign(gtk4::Align::Center)
                .css_classes(["flat"])
                .build();
            let text_clone = entry.text.clone();
            let input_sender = sender.input_sender().clone();
            btn_copy.connect_clicked(move |_| {
                let _ = input_sender.send(AppMsg::CopyText(text_clone.clone()));
            });
            row.add_suffix(&btn_copy);
            list.append(&row);
        }
    }

    fn update_state_widgets(&self, root_visible: bool) {
        if root_visible {
            let status = format_status_text(&self.engine_state, self.strings);
            self.widgets.status_label.set_text(&status);
            let recording = self.engine_state.is_recording();
            let busy = self.engine_state.is_busy();
            self.widgets.status_spinner.set_visible(busy);
            if busy {
                self.widgets.status_spinner.start();
            } else {
                self.widgets.status_spinner.stop();
            }
            let ready_or_rec = matches!(
                self.engine_state,
                EngineState::Ready { .. } | EngineState::Standby { .. } | EngineState::Recording { .. }
            );
            self.widgets.btn_record.set_label(if recording {
                self.strings.btn_stop
            } else {
                self.strings.btn_record
            });
            if recording {
                self.widgets.btn_record.add_css_class("destructive-action");
                self.widgets.btn_record.remove_css_class("suggested-action");
            } else {
                self.widgets.btn_record.add_css_class("suggested-action");
                self.widgets.btn_record.remove_css_class("destructive-action");
            }
            self.widgets.btn_record.set_sensitive(ready_or_rec && (!busy || recording));
            self.widgets.btn_cancel.set_sensitive(recording);
        } else {
            // Stop hidden spinner frame-clock ticks while minimized to tray.
            self.widgets.status_spinner.stop();
        }

        match &self.engine_state {
            EngineState::Recording { .. } => {
                self.hud
                    .update_recording(self.strings, 0.0, 0.0, &self.last_partial);
            }
            EngineState::Transcribing { .. } => {
                self.hud.update_transcribing(self.strings);
            }
            _ => {
                self.hud.hide();
                if root_visible {
                    self.widgets.timer_label.set_text("00:00");
                    self.widgets.rms_bar.set_value(0.0);
                }
            }
        }
        self.sync_tray();
    }

    fn maybe_print_smoke(&mut self) {
        if !self.smoke_gui || self.smoke_printed {
            return;
        }
        if matches!(
            self.engine_state,
            EngineState::Ready { .. }
                | EngineState::Standby { .. }
                | EngineState::NoModel
                | EngineState::Error(_)
        ) {
            self.smoke_printed = true;
            let fallback = self.fallback_banner.is_some();
            println!(
                "smoke-gui-ok:layer_shell={}:fallback={fallback}:model={}:state={}",
                is_layer_shell_supported(),
                self.cfg.active_model,
                self.engine_state.ipc_status()
            );
            let _ = std::io::Write::flush(&mut std::io::stdout());
        }
    }

    fn shutdown_all(&mut self) {
        if self.pending_save.borrow().is_some() {
            self.persist_config();
        }
        self.hud.hide();
        self.manager.shutdown();
        self.portal.shutdown();
        self.tray.shutdown();
        if let Some(mut ipc) = self._ipc.take() {
            ipc.stop();
        }
        if let Ok(mut guard) = self.controller.lock() {
            if let Some(mut ctrl) = guard.take() {
                ctrl.shutdown();
            }
        }
        self._lock = None;
    }
}

impl Component for ArcVoiceApp {
    type CommandOutput = ();
    type Init = (SingleInstanceLock, AppLaunchOptions);
    type Input = AppMsg;
    type Output = ();
    type Root = adw::ApplicationWindow;
    type Widgets = ();

    fn init_root() -> Self::Root {
        adw::ApplicationWindow::builder()
            .title("BRT ArcVoice")
            .default_width(720)
            .default_height(680)
            .build()
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let (lock, options) = init;
        let xdg = XdgPaths::discover();
        let cfg = AppConfig::load_from_file(&xdg.config_file());
        let dict = Dictionary::load_from_file(&xdg.dictionary_file());
        let lang = UiLang::detect(cfg.ui_language.as_deref());
        let strings = Strings::for_lang(lang);
        let suppress_signals = Rc::new(RefCell::new(true));
        install_highlight_css();

        root.set_title(Some(strings.app_title));

        // HeaderBar + ViewSwitcher
        let header = adw::HeaderBar::new();
        let stack = adw::ViewStack::new();
        let switcher = adw::ViewSwitcher::builder()
            .stack(&stack)
            .policy(adw::ViewSwitcherPolicy::Wide)
            .build();
        header.set_title_widget(Some(&switcher));

        let btn_models = gtk4::Button::new();
        let btn_dict = gtk4::Button::new();
        header.pack_start(&btn_models);
        header.pack_end(&btn_dict);

        let toast_overlay = adw::ToastOverlay::new();
        let banner = adw::Banner::builder().revealed(false).build();

        let body_vbox = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .build();
        body_vbox.append(&banner);
        body_vbox.append(&stack);
        toast_overlay.set_child(Some(&body_vbox));

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&toast_overlay));
        root.set_content(Some(&toolbar));

        // --- Dictation Page ---
        let dict_page = adw::PreferencesPage::new();

        // Hero record group
        let hero_group = adw::PreferencesGroup::new();
        let hero_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(10)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        let status_row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(8)
            .halign(gtk4::Align::Start)
            .valign(gtk4::Align::Center)
            .build();
        let status_spinner = gtk4::Spinner::builder()
            .visible(true)
            .spinning(true)
            .valign(gtk4::Align::Center)
            .build();
        let status_label = gtk4::Label::builder()
            .label(strings.lbl_status_loading)
            .css_classes(["title-3"])
            .halign(gtk4::Align::Start)
            .wrap(true)
            .build();
        status_row.append(&status_spinner);
        status_row.append(&status_label);
        let meter_row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(12)
            .build();
        let timer_label = gtk4::Label::builder()
            .label("00:00")
            .css_classes(["monospace"])
            .build();
        let rms_bar = gtk4::LevelBar::builder()
            .min_value(0.0)
            .max_value(1.0)
            .value(0.0)
            .hexpand(true)
            .valign(gtk4::Align::Center)
            .build();
        meter_row.append(&timer_label);
        meter_row.append(&rms_bar);

        let rec_btn_row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(10)
            .build();
        let btn_record = gtk4::Button::builder()
            .label(strings.btn_record)
            .css_classes(["suggested-action", "pill"])
            .sensitive(false)
            .build();
        let btn_cancel = gtk4::Button::builder()
            .css_classes(["pill"])
            .sensitive(false)
            .build();
        rec_btn_row.append(&btn_record);
        rec_btn_row.append(&btn_cancel);

        hero_box.append(&status_row);
        hero_box.append(&meter_row);
        hero_box.append(&rec_btn_row);
        hero_group.add(&hero_box);
        dict_page.add(&hero_group);

        // Controls group
        let controls_group = adw::PreferencesGroup::new();
        let combo_model = adw::ComboRow::new();
        let combo_mode = adw::ComboRow::builder()
            .model(&gtk4::StringList::new(&[
                strings.lbl_mode_batch,
                strings.lbl_mode_realtime,
            ]))
            .selected(u32::from(cfg.transcription_mode == TranscriptionMode::RealTime))
            .build();
        let lang_row = adw::ActionRow::new();
        let lang_popover_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(6)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(8)
            .margin_end(8)
            .width_request(330)
            .build();
        let lang_search = gtk4::SearchEntry::new();
        let lang_list = gtk4::ListBox::builder()
            .selection_mode(gtk4::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        let lang_scroll = gtk4::ScrolledWindow::builder()
            .min_content_height(260)
            .max_content_height(340)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .child(&lang_list)
            .build();
        lang_popover_box.append(&lang_search);
        lang_popover_box.append(&lang_scroll);
        let lang_popover = gtk4::Popover::builder()
            .child(&lang_popover_box)
            .has_arrow(true)
            .build();
        let lang_button = gtk4::MenuButton::builder()
            .label(strings.lbl_lang_auto)
            .popover(&lang_popover)
            .valign(gtk4::Align::Center)
            .build();
        lang_row.add_suffix(&lang_button);
        let combo_paste = adw::ComboRow::builder()
            .model(&gtk4::StringList::new(&[
                strings.lbl_paste_ctrl_v,
                strings.lbl_paste_ctrl_shift_v,
                strings.lbl_paste_copy_only,
            ]))
            .selected(match cfg.paste_mode {
                PasteMode::CtrlV => 0,
                PasteMode::CtrlShiftV => 1,
                PasteMode::CopyOnly => 2,
            })
            .build();
        let combo_mic = adw::ComboRow::new();
        combo_mic.set_use_markup(false);
        attach_combo_tooltip_factory(&combo_model);
        attach_combo_tooltip_factory(&combo_mode);
        attach_combo_tooltip_factory(&combo_paste);
        attach_combo_tooltip_factory(&combo_mic);
        let btn_refresh_mics = gtk4::Button::builder()
            .icon_name("view-refresh-symbolic")
            .valign(gtk4::Align::Center)
            .css_classes(["flat"])
            .build();
        combo_mic.add_suffix(&btn_refresh_mics);

        controls_group.add(&combo_model);
        controls_group.add(&combo_mode);
        controls_group.add(&lang_row);
        controls_group.add(&combo_paste);
        controls_group.add(&combo_mic);
        dict_page.add(&controls_group);

        // File transcription (Drag-and-Drop + FileDialog)
        let file_group = adw::PreferencesGroup::new();
        let file_row = adw::ActionRow::builder()
            .title_lines(2)
            .build();
        let btn_pick_file = gtk4::Button::builder()
            .valign(gtk4::Align::Center)
            .build();
        file_row.add_suffix(&btn_pick_file);
        file_group.add(&file_row);
        dict_page.add(&file_group);

        // Recent transcript history
        let hist_group = adw::PreferencesGroup::new();
        let btn_clear_hist = gtk4::Button::builder()
            .css_classes(["flat"])
            .build();
        hist_group.set_header_suffix(Some(&btn_clear_hist));
        let history_list = gtk4::ListBox::builder()
            .selection_mode(gtk4::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        hist_group.add(&history_list);
        dict_page.add(&hist_group);

        let dict_tab = stack.add_titled_with_icon(
            &dict_page,
            Some("dictation"),
            strings.tab_dictation,
            "audio-input-microphone-symbolic",
        );

        // --- Settings Page ---
        let settings_page = adw::PreferencesPage::new();

        let behav_group = adw::PreferencesGroup::new();
        let sw_trailing = adw::SwitchRow::builder()
            .active(cfg.trailing_space)
            .build();
        let sw_clipboard = adw::SwitchRow::builder()
            .active(cfg.preserve_clipboard)
            .build();
        let sw_mute = adw::SwitchRow::builder()
            .active(cfg.chimes_muted)
            .build();
        let combo_ui_lang = adw::ComboRow::builder()
            .model(&gtk4::StringList::new(&[
                strings.lbl_ui_lang_system,
                "English",
                "Русский",
            ]))
            .selected(match cfg.ui_language.as_deref() {
                Some("en") => 1,
                Some("ru") => 2,
                _ => 0,
            })
            .build();
        behav_group.add(&sw_trailing);
        behav_group.add(&sw_clipboard);
        behav_group.add(&sw_mute);
        behav_group.add(&combo_ui_lang);
        settings_page.add(&behav_group);

        let vad_group = adw::PreferencesGroup::new();
        let sw_vad_trim = adw::SwitchRow::builder()
            .active(cfg.vad_trim_silence)
            .build();
        let sw_vad_stop = adw::SwitchRow::builder()
            .active(cfg.vad_auto_stop)
            .build();
        let spin_pause = adw::SpinRow::with_range(1.0, 30.0, 0.5);
        spin_pause.set_digits(1);
        spin_pause.set_value((f64::from(cfg.vad_auto_stop_pause_ms) / 1000.0).clamp(1.0, 30.0));
        vad_group.add(&sw_vad_trim);
        vad_group.add(&sw_vad_stop);
        vad_group.add(&spin_pause);
        settings_page.add(&vad_group);

        let gpu_group = adw::PreferencesGroup::new();
        let spin_idle = adw::SpinRow::with_range(0.0, 60.0, 1.0);
        spin_idle.set_value(f64::from(cfg.idle_unload_minutes));
        let sw_keep_tinyasr = adw::SwitchRow::builder()
            .active(cfg.keep_tinyasr_preloaded)
            .build();
        let sw_whisper_live = adw::SwitchRow::builder()
            .active(cfg.whisper_live_experimental)
            .build();
        let sw_gigaam_live = adw::SwitchRow::builder()
            .active(cfg.gigaam_live_experimental)
            .build();
        let hud_labels: Vec<&str> = HudPosition::ALL
            .iter()
            .map(|&p| strings.hud_position_label(p))
            .collect();
        let combo_hud = adw::ComboRow::builder()
            .model(&gtk4::StringList::new(&hud_labels))
            .selected(cfg.hud_position.to_index())
            .build();
        attach_combo_tooltip_factory(&combo_hud);
        gpu_group.add(&spin_idle);
        gpu_group.add(&sw_keep_tinyasr);
        gpu_group.add(&sw_whisper_live);
        gpu_group.add(&sw_gigaam_live);
        gpu_group.add(&combo_hud);
        settings_page.add(&gpu_group);

        let sc_group = adw::PreferencesGroup::new();
        let portal_row = adw::ActionRow::builder()
            .use_markup(false)
            .build();
        let btn_configure_portal = gtk4::Button::builder()
            .valign(gtk4::Align::Center)
            .sensitive(false)
            .build();
        portal_row.add_suffix(&btn_configure_portal);

        let kde_row = adw::ActionRow::builder()
            .subtitle("Ctrl+Alt+S")
            .build();
        let btn_kde = gtk4::Button::builder()
            .valign(gtk4::Align::Center)
            .build();
        kde_row.add_suffix(&btn_kde);

        let cli_row = adw::ActionRow::builder()
            .subtitle("arc-voice --toggle")
            .build();
        let btn_copy_cli = gtk4::Button::builder()
            .icon_name("edit-copy-symbolic")
            .valign(gtk4::Align::Center)
            .css_classes(["flat"])
            .build();
        cli_row.add_suffix(&btn_copy_cli);

        let sw_autostart = adw::SwitchRow::builder()
            .active(cfg.autostart)
            .build();

        sc_group.add(&portal_row);
        sc_group.add(&kde_row);
        sc_group.add(&cli_row);
        sc_group.add(&sw_autostart);
        settings_page.add(&sc_group);

        let settings_tab = stack.add_titled_with_icon(
            &settings_page,
            Some("settings"),
            strings.tab_settings,
            "preferences-system-symbolic",
        );

        // Wire signals -> Relm4 messages
        let tx_ui = sender.input_sender().clone();
        btn_record.connect_clicked({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::ToggleRecord);
            }
        });
        btn_cancel.connect_clicked({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::CancelRecord);
            }
        });
        btn_models.connect_clicked({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::OpenModels);
            }
        });
        btn_dict.connect_clicked({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::OpenDictionary);
            }
        });
        btn_refresh_mics.connect_clicked({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::RefreshMics);
            }
        });
        btn_pick_file.connect_clicked({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::TranscribeFilePrompt);
            }
        });
        btn_clear_hist.connect_clicked({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::ClearHistory);
            }
        });
        btn_configure_portal.connect_clicked({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::ConfigurePortal);
            }
        });
        btn_kde.connect_clicked({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::InstallKdeShortcut);
            }
        });
        btn_copy_cli.connect_clicked({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::CopyText("arc-voice --toggle".into()));
            }
        });

        // Drag-and-Drop onto the main window
        let drop_target = gtk4::DropTarget::new(gtk4::gio::File::static_type(), gtk4::gdk::DragAction::COPY);
        drop_target.connect_drop({
            let tx = tx_ui.clone();
            move |_, value, _, _| {
                if let Ok(file) = value.get::<gtk4::gio::File>() {
                    if let Some(path) = file.path() {
                        let _ = tx.send(AppMsg::TranscribeFilePath(path));
                        return true;
                    }
                }
                false
            }
        });
        root.add_controller(drop_target);

        let sup = Rc::clone(&suppress_signals);
        combo_mode.connect_selected_notify({
            let tx = tx_ui.clone();
            let sup = Rc::clone(&sup);
            move |row| {
                if *sup.borrow() {
                    return;
                }
                let mode = if row.selected() == 1 {
                    TranscriptionMode::RealTime
                } else {
                    TranscriptionMode::Batch
                };
                let _ = tx.send(AppMsg::SetMode(mode));
            }
        });
        combo_paste.connect_selected_notify({
            let tx = tx_ui.clone();
            let sup = Rc::clone(&sup);
            move |row| {
                if *sup.borrow() {
                    return;
                }
                let mode = match row.selected() {
                    1 => PasteMode::CtrlShiftV,
                    2 => PasteMode::CopyOnly,
                    _ => PasteMode::CtrlV,
                };
                let _ = tx.send(AppMsg::SetPasteMode(mode));
            }
        });
        sw_trailing.connect_active_notify({
            let tx = tx_ui.clone();
            move |r| {
                let _ = tx.send(AppMsg::SetTrailingSpace(r.is_active()));
            }
        });
        sw_clipboard.connect_active_notify({
            let tx = tx_ui.clone();
            move |r| {
                let _ = tx.send(AppMsg::SetPreserveClipboard(r.is_active()));
            }
        });
        sw_mute.connect_active_notify({
            let tx = tx_ui.clone();
            let sup = Rc::clone(&sup);
            move |r| {
                if !*sup.borrow() {
                    let _ = tx.send(AppMsg::SetMuteChimes(r.is_active()));
                }
            }
        });
        sw_vad_trim.connect_active_notify({
            let tx = tx_ui.clone();
            move |r| {
                let _ = tx.send(AppMsg::SetVadTrim(r.is_active()));
            }
        });
        sw_vad_stop.connect_active_notify({
            let tx = tx_ui.clone();
            move |r| {
                let _ = tx.send(AppMsg::SetVadAutoStop(r.is_active()));
            }
        });
        spin_pause.connect_value_notify({
            let tx = tx_ui.clone();
            move |r| {
                let ms = (r.value() * 1000.0).round().clamp(1000.0, 30_000.0) as u32;
                let _ = tx.send(AppMsg::SetVadPauseMs(ms));
            }
        });
        spin_idle.connect_value_notify({
            let tx = tx_ui.clone();
            move |r| {
                let _ = tx.send(AppMsg::SetIdleUnloadMin(r.value().round() as u32));
            }
        });
        sw_keep_tinyasr.connect_active_notify({
            let tx = tx_ui.clone();
            move |r| {
                let _ = tx.send(AppMsg::SetKeepTinyAsrPreloaded(r.is_active()));
            }
        });
        sw_whisper_live.connect_active_notify({
            let tx = tx_ui.clone();
            move |r| {
                let _ = tx.send(AppMsg::SetWhisperLiveExp(r.is_active()));
            }
        });
        sw_gigaam_live.connect_active_notify({
            let tx = tx_ui.clone();
            let sup = Rc::clone(&sup);
            move |r| {
                if *sup.borrow() {
                    return;
                }
                let _ = tx.send(AppMsg::SetGigaAmLiveExp(r.is_active()));
            }
        });
        combo_hud.connect_selected_notify({
            let tx = tx_ui.clone();
            let sup = Rc::clone(&sup);
            move |r| {
                if *sup.borrow() {
                    return;
                }
                let pos = HudPosition::from_index(r.selected());
                let _ = tx.send(AppMsg::SetHudPosition(pos));
            }
        });
        combo_ui_lang.connect_selected_notify({
            let tx = tx_ui.clone();
            let sup = Rc::clone(&sup);
            move |r| {
                if *sup.borrow() {
                    return;
                }
                let ov = match r.selected() {
                    1 => Some("en".to_string()),
                    2 => Some("ru".to_string()),
                    _ => None,
                };
                let _ = tx.send(AppMsg::SetUiLanguage(ov));
            }
        });
        sw_autostart.connect_active_notify({
            let tx = tx_ui.clone();
            let sup = Rc::clone(&sup);
            move |r| {
                if !*sup.borrow() {
                    let _ = tx.send(AppMsg::SetAutostart(r.is_active()));
                }
            }
        });

        // Close button hides to tray instead of quitting when tray is active.
        root.connect_close_request({
            let tx = tx_ui.clone();
            move |_| {
                let _ = tx.send(AppMsg::HideOrQuit);
                gtk4::glib::Propagation::Stop
            }
        });

        // Spawn backend controller
        let ctrl_tx = tx_ui.clone();
        let forward = move |ev| {
            let _ = ctrl_tx.send(AppMsg::ControllerEv(ev));
        };
        let controller = if options.smoke_gui {
            Controller::spawn_with_all_hooks(
                xdg.clone(), cfg.clone(), dict.clone(),
                crate::controller::default_backend_factory(),
                Box::new(crate::controller::DisabledOutputSink),
                Box::new(|_, _| anyhow::bail!("Capture disabled during GUI smoke test")),
                false, None, forward,
            )
        } else {
            Controller::spawn(xdg.clone(), cfg.clone(), dict.clone(), forward)
        };
        let controller_arc = Arc::new(Mutex::new(Some(controller)));

        // Spawn IPC server backed by the controller
        let ipc_ctrl = Arc::clone(&controller_arc);
        let ipc_tx = tx_ui.clone();
        let ipc = match IpcServer::bind(xdg.ipc_socket(), move |cmd| match cmd {
            IpcCommand::Toggle => {
                let _ = ipc_tx.send(AppMsg::ToggleRecord);
                "ok:toggle".to_string()
            }
            IpcCommand::Start => {
                if let Ok(g) = ipc_ctrl.lock() {
                    if let Some(c) = g.as_ref() {
                        c.send(ControllerCommand::Start);
                    }
                }
                "ok:start".to_string()
            }
            IpcCommand::Stop => {
                if let Ok(g) = ipc_ctrl.lock() {
                    if let Some(c) = g.as_ref() {
                        c.send(ControllerCommand::Stop);
                    }
                }
                "ok:stop".to_string()
            }
            IpcCommand::Cancel => {
                let _ = ipc_tx.send(AppMsg::CancelRecord);
                "ok:cancel".to_string()
            }
            IpcCommand::Show => {
                let _ = ipc_tx.send(AppMsg::ShowWindow);
                "ok:show".to_string()
            }
            IpcCommand::Status => {
                let st = ipc_ctrl
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(|c| c.status().state.ipc_status()))
                    .unwrap_or_else(|| "idle".to_string());
                st
            }
            IpcCommand::Quit => {
                let _ = ipc_tx.send(AppMsg::Quit);
                "ok:quit".to_string()
            }
        }) {
            Ok(srv) => Some(srv),
            Err(err) => {
                log::warn!("failed to bind IPC socket: {}", crate::logging::failure(&err));
                None
            }
        };

        // Spawn system tray
        let tray_tx = tx_ui.clone();
        let tray = if options.smoke_gui { TrayController::default() } else { TrayController::spawn(
            TraySnapshot {
                lang,
                status_text: strings.lbl_status_loading.to_string(),
                active_model: cfg.active_model.clone(),
                paste_mode: cfg.paste_mode,
                chimes_muted: cfg.chimes_muted,
                ..Default::default()
            },
            move |action| {
                let _ = tray_tx.send(AppMsg::Tray(action));
            },
        ) };

        // Build floating HUD (layer-shell or clean no-op fallback on GNOME)
        let hud = HudOverlay::new(cfg.hud_position);

        // Start xdg-desktop-portal GlobalShortcuts (skip prompt dialog in --smoke-gui mode)
        let portal_ev_tx = tx_ui.clone();
        let portal_st_tx = tx_ui.clone();
        let portal = if options.smoke_gui {
            portal_row.set_sensitive(false);
            PortalShortcutsHandle::disabled()
        } else {
            PortalShortcutsHandle::spawn(
                move |ev| {
                    let _ = portal_ev_tx.send(AppMsg::PortalEvent(ev));
                },
                move |st| {
                    let _ = portal_st_tx.send(AppMsg::PortalStatus(st));
                },
            )
        };

        // Model & mic selection handlers referencing dynamic lists via state updates
        let model_ids_slot: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let mic_names_slot: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(vec![None]));

        // The labels are also applied on startup, using the same bindings as a locale change.
        let translate_extra = move |s: &Strings| {
            dict_tab.set_title(Some(s.tab_dictation));
            settings_tab.set_title(Some(s.tab_settings));
            btn_models.set_label(s.btn_models);
            btn_dict.set_label(s.btn_dictionary);
            controls_group.set_title(s.grp_controls);
            file_group.set_title(s.grp_file_transcribe);
            file_row.set_title(s.lbl_drop_hint);
            btn_pick_file.set_label(s.btn_transcribe_file);
            hist_group.set_title(s.grp_history);
            btn_clear_hist.set_label(s.btn_clear);
            behav_group.set_title(s.grp_behavior);
            sw_trailing.set_title(s.lbl_trailing_space);
            sw_clipboard.set_title(s.lbl_preserve_clipboard);
            combo_ui_lang.set_title(s.lbl_ui_language);
            vad_group.set_title(s.grp_vad);
            sw_vad_trim.set_title(s.lbl_vad_trim);
            sw_vad_stop.set_title(s.lbl_vad_auto_stop);
            gpu_group.set_title(s.grp_gpu_and_live);
            sw_keep_tinyasr.set_title(s.lbl_keep_tinyasr_preloaded);
            sw_keep_tinyasr.set_subtitle(s.lbl_keep_tinyasr_preloaded_sub);
            combo_hud.set_title(s.lbl_hud_position);
            sc_group.set_title(s.grp_shortcuts);
            kde_row.set_title(s.lbl_kde_shortcut);
            cli_row.set_title(s.lbl_cli_fallback);
            btn_copy_cli.set_tooltip_text(Some(s.btn_copy));
            spin_pause.set_title(s.lbl_vad_pause_sec);
            spin_pause.set_subtitle(s.lbl_vad_pause_sub);
            spin_idle.set_title(s.lbl_idle_unload);
            spin_idle.set_subtitle(s.lbl_idle_unload_sub);
            relabel_combo(&combo_ui_lang, &[s.lbl_ui_lang_system, "English", "Русский"]);
            let labels: Vec<_> = HudPosition::ALL.iter().map(|&p| s.hud_position_label(p)).collect();
            relabel_combo(&combo_hud, &labels);
        };
        let widgets = AppWidgets {
            translate_extra: Box::new(translate_extra),
            stack,
            toast_overlay,
            banner,
            status_spinner,
            status_label,
            timer_label,
            rms_bar,
            btn_record,
            btn_cancel,
            combo_model: combo_model.clone(),
            combo_mode,
            lang_row,
            lang_button,
            lang_popover,
            lang_search: lang_search.clone(),
            lang_list,
            combo_paste,
            combo_mic: combo_mic.clone(),
            btn_refresh_mics,
            btn_kde,
            sw_autostart,
            sw_mute,
            sw_whisper_live,
            sw_gigaam_live,
            history_list,
            portal_row,
            btn_configure_portal,
        };
        widgets.translate(strings);
        if options.smoke_gui {
            widgets.btn_kde.set_sensitive(false);
            widgets.sw_autostart.set_sensitive(false);
        }

        let tx = tx_ui.clone();
        let manager = ModelsManager::new(xdg.clone(), move |event| {
            let _ = tx.send(AppMsg::ModelsDialog(event));
        });
        let mut model = Self {
            manager,
            xdg,
            cfg,
            dict,
            lang,
            strings,
            engine_state: EngineState::Idle,
            inventory: ModelInventory::default(),
            model_ids: Rc::clone(&model_ids_slot),
            mic_sources: Vec::new(),
            mic_names: Rc::clone(&mic_names_slot),
            active_model_langs: Vec::new(),
            portal_status: None,
            uinput_warning: false,
            pending_save: Rc::default(),
            pending_model_switch: None,
            history_items: Vec::new(),
            history_dirty: false,
            copying: false,
            queued_copy: None,
            last_partial: String::new(),
            fallback_banner: None,
            smoke_gui: options.smoke_gui,
            smoke_printed: false,
            suppress_signals: Rc::clone(&suppress_signals),
            controller: controller_arc,
            tray,
            hud,
            portal,
            _ipc: ipc,
            _lock: Some(lock),
            widgets,
        };

        model.refresh_portal();
        model.refresh_model_combo();
        model.scan_mics(&sender, false);
        model.refresh_mic_combo();
        model.refresh_language_ui(&sender);
        model.rebuild_history_list(&sender);

        // Live cross-language search inside the language picker popover.
        let search_tx = sender.input_sender().clone();
        lang_search.connect_search_changed(move |_| {
            let _ = search_tx.send(AppMsg::SearchLanguage);
        });

        let sup_m = Rc::clone(&suppress_signals);
        let m_ids = Rc::clone(&model_ids_slot);
        combo_model.connect_selected_notify({
            let tx = tx_ui.clone();
            move |row| {
                if *sup_m.borrow() {
                    return;
                }
                if let Some(id) = m_ids.borrow().get(row.selected() as usize).cloned() {
                    let _ = tx.send(AppMsg::SelectModelId(id));
                }
            }
        });

        let sup_mic = Rc::clone(&suppress_signals);
        let m_names = Rc::clone(&mic_names_slot);
        combo_mic.connect_selected_notify({
            let tx = tx_ui.clone();
            move |row| {
                if *sup_mic.borrow() {
                    return;
                }
                if let Some(name) = m_names.borrow().get(row.selected() as usize).cloned() {
                    let _ = tx.send(AppMsg::SetMicrophone(name));
                }
            }
        });

        // In --smoke-gui mode, guarantee automatic exit if IPC --quit does not arrive.
        if options.smoke_gui {
            let tx_quit = tx_ui.clone();
            gtk4::glib::timeout_add_local_once(Duration::from_secs(15), move || {
                let _ = tx_quit.send(AppMsg::Quit);
            });
        }

        if options.minimized && model.tray.is_active() {
            root.set_visible(false);
        } else {
            root.present();
        }

        model.sync_tray();
        ComponentParts { model, widgets: () }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>, root: &Self::Root) {
        match msg {
            AppMsg::ControllerEv(ev) => match ev {
                ControllerEvent::InventoryUpdated(inventory) => {
                    self.inventory = inventory;
                    self.manager.sync(&self.cfg, &self.inventory, &self.engine_state);
                    self.refresh_model_combo();
                    self.sync_tray();
                }
                ControllerEvent::StateChanged(next) => {
                    match &next {
                        EngineState::Ready { model_id, .. }
                        | EngineState::Standby { model_id, .. } => {
                            if self.cfg.active_model != *model_id {
                                self.cfg.active_model = model_id.clone();
                                self.persist_config();
                            }
                            if self.fallback_banner.take().is_some() {
                                self.refresh_banner();
                            }
                            self.refresh_model_combo();
                            self.refresh_language_ui(&sender);
                        }
                        EngineState::Recording { .. } => {
                            self.last_partial.clear();
                        }
                        _ => {}
                    }
                    self.engine_state = next;
                    self.manager.sync(&self.cfg, &self.inventory, &self.engine_state);
                    self.update_state_widgets(root.is_visible());
                    self.maybe_print_smoke();
                }
                ControllerEvent::RecordingTick { elapsed_sec, rms } => {
                    if root.is_visible() {
                        self.widgets.timer_label.set_text(&format_elapsed(elapsed_sec));
                        let scaled = (f64::from(rms) * 8.0).clamp(0.0, 1.0);
                        self.widgets.rms_bar.set_value(scaled);
                    }
                    self.hud
                        .update_recording(self.strings, elapsed_sec, rms, &self.last_partial);
                }
                ControllerEvent::PartialText(text) => {
                    self.last_partial = text;
                    self.hud.update_partial(&self.last_partial);
                }
                ControllerEvent::TranscriptCompleted(entry) => {
                    self.last_partial.clear();
                    self.history_items.insert(0, entry);
                    if self.history_items.len() > 20 {
                        self.history_items.truncate(20);
                    }
                    if root.is_visible() {
                        self.rebuild_history_list(&sender);
                    } else {
                        self.history_dirty = true;
                    }
                }
                ControllerEvent::HistoryCleared => {
                    self.history_items.clear();
                    if root.is_visible() {
                        self.rebuild_history_list(&sender);
                    } else {
                        self.history_dirty = true;
                    }
                }
                ControllerEvent::ModelLanguages(langs) => {
                    self.active_model_langs = langs;
                    self.refresh_language_ui(&sender);
                }
                ControllerEvent::FallbackNotice(notice) => {
                    let msg = format_fallback_notice(&notice, self.strings);
                    self.fallback_banner = Some(notice);
                    self.widgets.banner.set_title(&msg);
                    self.widgets.banner.set_revealed(true);
                }
                ControllerEvent::UinputUnavailable => {
                    self.uinput_warning = true;
                    self.widgets
                        .banner
                        .set_title(self.strings.lbl_banner_uinput_missing);
                    self.widgets.banner.set_revealed(true);
                }
                ControllerEvent::OutputFailed(problem) => {
                    use crate::controller::OutputFailure;
                    self.toast(match problem {
                        OutputFailure::Copy => self.strings.err_output_copy,
                        OutputFailure::Changed => self.strings.err_output_changed,
                        OutputFailure::Restore => self.strings.err_output_restore,
                    });
                }
                ControllerEvent::CaptureFailed(problem) => {
                    use crate::controller::CaptureFailure;
                    self.toast(match problem {
                        CaptureFailure::InputLost => self.strings.err_capture_lost,
                        CaptureFailure::Overloaded => self.strings.err_capture_overload,
                    });
                }
                ControllerEvent::Error(err) => {
                    self.toast(&err);
                }
                ControllerEvent::ShowWindow => {
                    root.present();
                }
                ControllerEvent::QuitRequested => {
                    root.application().inspect(|a| a.quit());
                }
            },
            AppMsg::Tray(action) => match action {
                TrayAction::Toggle => self.send_cmd(ControllerCommand::Toggle),
                TrayAction::Cancel => self.send_cmd(ControllerCommand::Cancel),
                TrayAction::SelectModel(id) => {
                    self.schedule_model_switch(id, &sender);
                }
                TrayAction::SelectPasteMode(mode) => {
                    self.cfg.paste_mode = mode;
                    *self.suppress_signals.borrow_mut() = true;
                    self.widgets.combo_paste.set_selected(match mode {
                        PasteMode::CtrlV => 0,
                        PasteMode::CtrlShiftV => 1,
                        PasteMode::CopyOnly => 2,
                    });
                    *self.suppress_signals.borrow_mut() = false;
                    self.save_and_push_cfg();
                }
                TrayAction::ToggleMuteChimes(muted) => {
                    self.cfg.chimes_muted = muted;
                    *self.suppress_signals.borrow_mut() = true;
                    self.widgets.sw_mute.set_active(muted);
                    *self.suppress_signals.borrow_mut() = false;
                    self.save_and_push_cfg();
                }
                TrayAction::ShowWindow => {
                    root.present();
                    self.update_state_widgets(true);
                    if self.history_dirty {
                        self.history_dirty = false;
                        self.rebuild_history_list(&sender);
                    }
                }
                TrayAction::Quit => {
                    self.shutdown_all();
                    root.application().inspect(|a| a.quit());
                }
            },
            AppMsg::PortalEvent(PortalShortcutEvent::Toggle) => {
                self.send_cmd(ControllerCommand::Toggle);
            }
            AppMsg::PortalEvent(PortalShortcutEvent::Cancel) => {
                self.send_cmd(ControllerCommand::Cancel);
            }
            AppMsg::PortalStatus(status) => {
                self.portal_status = Some(status);
                self.refresh_portal();
            }
            AppMsg::ToggleRecord => self.send_cmd(ControllerCommand::Toggle),
            AppMsg::CancelRecord => self.send_cmd(ControllerCommand::Cancel),
            AppMsg::RefreshMics => self.scan_mics(&sender, true),
            AppMsg::MicsReady { sources, manual } => {
                self.widgets.btn_refresh_mics.set_sensitive(true);
                if sources.is_none() && manual {
                    self.toast(self.strings.err_mic_list);
                }
                self.mic_sources = sources.unwrap_or_default();
                self.refresh_mic_combo();
            }
            AppMsg::OpenModels => {
                self.manager.sync(&self.cfg, &self.inventory, &self.engine_state);
                self.manager.open(root, self.lang);
            }
            AppMsg::OpenDictionary => {
                let tx = sender.input_sender().clone();
                show_dict_dialog(
                    root,
                    self.lang,
                    self.xdg.dictionary_file(),
                    self.dict.clone(),
                    move |d| {
                        let _ = tx.send(AppMsg::DictionarySaved(d));
                    },
                );
            }
            AppMsg::TranscribeFilePrompt => {
                let dialog = gtk4::FileDialog::builder()
                    .title(self.strings.btn_transcribe_file)
                    .build();
                let tx = sender.input_sender().clone();
                dialog.open(Some(root), gtk4::gio::Cancellable::NONE, move |res| {
                    if let Ok(file) = res {
                        if let Some(path) = file.path() {
                            let _ = tx.send(AppMsg::TranscribeFilePath(path));
                        }
                    }
                });
            }
            AppMsg::TranscribeFilePath(path) => {
                self.send_cmd(ControllerCommand::TranscribeFile(path));
            }
            AppMsg::CopyText(text) => {
                if self.copying {
                    self.queued_copy = Some(text);
                } else {
                    self.copying = true;
                    let tx = sender.input_sender().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(AppMsg::CopyFinished(copy_text(&text).is_ok()));
                    });
                }
            }
            AppMsg::ClearHistory => self.send_cmd(ControllerCommand::ClearHistory),
            AppMsg::SelectModelId(id) => {
                if ModelKind::from_id(&id).is_ok() {
                    self.schedule_model_switch(id, &sender);
                }
            }
            AppMsg::CommitModelSwitch(id) => {
                self.pending_model_switch = None;
                self.send_cmd(ControllerCommand::SwitchModel(id));
            }
            AppMsg::SetMode(mode) => {
                if mode == TranscriptionMode::RealTime {
                    match ModelKind::from_id(&self.cfg.active_model) {
                        Ok(ModelKind::WhisperLargeV3) => {
                            self.revert_mode_combo_to_batch();
                            self.toast(self.strings.lbl_whisper_v3_batch_only_toast);
                            return;
                        }
                        Ok(ModelKind::WhisperLargeV3Turbo) if !self.cfg.whisper_live_experimental => {
                            self.revert_mode_combo_to_batch();
                            self.widgets.stack.set_visible_child_name("settings");
                            flash_row_highlight(&self.widgets.sw_whisper_live);
                            self.toast(self.strings.lbl_enable_exp_live_toast);
                            return;
                        }
                        Ok(ModelKind::GigaAmV3E2eRnnt) if !self.cfg.gigaam_live_experimental => {
                            self.revert_mode_combo_to_batch();
                            self.widgets.stack.set_visible_child_name("settings");
                            flash_row_highlight(&self.widgets.sw_gigaam_live);
                            self.toast(self.strings.lbl_enable_exp_live_toast);
                            return;
                        }
                        _ => {}
                    }
                }
                self.cfg.transcription_mode = mode;
                self.update_mode_subtitle();
                self.save_and_push_cfg();
                if mode == TranscriptionMode::RealTime
                    && self.cfg.vad_auto_stop
                    && !self.cfg.realtime_autostop_warning_dismissed
                {
                    let tx = sender.input_sender().clone();
                    show_checkbox_warning_dialog(
                        root,
                        self.strings.title_rt_autostop_warn,
                        self.strings.body_rt_autostop_warn,
                        self.strings.lbl_dont_show_again,
                        None,
                        self.strings.btn_ok,
                        move |_, dont_show_again| {
                            let _ = tx.send(AppMsg::DismissRtAutoStopWarn { dont_show_again });
                        },
                    );
                }
            }
            AppMsg::ConfirmGigaAmLive {
                enable,
                dont_show_again,
            } => {
                if dont_show_again {
                    self.cfg.gigaam_live_warning_dismissed = true;
                }
                self.cfg.gigaam_live_experimental = enable;
                if !enable {
                    *self.suppress_signals.borrow_mut() = true;
                    self.widgets.sw_gigaam_live.set_active(false);
                    *self.suppress_signals.borrow_mut() = false;
                }
                self.update_mode_subtitle();
                self.save_and_push_cfg();
            }
            AppMsg::DismissRtAutoStopWarn { dont_show_again } => {
                if dont_show_again {
                    self.cfg.realtime_autostop_warning_dismissed = true;
                    self.save_and_push_cfg();
                }
            }
            AppMsg::SearchLanguage => {
                let query = self.widgets.lang_search.text();
                self.rebuild_language_list(query.as_str(), &sender);
            }
            AppMsg::SetLanguage(lang) => {
                self.cfg.language = lang;
                self.refresh_language_ui(&sender);
                self.save_and_push_cfg();
            }
            AppMsg::SetPasteMode(mode) => {
                self.cfg.paste_mode = mode;
                self.save_and_push_cfg();
            }
            AppMsg::SetMicrophone(mic) => {
                self.cfg.microphone = mic;
                self.refresh_mic_combo();
                self.save_and_push_cfg();
            }
            AppMsg::SetTrailingSpace(v) => {
                self.cfg.trailing_space = v;
                self.save_and_push_cfg();
            }
            AppMsg::SetPreserveClipboard(v) => {
                self.cfg.preserve_clipboard = v;
                self.save_and_push_cfg();
            }
            AppMsg::SetMuteChimes(v) => {
                self.cfg.chimes_muted = v;
                self.save_and_push_cfg();
            }
            AppMsg::SetVadTrim(v) => {
                self.cfg.vad_trim_silence = v;
                self.save_and_push_cfg();
            }
            AppMsg::SetVadAutoStop(v) => {
                self.cfg.vad_auto_stop = v;
                self.save_and_push_cfg();
                if v && self.cfg.transcription_mode == TranscriptionMode::RealTime
                    && !self.cfg.realtime_autostop_warning_dismissed
                {
                    let tx = sender.input_sender().clone();
                    show_checkbox_warning_dialog(
                        root,
                        self.strings.title_rt_autostop_warn,
                        self.strings.body_rt_autostop_warn,
                        self.strings.lbl_dont_show_again,
                        None,
                        self.strings.btn_ok,
                        move |_, dont_show_again| {
                            let _ = tx.send(AppMsg::DismissRtAutoStopWarn { dont_show_again });
                        },
                    );
                }
            }
            AppMsg::SetVadPauseMs(v) => {
                self.cfg.vad_auto_stop_pause_ms = v;
                self.apply_spin_change(&sender);
            }
            AppMsg::SetIdleUnloadMin(v) => {
                self.cfg.idle_unload_minutes = v;
                self.apply_spin_change(&sender);
            }
            AppMsg::SettingsWriteFailed => self.toast(self.strings.err_settings_save),
            AppMsg::SetKeepTinyAsrPreloaded(v) => {
                self.cfg.keep_tinyasr_preloaded = v;
                self.save_and_push_cfg();
            }
            AppMsg::SetWhisperLiveExp(v) => {
                self.cfg.whisper_live_experimental = v;
                self.update_mode_subtitle();
                self.save_and_push_cfg();
            }
            AppMsg::SetGigaAmLiveExp(v) => {
                if v && !self.cfg.gigaam_live_warning_dismissed {
                    let tx = sender.input_sender().clone();
                    show_checkbox_warning_dialog(
                        root,
                        self.strings.title_gigaam_live_warn,
                        self.strings.body_gigaam_live_warn,
                        self.strings.lbl_dont_show_again,
                        Some(self.strings.btn_switch_batch),
                        self.strings.btn_continue,
                        move |enable, dont_show_again| {
                            let _ = tx.send(AppMsg::ConfirmGigaAmLive {
                                enable,
                                dont_show_again,
                            });
                        },
                    );
                    return;
                }
                self.cfg.gigaam_live_experimental = v;
                self.update_mode_subtitle();
                self.save_and_push_cfg();
            }
            AppMsg::SetHudPosition(pos) => {
                self.cfg.hud_position = pos;
                self.hud.set_position(pos);
                self.save_and_push_cfg();
            }
            AppMsg::SetUiLanguage(ov) => {
                self.lang = UiLang::detect(ov.as_deref());
                self.strings = Strings::for_lang(self.lang);
                self.cfg.ui_language = ov;
                *self.suppress_signals.borrow_mut() = true;
                self.widgets.translate(self.strings);
                *self.suppress_signals.borrow_mut() = false;
                self.refresh_banner();
                self.refresh_portal();
                self.refresh_model_combo();
                self.refresh_mic_combo();
                self.refresh_language_ui(&sender);
                self.rebuild_history_list(&sender);
                self.update_state_widgets(root.is_visible());
                self.save_and_push_cfg();
            }
            AppMsg::SetAutostart(enabled) => {
                if self.smoke_gui || !self.widgets.sw_autostart.is_sensitive() {
                    return;
                }
                self.widgets.sw_autostart.set_sensitive(false);
                let tx = sender.input_sender().clone();
                let job = std::thread::Builder::new()
                    .name("arcvoice-autostart".into())
                    .spawn(move || {
                        let outcome = persistent_executable().and_then(|exe| {
                            set_autostart(enabled, &exe, DESKTOP_ICON)
                        });
                        if let Err(e) = &outcome {
                            log::warn!("Autostart update failed: {}", crate::logging::failure(e));
                        }
                        let _ = tx.send(AppMsg::AutostartFinished { enabled, success: outcome.is_ok() });
                    });
                if job.is_err() {
                    sender.input(AppMsg::AutostartFinished { enabled, success: false });
                }
            }
            AppMsg::AutostartFinished { enabled, success } => {
                self.widgets.sw_autostart.set_sensitive(true);
                if success {
                    self.cfg.autostart = enabled;
                    self.save_and_push_cfg();
                } else {
                    *self.suppress_signals.borrow_mut() = true;
                    self.widgets.sw_autostart.set_active(self.cfg.autostart);
                    *self.suppress_signals.borrow_mut() = false;
                    self.toast(self.strings.err_autostart);
                }
            }
            AppMsg::ConfigurePortal => self.portal.configure(),
            AppMsg::InstallKdeShortcut => {
                if self.smoke_gui || !self.widgets.btn_kde.is_sensitive() {
                    return;
                }
                self.widgets.btn_kde.set_sensitive(false);
                self.widgets.btn_kde.set_label(self.strings.lbl_kde_registering);
                let tx = sender.input_sender().clone();
                let job = std::thread::Builder::new()
                    .name("arcvoice-kde-shortcut".into())
                    .spawn(move || {
                        let outcome = persistent_executable()
                            .and_then(|exe| install_kde_shortcut(&exe, DESKTOP_ICON));
                        if let Err(e) = &outcome {
                            log::warn!("KDE shortcut failed: {}", crate::logging::failure(e));
                        }
                        let _ = tx.send(AppMsg::KdeFinished(outcome.is_ok()));
                    });
                if job.is_err() {
                    sender.input(AppMsg::KdeFinished(false));
                }
            }
            AppMsg::KdeFinished(success) => {
                self.widgets.btn_kde.set_sensitive(true);
                self.widgets.btn_kde.set_label(self.strings.btn_install_kde_shortcut);
                self.toast(if success {
                    self.strings.lbl_kde_installed
                } else {
                    self.strings.err_kde_register
                });
            }
            AppMsg::CopyFinished(success) => {
                self.copying = false;
                if let Some(text) = self.queued_copy.take() {
                    sender.input(AppMsg::CopyText(text));
                } else {
                    self.toast(if success { self.strings.lbl_copied } else { self.strings.err_copy });
                }
            }
            AppMsg::ModelsDialog(ev) => match ev {
                ModelsDialogEvent::FolderChanged(folder, path) => {
                    folder.apply(&mut self.cfg, path);
                    self.save_and_push_cfg();
                    self.manager.sync(&self.cfg, &self.inventory, &self.engine_state);
                }
                ModelsDialogEvent::SelectModel(id) => {
                    self.cfg.active_model = id.clone();
                    self.save_and_push_cfg();
                    self.refresh_model_combo();
                    self.send_cmd(ControllerCommand::SwitchModel(id));
                }
                ModelsDialogEvent::ModelsChanged => {
                    self.send_cmd(ControllerCommand::RefreshModels);
                    self.refresh_model_combo();
                    self.sync_tray();
                }
            },
            AppMsg::DictionarySaved(dict) => {
                self.dict = dict.clone();
                self.send_cmd(ControllerCommand::UpdateDictionary(dict));
            }
            AppMsg::HideOrQuit => {
                if self.tray.is_active() {
                    self.widgets.status_spinner.stop();
                    root.set_visible(false);
                } else {
                    self.shutdown_all();
                    root.application().inspect(|a| a.quit());
                }
            }
            AppMsg::ShowWindow => {
                root.present();
                self.update_state_widgets(true);
                if self.history_dirty {
                    self.history_dirty = false;
                    self.rebuild_history_list(&sender);
                }
            }
            AppMsg::Quit => {
                self.shutdown_all();
                root.application().inspect(|a| a.quit());
            }
        }
    }
}
