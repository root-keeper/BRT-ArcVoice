// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

use arc_voice::postprocess::dictionary::{Dictionary, ReplacementRule, format_output};
use tempfile::tempdir;

#[test]
fn cyrillic_and_latin_whole_word_replacement() {
    let mut dict = Dictionary::default();
    dict.add_rule(ReplacementRule::literal("1", "вайланд", "Wayland"))
        .unwrap();
    dict.add_rule(ReplacementRule::literal("2", "опенвино", "OpenVINO"))
        .unwrap();
    dict.add_rule(ReplacementRule::literal("3", "гит", "Git"))
        .unwrap();

    // Whole word Cyrillic matches case-insensitively, while substrings inside other words do NOT.
    assert_eq!(
        dict.apply("Работаю под Вайланд и опенвино, а гитара через гит."),
        "Работаю под Wayland и OpenVINO, а гитара через Git."
    );
}

#[test]
fn case_sensitive_regex_disabled_and_validation() {
    let mut dict = Dictionary::default();

    let mut cs = ReplacementRule::literal("cs", "Arc", "ARC");
    cs.case_sensitive = true;
    dict.add_rule(cs).unwrap();
    assert_eq!(dict.apply("Arc arc"), "ARC arc");

    let rx = ReplacementRule {
        id: "rx".to_string(),
        pattern: r"(\d+)\s+гб".to_string(),
        replacement: "$1 GB".to_string(),
        case_sensitive: false,
        whole_word: false,
        is_regex: true,
        enabled: true,
    };
    dict.add_rule(rx).unwrap();
    assert_eq!(dict.apply("карта на 12 гб"), "карта на 12 GB");

    // Disable rule and verify it no longer applies.
    assert!(dict.set_enabled("rx", false));
    assert_eq!(dict.apply("карта на 12 гб"), "карта на 12 гб");

    // Invalid regex and empty pattern must be rejected.
    let bad_rx = ReplacementRule {
        id: "bad".to_string(),
        pattern: "[unclosed".to_string(),
        replacement: "x".to_string(),
        case_sensitive: false,
        whole_word: false,
        is_regex: true,
        enabled: true,
    };
    assert!(dict.add_rule(bad_rx).is_err());
    assert!(
        dict.add_rule(ReplacementRule::literal("empty", "", "x"))
            .is_err()
    );

    // Update and remove.
    assert!(
        dict.update_rule(ReplacementRule::literal("cs", "Arc", "ArcVoice"))
            .unwrap()
    );
    assert_eq!(dict.apply("Arc"), "ArcVoice");
    assert!(dict.remove_rule("cs"));
    assert!(!dict.remove_rule("missing"));
}

#[test]
fn dictionary_persistence_and_trailing_space() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("dictionary.json");
    let mut dict = Dictionary::default();
    dict.add_rule(ReplacementRule::literal("1", "тайни", "TinyASR"))
        .unwrap();
    dict.save_to_file(&path).unwrap();

    let reloaded = Dictionary::load_from_file(&path);
    assert_eq!(reloaded, dict);
    assert_eq!(format_output("  тайни  ", &reloaded, false), "TinyASR");
    assert_eq!(format_output("  тайни  ", &reloaded, true), "TinyASR ");
    assert_eq!(format_output("   ", &reloaded, true), "");
}

#[test]
fn literal_replacements_preserve_every_dollar_and_regex_captures_still_expand() {
    for whole in [true, false] {
        let value = "$0 $1 $100 $$ ${var} <$name> & €";
        let mut rule = ReplacementRule::literal("literal", "cost", value);
        rule.whole_word = whole;
        let mut dict = Dictionary::default();
        dict.add_rule(rule).unwrap();
        assert_eq!(dict.apply("Cost = COST"), format!("{value} = {value}"));
        let embedded = if whole {
            "costly".to_owned()
        } else {
            format!("{value}ly")
        };
        assert_eq!(dict.apply("costly"), embedded);
    }
    let mut rule =
        ReplacementRule::literal("regex", "(?P<code>[a-z]+)([0-9]+)", "${code}:$2 $$ $0");
    rule.is_regex = true;
    let mut dict = Dictionary::default();
    dict.add_rule(rule).unwrap();
    assert_eq!(dict.apply("abc123"), "abc:123 $ abc123");
}

#[test]
fn editing_a_removed_rule_reports_a_conflict() {
    use arc_voice::ui::dict_dialog::upsert_rule_from_form;
    let mut dict = Dictionary::default();
    let result = upsert_rule_from_form(
        &mut dict,
        Some("removed"),
        "word",
        "target",
        false,
        false,
        false,
    );
    assert!(result.is_err());
    assert!(dict.rules.is_empty());
}
