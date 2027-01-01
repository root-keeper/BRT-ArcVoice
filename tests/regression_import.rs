// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "support/models.rs"]
mod models;
use arc_voice::asr::ModelKind;
use arc_voice::config::{AppConfig, XdgPaths};
use arc_voice::controller::{is_valid_model_dir, list_installed_tinyasr_packs, resolve_model_dir};
use std::fs;
use std::os::unix::fs::symlink;
use tempfile::tempdir;

#[test]
fn wrong_variant_missing_weights_and_empty_files_are_rejected() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    models::whisper(dir, 4);
    let turbo = ModelKind::WhisperLargeV3Turbo;
    let large = ModelKind::WhisperLargeV3;
    assert!(is_valid_model_dir(&turbo, dir));
    assert!(!is_valid_model_dir(&large, dir));
    models::whisper(dir, 32);
    assert!(!is_valid_model_dir(&turbo, dir));
    assert!(is_valid_model_dir(&large, dir));
    fs::remove_file(dir.join("openvino_decoder_model.bin")).unwrap();
    assert!(!is_valid_model_dir(&large, dir));
    models::gigaam(dir);
    assert!(is_valid_model_dir(&ModelKind::GigaAmV3E2eRnnt, dir));
    fs::write(dir.join("v3_e2e_rnnt_joint.bin"), "").unwrap();
    assert!(!is_valid_model_dir(&ModelKind::GigaAmV3E2eRnnt, dir));
}

#[test]
fn legacy_whisper_symlink_is_discovered_read_only() {
    let tmp = tempdir().unwrap();
    let mut xdg = XdgPaths::discover();
    xdg.models_dir = tmp.path().join("v3 models");
    fs::create_dir(&xdg.models_dir).unwrap();
    let model = tmp.path().join("Данные голоса");
    models::whisper(&model, 4);
    let legacy = xdg
        .models_dir
        .join("whisper-0250c28d68c7c10d6b5cb39707e876c0c66ab6f8");
    symlink(&model, &legacy).unwrap();
    let cfg = AppConfig::default();
    let found = resolve_model_dir(&ModelKind::WhisperLargeV3Turbo, &cfg, &xdg).unwrap();
    assert_eq!(found.canonicalize().unwrap(), model);
    assert!(legacy.is_symlink() && !model.join(".arcvoice").exists());
    assert!(resolve_model_dir(&ModelKind::WhisperLargeV3, &cfg, &xdg).is_none());
}

#[test]
fn imports_unwrap_one_unique_child_and_ignore_incomplete_transfers() {
    let tmp = tempdir().unwrap();
    let mut xdg = XdgPaths::discover();
    xdg.models_dir = tmp.path().join("empty");
    let parent = tmp.path().join("Папка & модели");
    let inner = parent.join("export");
    models::gigaam(&inner);
    let mut cfg = AppConfig::default();
    cfg.custom_model_paths
        .insert("gigaam-v3".into(), parent.clone());
    let kind = ModelKind::GigaAmV3E2eRnnt;
    assert_eq!(resolve_model_dir(&kind, &cfg, &xdg), Some(inner.clone()));
    models::gigaam(&parent.join("other.partial"));
    assert_eq!(resolve_model_dir(&kind, &cfg, &xdg), Some(inner));
    models::gigaam(&parent.join("other"));
    assert!(resolve_model_dir(&kind, &cfg, &xdg).is_none());
    let packs = tmp.path().join("packs");
    let tiny = packs.join("набор");
    fs::create_dir_all(&tiny).unwrap();
    fs::write(tmp.path().join("data"), "x").unwrap();
    symlink(tmp.path().join("data"), tiny.join("fr-de.tzf")).unwrap();
    fs::write(tiny.join("silero_vad.onnx"), "x").unwrap();
    fs::write(tiny.join("empty.tzf"), "").unwrap();
    cfg.custom_model_paths.insert("tinyasr".into(), packs);
    assert_eq!(list_installed_tinyasr_packs(&cfg, &xdg), vec!["fr-de"]);
    assert_eq!(
        resolve_model_dir(&ModelKind::from_id("tinyasr:fr-de").unwrap(), &cfg, &xdg),
        Some(tiny)
    );
}

#[test]
fn pack_ids_cannot_be_paths() {
    for id in [
        "tinyasr:../outside",
        "tinyasr:/tmp/path",
        "tinyasr:en--fr",
        "tinyasr:.partial",
    ] {
        assert!(ModelKind::from_id(id).is_err(), "{id}");
    }
}

#[test]
fn import_errors_identify_files_layers_and_relative_paths() {
    use arc_voice::model_paths::{ImportError, validate_model_dir};
    let temp = tempdir().unwrap();
    let kind = ModelKind::WhisperLargeV3Turbo;
    assert_eq!(
        validate_model_dir(&kind, std::path::Path::new("models")),
        Err(ImportError::Relative)
    );
    models::whisper(temp.path(), 32);
    assert_eq!(
        validate_model_dir(&kind, temp.path()),
        Err(ImportError::WhisperVariant(4))
    );
    fs::remove_file(temp.path().join("openvino_tokenizer.bin")).unwrap();
    assert_eq!(
        validate_model_dir(&kind, temp.path()),
        Err(ImportError::Missing("openvino_tokenizer.bin".into()))
    );
}

#[test]
fn badges_follow_engine_state_and_path_updates_preserve_other_settings() {
    use arc_voice::controller::EngineState;
    use arc_voice::ui::models_dialog::{Badge, Folder};
    let mut cfg = AppConfig {
        microphone: Some("other device".into()),
        ui_language: Some("ru".into()),
        ..Default::default()
    };
    let dir = tempdir().unwrap();
    let folder = Folder::Model("gigaam-v3".into());
    folder.apply(&mut cfg, Some(dir.path().to_owned()));
    assert_eq!(cfg.custom_model_paths["gigaam-v3"], dir.path());
    folder.apply(&mut cfg, None);
    assert_eq!(cfg.ui_language.as_deref(), Some("ru"));
    assert_eq!(cfg.microphone.as_deref(), Some("other device"));
    assert!(cfg.custom_model_paths.is_empty());
    assert_eq!(
        Badge::for_model(&cfg.active_model, &EngineState::NoModel, true),
        Badge::Installed
    );
    let id = "gigaam-v3".to_string();
    assert_eq!(
        Badge::for_model(&id, &EngineState::NoModel, false),
        Badge::NeedsRuntime
    );
    assert_eq!(
        Badge::for_model(
            &id,
            &EngineState::Standby {
                model_id: id.clone(),
                device: "Intel GPU".into()
            },
            true
        ),
        Badge::Standby
    );
    assert_eq!(
        Badge::for_model(
            &id,
            &EngineState::Ready {
                model_id: id.clone(),
                device: "Intel GPU".into()
            },
            true
        ),
        Badge::Active
    );
}

#[test]
fn explicit_and_linked_unpublished_imports_are_never_selected() {
    use arc_voice::model_paths::{validate_model_dir, validate_tiny_folder};
    let temp = tempdir().unwrap();
    let staged = temp.path().join("model-revision.partial");
    let linked = temp.path().join("looks-complete");
    models::whisper(&staged, 4);
    fs::write(staged.join("test.tzf"), "data").unwrap();
    fs::write(staged.join("silero_vad.onnx"), "data").unwrap();
    symlink(&staged, &linked).unwrap();
    for dir in [staged.as_path(), linked.as_path(), temp.path()] {
        assert!(validate_model_dir(&ModelKind::WhisperLargeV3Turbo, dir).is_err());
        assert!(validate_tiny_folder(dir).is_err());
    }
    let published = temp.path().join("model-revision");
    fs::rename(staged, &published).unwrap();
    assert!(validate_model_dir(&ModelKind::WhisperLargeV3Turbo, &published).is_ok());
    assert!(validate_tiny_folder(&published).is_ok());
}

#[test]
fn gpu_commands_reject_partial_models_before_loading_the_runtime() {
    let tmp = tempdir().unwrap();
    let staged = tmp.path().join("gigaam.partial");
    models::gigaam(&staged);
    for action in ["--gpu-worker", "--precompile", "--transcribe"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_arc-voice"))
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("XDG_DATA_HOME", tmp.path())
            .args([action, "gigaam-v3", "missing.wav", "--model-dir"])
            .arg(&staged)
            .arg("--cache-dir")
            .arg(tmp.path().join("cache"))
            .arg("--runtime-dir")
            .arg(tmp.path().join("absent"))
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success());
        assert!(error.contains("transfer"), "{action}: {error}");
        assert!(!tmp.path().join("cache").exists());
    }
}
