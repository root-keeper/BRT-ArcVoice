// SPDX-License-Identifier: GPL-3.0-or-later

//! Read-only model imports. Importing never grants ownership to the store.

use crate::asr::{ModelKind, valid_pack_id};
use crate::config::{AppConfig, XdgPaths};
use crate::controller::manifest_for_model;
use crate::store;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ImportError {
    #[error("select an absolute path")]
    Relative,
    #[error("select a published folder, not a transfer in progress")]
    Staging,
    #[error("select one model folder")]
    Ambiguous,
    #[error("missing or empty files: {0}")]
    Missing(String),
    #[error("invalid config.json, expected decoder_layers={0}")]
    WhisperVariant(u64),
    #[error("invalid TinyASR pack identifier")]
    Pack,
}

fn nonempty(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
        && (!path.is_symlink() || !store::is_staging_path(path))
}

fn required(dir: &Path, names: &[&str]) -> Result<(), ImportError> {
    let absent: Vec<_> = names
        .iter()
        .copied()
        .filter(|n| !nonempty(&dir.join(n)))
        .collect();
    if absent.is_empty() {
        Ok(())
    } else {
        Err(ImportError::Missing(absent.join(", ")))
    }
}

fn direct(kind: &ModelKind, dir: &Path) -> Result<(), ImportError> {
    if !dir.is_absolute() {
        return Err(ImportError::Relative);
    }
    if store::is_staging_path(dir) {
        return Err(ImportError::Staging);
    }
    match kind {
        ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3 => {
            required(
                dir,
                &[
                    "config.json",
                    "generation_config.json",
                    "preprocessor_config.json",
                    "tokenizer_config.json",
                    "openvino_encoder_model.xml",
                    "openvino_encoder_model.bin",
                    "openvino_decoder_model.xml",
                    "openvino_decoder_model.bin",
                    "openvino_tokenizer.xml",
                    "openvino_tokenizer.bin",
                    "openvino_detokenizer.xml",
                    "openvino_detokenizer.bin",
                ],
            )?;
            let config = dir.join("config.json");
            let layers = if matches!(kind, ModelKind::WhisperLargeV3Turbo) {
                4
            } else {
                32
            };
            let actual = config
                .metadata()
                .ok()
                .filter(|m| m.len() <= 1024 * 1024)
                .and_then(|_| fs::read(config).ok())
                .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
                .and_then(|json| json["decoder_layers"].as_u64());
            if actual != Some(layers) {
                return Err(ImportError::WhisperVariant(layers));
            }
            Ok(())
        }
        ModelKind::GigaAmV3E2eRnnt => required(
            dir,
            &[
                "v3_e2e_rnnt_encoder.xml",
                "v3_e2e_rnnt_encoder.bin",
                "v3_e2e_rnnt_decoder.xml",
                "v3_e2e_rnnt_decoder.bin",
                "v3_e2e_rnnt_joint.xml",
                "v3_e2e_rnnt_joint.bin",
                "tokenizer.model",
            ],
        ),
        ModelKind::TinyAsr { pack_id } => {
            if !valid_pack_id(pack_id) {
                return Err(ImportError::Pack);
            }
            required(dir, &[&format!("{pack_id}.tzf"), "silero_vad.onnx"])
        }
    }
}

fn children(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || name.ends_with(".partial") || name.ends_with(".extracting")
            {
                return None;
            }
            let path = entry.path();
            (path.is_dir() && !store::is_staging_path(&path)).then_some(path)
        })
}

fn unwrap_one(
    dir: &Path,
    validate: impl Fn(&Path) -> Result<(), ImportError>,
) -> Result<PathBuf, ImportError> {
    if !dir.is_absolute() {
        return Err(ImportError::Relative);
    }
    if store::is_staging_path(dir) {
        return Err(ImportError::Staging);
    }
    let Err(original) = validate(dir) else {
        return Ok(dir.to_owned());
    };
    let mut found = None;
    let mut only_error = None;
    let mut count = 0;
    for child in children(dir) {
        count += 1;
        if count > 128 {
            return Err(ImportError::Ambiguous);
        }
        match validate(&child) {
            Ok(()) if found.is_some() => return Err(ImportError::Ambiguous),
            Ok(()) => found = Some(child),
            Err(error) => only_error = Some(error),
        }
    }
    found.ok_or_else(|| {
        if count == 1 && !dir.join("config.json").exists() {
            only_error.unwrap_or(original)
        } else {
            original
        }
    })
}

pub fn validate_model_dir(kind: &ModelKind, dir: &Path) -> Result<PathBuf, ImportError> {
    unwrap_one(dir, |p| direct(kind, p))
}

pub fn is_valid_model_dir(kind: &ModelKind, dir: &Path) -> bool {
    validate_model_dir(kind, dir).is_ok()
}

fn packs_at(dir: &Path) -> Vec<String> {
    if !dir.is_absolute() || store::is_staging_path(dir) || !nonempty(&dir.join("silero_vad.onnx"))
    {
        return Vec::new();
    }
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let pack = path.file_name()?.to_str()?.strip_suffix(".tzf")?;
            (valid_pack_id(pack) && nonempty(&path)).then(|| pack.to_owned())
        })
        .collect()
}

pub fn validate_tiny_folder(dir: &Path) -> Result<PathBuf, ImportError> {
    unwrap_one(dir, |p| {
        required(p, &["silero_vad.onnx"])?;
        if packs_at(p).is_empty() {
            return Err(ImportError::Missing("*.tzf".into()));
        }
        Ok(())
    })
}

pub fn effective_models_dir(cfg: &AppConfig, xdg: &XdgPaths) -> PathBuf {
    cfg.custom_models_dir
        .clone()
        .unwrap_or_else(|| xdg.models_dir.clone())
}

fn roots<'a>(cfg: &'a AppConfig, xdg: &'a XdgPaths) -> impl Iterator<Item = &'a Path> {
    cfg.custom_models_dir
        .as_deref()
        .filter(|p| p.is_absolute() && *p != xdg.models_dir)
        .into_iter()
        .chain(std::iter::once(xdg.models_dir.as_path()))
}

fn tiny_dirs(cfg: &AppConfig, xdg: &XdgPaths) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(folder) = cfg
        .custom_model_paths
        .get("tinyasr")
        .and_then(|p| validate_tiny_folder(p).ok())
    {
        dirs.push(folder);
    }
    for root in roots(cfg, xdg) {
        dirs.push(root.join("tinyasr"));
        dirs.push(root.to_owned());
    }
    dirs
}

pub fn list_installed_tinyasr_packs(cfg: &AppConfig, xdg: &XdgPaths) -> Vec<String> {
    let mut packs: BTreeSet<_> = tiny_dirs(cfg, xdg)
        .iter()
        .flat_map(|d| packs_at(d))
        .collect();
    for (id, dir) in &cfg.custom_model_paths {
        if let Some(pack) = id.strip_prefix("tinyasr:") {
            if valid_pack_id(pack)
                && is_valid_model_dir(
                    &ModelKind::TinyAsr {
                        pack_id: pack.to_owned(),
                    },
                    dir,
                )
            {
                packs.insert(pack.to_owned());
            }
        }
    }
    packs.into_iter().collect()
}

pub fn resolve_model_dir(kind: &ModelKind, cfg: &AppConfig, xdg: &XdgPaths) -> Option<PathBuf> {
    if let Some(custom) = cfg.custom_model_paths.get(&kind.id()) {
        if let Ok(dir) = validate_model_dir(kind, custom) {
            return Some(dir);
        }
    }
    let flat = match kind {
        ModelKind::TinyAsr { .. } => {
            return tiny_dirs(cfg, xdg)
                .into_iter()
                .find(|p| direct(kind, p).is_ok());
        }
        ModelKind::WhisperLargeV3Turbo => "whisper-large-v3-turbo-fp16-ov",
        ModelKind::WhisperLargeV3 => "whisper-large-v3-fp16-ov",
        ModelKind::GigaAmV3E2eRnnt => "gigaam-v3-e2e-rnnt-ov",
    };
    let manifest = manifest_for_model(kind)?;
    for root in roots(cfg, xdg) {
        if store::is_owned(root, &manifest) {
            let path = store::managed_dir(root, &manifest);
            if direct(kind, &path).is_ok() {
                return Some(path);
            }
        }
        let path = root.join(flat);
        if direct(kind, &path).is_ok() {
            return Some(path);
        }
        if *kind == ModelKind::WhisperLargeV3Turbo {
            let legacy = root.join(format!("whisper-{}", manifest.revision));
            if direct(kind, &legacy).is_ok() {
                return Some(legacy);
            }
        }
    }
    None
}

pub fn find_shared_vad_path(cfg: &AppConfig, xdg: &XdgPaths) -> Option<PathBuf> {
    let active = ModelKind::from_id(&cfg.active_model)
        .ok()
        .filter(|k| matches!(k, ModelKind::TinyAsr { .. }))
        .and_then(|k| resolve_model_dir(&k, cfg, xdg));
    let per_pack = cfg.custom_model_paths.iter().filter_map(|(id, path)| {
        let kind = ModelKind::from_id(id).ok()?;
        if !id.starts_with("tinyasr:") {
            return None;
        }
        validate_model_dir(&kind, path).ok()
    });
    active
        .into_iter()
        .chain(per_pack)
        .chain(tiny_dirs(cfg, xdg))
        .map(|d| d.join("silero_vad.onnx"))
        .find(|p| nonempty(p) && !store::is_staging_path(p))
}
