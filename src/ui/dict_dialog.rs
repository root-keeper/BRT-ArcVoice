// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Built-in GUI editor for the user replacement dictionary (`dictionary.json`).

use crate::postprocess::dictionary::{Dictionary, ReplacementRule, format_output};
use crate::ui::i18n::{Strings, UiLang};
use adw::prelude::*;
use libadwaita as adw;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// Generate a unique rule identifier not currently present in `dict`.
pub fn next_rule_id(dict: &Dictionary) -> String {
    let mut idx = dict.rules.len() + 1;
    loop {
        let candidate = format!("rule-{idx}");
        if !dict.rules.iter().any(|r| r.id == candidate) {
            return candidate;
        }
        idx += 1;
    }
}

/// Apply an add-or-update operation from editor fields, validating regex/empty pattern syntax.
pub fn upsert_rule_from_form(
    dict: &mut Dictionary,
    editing_id: Option<&str>,
    pattern: &str,
    replacement: &str,
    case_sensitive: bool,
    whole_word: bool,
    is_regex: bool,
) -> Result<(), String> {
    if pattern.is_empty() {
        return Err("Pattern must not be empty".to_string());
    }
    let rule = ReplacementRule {
        id: editing_id
            .map(str::to_string)
            .unwrap_or_else(|| next_rule_id(dict)),
        pattern: pattern.to_string(),
        replacement: replacement.to_string(),
        case_sensitive,
        whole_word,
        is_regex,
        enabled: editing_id
            .and_then(|id| dict.rules.iter().find(|r| r.id == id).map(|r| r.enabled))
            .unwrap_or(true),
    };
    rule.validate().map_err(|e| format!("{e:#}"))?;
    if editing_id.is_some() {
        dict.update_rule(rule).map_err(|e| format!("{e:#}"))?;
    } else {
        dict.add_rule(rule).map_err(|e| format!("{e:#}"))?;
    }
    Ok(())
}

/// Open the modal Replacement Dictionary editor dialog.
pub fn show_dict_dialog<F>(
    parent: &impl IsA<gtk4::Window>,
    lang: UiLang,
    dict_path: PathBuf,
    initial_dict: Dictionary,
    on_saved: F,
) where
    F: Fn(Dictionary) + 'static,
{
    let strings = Strings::for_lang(lang);
    let dict = Rc::new(RefCell::new(initial_dict));
    let editing_id = Rc::new(RefCell::new(Option::<String>::None));
    let on_saved = Rc::new(on_saved);

    let win = adw::Window::builder()
        .title(strings.title_dict_dialog)
        .transient_for(parent)
        .modal(true)
        .default_width(600)
        .default_height(560)
        .build();

    let header = adw::HeaderBar::new();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);

    let page = adw::PreferencesPage::new();

    // Form group with grey placeholder examples
    let form_group = adw::PreferencesGroup::builder()
        .title(strings.grp_rule_editor)
        .description(strings.lbl_dict_help)
        .build();
    let row_pattern = adw::ActionRow::builder().title(strings.lbl_pattern).build();
    let entry_pattern = gtk4::Entry::builder()
        .placeholder_text(strings.ph_dict_pattern)
        .valign(gtk4::Align::Center)
        .hexpand(true)
        .width_chars(24)
        .build();
    row_pattern.add_suffix(&entry_pattern);

    let row_replacement = adw::ActionRow::builder()
        .title(strings.lbl_replacement)
        .build();
    let entry_replacement = gtk4::Entry::builder()
        .placeholder_text(strings.ph_dict_replacement)
        .valign(gtk4::Align::Center)
        .hexpand(true)
        .width_chars(24)
        .build();
    row_replacement.add_suffix(&entry_replacement);

    let sw_case = adw::SwitchRow::builder()
        .title(strings.lbl_case_sensitive)
        .build();
    let sw_whole = adw::SwitchRow::builder()
        .title(strings.lbl_whole_word)
        .active(true)
        .build();
    let sw_regex = adw::SwitchRow::builder()
        .title(strings.lbl_is_regex)
        .build();

    let update_placeholders = {
        let entry_pattern = entry_pattern.clone();
        let entry_replacement = entry_replacement.clone();
        move |is_regex: bool| {
            if is_regex {
                entry_pattern.set_placeholder_text(Some(strings.ph_dict_pattern_regex));
                entry_replacement.set_placeholder_text(Some(strings.ph_dict_replacement_regex));
            } else {
                entry_pattern.set_placeholder_text(Some(strings.ph_dict_pattern));
                entry_replacement.set_placeholder_text(Some(strings.ph_dict_replacement));
            }
        }
    };
    sw_regex.connect_active_notify({
        let update_placeholders = update_placeholders.clone();
        move |sw| update_placeholders(sw.is_active())
    });

    let err_label = gtk4::Label::builder()
        .visible(false)
        .halign(gtk4::Align::Start)
        .wrap(true)
        .css_classes(["error"])
        .margin_top(6)
        .build();

    let btn_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .margin_top(8)
        .build();
    let btn_save = gtk4::Button::builder()
        .label(strings.btn_add_rule)
        .css_classes(["suggested-action"])
        .build();
    let btn_cancel_edit = gtk4::Button::builder()
        .label(strings.btn_cancel_edit)
        .visible(false)
        .build();
    btn_box.append(&btn_save);
    btn_box.append(&btn_cancel_edit);

    form_group.add(&row_pattern);
    form_group.add(&row_replacement);
    form_group.add(&sw_case);
    form_group.add(&sw_whole);
    form_group.add(&sw_regex);
    form_group.add(&err_label);
    form_group.add(&btn_box);

    // Live preview group
    let preview_group = adw::PreferencesGroup::builder()
        .title(strings.grp_rule_preview)
        .build();
    let row_preview = adw::ActionRow::builder()
        .title(strings.lbl_preview_input)
        .build();
    let preview_input = gtk4::Entry::builder()
        .placeholder_text(strings.ph_dict_preview)
        .valign(gtk4::Align::Center)
        .hexpand(true)
        .width_chars(24)
        .build();
    row_preview.add_suffix(&preview_input);
    let preview_out = adw::ActionRow::builder().title("→").subtitle("—").build();
    preview_group.add(&row_preview);
    preview_group.add(&preview_out);

    // Rules list group
    let rules_group = adw::PreferencesGroup::builder()
        .title(strings.grp_rules_list)
        .build();
    let rules_list = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    rules_group.add(&rules_list);

    page.add(&form_group);
    page.add(&preview_group);
    page.add(&rules_group);
    toolbar.set_content(Some(&page));
    win.set_content(Some(&toolbar));

    let refresh_preview = {
        let dict = Rc::clone(&dict);
        let preview_input = preview_input.clone();
        let preview_out = preview_out.clone();
        Rc::new(move || {
            let txt = preview_input.text();
            if txt.is_empty() {
                preview_out.set_subtitle("—");
            } else {
                let res = format_output(&txt, &dict.borrow(), false);
                preview_out.set_subtitle(&res);
            }
        })
    };

    preview_input.connect_changed({
        let refresh_preview = Rc::clone(&refresh_preview);
        move |_| refresh_preview()
    });

    let persist = {
        let dict_path = dict_path.clone();
        let on_saved = Rc::clone(&on_saved);
        let dict = Rc::clone(&dict);
        let err_label = err_label.clone();
        let refresh_preview = Rc::clone(&refresh_preview);
        Rc::new(move || {
            let snapshot = dict.borrow().clone();
            if let Err(err) = snapshot.save_to_file(&dict_path) {
                err_label.set_text(&format!("{err:#}"));
                err_label.set_visible(true);
                return;
            }
            on_saved(snapshot);
            refresh_preview();
        })
    };

    let rebuild_ref: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let rebuild = {
        let dict = Rc::clone(&dict);
        let rules_list = rules_list.clone();
        let editing_id = Rc::clone(&editing_id);
        let entry_pattern = entry_pattern.clone();
        let entry_replacement = entry_replacement.clone();
        let sw_case = sw_case.clone();
        let sw_whole = sw_whole.clone();
        let sw_regex = sw_regex.clone();
        let btn_save = btn_save.clone();
        let btn_cancel_edit = btn_cancel_edit.clone();
        let persist = Rc::clone(&persist);
        let rebuild_ref = Rc::clone(&rebuild_ref);
        Rc::new(move || {
            while let Some(child) = rules_list.first_child() {
                rules_list.remove(&child);
            }
            let rules = dict.borrow().rules.clone();
            for rule in rules {
                let mut flags = Vec::new();
                if rule.case_sensitive {
                    flags.push("Aa");
                }
                if rule.whole_word {
                    flags.push("W");
                }
                if rule.is_regex {
                    flags.push(".*");
                }
                let row = adw::ActionRow::builder()
                    .title(format!("{} → {}", rule.pattern, rule.replacement))
                    .subtitle(flags.join(" · "))
                    .build();

                let sw = gtk4::Switch::builder()
                    .active(rule.enabled)
                    .valign(gtk4::Align::Center)
                    .build();
                let id_toggle = rule.id.clone();
                sw.connect_state_set({
                    let dict = Rc::clone(&dict);
                    let persist = Rc::clone(&persist);
                    move |_, active| {
                        dict.borrow_mut().set_enabled(&id_toggle, active);
                        persist();
                        gtk4::glib::Propagation::Proceed
                    }
                });

                let btn_edit = gtk4::Button::builder()
                    .icon_name("document-edit-symbolic")
                    .tooltip_text(strings.btn_edit)
                    .valign(gtk4::Align::Center)
                    .css_classes(["flat"])
                    .build();
                let rule_edit = rule.clone();
                btn_edit.connect_clicked({
                    let editing_id = Rc::clone(&editing_id);
                    let entry_pattern = entry_pattern.clone();
                    let entry_replacement = entry_replacement.clone();
                    let sw_case = sw_case.clone();
                    let sw_whole = sw_whole.clone();
                    let sw_regex = sw_regex.clone();
                    let btn_save = btn_save.clone();
                    let btn_cancel_edit = btn_cancel_edit.clone();
                    move |_| {
                        *editing_id.borrow_mut() = Some(rule_edit.id.clone());
                        entry_pattern.set_text(&rule_edit.pattern);
                        entry_replacement.set_text(&rule_edit.replacement);
                        sw_case.set_active(rule_edit.case_sensitive);
                        sw_whole.set_active(rule_edit.whole_word);
                        sw_regex.set_active(rule_edit.is_regex);
                        btn_save.set_label(strings.btn_save_rule);
                        btn_cancel_edit.set_visible(true);
                    }
                });

                let btn_del = gtk4::Button::builder()
                    .icon_name("user-trash-symbolic")
                    .tooltip_text(strings.btn_delete)
                    .valign(gtk4::Align::Center)
                    .css_classes(["flat", "destructive-action"])
                    .build();
                let id_del = rule.id.clone();
                btn_del.connect_clicked({
                    let dict = Rc::clone(&dict);
                    let persist = Rc::clone(&persist);
                    let rebuild_ref = Rc::clone(&rebuild_ref);
                    move |_| {
                        dict.borrow_mut().remove_rule(&id_del);
                        persist();
                        if let Some(f) = rebuild_ref.borrow().as_ref() {
                            f();
                        }
                    }
                });

                row.add_suffix(&sw);
                row.add_suffix(&btn_edit);
                row.add_suffix(&btn_del);
                rules_list.append(&row);
            }
        })
    };
    *rebuild_ref.borrow_mut() = Some(Rc::clone(&rebuild) as Rc<dyn Fn()>);

    let reset_form = {
        let editing_id = Rc::clone(&editing_id);
        let entry_pattern = entry_pattern.clone();
        let entry_replacement = entry_replacement.clone();
        let sw_case = sw_case.clone();
        let sw_whole = sw_whole.clone();
        let sw_regex = sw_regex.clone();
        let btn_save = btn_save.clone();
        let btn_cancel_edit = btn_cancel_edit.clone();
        let err_label = err_label.clone();
        Rc::new(move || {
            *editing_id.borrow_mut() = None;
            entry_pattern.set_text("");
            entry_replacement.set_text("");
            sw_case.set_active(false);
            sw_whole.set_active(true);
            sw_regex.set_active(false);
            btn_save.set_label(strings.btn_add_rule);
            btn_cancel_edit.set_visible(false);
            err_label.set_visible(false);
        })
    };

    btn_cancel_edit.connect_clicked({
        let reset_form = Rc::clone(&reset_form);
        move |_| reset_form()
    });

    btn_save.connect_clicked({
        let dict = Rc::clone(&dict);
        let editing_id = Rc::clone(&editing_id);
        let entry_pattern = entry_pattern.clone();
        let entry_replacement = entry_replacement.clone();
        let sw_case = sw_case.clone();
        let sw_whole = sw_whole.clone();
        let sw_regex = sw_regex.clone();
        let err_label = err_label.clone();
        let persist = Rc::clone(&persist);
        let rebuild = Rc::clone(&rebuild);
        let reset_form = Rc::clone(&reset_form);
        move |_| {
            let pat = entry_pattern.text().to_string();
            let rep = entry_replacement.text().to_string();
            let cs = sw_case.is_active();
            let ww = sw_whole.is_active();
            let rx = sw_regex.is_active();
            let edit_opt = editing_id.borrow().clone();

            let res = {
                let mut d = dict.borrow_mut();
                upsert_rule_from_form(&mut d, edit_opt.as_deref(), &pat, &rep, cs, ww, rx)
            };
            match res {
                Ok(()) => {
                    persist();
                    rebuild();
                    reset_form();
                }
                Err(msg) => {
                    err_label.set_text(if pat.is_empty() {
                        strings.err_empty_pattern
                    } else {
                        &msg
                    });
                    err_label.set_visible(true);
                }
            }
        }
    });

    rebuild();
    win.present();
}
