// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

use arc_voice::config::{
    AppConfig, HudPosition, LanguageChoice, PasteMode, TranscriptionMode, XdgPaths,
};
use arc_voice::logging::{RotatingWriter, backup_path};
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

#[test]
fn config_roundtrip_and_corrupt_recovery() {
    let dir = tempdir().unwrap();
    let cfg_path = dir.path().join("arcvoice/config_v4.json");

    let cfg = AppConfig {
        active_model: "gigaam-v3".to_string(),
        transcription_mode: TranscriptionMode::RealTime,
        paste_mode: PasteMode::CtrlShiftV,
        language: LanguageChoice::Russian,
        microphone: Some("alsa_input.usb-mic".to_string()),
        trailing_space: true,
        chimes_muted: true,
        preserve_clipboard: false,
        vad_trim_silence: false,
        vad_auto_stop: true,
        vad_auto_stop_pause_ms: 2000,
        idle_unload_minutes: 10,
        whisper_live_experimental: true,
        gigaam_live_experimental: false,
        keep_tinyasr_preloaded: true,
        gigaam_live_warning_dismissed: true,
        realtime_autostop_warning_dismissed: true,
        custom_model_paths: [("gigaam-v3".to_string(), PathBuf::from("/tmp/m"))].into(),
        custom_models_dir: Some(PathBuf::from("/tmp/models")),
        custom_runtime_dir: Some(PathBuf::from("/tmp/ov")),
        ui_language: Some("ru".to_string()),
        hud_position: HudPosition::Top,
        autostart: true,
    };

    cfg.save_to_file(&cfg_path).unwrap();
    let loaded = AppConfig::load_from_file(&cfg_path);
    assert_eq!(loaded, cfg);

    // Idle unload must be disabled in RealTime mode.
    assert_eq!(loaded.effective_idle_unload_minutes(), None);
    let mut batch_cfg = loaded.clone();
    batch_cfg.transcription_mode = TranscriptionMode::Batch;
    assert_eq!(batch_cfg.effective_idle_unload_minutes(), Some(10));
    batch_cfg.idle_unload_minutes = 0;
    assert_eq!(batch_cfg.effective_idle_unload_minutes(), None);

    // Corrupted JSON falls back cleanly to defaults.
    fs::write(&cfg_path, "{ not valid json !!!").unwrap();
    assert_eq!(AppConfig::load_from_file(&cfg_path), AppConfig::default());

    // Missing file falls back cleanly to defaults.
    let missing = dir.path().join("does-not-exist.json");
    assert_eq!(AppConfig::load_from_file(&missing), AppConfig::default());
}

#[test]
fn language_token_and_default_model_helpers() {
    assert_eq!(LanguageChoice::from_token("auto"), LanguageChoice::Auto);
    assert_eq!(LanguageChoice::from_token(""), LanguageChoice::Auto);
    assert_eq!(LanguageChoice::from_token("ru"), LanguageChoice::Russian);
    assert_eq!(
        LanguageChoice::from_token("Russian"),
        LanguageChoice::Russian
    );
    assert_eq!(LanguageChoice::from_token("en"), LanguageChoice::English);
    assert_eq!(
        LanguageChoice::from_token("fr"),
        LanguageChoice::Code("fr".to_string())
    );
    assert_eq!(AppConfig::default_active_model(true), "whisper-turbo");
    assert_eq!(AppConfig::default_active_model(false), "tinyasr:en-ru-uk");
}

#[test]
fn xdg_paths_structure() {
    let xdg = XdgPaths::discover();
    assert!(xdg.config_file().ends_with("arcvoice/config_v4.json"));
    assert!(xdg.dictionary_file().ends_with("arcvoice/dictionary.json"));
    assert!(xdg.log_file().ends_with("arcvoice/arcvoice.log"));
    assert!(xdg.ipc_socket().ends_with("arc_voice.sock"));
    assert!(xdg.instance_lock().ends_with("arc_voice.lock"));
    assert!(
        xdg.model_ov_cache("gigaam-v3")
            .ends_with("ov_cache/gigaam-v3")
    );
}

#[test]
fn rotating_log_writer_caps_and_keeps_two_backups() {
    let dir = tempdir().unwrap();
    let log_path = dir.path().join("arcvoice.log");
    let mut writer = RotatingWriter::open(&log_path, 45, 2).unwrap();

    for i in 0..8 {
        writer
            .write_line(&format!("entry-{i}-0123456789abcdef"))
            .unwrap();
    }

    assert!(log_path.is_file());
    assert!(backup_path(&log_path, 1).is_file());
    assert!(backup_path(&log_path, 2).is_file());
    assert!(!backup_path(&log_path, 3).exists());

    let cur_len = fs::metadata(&log_path).unwrap().len();
    assert!(cur_len <= 45, "primary log exceeded cap: {cur_len}");
    assert!(fs::read_to_string(&log_path).unwrap().contains("entry-7"));
}

#[test]
fn private_json_updates_never_follow_known_temporary_or_final_links() {
    use arc_voice::postprocess::dictionary::Dictionary;
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempdir().unwrap();
    let dir = root.path().join("settings");
    fs::create_dir(&dir).unwrap();
    let other = root.path().join("unrelated");
    fs::write(&other, "preserve").unwrap();
    for name in ["config_v4.json", "dictionary.json"] {
        let path = dir.join(name);
        let temp = path.with_extension("json.tmp");
        symlink(&other, &temp).unwrap();
        let write = || {
            if name == "config_v4.json" {
                AppConfig::default().save_to_file(&path)
            } else {
                Dictionary::default().save_to_file(&path)
            }
        };
        write().unwrap();
        assert_eq!(fs::read_to_string(&other).unwrap(), "preserve");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(temp.is_symlink());
        fs::remove_file(&path).unwrap();
        symlink(&other, &path).unwrap();
        assert!(write().is_err());
        assert!(path.is_symlink());
        assert_eq!(fs::read_to_string(&other).unwrap(), "preserve");
    }
}

#[test]
fn competing_saves_are_atomic_and_unchanged_json_keeps_its_inode() {
    use std::os::unix::fs::MetadataExt;
    let root = tempdir().unwrap();
    let target = root.path().join("settings/config_v4.json");
    let cfg = AppConfig::default();
    cfg.save_to_file(&target).unwrap();
    let before = fs::metadata(&target).unwrap();
    cfg.save_to_file(&target).unwrap();
    assert_eq!(fs::metadata(&target).unwrap().ino(), before.ino());
    std::thread::scope(|scope| {
        for idx in 0..8 {
            let path = &target;
            scope.spawn(move || {
                for n in 0..8 {
                    let cfg = AppConfig {
                        microphone: Some(format!("source-{idx}-{n}")),
                        ..Default::default()
                    };
                    cfg.save_to_file(path).unwrap();
                    let _cfg: AppConfig = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
                }
            });
        }
    });
    assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
}
