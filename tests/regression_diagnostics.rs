// SPDX-License-Identifier: GPL-3.0-or-later

use arc_voice::{
    config::{AppConfig, XdgPaths},
    controller::resolve_startup_plan,
    logging::{RotatingFileLogger, RotatingWriter, backup_path},
    postprocess::dictionary::Dictionary,
};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use tempfile::tempdir;

#[test]
fn startup_failures_are_actionable_and_exclude_input_data_and_foreign_targets() {
    let dir = tempdir().unwrap();
    let log_file = dir.path().join("arcvoice.log");
    RotatingFileLogger::init(&log_file, log::LevelFilter::Info).unwrap();
    let private = dir.path().join("PRIVATE-DICTATION");
    fs::create_dir(&private).unwrap();
    let xdg = XdgPaths {
        models_dir: private.join("models"),
        runtime_dir_managed: private.join("runtime"),
        ..XdgPaths::discover()
    };
    fs::write(
        private.join("config.json"),
        br#"{"paste_mode":"SECRET-TEXT"}"#,
    )
    .unwrap();
    let mut cfg = AppConfig::load_from_file(&private.join("config.json"));
    fs::write(
        private.join("dictionary.json"),
        br#"{"rules":"SECRET-DICT"}"#,
    )
    .unwrap();
    Dictionary::load_from_file(&private.join("dictionary.json"));
    cfg.custom_runtime_dir = Some(private.join("retired"));
    cfg.active_model = "whisper-v3".to_owned();
    assert!(resolve_startup_plan(&cfg, &xdg).model_to_load.is_none());
    log::warn!(target:"reqwest::connect", "https://proxy:credential@host/file?signature=secret");
    let log = fs::read_to_string(log_file).unwrap();
    for token in [
        "runtime probe",
        "source=custom",
        "source=managed",
        "missing",
        "startup plan",
        "whisper-v3",
        "selected=none",
        "install OpenVINO",
    ] {
        assert!(log.contains(token), "missing {token}");
    }
    for value in [
        "PRIVATE-DICTATION",
        "SECRET",
        "https://",
        "credential",
        "signature=",
    ] {
        assert!(!log.contains(value), "leaked {value}");
    }
}

#[test]
fn rotating_logs_are_private_and_reject_linked_destinations() {
    let dir = tempdir().unwrap();
    let other = dir.path().join("other");
    let path = dir.path().join("test.log");
    fs::write(&other, "preserve").unwrap();
    symlink(&other, &path).unwrap();
    assert!(RotatingWriter::open(&path, 10, 1).is_err());
    fs::remove_file(&path).unwrap();
    fs::hard_link(&other, &path).unwrap();
    assert!(RotatingWriter::open(&path, 10, 1).is_err());
    fs::remove_file(&path).unwrap();
    let mut writer = RotatingWriter::open(&path, 10, 1).unwrap();
    writer.write_line("first").unwrap();
    writer.write_line("second").unwrap();
    for file in [&path, &backup_path(&path, 1)] {
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert_eq!(fs::read_to_string(other).unwrap(), "preserve");
}
