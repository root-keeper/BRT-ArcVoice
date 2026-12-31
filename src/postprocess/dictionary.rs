// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! User-editable replacement dictionary with literal/regex and Unicode whole-word matching.

use anyhow::{Context, Result};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// A single replacement rule stored in `dictionary.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplacementRule {
    pub id: String,
    pub pattern: String,
    pub replacement: String,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default = "default_true")]
    pub whole_word: bool,
    #[serde(default)]
    pub is_regex: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

impl ReplacementRule {
    /// Construct a simple enabled literal whole-word rule.
    pub fn literal(
        id: impl Into<String>,
        pattern: impl Into<String>,
        replacement: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            pattern: pattern.into(),
            replacement: replacement.into(),
            case_sensitive: false,
            whole_word: true,
            is_regex: false,
            enabled: true,
        }
    }

    /// Validate rule pattern syntax (empty patterns or invalid regexes are rejected).
    pub fn validate(&self) -> Result<()> {
        if self.pattern.is_empty() {
            anyhow::bail!("replacement pattern must not be empty");
        }
        if self.is_regex {
            RegexBuilder::new(&self.pattern)
                .case_insensitive(!self.case_sensitive)
                .build()
                .with_context(|| format!("invalid regex pattern {:?}", self.pattern))?;
        }
        Ok(())
    }

    fn apply(&self, input: &str) -> String {
        if !self.enabled || self.pattern.is_empty() {
            return input.to_string();
        }

        if self.is_regex {
            let Ok(re) = RegexBuilder::new(&self.pattern)
                .case_insensitive(!self.case_sensitive)
                .build()
            else {
                return input.to_string();
            };
            return re.replace_all(input, self.replacement.as_str()).into_owned();
        }

        let escaped = regex::escape(&self.pattern);
        let Ok(re) = RegexBuilder::new(&escaped)
            .case_insensitive(!self.case_sensitive)
            .build()
        else {
            return input.to_string();
        };

        if !self.whole_word {
            return re.replace_all(input, regex::NoExpand(&self.replacement)).into_owned();
        }

        // Manual Unicode word-boundary check so Cyrillic and Latin words work uniformly
        // without relying on lookaround assertions.
        replace_whole_word(input, &re, &self.replacement)
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn replace_whole_word(input: &str, re: &Regex, replacement: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last = 0usize;

    for m in re.find_iter(input) {
        let start = m.start();
        let end = m.end();

        let prev_is_word = input[..start].chars().next_back().is_some_and(is_word_char);
        let next_is_word = input[end..].chars().next().is_some_and(is_word_char);

        out.push_str(&input[last..start]);
        if !prev_is_word && !next_is_word {
            out.push_str(replacement);
        } else {
            out.push_str(m.as_str());
        }
        last = end;
    }

    out.push_str(&input[last..]);
    out
}

/// Ordered collection of replacement rules persisted to `dictionary.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dictionary {
    #[serde(default)]
    pub rules: Vec<ReplacementRule>,
}

impl Dictionary {
    pub fn load_from_file(path: &Path) -> Self {
        let raw = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(err) => {
                log::warn!("Failed to read dictionary: {:?}, using defaults", err.kind());
                return Self::default();
            }
        };
        match serde_json::from_str::<Self>(&raw) {
            Ok(dict) => dict,
            Err(err) => {
                log::warn!("Invalid dictionary at line {}, column {}, using defaults", err.line(), err.column());
                Self::default()
            }
        }
    }

    pub fn save_to_file(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create dictionary dir {}", parent.display()))?;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
        let tmp = path.with_extension("json.tmp");
        let mut json = serde_json::to_string_pretty(self).context("serialize Dictionary")?;
        json.push('\n');
        fs::write(&tmp, json).with_context(|| format!("write temp dict {}", tmp.display()))?;
        fs::rename(&tmp, path)
            .with_context(|| format!("rename {} -> {}", tmp.display(), path.display()))?;
        Ok(())
    }

    pub fn add_rule(&mut self, rule: ReplacementRule) -> Result<()> {
        rule.validate()?;
        self.rules.push(rule);
        Ok(())
    }

    pub fn update_rule(&mut self, rule: ReplacementRule) -> Result<bool> {
        rule.validate()?;
        if let Some(existing) = self.rules.iter_mut().find(|r| r.id == rule.id) {
            *existing = rule;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn remove_rule(&mut self, id: &str) -> bool {
        let before = self.rules.len();
        self.rules.retain(|r| r.id != id);
        self.rules.len() != before
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some(existing) = self.rules.iter_mut().find(|r| r.id == id) {
            existing.enabled = enabled;
            true
        } else {
            false
        }
    }

    /// Apply all enabled rules in order.
    pub fn apply(&self, text: &str) -> String {
        let mut cur = text.to_string();
        for rule in &self.rules {
            if rule.enabled {
                cur = rule.apply(&cur);
            }
        }
        cur
    }
}

/// Apply replacement dictionary and optional trailing space to transcribed text.
pub fn format_output(text: &str, dict: &Dictionary, trailing_space: bool) -> String {
    let replaced = dict.apply(text.trim());
    if replaced.is_empty() {
        return String::new();
    }
    if trailing_space {
        format!("{replaced} ")
    } else {
        replaced
    }
}
