// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Offline regression tests for ArcVoice v4 Phase 2 (history, i18n, tray icons, KDE shortcuts,
//! dictionary editor helpers, model resolution, CPU fallback, and controller pipeline).

#[path = "support/models.rs"]
#[allow(dead_code)]
mod models;

use arc_voice::asr::{
    AsrBackend, AsrStream, BackendCapabilities, ModelKind, StreamEvent, TranscribeRequest,
    TranscribeResult, capabilities_for,
};
use arc_voice::audio::chimes::synthesize_wav;
use arc_voice::config::{AppConfig, HudPosition, PasteMode, TranscriptionMode, XdgPaths};
use arc_voice::controller::{
    Controller, ControllerCommand, ControllerEvent, EngineState, FallbackNotice, OutputSink,
    deliver_stream_pcm, deliver_transcript, effective_models_dir, effective_transcription_mode,
    is_valid_model_dir, list_installed_tinyasr_packs, list_model_availability, resolve_model_dir,
    resolve_startup_plan,
};
use arc_voice::history::{DEFAULT_HISTORY_LIMIT, TranscriptHistory};
use arc_voice::postprocess::dictionary::{Dictionary, ReplacementRule, format_output};
use arc_voice::ui::dict_dialog::upsert_rule_from_form;
use arc_voice::ui::hud::format_elapsed;
use arc_voice::ui::i18n::{STRINGS_EN, STRINGS_RU, UiLang};
use arc_voice::ui::tray::{ICON_READY_PNG, ICON_REC_PNG, decode_png_to_ksni_icon};
use arc_voice::wayland::clipboard::ClipboardSnapshot;
use arc_voice::wayland::shortcuts::{
    AUTOSTART_DESKTOP_NAME, DESKTOP_ICON, TOGGLE_DESKTOP_NAME, install_kde_shortcut_in,
    set_autostart_in,
};
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::tempdir;

#[derive(Default)]
struct MockSinkState {
    saves: usize,
    copies: Vec<String>,
    pastes: Vec<bool>,
    restores: Vec<ClipboardSnapshot>,
    current: Option<ClipboardSnapshot>,
    keyboard_missing: bool,
    copy_failure: bool,
    replace_before_keys: bool,
    replace_after_keys: bool,
}

struct MockOutputSink(Arc<Mutex<MockSinkState>>);

impl OutputSink for MockOutputSink {
    fn clipboard_matches(&mut self, text: &str) -> bool {
        self.0
            .lock()
            .unwrap()
            .current
            .as_ref()
            .is_some_and(|s| s.bytes == text.as_bytes())
    }

    fn save_clipboard(&mut self) -> Option<ClipboardSnapshot> {
        let mut st = self.0.lock().unwrap();
        st.saves += 1;
        st.current.clone()
    }

    fn copy_text(&mut self, text: &str) -> anyhow::Result<()> {
        let mut st = self.0.lock().unwrap();
        anyhow::ensure!(!st.copy_failure, "simulated clipboard failure");
        let text = if st.replace_before_keys {
            "new selection"
        } else {
            text
        };
        st.copies.push(text.to_string());
        st.current = Some(ClipboardSnapshot {
            mime: "text/plain;charset=utf-8".to_string(),
            bytes: text.as_bytes().to_vec(),
        });
        Ok(())
    }

    fn restore_clipboard(&mut self, snapshot: &ClipboardSnapshot) -> anyhow::Result<()> {
        let mut st = self.0.lock().unwrap();
        st.restores.push(snapshot.clone());
        st.current = Some(snapshot.clone());
        Ok(())
    }

    fn send_paste(&mut self, with_shift: bool) -> anyhow::Result<bool> {
        let mut st = self.0.lock().unwrap();
        if st.keyboard_missing {
            return Ok(false);
        }
        st.pastes.push(with_shift);
        if st.replace_after_keys {
            st.current = Some(clip("new selection"));
        }
        Ok(true)
    }
}

struct MockAsrBackend {
    kind: ModelKind,
    batch_text: String,
    stream_events: Vec<StreamEvent>,
}

impl AsrBackend for MockAsrBackend {
    fn kind(&self) -> ModelKind {
        self.kind.clone()
    }

    fn capabilities(&self) -> BackendCapabilities {
        capabilities_for(&self.kind)
    }

    fn transcribe_batch(
        &mut self,
        pcm_16k: &[f32],
        _req: &TranscribeRequest,
    ) -> anyhow::Result<TranscribeResult> {
        Ok(TranscribeResult {
            text: self.batch_text.clone(),
            detected_language: Some("ru".to_string()),
            duration_sec: pcm_16k.len() as f32 / 16_000.0,
            elapsed_sec: 0.01,
        })
    }

    fn start_stream(
        &mut self,
        _req: &TranscribeRequest,
    ) -> anyhow::Result<Box<dyn AsrStream + '_>> {
        Ok(Box::new(MockStream {
            events: self.stream_events.clone(),
            pushed: false,
        }))
    }
}

struct MockStream {
    events: Vec<StreamEvent>,
    pushed: bool,
}

impl AsrStream for MockStream {
    fn push(&mut self, _pcm_16k: &[f32]) -> anyhow::Result<Vec<StreamEvent>> {
        if self.pushed {
            return Ok(Vec::new());
        }
        self.pushed = true;
        Ok(self.events.clone())
    }

    fn finish(&mut self) -> anyhow::Result<Vec<StreamEvent>> {
        Ok(vec![StreamEvent::Commit("финал".to_string())])
    }
}

#[test]
fn transcript_history_bounding_ordering_and_no_disk_persistence() {
    let mut hist = TranscriptHistory::default();
    assert_eq!(hist.max_items(), DEFAULT_HISTORY_LIMIT);
    assert!(hist.is_empty());

    assert!(hist.push("tinyasr:en-ru-uk", "   ", 1.0, 0.1).is_none());
    for i in 1..=25 {
        hist.push("tinyasr:en-ru-uk", format!("entry {i}"), 1.0, 0.1);
    }

    assert_eq!(hist.len(), DEFAULT_HISTORY_LIMIT);
    assert_eq!(hist.entries()[0].text, "entry 25");
    assert_eq!(hist.entries().last().unwrap().text, "entry 6");
    let newest_id = hist.entries()[0].id;
    assert_eq!(hist.get(newest_id).unwrap().text, "entry 25");

    hist.clear();
    assert!(hist.is_empty());
}

#[test]
fn i18n_completeness_and_locale_detection() {
    assert_eq!(UiLang::from_locale("ru_RU.UTF-8"), UiLang::Ru);
    assert_eq!(UiLang::from_locale("ru"), UiLang::Ru);
    assert_eq!(UiLang::from_locale("en_US.UTF-8"), UiLang::En);
    assert_eq!(UiLang::from_locale("C"), UiLang::En);
    assert_eq!(UiLang::detect(Some("ru")), UiLang::Ru);
    assert_eq!(UiLang::detect(Some("en")), UiLang::En);

    for s in [
        STRINGS_EN.app_title,
        STRINGS_EN.btn_record,
        STRINGS_EN.btn_stop,
        STRINGS_EN.btn_cancel,
        STRINGS_EN.btn_models,
        STRINGS_EN.btn_dictionary,
        STRINGS_EN.lbl_banner_ov_cpu_fallback,
        STRINGS_RU.app_title,
        STRINGS_RU.btn_record,
        STRINGS_RU.btn_stop,
        STRINGS_RU.btn_cancel,
        STRINGS_RU.btn_models,
        STRINGS_RU.btn_dictionary,
        STRINGS_RU.lbl_banner_ov_cpu_fallback,
    ] {
        assert!(!s.trim().is_empty());
    }

    assert_eq!(format_elapsed(0.0), "00:00");
    assert_eq!(format_elapsed(65.9), "01:05");
}

#[test]
fn tray_icon_png_decoding_argb32() {
    for raw in [ICON_READY_PNG, ICON_REC_PNG] {
        let icon = decode_png_to_ksni_icon(raw).unwrap();
        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.data.len(), 64 * 64 * 4);
        // At least some pixels must have non-zero alpha (byte 0 in ARGB32).
        assert!(icon.data.chunks_exact(4).any(|px| px[0] > 0));
    }
}

#[test]
fn kde_shortcut_and_autostart_desktop_entry_generation() {
    let dir = tempdir().unwrap();
    let apps_dir = dir.path().join("applications");
    let autostart_dir = dir.path().join("autostart");

    let sc_path = install_kde_shortcut_in(
        &apps_dir,
        "/usr/bin/arc-voice --toggle",
        DESKTOP_ICON,
        false,
    )
    .unwrap();
    assert!(sc_path.ends_with(TOGGLE_DESKTOP_NAME));
    let sc_text = fs::read_to_string(&sc_path).unwrap();
    assert!(sc_text.contains("Icon=org.byret.ArcVoice\n"));
    assert!(sc_text.contains("X-KDE-Shortcuts=Ctrl+Alt+S"));
    assert!(sc_text.contains("X-KDE-GlobalAccel-CommandShortcut=true"));
    assert!(sc_text.contains("NoDisplay=true"));
    assert!(sc_text.contains("Exec=/usr/bin/arc-voice --toggle"));

    let auto_path = set_autostart_in(&autostart_dir, true, "/usr/bin/arc-voice", DESKTOP_ICON)
        .unwrap()
        .unwrap();
    assert!(auto_path.ends_with(AUTOSTART_DESKTOP_NAME));
    let auto_text = fs::read_to_string(&auto_path).unwrap();
    assert!(auto_text.contains("Exec=/usr/bin/arc-voice --minimized"));
    assert!(auto_text.contains("Icon=org.byret.ArcVoice\n"));
    assert!(auto_text.contains("X-KDE-autostart-after=panel"));

    set_autostart_in(&autostart_dir, false, "/usr/bin/arc-voice", DESKTOP_ICON).unwrap();
    assert!(!auto_path.exists());
}

#[test]
fn model_availability_and_mode_capability_rules() {
    let dir = tempdir().unwrap();
    let mut xdg = XdgPaths::discover();
    xdg.models_dir = dir.path().join("models");
    xdg.runtime_dir_managed = dir.path().join("runtime");

    // Populate a flat TinyASR pack + Whisper Turbo + GigaAM dirs
    let tiny = xdg.models_dir.join("tinyasr");
    fs::create_dir_all(&tiny).unwrap();
    fs::write(tiny.join("en-ru-uk.tzf"), b"x").unwrap();
    fs::write(tiny.join("fr-de.tzf"), b"x").unwrap();
    fs::write(tiny.join("silero_vad.onnx"), b"x").unwrap();

    let whisper = xdg.models_dir.join("whisper-large-v3-turbo-fp16-ov");
    fs::create_dir_all(&whisper).unwrap();
    models::whisper(&whisper, 4);

    let cfg = AppConfig {
        active_model: "whisper-turbo".to_string(),
        transcription_mode: TranscriptionMode::RealTime,
        whisper_live_experimental: false,
        gigaam_live_experimental: true,
        ..Default::default()
    };

    assert_eq!(
        list_installed_tinyasr_packs(&cfg, &xdg),
        vec!["en-ru-uk".to_string(), "fr-de".to_string()]
    );
    assert!(is_valid_model_dir(
        &ModelKind::WhisperLargeV3Turbo,
        &whisper
    ));
    assert_eq!(
        resolve_model_dir(&ModelKind::WhisperLargeV3Turbo, &cfg, &xdg),
        Some(whisper)
    );
    let avail = list_model_availability(&cfg, &xdg);
    assert!(avail.iter().any(|m| m.id == "whisper-turbo" && m.installed));
    assert!(avail.iter().any(|m| m.id == "tinyasr:fr-de" && m.installed));

    // Mode gating rules
    assert_eq!(
        effective_transcription_mode(
            &ModelKind::TinyAsr {
                pack_id: "en-ru-uk".into()
            },
            &cfg
        ),
        TranscriptionMode::RealTime
    );
    assert_eq!(
        effective_transcription_mode(&ModelKind::WhisperLargeV3Turbo, &cfg),
        TranscriptionMode::Batch
    );
    assert_eq!(
        effective_transcription_mode(&ModelKind::WhisperLargeV3, &cfg),
        TranscriptionMode::Batch
    );
    assert_eq!(
        effective_transcription_mode(&ModelKind::GigaAmV3E2eRnnt, &cfg),
        TranscriptionMode::RealTime
    );
}

#[test]
fn controller_headless_cpu_fallback_without_openvino() {
    let dir = tempdir().unwrap();
    let mut xdg = XdgPaths::discover();
    xdg.models_dir = dir.path().join("models");
    xdg.runtime_dir_managed = dir.path().join("missing-runtime");

    // Case 1: neither OpenVINO nor TinyASR installed -> NoModelInstalled
    let cfg = AppConfig {
        active_model: "whisper-turbo".to_string(),
        ..Default::default()
    };
    let plan = resolve_startup_plan(&cfg, &xdg);
    assert_eq!(plan.model_to_load, None);
    assert_eq!(
        plan.fallback_notice,
        Some(FallbackNotice::OpenVinoMissingNoTinyAsr {
            requested: "whisper-turbo".to_string(),
        })
    );

    // Case 2: TinyASR installed, OpenVINO absent -> automatic CPU fallback
    let tiny = xdg.models_dir.join("tinyasr");
    fs::create_dir_all(&tiny).unwrap();
    fs::write(tiny.join("en-ru-uk.tzf"), b"x").unwrap();
    fs::write(tiny.join("silero_vad.onnx"), b"x").unwrap();

    let plan2 = resolve_startup_plan(&cfg, &xdg);
    assert_eq!(
        plan2.model_to_load,
        Some(ModelKind::TinyAsr {
            pack_id: "en-ru-uk".to_string(),
        })
    );
    assert_eq!(
        plan2.fallback_notice,
        Some(FallbackNotice::OpenVinoMissingCpuFallback {
            requested: "whisper-turbo".to_string(),
            active: "tinyasr:en-ru-uk".to_string(),
        })
    );
}

#[test]
fn controller_mock_pipeline_batch_cancel_file_and_realtime_stream() {
    let dir = tempdir().unwrap();
    let mut xdg = XdgPaths::discover();
    xdg.models_dir = dir.path().join("models");
    xdg.runtime_dir_managed = dir.path().join("no-ov");
    let tiny = xdg.models_dir.join("tinyasr");
    fs::create_dir_all(&tiny).unwrap();
    fs::write(tiny.join("en-ru-uk.tzf"), b"x").unwrap();
    fs::write(tiny.join("silero_vad.onnx"), b"x").unwrap();

    let mut dict = Dictionary::default();
    dict.add_rule(ReplacementRule::literal("1", "вайланд", "Wayland"))
        .unwrap();

    let cfg = AppConfig {
        active_model: "tinyasr:en-ru-uk".to_string(),
        trailing_space: true,
        preserve_clipboard: true,
        paste_mode: PasteMode::CtrlShiftV,
        vad_trim_silence: false,
        ..Default::default()
    };

    // 1. Batch delivery helper: dictionary + trailing space + save/copy/paste/restore
    let sink_state = Arc::new(Mutex::new(MockSinkState {
        current: Some(ClipboardSnapshot {
            mime: "text/plain;charset=utf-8".to_string(),
            bytes: b"ORIGINAL".to_vec(),
        }),
        ..Default::default()
    }));
    let mut sink = MockOutputSink(Arc::clone(&sink_state));
    let mut hist = TranscriptHistory::default();
    let (entry, paste_ok) = deliver_transcript(
        "tinyasr:en-ru-uk",
        "привет вайланд",
        1.2,
        0.05,
        &dict,
        &cfg,
        &mut hist,
        &mut sink,
        true,
    )
    .unwrap();
    assert!(paste_ok);
    assert_eq!(entry.unwrap().text, "привет Wayland");
    {
        let st = sink_state.lock().unwrap();
        assert_eq!(st.saves, 1);
        assert_eq!(st.copies, vec!["привет Wayland ".to_string()]);
        assert_eq!(st.pastes, vec![true]); // Ctrl+Shift+V
        assert_eq!(st.restores.len(), 1);
        assert_eq!(st.current.as_ref().unwrap().bytes, b"ORIGINAL");
    }

    // 2. RealTime streaming helper: single save/restore, HUD partials, commit chunks
    let mut stream_backend = MockAsrBackend {
        kind: ModelKind::TinyAsr {
            pack_id: "en-ru-uk".to_string(),
        },
        batch_text: "ignored".to_string(),
        stream_events: vec![
            StreamEvent::Partial("провер".to_string()),
            StreamEvent::Commit("вайланд".to_string()),
        ],
    };
    let stream_state = Arc::new(Mutex::new(MockSinkState {
        current: Some(ClipboardSnapshot {
            mime: "text/plain;charset=utf-8".to_string(),
            bytes: b"KEEP".to_vec(),
        }),
        ..Default::default()
    }));
    let mut stream_sink = MockOutputSink(Arc::clone(&stream_state));
    let mut partials = Vec::new();
    let (s_entry, s_ok) = deliver_stream_pcm(
        "tinyasr:en-ru-uk",
        &mut stream_backend,
        &vec![0.1f32; 3200],
        0.2,
        &TranscribeRequest::default(),
        &dict,
        &cfg,
        &mut hist,
        &mut stream_sink,
        None,
        |p| partials.push(p),
    )
    .unwrap();
    assert!(s_ok);
    assert_eq!(partials, vec!["провер".to_string()]);
    assert_eq!(s_entry.unwrap().text, "Wayland финал");
    {
        let st = stream_state.lock().unwrap();
        assert_eq!(
            st.saves, 1,
            "clipboard must be saved ONCE per stream session"
        );
        assert_eq!(
            st.copies,
            vec!["Wayland ".to_string(), "финал ".to_string()]
        );
        assert_eq!(
            st.restores.len(),
            1,
            "clipboard must be restored ONCE per stream session"
        );
        assert_eq!(st.current.as_ref().unwrap().bytes, b"KEEP");
    }

    // 3. Full threaded Controller: file transcription + cancel + clear history
    let wav_path = dir.path().join("sample.wav");
    fs::write(&wav_path, synthesize_wav(&[(440.0, 0.25)], 16_000, 0.2)).unwrap();

    let events = Arc::new(Mutex::new(Vec::<ControllerEvent>::new()));
    let ev_c = Arc::clone(&events);
    let ctrl_sink = Arc::new(Mutex::new(MockSinkState::default()));
    let mut ctrl = Controller::spawn_with_hooks(
        xdg,
        cfg,
        dict,
        Box::new(|kind, _, _, _| {
            Ok(Box::new(MockAsrBackend {
                kind: kind.clone(),
                batch_text: "тест вайланд".to_string(),
                stream_events: Vec::new(),
            }))
        }),
        Box::new(MockOutputSink(Arc::clone(&ctrl_sink))),
        false,
        move |ev| ev_c.lock().unwrap().push(ev),
    );

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if matches!(ctrl.status().state, EngineState::Ready { .. }) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(matches!(ctrl.status().state, EngineState::Ready { .. }));

    // Transcribe WAV file (uses real ffmpeg decoder + mock ASR + dictionary)
    ctrl.send(ControllerCommand::TranscribeFile(wav_path));
    let deadline2 = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline2 {
        if ctrl.status().history_len == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(ctrl.status().history_len, 1);
    assert_eq!(
        ctrl_sink.lock().unwrap().copies,
        vec!["тест Wayland ".to_string()]
    );
    assert!(
        ctrl_sink.lock().unwrap().pastes.is_empty(),
        "file transcription copies without auto-pasting"
    );

    // Clear history
    ctrl.send(ControllerCommand::ClearHistory);
    ctrl.send(ControllerCommand::Cancel); // safe no-op when idle
    ctrl.shutdown();
    assert!(
        events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, ControllerEvent::HistoryCleared))
    );
}

#[test]
fn dict_editor_crud_validation_and_persistence() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("dictionary.json");
    let mut dict = Dictionary::default();

    // Add valid literal rule
    upsert_rule_from_form(&mut dict, None, "гигаам", "GigaAM", false, true, false).unwrap();
    assert_eq!(dict.rules.len(), 1);
    let id = dict.rules[0].id.clone();

    // Reject empty and invalid regex
    assert!(upsert_rule_from_form(&mut dict, None, "", "X", false, true, false).is_err());
    assert!(upsert_rule_from_form(&mut dict, None, "[bad", "X", false, false, true).is_err());

    // Edit existing rule
    upsert_rule_from_form(
        &mut dict,
        Some(&id),
        "гигаам",
        "GigaAM-v3",
        false,
        true,
        false,
    )
    .unwrap();
    assert_eq!(format_output("тест гигаам", &dict, false), "тест GigaAM-v3");

    // Disable & persist & reload
    assert!(dict.set_enabled(&id, false));
    dict.save_to_file(&path).unwrap();
    let reloaded = Dictionary::load_from_file(&path);
    assert_eq!(
        format_output("тест гигаам", &reloaded, false),
        "тест гигаам"
    );
    assert_eq!(reloaded.rules.len(), 1);
}

#[test]
fn hud_positions_nine_way_and_custom_models_dir() {
    assert_eq!(HudPosition::ALL.len(), 9);
    for (idx, pos) in HudPosition::ALL.iter().copied().enumerate() {
        assert_eq!(HudPosition::from_index(idx as u32), pos);
        assert_eq!(pos.to_index(), idx as u32);
        let json = serde_json::to_string(&pos).unwrap();
        let back: HudPosition = serde_json::from_str(&json).unwrap();
        assert_eq!(back, pos);
    }

    // Verify new EN/RU labels & dictionary placeholders are non-empty.
    for pos in HudPosition::ALL {
        assert!(!STRINGS_EN.hud_position_label(pos).trim().is_empty());
        assert!(!STRINGS_RU.hud_position_label(pos).trim().is_empty());
    }
    for s in [
        STRINGS_EN.ph_dict_pattern,
        STRINGS_EN.ph_dict_replacement,
        STRINGS_EN.ph_dict_pattern_regex,
        STRINGS_EN.ph_dict_replacement_regex,
        STRINGS_EN.ph_dict_preview,
        STRINGS_EN.lbl_models_dir,
        STRINGS_RU.ph_dict_pattern,
        STRINGS_RU.ph_dict_replacement,
        STRINGS_RU.ph_dict_pattern_regex,
        STRINGS_RU.ph_dict_replacement_regex,
        STRINGS_RU.ph_dict_preview,
        STRINGS_RU.lbl_models_dir,
    ] {
        assert!(!s.trim().is_empty());
    }

    // Verify custom_models_dir overrides default XDG models dir for discovery & packs.
    let dir = tempdir().unwrap();
    let mut xdg = XdgPaths::discover();
    xdg.models_dir = dir.path().join("default_models");
    let custom = dir.path().join("custom_models");
    let custom_tiny = custom.join("tinyasr");
    fs::create_dir_all(&custom_tiny).unwrap();
    fs::write(custom_tiny.join("fr-de.tzf"), b"x").unwrap();
    fs::write(custom_tiny.join("silero_vad.onnx"), b"x").unwrap();

    let cfg = AppConfig {
        custom_models_dir: Some(custom.clone()),
        ..Default::default()
    };
    assert_eq!(effective_models_dir(&cfg, &xdg), custom);
    assert!(list_installed_tinyasr_packs(&cfg, &xdg).contains(&"fr-de".to_string()));
    assert_eq!(
        resolve_model_dir(
            &ModelKind::TinyAsr {
                pack_id: "fr-de".to_string(),
            },
            &cfg,
            &xdg,
        ),
        Some(custom_tiny)
    );
}

#[test]
fn desktop_helpers_reject_links_foreign_files_and_injected_keys() {
    use std::os::unix::fs::symlink;
    let dir = tempdir().unwrap();
    let foreign = dir.path().join("unrelated");
    let auto = dir.path().join(AUTOSTART_DESKTOP_NAME);
    let toggle = dir.path().join(TOGGLE_DESKTOP_NAME);
    let icon = "org.byret.ArcVoice";
    fs::write(&foreign, "untouched").unwrap();
    symlink(&foreign, &auto).unwrap();
    symlink(&foreign, &toggle).unwrap();
    assert!(install_kde_shortcut_in(dir.path(), "arc-voice --toggle", icon, false).is_err());
    assert!(set_autostart_in(dir.path(), true, "arc-voice", icon).is_err());
    assert!(set_autostart_in(dir.path(), false, "arc-voice", icon).is_err());
    assert_eq!(fs::read_to_string(&foreign).unwrap(), "untouched");
    assert!(auto.is_symlink() && toggle.is_symlink());
    fs::remove_file(&auto).unwrap();
    fs::remove_file(&toggle).unwrap();
    assert!(set_autostart_in(dir.path(), true, "arc-voice\nHidden=true", icon).is_err());
    assert!(install_kde_shortcut_in(dir.path(), "arc-voice --toggle", "test\rno", false).is_err());
    fs::write(&auto, "foreign entry").unwrap();
    assert!(set_autostart_in(dir.path(), false, "arc-voice", icon).is_err());
    assert!(set_autostart_in(dir.path(), true, "arc-voice", icon).is_err());
    assert_eq!(fs::read_to_string(auto).unwrap(), "foreign entry");
}

fn clip(text: &str) -> ClipboardSnapshot {
    ClipboardSnapshot {
        mime: "text/plain;charset=utf-8".into(),
        bytes: text.as_bytes().to_vec(),
    }
}

fn batch_with_clipboard(state: MockSinkState) -> (String, MockSinkState) {
    let sink = Arc::new(Mutex::new(state));
    let entry = deliver_transcript(
        "tinyasr:en-ru-uk",
        "dictation",
        1.0,
        0.1,
        &Dictionary::default(),
        &AppConfig::default(),
        &mut TranscriptHistory::default(),
        &mut MockOutputSink(sink.clone()),
        true,
    )
    .unwrap()
    .0
    .unwrap();
    (
        entry.text,
        Arc::into_inner(sink).unwrap().into_inner().unwrap(),
    )
}

#[test]
fn user_clipboard_changes_must_not_be_pasted_or_overwritten_by_restore() {
    for before in [true, false] {
        let (entry, st) = batch_with_clipboard(MockSinkState {
            current: Some(clip("initial")),
            replace_before_keys: before,
            replace_after_keys: !before,
            ..Default::default()
        });
        assert_eq!(entry, "dictation");
        assert_eq!(st.pastes.len(), usize::from(!before));
        assert!(st.restores.is_empty());
        assert_eq!(st.current, Some(clip("new selection")));
    }
}

#[test]
fn copy_failure_preserves_a_displayable_history_entry() {
    let (entry, st) = batch_with_clipboard(MockSinkState {
        copy_failure: true,
        current: Some(clip("initial")),
        ..Default::default()
    });
    assert_eq!(entry, "dictation");
    assert!(st.pastes.is_empty());
    assert_eq!(st.current, Some(clip("initial")));
}

#[test]
fn live_copy_only_or_unavailable_keyboard_keeps_the_complete_transcript() {
    for paste_mode in [PasteMode::CtrlV, PasteMode::CopyOnly] {
        let sink = Arc::new(Mutex::new(MockSinkState {
            keyboard_missing: true,
            current: Some(clip("before")),
            ..Default::default()
        }));
        let mut backend = MockAsrBackend {
            kind: ModelKind::TinyAsr {
                pack_id: "en-ru-uk".into(),
            },
            batch_text: String::new(),
            stream_events: vec![StreamEvent::Commit("начало".into())],
        };
        let (entry, success) = deliver_stream_pcm(
            "tinyasr:en-ru-uk",
            &mut backend,
            &[0.2; 1600],
            0.1,
            &TranscribeRequest::default(),
            &Dictionary::default(),
            &AppConfig {
                paste_mode,
                ..AppConfig::default()
            },
            &mut TranscriptHistory::default(),
            &mut MockOutputSink(sink.clone()),
            None,
            |_| {},
        )
        .unwrap();
        assert_eq!(success, paste_mode == PasteMode::CopyOnly);
        assert_eq!(entry.unwrap().text, "начало финал");
        let st = sink.lock().unwrap();
        assert!(st.restores.is_empty());
        assert_eq!(st.current, Some(clip("начало финал")));
    }
}

#[test]
#[ignore = "requires a disposable compositor, no input devices and wl-clipboard"]
fn isolated_wayland_paste_respects_external_copies_and_exact_utf8() {
    use arc_voice::wayland::clipboard as wl;
    use std::path::Path;
    assert!(!Path::new("/dev/uinput").exists());
    assert!(!Path::new("/dev/snd").exists());
    assert_eq!(
        std::env::var("ARCVOICE_TEST_ISOLATED_WAYLAND").as_deref(),
        Ok("1")
    );

    struct WaylandFixture {
        paste: Vec<String>,
        change_after: bool,
    }

    impl OutputSink for WaylandFixture {
        fn clipboard_matches(&mut self, text: &str) -> bool {
            wl::clipboard_matches(text)
        }

        fn save_clipboard(&mut self) -> Option<ClipboardSnapshot> {
            wl::save_clipboard(wl::DEFAULT_MAX_CLIPBOARD_BYTES)
        }

        fn copy_text(&mut self, text: &str) -> anyhow::Result<()> {
            wl::copy_text(text)
        }

        fn restore_clipboard(&mut self, saved: &ClipboardSnapshot) -> anyhow::Result<()> {
            wl::restore_clipboard(saved)
        }

        fn send_paste(&mut self, _: bool) -> anyhow::Result<bool> {
            let current = self.save_clipboard().expect("expected text");
            self.paste.push(String::from_utf8(current.bytes)?);
            if self.change_after {
                wl::copy_text("separate user copy")?;
            }
            Ok(true)
        }
    }

    let original = "ü & $0\nИсходный текст\n";
    for change_after in [false, true] {
        wl::copy_text(original).unwrap();
        assert!(wl::clipboard_matches(original));
        assert!(!wl::clipboard_matches(original.trim()));
        assert!(wl::save_clipboard(original.len() - 1).is_none());
        let mut sink = WaylandFixture {
            paste: Vec::new(),
            change_after,
        };
        let (_, delivered) = deliver_transcript(
            "test",
            "Привет!",
            1.0,
            0.1,
            &Dictionary::default(),
            &AppConfig::default(),
            &mut TranscriptHistory::default(),
            &mut sink,
            true,
        )
        .unwrap();
        assert!(delivered);
        assert_eq!(sink.paste, ["Привет!"]);
        assert!(wl::clipboard_matches(if change_after {
            "separate user copy"
        } else {
            original
        }));
    }
}
