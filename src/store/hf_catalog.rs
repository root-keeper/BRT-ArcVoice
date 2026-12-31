// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Dynamic Hugging Face catalog discovery & bilingual search for Telegram TinyASR language packs.

use anyhow::{Context, Result};
use serde::Deserialize;

pub const TINYASR_HF_TREE_URL: &str = "https://huggingface.co/api/models/TelegramMessenger/TinyASR/tree/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models";
pub const TINYASR_HF_RESOLVE_BASE: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models";

/// Metadata for a single independent TinyASR `.tzf.gz` language pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TinyAsrPackInfo {
    pub pack_id: String,
    pub filename: String,
    pub size_bytes: u64,
    pub sha256_oid: Option<String>,
    pub language_codes: Vec<String>,
    pub display_name: String,
}

#[derive(Deserialize)]
struct HfTreeEntry {
    path: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    lfs: Option<HfLfsInfo>,
    #[serde(default)]
    oid: Option<String>,
}

#[derive(Deserialize)]
struct HfLfsInfo {
    oid: String,
    #[serde(default)]
    size: Option<u64>,
}

/// Fetch the live TinyASR pack catalog from Hugging Face API.
pub fn fetch_catalog() -> Result<Vec<TinyAsrPackInfo>> {
    fetch_cancellable(&std::sync::atomic::AtomicBool::new(false))
}

pub fn fetch_cancellable(cancel: &std::sync::atomic::AtomicBool) -> Result<Vec<TinyAsrPackInfo>> {
    super::http::run(cancel, async {
        let mut response = super::http::get(TINYASR_HF_TREE_URL, 0).await?;
        anyhow::ensure!(
            response.status() == 200,
            "catalog HTTP error {}",
            response.status()
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| e.without_url())? {
            anyhow::ensure!(
                bytes.len() + chunk.len() <= 1_048_576,
                "catalog exceeds size limit"
            );
            bytes.extend_from_slice(&chunk);
        }
        parse_tree_json(std::str::from_utf8(&bytes)?)
    })
    .context("fetch TelegramMessenger/TinyASR catalog from Hugging Face")
}

/// Parse Hugging Face `/tree/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models` JSON into `TinyAsrPackInfo` entries (testable offline).
pub fn parse_tree_json(json: &str) -> Result<Vec<TinyAsrPackInfo>> {
    let entries: Vec<HfTreeEntry> = serde_json::from_str(json).context("parse HF tree JSON")?;
    let mut packs = Vec::new();

    for entry in entries {
        let Some(filename) = entry.path.strip_prefix("models/").map(str::to_owned) else {
            continue;
        };
        let Some(pack_id) = filename.strip_suffix(".tzf.gz") else {
            continue;
        };
        if !crate::asr::valid_pack_id(pack_id) {
            continue;
        }
        let size_bytes = entry
            .lfs
            .as_ref()
            .and_then(|l| l.size)
            .unwrap_or(entry.size);
        let sha256_oid = entry
            .lfs
            .as_ref()
            .map(|l| l.oid.clone())
            .or_else(|| entry.oid.filter(|o| o.len() == 64));

        let language_codes: Vec<String> = pack_id
            .split('-')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();

        let display_name = language_codes
            .iter()
            .map(|code| language_names(code).0)
            .collect::<Vec<_>>()
            .join(", ");

        packs.push(TinyAsrPackInfo {
            pack_id: pack_id.to_string(),
            filename,
            size_bytes,
            sha256_oid,
            language_codes,
            display_name,
        });
    }

    packs.sort_by(|a, b| a.pack_id.cmp(&b.pack_id));
    packs.dedup_by(|a, b| a.pack_id == b.pack_id);
    Ok(packs)
}

/// Filter TinyASR packs by case-insensitive pack ID, ISO code, English name, or Russian name.
pub fn search_packs<'a>(packs: &'a [TinyAsrPackInfo], query: &str) -> Vec<&'a TinyAsrPackInfo> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return packs.iter().collect();
    }

    packs
        .iter()
        .filter(|pack| {
            if pack.pack_id.to_lowercase().contains(&q)
                || pack.display_name.to_lowercase().contains(&q)
            {
                return true;
            }
            pack.language_codes.iter().any(|code| {
                if code.to_lowercase() == q || code.to_lowercase().contains(&q) {
                    return true;
                }
                let (en, ru) = language_names(code);
                en.to_lowercase().contains(&q) || ru.to_lowercase().contains(&q)
            })
        })
        .collect()
}

/// Bilingual `(English, Russian)` display labels for common TinyASR ISO language codes.
pub fn language_names(code: &str) -> (&str, &str) {
    match code.to_ascii_lowercase().as_str() {
        "ar" => ("Arabic", "арабский"),
        "az" => ("Azerbaijani", "азербайджанский"),
        "be" => ("Belarusian", "белорусский"),
        "bg" => ("Bulgarian", "болгарский"),
        "bn" => ("Bengali", "бенгальский"),
        "ca" => ("Catalan", "каталанский"),
        "cs" => ("Czech", "чешский"),
        "da" => ("Danish", "датский"),
        "de" => ("German", "немецкий"),
        "el" => ("Greek", "греческий"),
        "en" => ("English", "английский"),
        "es" => ("Spanish", "испанский"),
        "et" => ("Estonian", "эстонский"),
        "fa" => ("Persian", "персидский"),
        "fi" => ("Finnish", "финский"),
        "fr" => ("French", "французский"),
        "he" => ("Hebrew", "иврит"),
        "hi" => ("Hindi", "хинди"),
        "hr" => ("Croatian", "хорватский"),
        "hu" => ("Hungarian", "венгерский"),
        "hy" => ("Armenian", "армянский"),
        "id" => ("Indonesian", "индонезийский"),
        "it" => ("Italian", "итальянский"),
        "ja" => ("Japanese", "японский"),
        "ka" => ("Georgian", "грузинский"),
        "kk" => ("Kazakh", "казахский"),
        "ko" => ("Korean", "корейский"),
        "lt" => ("Lithuanian", "литовский"),
        "lv" => ("Latvian", "латышский"),
        "mk" => ("Macedonian", "македонский"),
        "mr" => ("Marathi", "маратхи"),
        "ms" => ("Malay", "малайский"),
        "nb" | "no" => ("Norwegian", "норвежский"),
        "nl" => ("Dutch", "нидерландский"),
        "pl" => ("Polish", "польский"),
        "pt" => ("Portuguese", "португальский"),
        "ro" => ("Romanian", "румынский"),
        "ru" => ("Russian", "русский"),
        "sk" => ("Slovak", "словацкий"),
        "sl" => ("Slovenian", "словенский"),
        "sq" => ("Albanian", "албанский"),
        "sr" => ("Serbian", "сербский"),
        "sv" => ("Swedish", "шведский"),
        "ta" => ("Tamil", "тамильский"),
        "te" => ("Telugu", "телугу"),
        "tg" => ("Tajik", "таджикский"),
        "th" => ("Thai", "тайский"),
        "tk" => ("Turkmen", "туркменский"),
        "tr" => ("Turkish", "турецкий"),
        "tt" => ("Tatar", "татарский"),
        "uk" => ("Ukrainian", "украинский"),
        "ur" => ("Urdu", "урду"),
        "uz" => ("Uzbek", "узбекский"),
        "vi" => ("Vietnamese", "вьетнамский"),
        "yue" => ("Cantonese", "кантонский"),
        "zh" => ("Chinese", "китайский"),
        _ => (code, code),
    }
}

/// Available immediately, including when the catalog service is offline.
pub fn recommended() -> TinyAsrPackInfo {
    TinyAsrPackInfo {
        pack_id: "en-ru-uk".into(),
        filename: "en-ru-uk.tzf.gz".into(),
        size_bytes: 33_400_935,
        sha256_oid: Some("5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53".into()),
        language_codes: vec!["en".into(), "ru".into(), "uk".into()],
        display_name: "English, Russian, Ukrainian".into(),
    }
}

pub fn installable_catalog(mut packs: Vec<TinyAsrPackInfo>) -> Vec<TinyAsrPackInfo> {
    let first = recommended();
    packs.retain(|p| p.pack_id != first.pack_id && p.installable());
    packs.insert(0, first);
    packs
}

impl TinyAsrPackInfo {
    pub fn installable(&self) -> bool {
        crate::asr::valid_pack_id(&self.pack_id)
            && self.filename == format!("{}.tzf.gz", self.pack_id)
            && (1..=256 * 1024 * 1024).contains(&self.size_bytes)
            && self
                .sha256_oid
                .as_deref()
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    }
}
