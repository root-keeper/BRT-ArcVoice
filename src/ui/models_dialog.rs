// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Model Manager dialog: OpenVINO runtime installer/override, GPU models, and TinyASR HF search.

use crate::asr::ModelKind;
use crate::asr::openvino_rt::{discover_runtime, resolve_runtime_layout};
use crate::config::{AppConfig, XdgPaths};
use crate::controller::{
    effective_models_dir, is_valid_model_dir, list_installed_tinyasr_packs, resolve_model_dir,
};
use crate::store::downloader::{DownloadProgress, available_disk_bytes, download_file_resumable};
use crate::store::hf_catalog::{TINYASR_HF_RESOLVE_BASE, TinyAsrPackInfo, fetch_catalog, search_packs};
use crate::store::{
    self, OPENVINO_RUNTIME_SHA256, OPENVINO_RUNTIME_URL, OPENVINO_RUNTIME_VERSION,
    SnapshotManifest, decompress_gzip, download_or_repair_snapshot, extract_archive_safe,
    gigaam_v3_manifest, remove_managed, tinyasr_shared_manifest, verify_file,
    whisper_turbo_manifest, whisper_v3_manifest,
};
use crate::ui::i18n::{Strings, UiLang};
use adw::prelude::*;
use libadwaita as adw;
use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

/// Messages sent from background download/catalog threads back to the dialog UI thread.
enum DlMsg {
    Progress { label: String, progress: DownloadProgress },
    Finished { label: String, result: Result<(), String> },
    CatalogLoaded(Result<Vec<TinyAsrPackInfo>, String>),
}

/// Callback actions emitted to the main window when models or runtime config change.
#[derive(Clone, Debug)]
pub enum ModelsDialogEvent {
    ConfigChanged(AppConfig),
    SelectModel(String),
    ModelsChanged,
}

/// Open the modal Model Manager window.
pub fn show_models_dialog<F>(
    parent: &impl IsA<gtk4::Window>,
    lang: UiLang,
    xdg: XdgPaths,
    initial_cfg: AppConfig,
    on_event: F,
) where
    F: Fn(ModelsDialogEvent) + 'static,
{
    let strings = Strings::for_lang(lang);
    let cfg = Rc::new(RefCell::new(initial_cfg));
    let on_event = Rc::new(on_event);
    let active_cancel = Rc::new(RefCell::new(Option::<Arc<AtomicBool>>::None));
    let catalog = Rc::new(RefCell::new(Vec::<TinyAsrPackInfo>::new()));

    let win = adw::Window::builder()
        .title(strings.title_models_dialog)
        .transient_for(parent)
        .modal(true)
        .default_width(680)
        .default_height(640)
        .build();

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    toolbar.add_top_bar(&header);

    // Shared transfer progress bar pinned below header.
    let progress_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(10)
        .margin_start(16)
        .margin_end(16)
        .margin_top(8)
        .margin_bottom(8)
        .visible(false)
        .build();
    let progress_bar = gtk4::ProgressBar::builder()
        .show_text(true)
        .hexpand(true)
        .valign(gtk4::Align::Center)
        .build();
    let btn_cancel_dl = gtk4::Button::builder()
        .label(strings.btn_cancel)
        .css_classes(["destructive-action"])
        .build();
    progress_box.append(&progress_bar);
    progress_box.append(&btn_cancel_dl);

    let err_banner = adw::Banner::builder().revealed(false).build();

    let top_vbox = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .build();
    top_vbox.append(&err_banner);
    top_vbox.append(&progress_box);

    let page = adw::PreferencesPage::new();

    // --- Section 0: Models Storage Folder ---
    let dir_group = adw::PreferencesGroup::builder()
        .title(strings.lbl_models_dir)
        .description(strings.lbl_models_dir_hint)
        .build();
    let dir_row = adw::ActionRow::builder()
        .title(effective_models_dir(&cfg.borrow(), &xdg).display().to_string())
        .build();
    let btn_dir_pick = gtk4::Button::builder()
        .label(strings.btn_choose_folder)
        .valign(gtk4::Align::Center)
        .build();
    let btn_dir_reset = gtk4::Button::builder()
        .icon_name("edit-clear-symbolic")
        .tooltip_text(strings.lbl_reset_default)
        .valign(gtk4::Align::Center)
        .css_classes(["flat"])
        .build();
    dir_row.add_suffix(&btn_dir_pick);
    dir_row.add_suffix(&btn_dir_reset);
    dir_group.add(&dir_row);
    page.add(&dir_group);

    // --- Section 1: OpenVINO GPU Runtime ---
    let rt_group = adw::PreferencesGroup::builder()
        .title(strings.grp_runtime)
        .build();
    let rt_row = adw::ActionRow::builder()
        .title(format!("OpenVINO GenAI {OPENVINO_RUNTIME_VERSION}"))
        .build();
    let btn_rt_download = gtk4::Button::builder()
        .label(strings.btn_install)
        .valign(gtk4::Align::Center)
        .css_classes(["suggested-action"])
        .build();
    let btn_rt_local = gtk4::Button::builder()
        .label(strings.btn_choose_folder)
        .valign(gtk4::Align::Center)
        .build();
    let btn_rt_clear = gtk4::Button::builder()
        .icon_name("edit-clear-symbolic")
        .tooltip_text(strings.btn_clear_custom)
        .valign(gtk4::Align::Center)
        .css_classes(["flat"])
        .build();
    rt_row.add_suffix(&btn_rt_download);
    rt_row.add_suffix(&btn_rt_local);
    rt_row.add_suffix(&btn_rt_clear);
    rt_group.add(&rt_row);
    page.add(&rt_group);

    // --- Section 2: Intel Arc GPU Models ---
    let gpu_group = adw::PreferencesGroup::builder()
        .title(strings.grp_gpu_models)
        .build();
    let gpu_list = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    gpu_group.add(&gpu_list);
    page.add(&gpu_group);

    // --- Section 3: Telegram TinyASR Packs ---
    let tiny_group = adw::PreferencesGroup::builder()
        .title(strings.grp_tinyasr_packs)
        .build();
    let search_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .margin_bottom(8)
        .build();
    let search_entry = gtk4::SearchEntry::builder()
        .placeholder_text(strings.lbl_search_packs)
        .hexpand(true)
        .build();
    let btn_load_cat = gtk4::Button::builder()
        .label(strings.btn_load_catalog)
        .build();
    search_row.append(&search_entry);
    search_row.append(&btn_load_cat);
    tiny_group.add(&search_row);

    let tiny_list = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    tiny_group.add(&tiny_list);
    page.add(&tiny_group);

    let content_vbox = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .build();
    content_vbox.append(&top_vbox);
    content_vbox.append(&page);
    toolbar.set_content(Some(&content_vbox));
    win.set_content(Some(&toolbar));

    let (tx, rx) = std::sync::mpsc::channel::<DlMsg>();
    let tx_rc = Rc::new(tx);

    let refresh_ui_ref: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));

    let start_task = {
        let active_cancel = Rc::clone(&active_cancel);
        let progress_box = progress_box.clone();
        let progress_bar = progress_bar.clone();
        let err_banner = err_banner.clone();
        let tx_rc = Rc::clone(&tx_rc);
        Rc::new(move |label: String, job: Box<dyn FnOnce(Arc<AtomicBool>, std::sync::mpsc::Sender<DlMsg>) + Send>| {
            if active_cancel.borrow().is_some() {
                return;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            *active_cancel.borrow_mut() = Some(Arc::clone(&cancel));
            err_banner.set_revealed(false);
            progress_bar.set_fraction(0.0);
            progress_bar.set_text(Some(&label));
            progress_box.set_visible(true);
            let tx_clone = (*tx_rc).clone();
            thread::spawn(move || job(cancel, tx_clone));
        })
    };

    btn_cancel_dl.connect_clicked({
        let active_cancel = Rc::clone(&active_cancel);
        move |_| {
            if let Some(flag) = active_cancel.borrow().as_ref() {
                flag.store(true, Ordering::Release);
            }
        }
    });

    // Models storage folder picker
    btn_dir_pick.connect_clicked({
        let win = win.clone();
        let cfg = Rc::clone(&cfg);
        let on_event = Rc::clone(&on_event);
        let refresh_ui_ref = Rc::clone(&refresh_ui_ref);
        move |_| {
            let dialog = gtk4::FileDialog::builder()
                .title(strings.lbl_models_dir)
                .build();
            let cfg = Rc::clone(&cfg);
            let on_event = Rc::clone(&on_event);
            let refresh_ui_ref = Rc::clone(&refresh_ui_ref);
            dialog.select_folder(Some(&win), gtk4::gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        cfg.borrow_mut().custom_models_dir = Some(path);
                        on_event(ModelsDialogEvent::ConfigChanged(cfg.borrow().clone()));
                        on_event(ModelsDialogEvent::ModelsChanged);
                        if let Some(f) = refresh_ui_ref.borrow().as_ref() {
                            f();
                        }
                    }
                }
            });
        }
    });

    btn_dir_reset.connect_clicked({
        let cfg = Rc::clone(&cfg);
        let on_event = Rc::clone(&on_event);
        let refresh_ui_ref = Rc::clone(&refresh_ui_ref);
        move |_| {
            cfg.borrow_mut().custom_models_dir = None;
            on_event(ModelsDialogEvent::ConfigChanged(cfg.borrow().clone()));
            on_event(ModelsDialogEvent::ModelsChanged);
            if let Some(f) = refresh_ui_ref.borrow().as_ref() {
                f();
            }
        }
    });

    // OpenVINO runtime download
    btn_rt_download.connect_clicked({
        let xdg = xdg.clone();
        let start_task = Rc::clone(&start_task);
        move |_| {
            let xdg = xdg.clone();
            let label = format!("OpenVINO {OPENVINO_RUNTIME_VERSION}");
            start_task(
                label.clone(),
                Box::new(move |cancel, tx| {
                    let res = (|| -> anyhow::Result<()> {
                        let archive_path = xdg
                            .runtime_dir_managed
                            .join(format!("openvino-{OPENVINO_RUNTIME_VERSION}.tar.gz"));
                        let target_dir = xdg
                            .runtime_dir_managed
                            .join(format!("openvino-{OPENVINO_RUNTIME_VERSION}"));
                        let tx_p = tx.clone();
                        let lbl = label.clone();
                        download_file_resumable(
                            OPENVINO_RUNTIME_URL,
                            &archive_path,
                            143_654_912, // Fallback sanity hint ignored when Content-Length differs if needed
                            &cancel,
                            move |p| {
                                let _ = tx_p.send(DlMsg::Progress {
                                    label: lbl.clone(),
                                    progress: p,
                                });
                            },
                        )
                        .or_else(|_| {
                            download_file_resumable(
                                OPENVINO_RUNTIME_URL,
                                &archive_path,
                                0,
                                &cancel,
                                |p| {
                                    let _ = tx.send(DlMsg::Progress {
                                        label: label.clone(),
                                        progress: p,
                                    });
                                },
                            )
                        })?;
                        let size = fs::metadata(&archive_path)?.len();
                        verify_file(&archive_path, size, OPENVINO_RUNTIME_SHA256)?;
                        extract_archive_safe(&archive_path, &target_dir)?;
                        let _ = fs::remove_file(&archive_path);
                        Ok(())
                    })();
                    let _ = tx.send(DlMsg::Finished {
                        label: "OpenVINO runtime".to_string(),
                        result: res.map_err(|e| format!("{e:#}")),
                    });
                }),
            );
        }
    });

    // OpenVINO local folder picker (offline override)
    btn_rt_local.connect_clicked({
        let win = win.clone();
        let cfg = Rc::clone(&cfg);
        let on_event = Rc::clone(&on_event);
        let err_banner = err_banner.clone();
        let refresh_ui_ref = Rc::clone(&refresh_ui_ref);
        move |_| {
            let dialog = gtk4::FileDialog::builder()
                .title(strings.btn_choose_folder)
                .build();
            let cfg = Rc::clone(&cfg);
            let on_event = Rc::clone(&on_event);
            let err_banner = err_banner.clone();
            let refresh_ui_ref = Rc::clone(&refresh_ui_ref);
            dialog.select_folder(Some(&win), gtk4::gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        if resolve_runtime_layout(&path).is_some() {
                            cfg.borrow_mut().custom_runtime_dir = Some(path);
                            err_banner.set_revealed(false);
                            on_event(ModelsDialogEvent::ConfigChanged(cfg.borrow().clone()));
                            on_event(ModelsDialogEvent::ModelsChanged);
                            if let Some(f) = refresh_ui_ref.borrow().as_ref() {
                                f();
                            }
                        } else {
                            err_banner.set_title(strings.err_invalid_runtime_dir);
                            err_banner.set_revealed(true);
                        }
                    }
                }
            });
        }
    });

    btn_rt_clear.connect_clicked({
        let cfg = Rc::clone(&cfg);
        let on_event = Rc::clone(&on_event);
        let refresh_ui_ref = Rc::clone(&refresh_ui_ref);
        move |_| {
            cfg.borrow_mut().custom_runtime_dir = None;
            on_event(ModelsDialogEvent::ConfigChanged(cfg.borrow().clone()));
            on_event(ModelsDialogEvent::ModelsChanged);
            if let Some(f) = refresh_ui_ref.borrow().as_ref() {
                f();
            }
        }
    });

    // Load TinyASR Hugging Face catalog
    btn_load_cat.connect_clicked({
        let tx_rc = Rc::clone(&tx_rc);
        let btn_load_cat = btn_load_cat.clone();
        move |_| {
            btn_load_cat.set_sensitive(false);
            let tx = (*tx_rc).clone();
            thread::spawn(move || {
                let res = fetch_catalog().map_err(|e| format!("{e:#}"));
                let _ = tx.send(DlMsg::CatalogLoaded(res));
            });
        }
    });

    let rebuild_ui = {
        let cfg = Rc::clone(&cfg);
        let xdg = xdg.clone();
        let on_event = Rc::clone(&on_event);
        let dir_row = dir_row.clone();
        let btn_dir_reset = btn_dir_reset.clone();
        let rt_row = rt_row.clone();
        let btn_rt_download = btn_rt_download.clone();
        let btn_rt_clear = btn_rt_clear.clone();
        let gpu_list = gpu_list.clone();
        let tiny_list = tiny_list.clone();
        let catalog = Rc::clone(&catalog);
        let search_entry = search_entry.clone();
        let win = win.clone();
        let err_banner = err_banner.clone();
        let start_task = Rc::clone(&start_task);
        let refresh_ui_ref = Rc::clone(&refresh_ui_ref);

        Rc::new(move || {
            let cur_cfg = cfg.borrow().clone();
            let models_root = effective_models_dir(&cur_cfg, &xdg);

            // Models storage folder row
            dir_row.set_title(&models_root.display().to_string());
            let free_sub = available_disk_bytes(&models_root)
                .map(|b| format!("{:.1} GiB {}", b as f64 / 1_073_741_824.0, strings.lbl_free_space))
                .unwrap_or_default();
            dir_row.set_subtitle(&free_sub);
            btn_dir_reset.set_visible(cur_cfg.custom_models_dir.is_some());

            // Runtime row (hide Download button when runtime is already present)
            match discover_runtime(cur_cfg.custom_runtime_dir.as_deref(), &xdg) {
                Some(rt) => {
                    rt_row.set_subtitle(&format!(
                        "{}: {}",
                        strings.lbl_runtime_installed,
                        rt.lib_dir.display()
                    ));
                    btn_rt_download.set_visible(false);
                }
                None => {
                    rt_row.set_subtitle(strings.lbl_runtime_not_installed);
                    btn_rt_download.set_visible(true);
                }
            }
            btn_rt_clear.set_visible(cur_cfg.custom_runtime_dir.is_some());

            // GPU models
            while let Some(child) = gpu_list.first_child() {
                gpu_list.remove(&child);
            }
            let gpu_defs: [(ModelKind, &str, &str, SnapshotManifest); 3] = [
                (
                    ModelKind::WhisperLargeV3Turbo,
                    "Whisper Large-v3 Turbo",
                    "1.52 GiB · MIT",
                    whisper_turbo_manifest(),
                ),
                (
                    ModelKind::WhisperLargeV3,
                    "Whisper Large-v3",
                    "3.0 GiB · Apache-2.0",
                    whisper_v3_manifest(),
                ),
                (
                    ModelKind::GigaAmV3E2eRnnt,
                    "GigaAM-v3 E2E (Russian)",
                    "428 MiB · MIT",
                    gigaam_v3_manifest(),
                ),
            ];

            for (kind, name, meta, manifest) in gpu_defs {
                let resolved = resolve_model_dir(&kind, &cur_cfg, &xdg);
                let is_managed = store::is_owned(&models_root, &manifest)
                    || store::is_owned(&xdg.models_dir, &manifest);
                let managed_root = if store::is_owned(&models_root, &manifest) {
                    models_root.clone()
                } else if store::is_owned(&xdg.models_dir, &manifest) {
                    xdg.models_dir.clone()
                } else {
                    models_root.clone()
                };
                let has_partial = store::partial_dir(&models_root, &manifest).exists();
                let can_download = !manifest.repo.starts_with("PENDING_");
                let is_active = kind.id() == cur_cfg.active_model;

                let suffix = match kind {
                    ModelKind::WhisperLargeV3Turbo => format!(" {}", strings.lbl_recommended_suffix),
                    ModelKind::WhisperLargeV3 => format!(" {}", strings.lbl_batch_only_suffix),
                    _ => String::new(),
                };
                let status = if let Some(dir) = &resolved {
                    format!("{} ({})", strings.lbl_status_installed, dir.display())
                } else if has_partial {
                    strings.lbl_status_partial.to_string()
                } else {
                    strings.lbl_status_missing.to_string()
                };

                let row = adw::ActionRow::builder()
                    .title(format!("{name}{suffix}"))
                    .subtitle(format!("{meta} — {status}"))
                    .build();

                if resolved.is_none() && can_download {
                    let btn_dl_lbl = if has_partial {
                        strings.btn_resume
                    } else {
                        strings.btn_install
                    };
                    let btn_dl = gtk4::Button::builder()
                        .label(btn_dl_lbl)
                        .valign(gtk4::Align::Center)
                        .css_classes(["suggested-action"])
                        .build();
                    let m_clone = manifest.clone();
                    let models_dir = models_root.clone();
                    let start_task = Rc::clone(&start_task);
                    let lbl = name.to_string();
                    btn_dl.connect_clicked(move |_| {
                        let m = m_clone.clone();
                        let root = models_dir.clone();
                        let lbl2 = lbl.clone();
                        start_task(
                            lbl.clone(),
                            Box::new(move |cancel, tx| {
                                let res = download_or_repair_snapshot(&root, &m, &cancel, |p| {
                                    let _ = tx.send(DlMsg::Progress {
                                        label: lbl2.clone(),
                                        progress: p,
                                    });
                                })
                                .map(|_| ())
                                .map_err(|e| format!("{e:#}"));
                                let _ = tx.send(DlMsg::Finished {
                                    label: m.key,
                                    result: res,
                                });
                            }),
                        );
                    });
                    row.add_suffix(&btn_dl);
                } else if resolved.is_some() && is_managed && can_download {
                    let btn_rep = gtk4::Button::builder()
                        .icon_name("view-refresh-symbolic")
                        .tooltip_text(strings.btn_repair)
                        .valign(gtk4::Align::Center)
                        .css_classes(["flat"])
                        .build();
                    let m_clone = manifest.clone();
                    let root_rep = managed_root.clone();
                    let start_task = Rc::clone(&start_task);
                    let lbl = name.to_string();
                    btn_rep.connect_clicked(move |_| {
                        let m = m_clone.clone();
                        let root = root_rep.clone();
                        let lbl2 = lbl.clone();
                        start_task(
                            lbl.clone(),
                            Box::new(move |cancel, tx| {
                                let res = download_or_repair_snapshot(&root, &m, &cancel, |p| {
                                    let _ = tx.send(DlMsg::Progress {
                                        label: lbl2.clone(),
                                        progress: p,
                                    });
                                })
                                .map(|_| ())
                                .map_err(|e| format!("{e:#}"));
                                let _ = tx.send(DlMsg::Finished {
                                    label: m.key,
                                    result: res,
                                });
                            }),
                        );
                    });
                    row.add_suffix(&btn_rep);
                }

                // Local folder override for offline/owner-verified models
                let btn_local = gtk4::Button::builder()
                    .icon_name("folder-open-symbolic")
                    .tooltip_text(strings.btn_choose_folder)
                    .valign(gtk4::Align::Center)
                    .css_classes(["flat"])
                    .build();
                let kind_local = kind.clone();
                let win_c = win.clone();
                let cfg_c = Rc::clone(&cfg);
                let on_ev_c = Rc::clone(&on_event);
                let err_c = err_banner.clone();
                let ref_c = Rc::clone(&refresh_ui_ref);
                btn_local.connect_clicked(move |_| {
                    let dialog = gtk4::FileDialog::builder()
                        .title(strings.btn_choose_folder)
                        .build();
                    let kind_c = kind_local.clone();
                    let cfg_c = Rc::clone(&cfg_c);
                    let on_ev_c = Rc::clone(&on_ev_c);
                    let err_c = err_c.clone();
                    let ref_c = Rc::clone(&ref_c);
                    dialog.select_folder(Some(&win_c), gtk4::gio::Cancellable::NONE, move |res| {
                        if let Ok(file) = res {
                            if let Some(path) = file.path() {
                                if is_valid_model_dir(&kind_c, &path) {
                                    cfg_c.borrow_mut().custom_model_paths.insert(kind_c.id(), path);
                                    err_c.set_revealed(false);
                                    on_ev_c(ModelsDialogEvent::ConfigChanged(cfg_c.borrow().clone()));
                                    on_ev_c(ModelsDialogEvent::ModelsChanged);
                                    if let Some(f) = ref_c.borrow().as_ref() {
                                        f();
                                    }
                                } else {
                                    err_c.set_title(strings.err_invalid_model_dir);
                                    err_c.set_revealed(true);
                                }
                            }
                        }
                    });
                });
                row.add_suffix(&btn_local);

                if is_managed {
                    let btn_del = gtk4::Button::builder()
                        .icon_name("user-trash-symbolic")
                        .tooltip_text(strings.btn_delete)
                        .valign(gtk4::Align::Center)
                        .css_classes(["flat", "destructive-action"])
                        .build();
                    let m_del = manifest.clone();
                    let root_del = managed_root.clone();
                    let on_ev_del = Rc::clone(&on_event);
                    let ref_del = Rc::clone(&refresh_ui_ref);
                    btn_del.connect_clicked(move |_| {
                        let _ = remove_managed(&root_del, &m_del);
                        on_ev_del(ModelsDialogEvent::ModelsChanged);
                        if let Some(f) = ref_del.borrow().as_ref() {
                            f();
                        }
                    });
                    row.add_suffix(&btn_del);
                }

                if resolved.is_some() {
                    if is_active {
                        let btn_active = gtk4::Button::builder()
                            .label(strings.lbl_status_active)
                            .valign(gtk4::Align::Center)
                            .sensitive(false)
                            .build();
                        row.add_suffix(&btn_active);
                    } else {
                        let btn_use = gtk4::Button::builder()
                            .label(strings.btn_use)
                            .valign(gtk4::Align::Center)
                            .build();
                        let id = kind.id();
                        let on_ev_use = Rc::clone(&on_event);
                        let cfg_use = Rc::clone(&cfg);
                        let ref_use = Rc::clone(&refresh_ui_ref);
                        btn_use.connect_clicked(move |_| {
                            cfg_use.borrow_mut().active_model = id.clone();
                            on_ev_use(ModelsDialogEvent::SelectModel(id.clone()));
                            if let Some(f) = ref_use.borrow().as_ref() {
                                f();
                            }
                        });
                        row.add_suffix(&btn_use);
                    }
                }

                gpu_list.append(&row);
            }

            // TinyASR packs (installed + HF catalog filtered)
            while let Some(child) = tiny_list.first_child() {
                tiny_list.remove(&child);
            }
            let installed_packs = list_installed_tinyasr_packs(&cur_cfg, &xdg);
            let tiny_dir = cur_cfg
                .custom_model_paths
                .get("tinyasr")
                .cloned()
                .unwrap_or_else(|| {
                    let p = models_root.join("tinyasr");
                    if p.is_dir() {
                        p
                    } else {
                        xdg.models_dir.join("tinyasr")
                    }
                });

            for pack_id in &installed_packs {
                let model_id = format!("tinyasr:{pack_id}");
                let is_active = model_id == cur_cfg.active_model;
                let row = adw::ActionRow::builder()
                    .title(format!("TinyASR: {pack_id}"))
                    .subtitle(strings.lbl_status_installed)
                    .build();
                if is_active {
                    let btn_active = gtk4::Button::builder()
                        .label(strings.lbl_status_active)
                        .valign(gtk4::Align::Center)
                        .sensitive(false)
                        .build();
                    row.add_suffix(&btn_active);
                } else {
                    let btn_use = gtk4::Button::builder()
                        .label(strings.btn_use)
                        .valign(gtk4::Align::Center)
                        .build();
                    let on_ev_u = Rc::clone(&on_event);
                    let cfg_u = Rc::clone(&cfg);
                    let ref_u = Rc::clone(&refresh_ui_ref);
                    btn_use.connect_clicked(move |_| {
                        cfg_u.borrow_mut().active_model = model_id.clone();
                        on_ev_u(ModelsDialogEvent::SelectModel(model_id.clone()));
                        if let Some(f) = ref_u.borrow().as_ref() {
                            f();
                        }
                    });
                    row.add_suffix(&btn_use);
                }

                let btn_del = gtk4::Button::builder()
                    .icon_name("user-trash-symbolic")
                    .tooltip_text(strings.btn_delete)
                    .valign(gtk4::Align::Center)
                    .css_classes(["flat", "destructive-action"])
                    .build();
                let tzf_path = tiny_dir.join(format!("{pack_id}.tzf"));
                let on_ev_d = Rc::clone(&on_event);
                let ref_d = Rc::clone(&refresh_ui_ref);
                btn_del.connect_clicked(move |_| {
                    let _ = fs::remove_file(&tzf_path);
                    on_ev_d(ModelsDialogEvent::ModelsChanged);
                    if let Some(f) = ref_d.borrow().as_ref() {
                        f();
                    }
                });
                row.add_suffix(&btn_del);
                tiny_list.append(&row);
            }

            let cat_guard = catalog.borrow();
            let query = search_entry.text();
            for pack in search_packs(&cat_guard, &query).into_iter().take(40) {
                if installed_packs.iter().any(|p| p == &pack.pack_id) {
                    continue;
                }
                let row = adw::ActionRow::builder()
                    .title(format!("{} — {}", pack.pack_id, pack.display_name))
                    .subtitle(format!("{:.1} MiB", pack.size_bytes as f64 / 1_048_576.0))
                    .build();
                let btn_inst = gtk4::Button::builder()
                    .label(strings.btn_install)
                    .valign(gtk4::Align::Center)
                    .css_classes(["suggested-action"])
                    .build();
                let pack_clone = pack.clone();
                let target_dir = models_root.join("tinyasr");
                let start_task = Rc::clone(&start_task);
                btn_inst.connect_clicked(move |_| {
                    let p = pack_clone.clone();
                    let dir = target_dir.clone();
                    let lbl = format!("TinyASR {}", p.pack_id);
                    start_task(
                        lbl.clone(),
                        Box::new(move |cancel, tx| {
                            let res = install_tinyasr_pack(&dir, &p, &cancel, &tx, &lbl)
                                .map_err(|e| format!("{e:#}"));
                            let _ = tx.send(DlMsg::Finished {
                                label: lbl,
                                result: res,
                            });
                        }),
                    );
                });
                row.add_suffix(&btn_inst);
                tiny_list.append(&row);
            }
        })
    };
    *refresh_ui_ref.borrow_mut() = Some(Rc::clone(&rebuild_ui) as Rc<dyn Fn()>);

    search_entry.connect_search_changed({
        let rebuild_ui = Rc::clone(&rebuild_ui);
        move |_| rebuild_ui()
    });

    // Poll background transfer channel on the GTK main loop.
    let active_cancel_poll = Rc::clone(&active_cancel);
    let progress_box_poll = progress_box.clone();
    let progress_bar_poll = progress_bar.clone();
    let err_banner_poll = err_banner.clone();
    let catalog_poll = Rc::clone(&catalog);
    let btn_load_poll = btn_load_cat.clone();
    let on_event_poll = Rc::clone(&on_event);
    let rebuild_poll = Rc::clone(&rebuild_ui);

    let win_weak = win.downgrade();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
        if win_weak.upgrade().is_none() {
            return gtk4::glib::ControlFlow::Break;
        }
        while let Ok(msg) = rx.try_recv() {
            match msg {
                DlMsg::Progress { label, progress } => {
                    let frac = if progress.total_bytes > 0 {
                        (progress.bytes_done as f64 / progress.total_bytes as f64).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    progress_bar_poll.set_fraction(frac);
                    progress_bar_poll.set_text(Some(&format!(
                        "{label}: {:.0}% ({:.1} MiB/s)",
                        frac * 100.0,
                        progress.speed_mib_s
                    )));
                }
                DlMsg::Finished { label, result } => {
                    *active_cancel_poll.borrow_mut() = None;
                    progress_box_poll.set_visible(false);
                    if let Err(err) = result {
                        err_banner_poll.set_title(&format!("{label}: {err}"));
                        err_banner_poll.set_revealed(true);
                    } else {
                        err_banner_poll.set_revealed(false);
                        on_event_poll(ModelsDialogEvent::ModelsChanged);
                    }
                    rebuild_poll();
                }
                DlMsg::CatalogLoaded(res) => {
                    btn_load_poll.set_sensitive(true);
                    match res {
                        Ok(list) => {
                            *catalog_poll.borrow_mut() = list;
                            err_banner_poll.set_revealed(false);
                            rebuild_poll();
                        }
                        Err(err) => {
                            err_banner_poll.set_title(&err);
                            err_banner_poll.set_revealed(true);
                        }
                    }
                }
            }
        }
        gtk4::glib::ControlFlow::Continue
    });

    rebuild_ui();
    win.present();
}

fn install_tinyasr_pack(
    target_dir: &PathBuf,
    pack: &TinyAsrPackInfo,
    cancel: &AtomicBool,
    tx: &std::sync::mpsc::Sender<DlMsg>,
    label: &str,
) -> anyhow::Result<()> {
    fs::create_dir_all(target_dir)?;

    // Ensure shared support files exist.
    let shared = tinyasr_shared_manifest();
    for spec in &shared.files {
        let out_name = spec.name.strip_suffix(".gz").unwrap_or(&spec.name);
        let out_path = target_dir.join(out_name);
        if out_path.is_file() {
            continue;
        }
        let gz_path = target_dir.join(&spec.name);
        download_file_resumable(&shared.file_url(&spec.name), &gz_path, spec.size, cancel, |p| {
            let _ = tx.send(DlMsg::Progress {
                label: out_name.to_string(),
                progress: p,
            });
        })?;
        verify_file(&gz_path, spec.size, &spec.digest)?;
        decompress_gzip(&gz_path, &out_path)?;
        let _ = fs::remove_file(&gz_path);
    }

    // Download and decompress the selected pack.
    let gz_path = target_dir.join(&pack.filename);
    let url = format!("{TINYASR_HF_RESOLVE_BASE}/{}", pack.filename);
    download_file_resumable(&url, &gz_path, pack.size_bytes, cancel, |p| {
        let _ = tx.send(DlMsg::Progress {
            label: label.to_string(),
            progress: p,
        });
    })?;
    if let Some(sha) = &pack.sha256_oid {
        verify_file(&gz_path, pack.size_bytes, sha)?;
    }
    let out_path = target_dir.join(format!("{}.tzf", pack.pack_id));
    decompress_gzip(&gz_path, &out_path)?;
    let _ = fs::remove_file(&gz_path);
    Ok(())
}
