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
    if editing_id.is_some() {
        if !dict.update_rule(rule).map_err(|e| format!("{e:#}"))? {
            return Err("Rule no longer exists".into());
        }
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

    let win = adw::Window::builder()
        .title(strings.title_dict_dialog)
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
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
    row_pattern.set_activatable_widget(Some(&entry_pattern));
    entry_pattern.update_property(&[gtk4::accessible::Property::Label(strings.lbl_pattern)]);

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
    row_replacement.set_activatable_widget(Some(&entry_replacement));
    entry_replacement
        .update_property(&[gtk4::accessible::Property::Label(strings.lbl_replacement)]);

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
        let whole = sw_whole.clone();
        move |sw| {
            whole.set_sensitive(!sw.is_active());
            update_placeholders(sw.is_active());
        }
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
    row_preview.set_activatable_widget(Some(&preview_input));
    preview_input.update_property(&[gtk4::accessible::Property::Label(strings.lbl_preview_input)]);
    let preview_out = adw::ActionRow::builder()
        .use_markup(false)
        .title("→")
        .subtitle("—")
        .build();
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

    // The window owns the editor. Child callbacks hold only weak references,
    // so closing the dialog releases entries, rules and preview text together.
    let editor = Rc::new(Editor {
        strings,
        path: dict_path,
        saved: Box::new(on_saved),
        dict: RefCell::new(initial_dict),
        editing: RefCell::new(None),
        entry_pattern,
        entry_replacement,
        sw_case,
        sw_whole,
        sw_regex,
        err_label,
        btn_save,
        btn_cancel_edit,
        preview_input,
        preview_out,
        rules_list,
    });
    let weak = Rc::downgrade(&editor);
    editor.preview_input.connect_changed(move |_| {
        if let Some(editor) = weak.upgrade() {
            editor.refresh_preview();
        }
    });
    let weak = Rc::downgrade(&editor);
    editor.btn_cancel_edit.connect_clicked(move |_| {
        if let Some(editor) = weak.upgrade() {
            editor.reset();
        }
    });
    let weak = Rc::downgrade(&editor);
    editor.btn_save.connect_clicked(move |_| {
        if let Some(editor) = weak.upgrade() {
            editor.submit();
        }
    });
    editor.rebuild();
    win.connect_show(move |_| {
        editor.entry_pattern.grab_focus();
    });
    win.present();
}

struct Editor {
    strings: &'static Strings,
    path: PathBuf,
    saved: Box<dyn Fn(Dictionary)>,
    dict: RefCell<Dictionary>,
    editing: RefCell<Option<String>>,
    entry_pattern: gtk4::Entry,
    entry_replacement: gtk4::Entry,
    sw_case: adw::SwitchRow,
    sw_whole: adw::SwitchRow,
    sw_regex: adw::SwitchRow,
    err_label: gtk4::Label,
    btn_save: gtk4::Button,
    btn_cancel_edit: gtk4::Button,
    preview_input: gtk4::Entry,
    preview_out: adw::ActionRow,
    rules_list: gtk4::ListBox,
}

impl Editor {
    fn refresh_preview(&self) {
        let input = self.preview_input.text();
        let text = if input.is_empty() {
            "—".to_owned()
        } else {
            format_output(&input, &self.dict.borrow(), false)
        };
        self.preview_out.set_subtitle(&text);
    }

    fn error(&self, message: &str) {
        self.err_label.set_text(message);
        self.err_label.set_visible(true);
    }

    fn persist(&self, next: Dictionary) -> bool {
        if let Err(error) = next.save_to_file(&self.path) {
            log::warn!(
                "Dictionary write failed: {}",
                crate::logging::failure(&error)
            );
            self.error(self.strings.err_save_dictionary);
            return false;
        }
        self.err_label.set_visible(false);
        self.dict.replace(next.clone());
        (self.saved)(next);
        self.refresh_preview();
        true
    }

    fn reset(&self) {
        self.editing.take();
        self.entry_pattern.set_text("");
        self.entry_replacement.set_text("");
        self.sw_case.set_active(false);
        self.sw_whole.set_active(true);
        self.sw_regex.set_active(false);
        self.btn_save.set_label(self.strings.btn_add_rule);
        self.btn_cancel_edit.set_visible(false);
        self.err_label.set_visible(false);
    }

    fn submit(self: &Rc<Self>) {
        let mut next = self.dict.borrow().clone();
        let pattern = self.entry_pattern.text();
        let regex = self.sw_regex.is_active();
        let result = upsert_rule_from_form(
            &mut next,
            self.editing.borrow().as_deref(),
            &pattern,
            &self.entry_replacement.text(),
            self.sw_case.is_active(),
            !regex && self.sw_whole.is_active(),
            regex,
        );
        if let Err(msg) = result {
            if pattern.is_empty() {
                self.error(self.strings.err_empty_pattern);
            } else {
                self.error(&format!("{}\n{msg}", self.strings.err_bad_expression));
            }
        } else if self.persist(next) {
            self.reset();
            self.rebuild();
        }
    }

    fn edit(&self, rule: &ReplacementRule) {
        self.editing.replace(Some(rule.id.clone()));
        self.entry_pattern.set_text(&rule.pattern);
        self.entry_replacement.set_text(&rule.replacement);
        self.sw_case.set_active(rule.case_sensitive);
        self.sw_whole.set_active(rule.whole_word);
        self.sw_regex.set_active(rule.is_regex);
        self.btn_save.set_label(self.strings.btn_save_rule);
        self.btn_cancel_edit.set_visible(true);
        self.err_label.set_visible(false);
        self.entry_pattern.grab_focus();
    }

    fn delete(self: &Rc<Self>, id: &str) {
        let mut next = self.dict.borrow().clone();
        if next.remove_rule(id) && self.persist(next) {
            if self.editing.borrow().as_deref() == Some(id) {
                self.reset();
            }
            self.rebuild();
        }
    }

    fn rebuild(self: &Rc<Self>) {
        while let Some(child) = self.rules_list.first_child() {
            self.rules_list.remove(&child);
        }
        for rule in &self.dict.borrow().rules {
            let mut flags = Vec::new();
            if rule.case_sensitive {
                flags.push(self.strings.lbl_case_sensitive);
            }
            if rule.is_regex {
                flags.push(self.strings.lbl_is_regex);
            } else if rule.whole_word {
                flags.push(self.strings.lbl_whole_word);
            }
            let row = adw::ActionRow::new();
            row.set_use_markup(false);
            row.set_title(&format!("{} → {}", rule.pattern, rule.replacement));
            row.set_subtitle(&flags.join(" · "));
            let switch = gtk4::Switch::builder()
                .active(rule.enabled)
                .valign(gtk4::Align::Center)
                .tooltip_text(self.strings.lbl_enable_rule)
                .build();
            let id = rule.id.clone();
            let weak = Rc::downgrade(self);
            switch.connect_state_set(move |switch, active| {
                let Some(editor) = weak.upgrade() else {
                    return gtk4::glib::Propagation::Stop;
                };
                let mut next = editor.dict.borrow().clone();
                if next.rules.iter().any(|r| r.id == id && r.enabled == active) {
                    return gtk4::glib::Propagation::Proceed;
                }
                if next.set_enabled(&id, active) && editor.persist(next) {
                    gtk4::glib::Propagation::Proceed
                } else {
                    switch.set_active(!active);
                    gtk4::glib::Propagation::Stop
                }
            });
            let edit = gtk4::Button::builder()
                .icon_name("document-edit-symbolic")
                .tooltip_text(self.strings.btn_edit)
                .valign(gtk4::Align::Center)
                .css_classes(["flat"])
                .build();
            let weak = Rc::downgrade(self);
            let original = rule.clone();
            edit.connect_clicked(move |_| {
                if let Some(editor) = weak.upgrade() {
                    editor.edit(&original);
                }
            });
            let delete = gtk4::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text(self.strings.btn_delete)
                .valign(gtk4::Align::Center)
                .css_classes(["flat", "destructive-action"])
                .build();
            let id = rule.id.clone();
            let weak = Rc::downgrade(self);
            delete.connect_clicked(move |_| {
                if let Some(editor) = weak.upgrade() {
                    editor.delete(&id);
                }
            });
            row.add_suffix(&switch);
            row.add_suffix(&edit);
            row.add_suffix(&delete);
            self.rules_list.append(&row);
        }
    }
}
