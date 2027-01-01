// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Model Manager. Application-owned jobs outlive any individual GTK window.

use crate::asr::{
    ModelKind, gpu_cache,
    openvino_rt::{resolve_runtime_layout, runtime_storage},
};
use crate::config::{AppConfig, XdgPaths};
use crate::controller::{
    EngineState, ModelAvailability, ModelInventory, effective_models_dir, manifest_for_model,
};
use crate::model_paths::{ImportError, validate_model_dir, validate_tiny_folder};
use crate::store::{
    self,
    downloader::{DownloadProgress, available_disk_bytes},
    hf_catalog::{self, TinyAsrPackInfo},
    runtime, tiny,
    transfers::TransferService,
};
use crate::ui::i18n::{Strings, UiLang};
use adw::prelude::*;
use gtk4::{Align, Button, glib};
use libadwaita as adw;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

#[derive(Clone, Debug)]
pub enum ModelsDialogEvent {
    FolderChanged(Folder, Option<PathBuf>),
    SelectModel(String),
    ModelsChanged,
}

#[derive(Clone, Debug)]
pub enum Folder {
    Storage,
    Runtime,
    Model(String),
}
impl Folder {
    pub fn apply(&self, cfg: &mut AppConfig, path: Option<PathBuf>) {
        match self {
            Self::Storage => cfg.custom_models_dir = path,
            Self::Runtime => cfg.custom_runtime_dir = path,
            Self::Model(id) => {
                if let Some(dir) = path {
                    cfg.custom_model_paths.insert(id.clone(), dir);
                } else {
                    cfg.custom_model_paths.remove(id);
                }
            }
        }
    }

    fn validate(&self, path: &Path, s: &Strings) -> Result<PathBuf, String> {
        if store::is_staging_path(path) {
            return Err(s.err_import_staging.to_owned());
        }
        let result = match self {
            Self::Storage => {
                if path.is_absolute() {
                    Ok(path.to_owned())
                } else {
                    Err(ImportError::Relative)
                }
            }
            Self::Runtime => {
                return resolve_runtime_layout(path)
                    .map(|_| path.to_owned())
                    .ok_or_else(|| s.err_invalid_runtime_dir.to_owned());
            }
            Self::Model(id) if id == "tinyasr" => validate_tiny_folder(path),
            Self::Model(id) => validate_model_dir(
                &ModelKind::from_id(id).map_err(|_| s.err_invalid_model_dir.to_owned())?,
                path,
            ),
        };
        result.map_err(|error| match error {
            ImportError::Missing(names) => format!("{}: {names}", s.err_import_missing),
            ImportError::WhisperVariant(n) => {
                format!("{}: decoder_layers={n}", s.err_import_layers)
            }
            ImportError::Relative => s.err_import_absolute.into(),
            ImportError::Staging => s.err_import_staging.into(),
            ImportError::Ambiguous => s.err_import_ambiguous.into(),
            ImportError::Pack => s.err_invalid_model_dir.into(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Installed,
    NeedsRuntime,
    Active,
    Standby,
    Loading,
}
impl Badge {
    pub fn for_model(id: &str, state: &EngineState, runnable: bool) -> Self {
        if !runnable {
            return Self::NeedsRuntime;
        }
        match state {
            EngineState::Ready { model_id, .. }
            | EngineState::Recording { model_id, .. }
            | EngineState::Transcribing { model_id }
                if model_id == id =>
            {
                Self::Active
            }
            EngineState::Standby { model_id, .. } if model_id == id => Self::Standby,
            EngineState::LoadingModel(model_id) if model_id == id => Self::Loading,
            _ => Self::Installed,
        }
    }
}

struct View {
    window: adw::Window,
    lang: UiLang,
    error: adw::Banner,
    progress: gtk4::ProgressBar,
    cancel: Button,
    storage: gtk4::ListBox,
    runtime: gtk4::ListBox,
    gpu: gtk4::ListBox,
    tiny: gtk4::ListBox,
    search: gtk4::SearchEntry,
    catalog_status: gtk4::Label,
    retry: Button,
    spinner: gtk4::Spinner,
}

fn group(page: &adw::PreferencesPage, title: &str) -> gtk4::ListBox {
    let group = adw::PreferencesGroup::builder().title(title).build();
    let list = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    group.add(&list);
    page.add(&group);
    list
}

fn row(title: &str, subtitle: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title_lines(2)
        .subtitle_lines(3)
        .build();
    row.set_use_markup(false);
    row.set_title(title);
    row.set_subtitle(subtitle);
    if !subtitle.is_empty() {
        row.set_tooltip_text(Some(subtitle));
    }
    row
}

fn button(label: &str) -> Button {
    Button::builder().label(label).valign(Align::Center).build()
}

fn icon(name: &str, tip: &str) -> Button {
    Button::builder()
        .icon_name(name)
        .tooltip_text(tip)
        .valign(Align::Center)
        .css_classes(["flat"])
        .build()
}

fn clear(list: &gtk4::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

impl View {
    fn new(parent: &impl IsA<gtk4::Window>, lang: UiLang) -> Self {
        let s = Strings::for_lang(lang);
        let window = adw::Window::builder()
            .title(s.title_models_dialog)
            .transient_for(parent)
            .modal(true)
            .default_width(760)
            .default_height(720)
            .build();
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        let error = adw::Banner::builder()
            .revealed(false)
            .use_markup(false)
            .build();
        toolbar.add_top_bar(&error);
        let bar = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(12)
            .margin_start(16)
            .margin_end(16)
            .build();
        let progress = gtk4::ProgressBar::builder()
            .show_text(true)
            .hexpand(true)
            .valign(Align::Center)
            .visible(false)
            .build();
        let cancel = button(s.btn_cancel);
        cancel.set_visible(false);
        bar.append(&progress);
        bar.append(&cancel);
        toolbar.add_top_bar(&bar);
        let page = adw::PreferencesPage::new();
        let storage = group(&page, s.lbl_models_dir);
        let runtime = group(&page, s.grp_runtime);
        let gpu = group(&page, s.grp_gpu_models);
        let section = adw::PreferencesGroup::builder()
            .title(s.grp_tinyasr_packs)
            .build();
        let search = gtk4::SearchEntry::builder()
            .placeholder_text(s.lbl_search_packs)
            .hexpand(true)
            .build();
        let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let retry = button(s.btn_retry);
        let spinner = gtk4::Spinner::new();
        controls.append(&search);
        controls.append(&spinner);
        controls.append(&retry);
        let catalog_status = gtk4::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label"])
            .build();
        section.add(&controls);
        section.add(&catalog_status);
        let tiny = gtk4::ListBox::builder()
            .selection_mode(gtk4::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        section.add(&tiny);
        page.add(&section);
        toolbar.set_content(Some(&page));
        window.set_content(Some(&toolbar));
        Self {
            window,
            lang,
            error,
            progress,
            cancel,
            storage,
            runtime,
            gpu,
            tiny,
            search,
            catalog_status,
            retry,
            spinner,
        }
    }
}

/// All mutable UI state stays on the GTK thread. Worker threads receive only
/// owned paths, specs and cancellation flags. No widget owns the manager.
pub struct ModelsManager {
    xdg: XdgPaths,
    cfg: RefCell<AppConfig>,
    inventory: RefCell<ModelInventory>,
    engine: RefCell<EngineState>,
    view: RefCell<Option<View>>,
    transfer: RefCell<TransferService>,
    cancelled: Cell<bool>,
    catalog: RefCell<Vec<TinyAsrPackInfo>>,
    fetching: Cell<bool>,
    offline: Cell<bool>,
    stop: Arc<AtomicBool>,
    error: RefCell<Option<String>>,
    emit: Box<dyn Fn(ModelsDialogEvent)>,
}

impl ModelsManager {
    pub fn new(xdg: XdgPaths, emit: impl Fn(ModelsDialogEvent) + 'static) -> Rc<Self> {
        Rc::new(Self {
            xdg,
            cfg: RefCell::new(AppConfig::default()),
            inventory: RefCell::default(),
            engine: RefCell::new(EngineState::Idle),
            view: RefCell::default(),
            transfer: RefCell::default(),
            cancelled: Cell::new(false),
            catalog: RefCell::new(vec![hf_catalog::recommended()]),
            fetching: Cell::new(false),
            offline: Cell::new(false),
            stop: Arc::new(AtomicBool::new(false)),
            error: RefCell::default(),
            emit: Box::new(emit),
        })
    }

    pub fn sync(
        self: &Rc<Self>,
        cfg: &AppConfig,
        inventory: &ModelInventory,
        engine: &EngineState,
    ) {
        self.cfg.replace(cfg.clone());
        self.inventory.replace(inventory.clone());
        self.engine.replace(engine.clone());
        self.rebuild();
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Release);
        self.transfer.borrow_mut().shutdown();
        let view = self.view.take();
        if let Some(view) = view {
            view.window.destroy();
        }
    }

    pub fn open(self: &Rc<Self>, parent: &impl IsA<gtk4::Window>, lang: UiLang) {
        if let Some(v) = self.view.borrow().as_ref() {
            v.window.present();
            return;
        }
        let v = View::new(parent, lang);
        let weak = Rc::downgrade(self);
        v.window.connect_close_request(move |_| {
            if let Some(manager) = weak.upgrade() {
                manager.view.take();
            }
            glib::Propagation::Proceed
        });
        let weak = Rc::downgrade(self);
        v.search.connect_search_changed(move |_| {
            if let Some(m) = weak.upgrade() {
                m.rebuild_tiny();
            }
        });
        self.connect(&v.retry, |m| m.fetch());
        self.connect(&v.cancel, |m| {
            m.cancelled.set(true);
            m.transfer.borrow().cancel();
            m.update_progress();
        });
        let window = v.window.clone();
        self.view.replace(Some(v));
        self.rebuild();
        window.present();
        if self.catalog.borrow().len() == 1 {
            self.fetch();
        }
    }

    fn connect(self: &Rc<Self>, btn: &Button, action: impl Fn(&Rc<Self>) + 'static) {
        let weak = Rc::downgrade(self);
        btn.connect_clicked(move |_| {
            if let Some(m) = weak.upgrade() {
                action(&m);
            }
        });
    }

    fn fetch(self: &Rc<Self>) {
        if self.fetching.replace(true) {
            return;
        }
        self.offline.set(false);
        self.rebuild_tiny();
        let stop = self.stop.clone();
        let worker = std::thread::spawn(move || hf_catalog::fetch_cancellable(&stop));
        let weak = Rc::downgrade(self);
        let mut worker = Some(worker);
        glib::timeout_add_local(Duration::from_millis(100), move || {
            let Some(m) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if worker.as_ref().is_some_and(|w| !w.is_finished()) {
                return glib::ControlFlow::Continue;
            }
            m.fetching.set(false);
            match worker.take().and_then(|w| w.join().ok()) {
                Some(Ok(packs)) if packs.iter().any(TinyAsrPackInfo::installable) => {
                    m.catalog.replace(hf_catalog::installable_catalog(packs));
                    log::info!("TinyASR catalog ready: {} packs", m.catalog.borrow().len());
                }
                _ => {
                    m.offline.set(true);
                    log::warn!("TinyASR catalog unavailable, keeping offline recommendation");
                }
            }
            m.rebuild_tiny();
            glib::ControlFlow::Break
        });
    }

    fn busy(&self) -> bool {
        self.transfer.borrow().snapshot().is_some()
    }

    fn set_error(&self, text: Option<String>) {
        self.error.replace(text);
        if let Some(v) = self.view.borrow().as_ref() {
            let error = self.error.borrow();
            v.error.set_title(error.as_deref().unwrap_or(""));
            v.error.set_revealed(error.is_some());
            v.error.set_visible(error.is_some());
        }
    }

    fn start(
        self: &Rc<Self>,
        label: String,
        job: impl FnOnce(&AtomicBool, &mut dyn FnMut(DownloadProgress)) -> anyhow::Result<()>
        + Send
        + 'static,
    ) {
        let operation = label.clone();
        if !self
            .transfer
            .borrow_mut()
            .start(label.clone(), move |cancel, progress| {
                log::info!("Started store operation: {operation}");
                job(cancel, progress)
            })
        {
            return;
        }
        self.cancelled.set(false);
        self.set_error(None);
        self.rebuild();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(75), move || {
            let Some(m) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            m.update_progress();
            let result = m.transfer.borrow_mut().finish();
            let Some(result) = result else {
                return glib::ControlFlow::Continue;
            };
            let lang = m
                .view
                .borrow()
                .as_ref()
                .map(|v| v.lang)
                .unwrap_or_else(|| UiLang::detect(m.cfg.borrow().ui_language.as_deref()));
            let s = Strings::for_lang(lang);
            match result {
                Ok(()) => {
                    log::info!("Completed store operation: {label}");
                    (m.emit)(ModelsDialogEvent::ModelsChanged);
                    if let Some(v) = m.view.borrow().as_ref() {
                        v.progress.set_fraction(1.0);
                        v.progress
                            .set_text(Some(&format!("{label} · 100% · {}", s.lbl_transfer_done)));
                        v.cancel.set_visible(false);
                    }
                    let weak = Rc::downgrade(&m);
                    glib::timeout_add_local_once(Duration::from_millis(900), move || {
                        if let Some(m) = weak.upgrade() {
                            if !m.busy() {
                                m.hide_progress();
                            }
                        }
                    });
                }
                Err(err) => {
                    log::warn!(
                        "Store operation failed: {label}: {}",
                        crate::logging::failure(&err)
                    );
                    m.hide_progress();
                    m.set_error(Some(if m.cancelled.get() {
                        s.lbl_cancelled.into()
                    } else {
                        format!("{} · {label}: {err}", s.err_transfer)
                    }));
                }
            }
            m.rebuild();
            glib::ControlFlow::Break
        });
    }

    fn hide_progress(&self) {
        if let Some(v) = self.view.borrow().as_ref() {
            v.progress.set_visible(false);
            v.cancel.set_visible(false);
        }
    }

    fn update_progress(&self) {
        let view = self.view.borrow();
        let Some(v) = view.as_ref() else {
            return;
        };
        let Some(snap) = self.transfer.borrow().snapshot() else {
            return;
        };
        let p = snap.progress;
        let f = (p.bytes_done as f64 / p.total_bytes.max(1) as f64).clamp(0.0, 0.99);
        v.progress.set_fraction(f);
        let speed = if p.speed_mib_s > 0.0 {
            format!(" · {:.1} MiB/s", p.speed_mib_s)
        } else {
            String::new()
        };
        v.progress
            .set_text(Some(&format!("{} · {:.0}%{speed}", snap.label, f * 100.0)));
        v.progress.set_visible(true);
        v.cancel.set_visible(true);
        v.cancel.set_sensitive(!self.cancelled.get());
        let s = Strings::for_lang(v.lang);
        v.cancel.set_label(if self.cancelled.get() {
            s.lbl_cancel_wait
        } else {
            s.btn_cancel
        });
    }

    fn folder_buttons(
        self: &Rc<Self>,
        r: &adw::ActionRow,
        folder: Folder,
        configured: bool,
        s: &'static Strings,
    ) {
        let pick = if matches!(folder, Folder::Model(_)) {
            icon("folder-open-symbolic", s.btn_choose_folder)
        } else {
            button(s.btn_choose_folder)
        };
        let current = folder.clone();
        self.connect(&pick, move |m| {
            let weak = Rc::downgrade(m);
            let folder = current.clone();
            let view = m.view.borrow();
            let Some(v) = view.as_ref() else {
                return;
            };
            let dialog = gtk4::FileDialog::builder()
                .title(s.btn_choose_folder)
                .build();
            dialog.select_folder(
                Some(&v.window),
                gtk4::gio::Cancellable::NONE,
                move |result| {
                    let Some(m) = weak.upgrade() else {
                        return;
                    };
                    let Ok(file) = result else {
                        return;
                    };
                    let Some(path) = file.path() else {
                        m.set_error(Some(s.err_import_absolute.into()));
                        return;
                    };
                    match folder.validate(&path, s) {
                        Ok(path) => {
                            m.set_error(None);
                            log::info!("Validated local folder for {folder:?}");
                            (m.emit)(ModelsDialogEvent::FolderChanged(folder, Some(path)));
                        }
                        Err(error) => {
                            log::warn!("Local import failed validation for {folder:?}, check required files and model variant");
                            m.set_error(Some(error));
                        }
                    }
                },
            );
        });
        r.add_suffix(&pick);
        if configured {
            let reset = icon(
                "edit-clear-symbolic",
                if matches!(folder, Folder::Storage) {
                    s.lbl_reset_default
                } else {
                    s.btn_clear_custom
                },
            );
            self.connect(&reset, move |m| {
                m.set_error(None);
                (m.emit)(ModelsDialogEvent::FolderChanged(folder.clone(), None));
            });
            r.add_suffix(&reset);
        }
    }

    fn use_button(self: &Rc<Self>, r: &adw::ActionRow, id: &str, runnable: bool, s: &Strings) {
        let state = self.engine.borrow();
        let badge = Badge::for_model(id, &state, runnable);
        let label = match badge {
            Badge::Active => s.lbl_status_active,
            Badge::Standby => s.lbl_status_standby,
            Badge::Loading => s.lbl_status_loading,
            Badge::NeedsRuntime => s.lbl_needs_runtime,
            Badge::Installed => s.btn_use,
        };
        let btn = button(label);
        btn.set_sensitive(badge == Badge::Installed && !state.is_busy() && !state.is_recording());
        let id = id.to_owned();
        self.connect(&btn, move |m| {
            (m.emit)(ModelsDialogEvent::SelectModel(id.clone()))
        });
        r.add_suffix(&btn);
    }

    fn rebuild(self: &Rc<Self>) {
        let view = self.view.borrow();
        let Some(v) = view.as_ref() else {
            return;
        };
        let s = Strings::for_lang(v.lang);
        let cfg = self.cfg.borrow();
        let root = effective_models_dir(&cfg, &self.xdg);
        let inv = self.inventory.borrow();
        let busy = self.busy();
        if let Some(message) = self.error.borrow().as_ref() {
            v.error.set_title(message);
            v.error.set_revealed(true);
        }
        clear(&v.storage);
        let free = available_disk_bytes(&root)
            .map(|size| {
                format!(
                    "{} · {:.1} GiB {}",
                    s.lbl_models_dir_hint,
                    size as f64 / 1_073_741_824.0,
                    s.lbl_free_space
                )
            })
            .unwrap_or_else(|_| s.lbl_models_dir_hint.into());
        let r = row(
            &root.display().to_string(),
            if root.is_absolute() {
                &free
            } else {
                s.err_import_absolute
            },
        );
        self.folder_buttons(&r, Folder::Storage, cfg.custom_models_dir.is_some(), s);
        v.storage.append(&r);
        let usage = gpu_cache::usage(&self.xdg.ov_cache_dir);
        let detail = match &usage {
            Ok(bytes) => format!(
                "{:.1} MiB · {:.1} MiB {}",
                bytes.bytes as f64 / 1048576.0,
                bytes.reclaimable as f64 / 1048576.0,
                s.lbl_cache_available
            ),
            Err(_) => s.lbl_cache_unavailable.to_owned(),
        };
        let cache_row = row(s.lbl_gpu_cache, &detail);
        let cleanup = button(s.btn_clear_gpu_cache);
        cleanup.set_sensitive(usage.is_ok_and(|u| u.reclaimable > 0));
        self.connect(&cleanup, move |m| {
            let cache = m.xdg.ov_cache_dir.clone();
            m.start("GPU".into(), move |_, _| gpu_cache::clear_inactive(&cache));
        });
        cache_row.add_suffix(&cleanup);
        v.storage.append(&cache_row);
        clear(&v.runtime);
        let mut status = inv
            .runtime
            .as_ref()
            .map(|rt| format!("{}: {}", s.lbl_runtime_installed, rt.lib_dir.display()))
            .unwrap_or_else(|| s.lbl_runtime_not_installed.into());
        if inv.stale_runtime {
            status = format!("{} {status}", s.lbl_runtime_stale);
        }
        let r = row(
            &format!("OpenVINO GenAI {}", store::OPENVINO_RUNTIME_VERSION),
            &status,
        );
        if inv.runtime.is_none() {
            let storage = runtime_storage(&cfg, &self.xdg);
            let partial = [runtime::COMPACT, runtime::INTEL]
                .iter()
                .any(|spec| spec.partial_path(&storage).is_file());
            let dl = button(if partial { s.btn_resume } else { s.btn_install });
            dl.add_css_class("suggested-action");
            self.connect(&dl, move |m| {
                let path = storage.clone();
                m.start("OpenVINO".into(), move |cancel, emit| {
                    runtime::install_from(&path, &[runtime::COMPACT, runtime::INTEL], cancel, emit)
                        .map(|_| ())
                });
            });
            r.add_suffix(&dl);
        }
        self.folder_buttons(&r, Folder::Runtime, cfg.custom_runtime_dir.is_some(), s);
        v.runtime.append(&r);
        clear(&v.gpu);
        for model in inv.models.iter().filter(|m| m.needs_openvino) {
            self.gpu_row(v, model, &root, &cfg, inv.runtime.is_some());
        }
        for list in [&v.storage, &v.runtime, &v.gpu] {
            list.set_sensitive(!busy);
        }
        self.rebuild_tiny();
        self.update_progress();
    }

    fn gpu_row(
        self: &Rc<Self>,
        v: &View,
        model: &ModelAvailability,
        root: &Path,
        cfg: &AppConfig,
        has_runtime: bool,
    ) {
        let s = Strings::for_lang(v.lang);
        let Some(manifest) = manifest_for_model(&model.kind) else {
            return;
        };
        let (title, license) = match model.kind {
            ModelKind::WhisperLargeV3Turbo => (
                format!("Whisper Large-v3 Turbo {}", s.lbl_recommended_suffix),
                "MIT",
            ),
            ModelKind::WhisperLargeV3 => (
                format!("Whisper Large-v3 {}", s.lbl_batch_only_suffix),
                "Apache-2.0",
            ),
            ModelKind::GigaAmV3E2eRnnt => (format!("GigaAM-v3 E2E ({})", s.lbl_giga_ru), "MIT"),
            ModelKind::TinyAsr { .. } => return,
        };
        let managed = [root, &self.xdg.models_dir].into_iter().find(|base| {
            store::is_owned(base, &manifest)
                && model
                    .resolved_dir
                    .as_ref()
                    .is_none_or(|dir| *dir == store::managed_dir(base, &manifest))
        });
        let base = managed.unwrap_or(root).to_owned();
        let partial = store::partial_dir(&base, &manifest).is_dir();
        let status = if let Some(path) = &model.resolved_dir {
            format!("{} · {}", s.lbl_status_installed, path.display())
        } else if partial || managed.is_some() {
            s.lbl_status_partial.into()
        } else {
            s.lbl_status_missing.into()
        };
        let size = manifest.total_bytes() as f64 / 1_073_741_824.0;
        let r = row(&title, &format!("{size:.2} GiB · {license} · {status}"));
        if (!model.installed || managed.is_some()) && !manifest.repo.starts_with("PENDING_") {
            let dl = if managed.is_some() {
                icon("view-refresh-symbolic", s.btn_repair)
            } else {
                button(if partial { s.btn_resume } else { s.btn_install })
            };
            let spec = manifest.clone();
            let dir = base.clone();
            self.connect(&dl, move |m| {
                let spec = spec.clone();
                let dir = dir.clone();
                m.start(spec.key.clone(), move |cancel, emit| {
                    store::download_or_repair_snapshot(&dir, &spec, cancel, emit).map(|_| ())
                });
            });
            r.add_suffix(&dl);
        }
        self.folder_buttons(
            &r,
            Folder::Model(model.id.clone()),
            cfg.custom_model_paths.contains_key(&model.id),
            s,
        );
        if managed.is_some() || partial {
            let del = icon(
                "user-trash-symbolic",
                if partial {
                    s.lbl_remove_partial
                } else {
                    s.btn_delete
                },
            );
            let active = Badge::for_model(&model.id, &self.engine.borrow(), true);
            del.set_sensitive(partial || active == Badge::Installed);
            self.connect(&del, move |m| {
                let dir = base.clone();
                let spec = manifest.clone();
                let cache = m.xdg.ov_cache_dir.clone();
                m.start(spec.key.clone(), move |cancel, _| {
                    if partial {
                        store::remove_partial(&dir, &spec)
                    } else {
                        store::remove_gpu_model(&dir, &spec, &cache, cancel)
                    }
                });
            });
            r.add_suffix(&del);
        }
        if model.installed {
            self.use_button(&r, &model.id, has_runtime, s);
        }
        v.gpu.append(&r);
    }

    fn rebuild_tiny(self: &Rc<Self>) {
        let view = self.view.borrow();
        let Some(v) = view.as_ref() else {
            return;
        };
        let s = Strings::for_lang(v.lang);
        v.retry.set_visible(self.offline.get());
        v.spinner.set_visible(self.fetching.get());
        v.spinner.set_spinning(self.fetching.get());
        v.catalog_status.set_label(if self.offline.get() {
            s.lbl_catalog_failed
        } else if self.fetching.get() {
            s.lbl_catalog_loading
        } else {
            ""
        });
        v.catalog_status
            .set_visible(self.fetching.get() || self.offline.get());
        clear(&v.tiny);
        v.tiny.set_sensitive(!self.busy());
        let cfg = self.cfg.borrow();
        let root = effective_models_dir(&cfg, &self.xdg);
        let local = cfg.custom_model_paths.get("tinyasr");
        let folder = row(
            s.lbl_tiny_folder,
            &local.map(|p| p.display().to_string()).unwrap_or_default(),
        );
        self.folder_buttons(&folder, Folder::Model("tinyasr".into()), local.is_some(), s);
        v.tiny.append(&folder);
        let query = v.search.text();
        let catalog = self.catalog.borrow();
        let matches = hf_catalog::search_packs(&catalog, &query);
        let inv = self.inventory.borrow();
        let installed: Vec<_> = inv
            .models
            .iter()
            .filter(|m| !m.needs_openvino && m.installed)
            .collect();
        let mut rows = 0;
        for model in &installed {
            let ModelKind::TinyAsr { pack_id } = &model.kind else {
                continue;
            };
            if !pack_id.contains(&query.trim().to_lowercase())
                && !matches.iter().any(|p| p.pack_id == *pack_id)
            {
                continue;
            }
            let Some(dir) = model.resolved_dir.as_ref() else {
                continue;
            };
            let r = row(
                &format!("TinyASR · {pack_id}"),
                &format!("{} · {}", s.lbl_status_installed, dir.display()),
            );
            self.use_button(&r, &model.id, true, s);
            if [root.join("tinyasr"), self.xdg.models_dir.join("tinyasr")].contains(dir)
                && !cfg.custom_model_paths.contains_key(&model.id)
                && local != Some(dir)
                && tiny::owned(dir, pack_id)
            {
                let btn = icon("user-trash-symbolic", s.btn_delete);
                btn.set_sensitive(
                    Badge::for_model(&model.id, &self.engine.borrow(), true) == Badge::Installed,
                );
                let path = dir.clone();
                let id = pack_id.clone();
                self.connect(&btn, move |m| {
                    let dir = path.clone();
                    let id = id.clone();
                    m.start(format!("TinyASR {id}"), move |_, _| tiny::remove(&dir, &id));
                });
                r.add_suffix(&btn);
            }
            v.tiny.append(&r);
            rows += 1;
        }
        for pack in matches {
            if installed
                .iter()
                .any(|m| m.id == format!("tinyasr:{}", pack.pack_id))
            {
                continue;
            }
            let dir = root.join("tinyasr");
            let partial = tiny::partial_dir(&dir, &pack.pack_id).is_ok_and(|d| d.is_dir());
            let recommended = if pack.pack_id == "en-ru-uk" {
                s.lbl_recommended_suffix
            } else {
                ""
            };
            let names = pack
                .language_codes
                .iter()
                .map(|code| {
                    let (en, ru) = hf_catalog::language_names(code);
                    if v.lang == UiLang::Ru { ru } else { en }
                })
                .collect::<Vec<_>>()
                .join(", ");
            let r = row(
                format!("{} {recommended}", pack.pack_id).trim(),
                &format!("{names} · {:.1} MiB", pack.size_bytes as f64 / 1_048_576.0),
            );
            let btn = button(if partial { s.btn_resume } else { s.btn_install });
            if !recommended.is_empty() {
                btn.add_css_class("suggested-action");
            }
            if partial {
                let discard = icon("user-trash-symbolic", s.lbl_remove_partial);
                let path = dir.clone();
                let id = pack.pack_id.clone();
                self.connect(&discard, move |m| {
                    let path = path.clone();
                    let id = id.clone();
                    m.start(format!("TinyASR {id}"), move |_, _| {
                        tiny::cleanup(&path, &id)
                    });
                });
                r.add_suffix(&discard);
            }
            let pack = pack.clone();
            self.connect(&btn, move |m| {
                let dir = dir.clone();
                let pack = pack.clone();
                m.start(format!("TinyASR {}", pack.pack_id), move |cancel, emit| {
                    tiny::install(&dir, &pack, &store::tinyasr_shared_manifest(), cancel, emit)
                });
            });
            r.add_suffix(&btn);
            v.tiny.append(&r);
            rows += 1;
        }
        if rows == 0 && !self.fetching.get() {
            v.tiny.append(&row(s.lbl_tiny_no_match, ""));
        }
    }
}
