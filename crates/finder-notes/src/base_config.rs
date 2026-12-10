//! The toolbar of a base view, like the one of Obsidian: the columns, the sort, the group, the filters, the formulas
//! and the views, as menus. It draws, keeps the text being typed, and returns [`BaseEdit`]s; it never writes. A
//! change is returned only when the person acts (a click, Enter, or leaving a field whose text changed and is valid):
//! a field that is only shown gives nothing, and a formula or a filter that does not parse is never returned.
//!
//! the view applies the edits to the model at once (so the toolbar shows them) and hands them to the app,
//! which writes them with [`crate::base_edit::apply`].

use std::collections::HashMap;

use egui::{RichText, ScrollArea, TextEdit, Ui};

use crate::base::{Base, Filter, SortKey, ViewResult};
use crate::base_edit::{delete_formula_edits, valid_formula_name, BaseEdit};
use crate::base_expr;
use crate::toolbar_texts::BaseTexts;

/// A text being typed for something that is kept in the file: the text is taken again from the file when `key` changes
#[derive(Default)]
struct Buf {
    key: String,
    text: String,
}

impl Buf {
    fn get(&mut self, key: &str, init: &str) -> &mut String {
        if self.key != key {
            self.key = key.to_owned();
            self.text = init.to_owned();
        }
        &mut self.text
    }
}

/// The filters being edited: the tree, with the text of the conditions as typed
struct Draft {
    key: String,
    tree: Filter,
}

/// What the toolbar keeps between frames
#[derive(Default)]
pub struct ConfigState {
    rename: Buf,
    limit: Buf,
    confirm_delete: bool,
    view_draft: Option<Draft>,
    global_draft: Option<Draft>,
    formula_text: HashMap<String, String>,
    formula_name: HashMap<String, String>,
    new_name: String,
    new_expr: String,
    confirm_formula: Option<String>,
    /// the text last previewed and when it changed: a formula is evaluated once the typing stops, one per frame
    typed: (String, Option<std::time::Instant>),
    previewed: bool,
    previews: HashMap<String, Result<Vec<(String, Result<String, String>)>, String>>,
    preview_epoch: u64,
}

/// What the toolbar needs
pub struct ToolbarInput<'a> {
    pub base: &'a Base,
    pub view: usize,
    pub result: Option<&'a ViewResult>,
    pub texts: &'a BaseTexts,
    /// changes when the formulas or the notes shown change: the previews are made again
    pub epoch: u64,
    /// the types a view can have, as (type, label); None: table, cards and list of the texts
    pub kinds: Option<&'a [(String, String)]>,
}

impl<'a> ToolbarInput<'a> {
    /// The toolbar of a base: the three types of Obsidian, every menu
    pub fn new(base: &'a Base, view: usize, result: Option<&'a ViewResult>, texts: &'a BaseTexts, epoch: u64) -> Self {
        ToolbarInput { base, view, result, texts, epoch, kinds: None }
    }
}

/// What the toolbar gives back
#[derive(Default, Debug)]
pub struct ToolbarOutput {
    pub edits: Vec<BaseEdit>,
}

/// The height of the lists of properties of the menus, before they scroll
pub const LIST_HEIGHT: f32 = 520.0;

/// The height of a list in a menu: as tall as `LIST_HEIGHT`, but never more than what is left of the window under
/// the place where the list starts (a taller popup is moved up and covers its button)
pub fn list_height(ui: &Ui) -> f32 {
    (ui.ctx().content_rect().bottom() - ui.next_widget_position().y - 24.0).clamp(140.0, LIST_HEIGHT)
}

/// A search field kept by its `id` (the text lives in the memory of egui, so it is still there at the next frame);
/// returns what is typed, in lower case. The field takes the focus when `focus` is true (a list just opened)
pub fn search_box(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, hint: &str) -> String {
    let id = ui.make_persistent_id(("finder-search", id));
    let mut text: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    // a finite width: in a popup the room left is the whole screen, and the menu would grow to it
    let width = ui.available_width().clamp(120.0, 260.0);
    ui.horizontal(|ui| {
        ui.add(finder_widgets::icons::Glyph::Search.image(ui.visuals().weak_text_color(), 14.0));
        ui.add(TextEdit::singleline(&mut text).hint_text(hint).desired_width((width - 20.0).max(80.0)));
    });
    ui.data_mut(|d| d.insert_temp(id, text.clone()));
    text.trim().to_lowercase()
}

/// Whether a property (its title or its id) answers the search typed in a [`search_box`]
pub fn matches_search(query: &str, title: &str, id: &str) -> bool {
    query.is_empty() || title.to_lowercase().contains(query) || id.to_lowercase().contains(query)
}

/// A list of choices for the content of a menu. egui's `ComboBox` opens its list in a layer of its own, and for the menu
/// around it a click on a choice is a click elsewhere: the menu closes. This one opens its list in the menu itself, under
/// its button (one list at a time), keeps it open while its search field is used and closes it when a choice is clicked;
/// the calls are the ones of `ComboBox`.
pub struct MenuCombo {
    id: egui::Id,
    text: String,
    width: f32,
}

impl MenuCombo {
    pub fn new(id: impl std::hash::Hash + std::fmt::Debug) -> Self {
        MenuCombo { id: egui::Id::unique(id), text: String::new(), width: 200.0 }
    }

    pub fn selected_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn show_ui(self, ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
        let width = self.width;
        // a sub menu of the menu: its list is a child of the menu, so a click in it keeps the menu open
        let button = egui::Button::new(self.text).min_size(egui::vec2(width, 0.0)).right_text(egui::containers::menu::SubMenuButton::arrow_atom(None));
        let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        use egui::containers::menu::MenuState;
        let parent = MenuState::from_ui(ui, |_, stack| stack.unique_id);
        // the list is closed one frame after the click: closed in the frame of the click, the menu would take it for a
        // click outside and close too
        let flag = parent.with(("finder-combo-choice", self.id));
        if ui.data_mut(|d| d.remove_temp::<bool>(flag)).is_some() {
            MenuState::from_id(ui.ctx(), parent, |state| state.open_item = None);
        }
        egui::containers::menu::SubMenuButton::from_button(button).config(config).ui(ui, |ui| {
            ui.set_min_width(width);
            content(ui);
            // a click on a choice closes the list, not the menu (`ui.close()` would close both); a click in the search
            // field keeps it open
            if ui.input(|i| i.pointer.any_click()) && ui.rect_contains_pointer(ui.min_rect()) && !ui.ctx().text_edit_focused() {
                ui.data_mut(|d| d.insert_temp(flag, true));
                ui.ctx().request_repaint();
            }
        });
    }
}

fn error_text(ui: &Ui, text: &str) -> RichText {
    RichText::new(text).color(ui.visuals().error_fg_color)
}

pub(crate) fn property_combo(ui: &mut Ui, id: egui::Id, current: &str, available: &[String], base: &Base, hint: &str) -> Option<String> {
    let mut picked = None;
    MenuCombo::new(id).selected_text(base.title_of(current)).width(220.0).show_ui(ui, |ui| {
        let q = search_box(ui, id, hint);
        ScrollArea::vertical().id_salt((id, "list")).max_height(list_height(ui)).min_scrolled_height(list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
            for p in available.iter().filter(|p| matches_search(&q, &base.title_of(p), p)) {
                if ui.selectable_label(p == current, base.title_of(p)).clicked() && p != current {
                    picked = Some(p.clone());
                }
            }
        });
    });
    picked
}

fn available_with(result: Option<&ViewResult>, extra: &[String]) -> Vec<String> {
    let mut v: Vec<String> = result.map(|r| r.available.clone()).unwrap_or_default();
    for e in extra {
        if !v.contains(e) {
            v.push(e.clone());
        }
    }
    v
}

impl ToolbarInput<'_> {
    fn view_ref(&self) -> &crate::base::View {
        &self.base.views[self.view.min(self.base.views.len() - 1)]
    }
}

// ---- sort and group

fn direction_button(ui: &mut Ui, descending: bool, t: &BaseTexts) -> bool {
    ui.button(if descending { &t.descending } else { &t.ascending }).clicked()
}

pub(crate) fn sort_menu(ui: &mut Ui, i: &ToolbarInput, out: &mut ToolbarOutput) {
    let view = i.view_ref();
    let available = available_with(i.result, &view.sort.iter().map(|s| s.property.clone()).collect::<Vec<_>>());
    let mut sort = view.sort.clone();
    let mut changed = false;
    let mut remove = None;
    for (n, s) in sort.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            if let Some(p) = property_combo(ui, egui::Id::unique(("base-sort", n)), &s.property, &available, i.base, &i.texts.search_property) {
                s.property = p;
                changed = true;
            }
            if direction_button(ui, s.descending, i.texts) {
                s.descending = !s.descending;
                changed = true;
            }
            if finder_widgets::icons::close_button(ui).on_hover_text(&i.texts.remove).clicked() {
                remove = Some(n);
            }
        });
    }
    if let Some(n) = remove {
        sort.remove(n);
        changed = true;
    }
    MenuCombo::new("base-sort-add").selected_text(&i.texts.add_sort).width(220.0).show_ui(ui, |ui| {
        let q = search_box(ui, "base-sort-add", &i.texts.search_property);
        ScrollArea::vertical().id_salt("base-sort-add-list").max_height(list_height(ui)).min_scrolled_height(list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
            for p in available.iter().filter(|p| matches_search(&q, &i.base.title_of(p), p)) {
                if ui.selectable_label(false, i.base.title_of(p)).clicked() {
                    sort.push(SortKey { property: p.clone(), descending: false });
                    changed = true;
                }
            }
        });
    });
    if changed {
        out.edits.push(BaseEdit::SetSort { view: i.view, sort });
    }
}

pub(crate) fn group_menu(ui: &mut Ui, i: &ToolbarInput, out: &mut ToolbarOutput) {
    let view = i.view_ref();
    let available = available_with(i.result, &view.group_by.iter().map(|s| s.property.clone()).collect::<Vec<_>>());
    let current = view.group_by.clone();
    ui.horizontal(|ui| {
        let title = current.as_ref().map(|g| i.base.title_of(&g.property)).unwrap_or_else(|| i.texts.none.clone());
        let mut picked: Option<Option<String>> = None;
        MenuCombo::new("base-group").selected_text(title).width(220.0).show_ui(ui, |ui| {
            let q = search_box(ui, "base-group", &i.texts.search_property);
            if ui.selectable_label(current.is_none(), &i.texts.none).clicked() && current.is_some() {
                picked = Some(None);
            }
            ScrollArea::vertical().id_salt("base-group-list").max_height(list_height(ui)).min_scrolled_height(list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
                for p in available.iter().filter(|p| matches_search(&q, &i.base.title_of(p), p)) {
                    if ui.selectable_label(current.as_ref().is_some_and(|g| g.property == *p), i.base.title_of(p)).clicked() {
                        picked = Some(Some(p.clone()));
                    }
                }
            });
        });
        match picked {
            Some(None) => out.edits.push(BaseEdit::SetGroup { view: i.view, group: None }),
            Some(Some(p)) => out.edits.push(BaseEdit::SetGroup { view: i.view, group: Some(SortKey { property: p, descending: current.as_ref().is_some_and(|g| g.descending) }) }),
            None => {}
        }
        if let Some(g) = &current {
            if direction_button(ui, g.descending, i.texts) {
                out.edits.push(BaseEdit::SetGroup { view: i.view, group: Some(SortKey { property: g.property.clone(), descending: !g.descending }) });
            }
        }
    });
}

// ---- filters

fn clean(f: &Filter) -> Option<Filter> {
    match f {
        Filter::Expr(s) => (!s.trim().is_empty()).then(|| Filter::Expr(s.trim().to_owned())),
        Filter::And(v) | Filter::Or(v) | Filter::Not(v) => {
            let kids: Vec<Filter> = v.iter().filter_map(clean).collect();
            if kids.is_empty() {
                return None;
            }
            Some(match f {
                Filter::And(_) => Filter::And(kids),
                Filter::Or(_) => Filter::Or(kids),
                _ => Filter::Not(kids),
            })
        }
    }
}

fn all_parse(f: &Filter) -> bool {
    match f {
        Filter::Expr(s) => s.trim().is_empty() || base_expr::parse(s).is_ok(),
        Filter::And(v) | Filter::Or(v) | Filter::Not(v) => v.iter().all(all_parse),
    }
}

fn root_of(f: Option<&Filter>) -> Filter {
    match f {
        None => Filter::And(vec![]),
        Some(Filter::Expr(s)) => Filter::And(vec![Filter::Expr(s.clone())]),
        Some(other) => other.clone(),
    }
}

/// Draws a group; returns true when something was done that must be written (a click, or a field left with its text)
fn group_ui(ui: &mut Ui, f: &mut Filter, depth: usize, t: &BaseTexts, id: egui::Id) -> bool {
    let mut done = false;
    let (mut kind, mut kids) = match std::mem::replace(f, Filter::And(vec![])) {
        Filter::And(v) => (0, v),
        Filter::Or(v) => (1, v),
        Filter::Not(v) => (2, v),
        Filter::Expr(s) => (0, vec![Filter::Expr(s)]),
    };
    ui.horizontal(|ui| {
        let before = kind;
        MenuCombo::new(id.with("kind")).selected_text([&t.all_of, &t.any_of, &t.none_of][kind]).width(120.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut kind, 0, &t.all_of);
            ui.selectable_value(&mut kind, 1, &t.any_of);
            ui.selectable_value(&mut kind, 2, &t.none_of);
        });
        if before != kind {
            done = true;
        }
    });
    let mut remove = None;
    for (n, k) in kids.iter_mut().enumerate() {
        ui.horizontal_top(|ui| match k {
            Filter::Expr(s) => {
                let r = ui.add(TextEdit::singleline(s).hint_text(&t.condition_hint).desired_width(280.0));
                if r.lost_focus() {
                    done = true;
                }
                if finder_widgets::icons::close_button(ui).on_hover_text(&t.remove).clicked() {
                    remove = Some(n);
                }
                if !s.trim().is_empty() {
                    if let Err(e) = base_expr::parse(s) {
                        ui.label(error_text(ui, &e));
                    }
                }
            }
            nested => {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        if finder_widgets::icons::close_button(ui).on_hover_text(&t.remove).clicked() {
                            remove = Some(n);
                        }
                    });
                    ui.indent(id.with(n), |ui| {
                        if group_ui(ui, nested, depth + 1, t, id.with(n)) {
                            done = true;
                        }
                    });
                });
            }
        });
    }
    if let Some(n) = remove {
        kids.remove(n);
        done = true;
    }
    ui.horizontal(|ui| {
        if ui.button(&t.add_condition).clicked() {
            kids.push(Filter::Expr(String::new()));
        }
        if depth < 2 && ui.button(&t.add_group).clicked() {
            kids.push(Filter::And(vec![Filter::Expr(String::new())]));
        }
    });
    *f = match kind {
        0 => Filter::And(kids),
        1 => Filter::Or(kids),
        _ => Filter::Not(kids),
    };
    done
}

fn filter_section(ui: &mut Ui, draft: &mut Option<Draft>, current: Option<&Filter>, scope: &str, t: &BaseTexts) -> Option<Option<Filter>> {
    let key = format!("{scope}:{current:?}");
    if draft.as_ref().is_none_or(|d| d.key != key) {
        *draft = Some(Draft { key: key.clone(), tree: root_of(current) });
    }
    let d = draft.as_mut().expect("draft");
    let done = group_ui(ui, &mut d.tree, 0, t, egui::Id::unique(("base-filter", scope)));
    if !done || !all_parse(&d.tree) {
        return None;
    }
    let cleaned = clean(&d.tree);
    // what is written is the tree without its empty conditions, and only if it is not what the file has
    if cleaned.as_ref() == current.map(|c| root_of(Some(c))).as_ref() || (cleaned.is_none() && current.is_none()) {
        return None;
    }
    Some(cleaned)
}

pub(crate) fn filters_menu(ui: &mut Ui, cfg: &mut ConfigState, i: &ToolbarInput, out: &mut ToolbarOutput) {
    let view = i.view_ref();
    ui.label(RichText::new(&i.texts.view_filters).strong());
    if let Some(f) = filter_section(ui, &mut cfg.view_draft, view.filters.as_ref(), &format!("view{}", i.view), i.texts) {
        out.edits.push(BaseEdit::SetViewFilters { view: i.view, filters: f });
    }
    ui.separator();
    ui.label(RichText::new(&i.texts.global_filters).strong());
    if let Some(f) = filter_section(ui, &mut cfg.global_draft, i.base.filters.as_ref(), "global", i.texts) {
        out.edits.push(BaseEdit::SetFilters { filters: f });
    }
}

// ---- formulas

pub(crate) fn formulas_menu(ui: &mut Ui, cfg: &mut ConfigState, i: &ToolbarInput, preview: &mut dyn FnMut(&str) -> Option<Result<Vec<(String, Result<String, String>)>, String>>, out: &mut ToolbarOutput) {
    let t = i.texts;
    if cfg.preview_epoch != i.epoch {
        cfg.preview_epoch = i.epoch;
        cfg.previews.clear();
    }
    ui.set_min_width(420.0);
    let view = i.view_ref();
    ScrollArea::vertical().id_salt("base-formulas").max_height(360.0).show(ui, |ui| {
        for (name, expr) in &i.base.formulas {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    let id = format!("formula.{name}");
                    let shown = view.order.contains(&id);
                    let mut s = shown;
                    if ui.checkbox(&mut s, &t.show_column).changed() {
                        let mut order = if view.order.is_empty() { vec!["file.name".to_owned()] } else { view.order.clone() };
                        if s {
                            order.push(id.clone());
                        } else {
                            order.retain(|x| *x != id);
                        }
                        out.edits.push(BaseEdit::SetOrder { view: i.view, order });
                    }
                    let nm = cfg.formula_name.entry(name.clone()).or_insert_with(|| name.clone());
                    let r = ui.add(TextEdit::singleline(nm).desired_width(140.0));
                    if r.lost_focus() && nm != name {
                        if !valid_formula_name(nm) {
                            // shown below, nothing is written
                        } else if i.base.formulas.iter().any(|(k, _)| k == nm.as_str()) {
                        } else {
                            out.edits.push(BaseEdit::RenameFormula { from: name.clone(), to: nm.clone() });
                        }
                    }
                    if nm != name && !valid_formula_name(nm) {
                        ui.label(error_text(ui, &t.invalid_name));
                    } else if nm != name && i.base.formulas.iter().any(|(k, _)| k == nm.as_str()) {
                        ui.label(error_text(ui, &t.name_exists));
                    }
                    if !r.has_focus() && nm == name {
                        cfg.formula_name.remove(name);
                    }
                    if cfg.confirm_formula.as_deref() == Some(name.as_str()) {
                        if ui.button(error_text(ui, &t.confirm_delete)).clicked() {
                            // the columns, sorts, group and title that name it go with it
                            out.edits.extend(delete_formula_edits(i.base, name));
                            cfg.confirm_formula = None;
                        }
                        if ui.small_button(&t.cancel).clicked() {
                            cfg.confirm_formula = None;
                        }
                    } else if finder_widgets::icons::close_button(ui).on_hover_text(&t.delete_formula).clicked() {
                        cfg.confirm_formula = Some(name.clone());
                    }
                });
                let mut text = cfg.formula_text.get(name).cloned().unwrap_or_else(|| expr.clone());
                let r = ui.add(TextEdit::multiline(&mut text).desired_rows(1).desired_width(f32::INFINITY).code_editor());
                let parsed = base_expr::parse(&text);
                if r.lost_focus() && text != *expr && parsed.is_ok() {
                    out.edits.push(BaseEdit::SetFormula { name: name.clone(), expr: Some(text.clone()) });
                }
                if !r.has_focus() && text == *expr {
                    cfg.formula_text.remove(name);
                } else {
                    cfg.formula_text.insert(name.clone(), text.clone());
                }
                formula_status(ui, cfg, &text, &parsed, preview, t);
            });
        }
        ui.separator();
        ui.label(RichText::new(&t.add_formula).strong());
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut cfg.new_name).hint_text(&t.formula_name_hint).desired_width(140.0));
        });
        ui.add(TextEdit::multiline(&mut cfg.new_expr).hint_text(&t.formula_expr_hint).desired_rows(1).desired_width(f32::INFINITY).code_editor());
        let expr = cfg.new_expr.clone();
        let parsed = if expr.trim().is_empty() { Err(String::new()) } else { base_expr::parse(&expr) };
        let name = cfg.new_name.trim().to_owned();
        let exists = i.base.formulas.iter().any(|(k, _)| *k == name);
        if !name.is_empty() && !valid_formula_name(&name) {
            ui.label(error_text(ui, &t.invalid_name));
        } else if exists {
            ui.label(error_text(ui, &t.name_exists));
        }
        if !expr.trim().is_empty() {
            formula_status(ui, cfg, &expr, &parsed, preview, t);
        }
        let ok = valid_formula_name(&name) && !exists && parsed.is_ok();
        if ui.add_enabled(ok, egui::Button::new(&t.add)).clicked() {
            out.edits.push(BaseEdit::SetFormula { name: name.clone(), expr: Some(expr.trim().to_owned()) });
            let mut order = if view.order.is_empty() { vec!["file.name".to_owned()] } else { view.order.clone() };
            order.push(format!("formula.{name}"));
            out.edits.push(BaseEdit::SetOrder { view: i.view, order });
            cfg.new_name.clear();
            cfg.new_expr.clear();
        }
    });
}

fn formula_status(ui: &mut Ui, cfg: &mut ConfigState, text: &str, parsed: &Result<base_expr::Expr, String>, preview: &mut dyn FnMut(&str) -> Option<Result<Vec<(String, Result<String, String>)>, String>>, t: &BaseTexts) {
    match parsed {
        Err(e) if e.is_empty() => {}
        Err(e) => {
            ui.label(error_text(ui, e));
        }
        Ok(_) => {
            if !cfg.previews.contains_key(text) {
                if cfg.typed.0 != text {
                    cfg.typed = (text.to_owned(), Some(std::time::Instant::now()));
                }
                let settled = cfg.typed.1.is_none_or(|at| at.elapsed() >= std::time::Duration::from_millis(250));
                if settled && !cfg.previewed {
                    if cfg.previews.len() > 40 {
                        cfg.previews.clear();
                    }
                    if let Some(r) = preview(text) {
                        cfg.previews.insert(text.to_owned(), r);
                        cfg.previewed = true;
                    }
                }
            }
            match cfg.previews.get(text) {
                Some(Ok(rows)) => {
                    for (name, v) in rows {
                        match v {
                            Ok(v) => ui.label(RichText::new(format!("{name}: {v}")).color(ui.visuals().weak_text_color())),
                            Err(e) => ui.label(error_text(ui, &format!("{name}: {e}"))),
                        };
                    }
                }
                Some(Err(e)) => {
                    ui.label(error_text(ui, e));
                }
                None => {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                    ui.label(RichText::new(&t.preview_busy).color(ui.visuals().weak_text_color()));
                }
            }
        }
    }
}

// ---- the view

pub(crate) fn view_menu(ui: &mut Ui, cfg: &mut ConfigState, i: &ToolbarInput, out: &mut ToolbarOutput) {
    let t = i.texts;
    let view = i.view_ref();
    let shown_name = if view.name.is_empty() { view.kind.clone() } else { view.name.clone() };
    ui.horizontal(|ui| {
        ui.label(&t.view_name);
        let text = cfg.rename.get(&format!("{}:{}", i.view, view.name), &view.name);
        let r = ui.add(TextEdit::singleline(text).desired_width(180.0));
        if r.lost_focus() && *text != view.name && !text.trim().is_empty() {
            out.edits.push(BaseEdit::RenameView { view: i.view, name: text.trim().to_owned() });
        }
    });
    ui.horizontal(|ui| {
        ui.label(&t.view_type);
        let default_kinds = [("table".to_owned(), t.type_table.clone()), ("cards".to_owned(), t.type_cards.clone()), ("list".to_owned(), t.type_list.clone())];
        for (kind, label) in i.kinds.unwrap_or(&default_kinds) {
            if ui.selectable_label(view.kind == *kind, label).clicked() && view.kind != *kind {
                out.edits.push(BaseEdit::SetViewType { view: i.view, kind: kind.clone() });
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label(&t.limit);
        let init = view.limit.map(|n| n.to_string()).unwrap_or_default();
        let text = cfg.limit.get(&format!("{}:{init}", i.view), &init);
        let r = ui.add(TextEdit::singleline(text).hint_text(&t.no_limit).desired_width(80.0));
        if r.lost_focus() && *text != init {
            let digits = text.trim();
            if digits.is_empty() {
                out.edits.push(BaseEdit::SetLimit { view: i.view, limit: None });
            } else if let Ok(n) = digits.parse::<usize>() {
                out.edits.push(BaseEdit::SetLimit { view: i.view, limit: Some(n) });
            } else {
                *text = init;
            }
        }
    });
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button(&t.duplicate).clicked() {
            out.edits.push(BaseEdit::DuplicateView { view: i.view, name: format!("{shown_name} {}", t.copy_suffix) });
        }
        if ui.button(&t.new_view).clicked() {
            out.edits.push(BaseEdit::AddView { kind: "table".into(), name: t.new_view_name.clone() });
        }
    });
    if i.base.views.len() > 1 {
        ui.horizontal(|ui| {
            if cfg.confirm_delete {
                if ui.button(error_text(ui, &t.confirm_delete)).clicked() {
                    out.edits.push(BaseEdit::DeleteView { view: i.view });
                    cfg.confirm_delete = false;
                }
                if ui.button(&t.cancel).clicked() {
                    cfg.confirm_delete = false;
                }
            } else if ui.button(&t.delete_view).clicked() {
                cfg.confirm_delete = true;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    /// A combo in a menu opens its list beside the menu, a click on a choice picks it and leaves the menu open
    #[test]
    fn a_combo_in_a_menu_keeps_the_menu_open() {
        use std::cell::{Cell, RefCell};
        let ctx = egui::Context::default();
        let picked = Cell::new(None::<usize>);
        let menu_open = Cell::new(false);
        let rects: RefCell<(Option<egui::Rect>, Option<egui::Rect>, Vec<egui::Rect>)> = RefCell::new((None, None, vec![]));
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.05;
            let mut events = Some(events);
            for _ in 0..3 {
                menu_open.set(false);
                // the events of the frame go to its first pass only
                let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), time: Some(time), events: events.take().unwrap_or_default(), ..Default::default() };
                let mut o = ctx.run_ui(raw, |ui| {
                    let r = egui::containers::menu::MenuButton::new("M").config(finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)).ui(ui, |ui| {
                        menu_open.set(true);
                        let before = ui.next_widget_position();
                        super::MenuCombo::new("c").selected_text("x").show_ui(ui, |ui| {
                            for n in 0..3 {
                                let r = ui.selectable_label(false, format!("choice {n}"));
                                rects.borrow_mut().2.push(r.rect);
                                if r.clicked() {
                                    picked.set(Some(n));
                                }
                            }
                        });
                        rects.borrow_mut().1 = Some(egui::Rect::from_min_size(before, egui::vec2(100.0, 20.0)));
                    });
                    rects.borrow_mut().0 = Some(r.0.rect);
                });
                o.textures_delta.clear();
            }
        };
        let click = |pos: egui::Pos2| {
            let b = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            vec![egui::Event::PointerMoved(pos), b(true), b(false)]
        };
        frame(vec![]);
        let button = rects.borrow().0.unwrap().center();
        frame(click(button));
        frame(vec![]);
        assert!(menu_open.get(), "the menu opens");
        let combo = rects.borrow().1.unwrap().center();
        frame(click(combo));
        rects.borrow_mut().2.clear();
        frame(vec![egui::Event::PointerMoved(combo)]);
        frame(vec![]);
        let choice = rects.borrow().2.first().copied();
        let Some(choice) = choice else { panic!("the list is open") };
        frame(click(choice.center()));
        assert_eq!(picked.get(), Some(0));
        frame(vec![]);
        assert!(menu_open.get(), "the menu is still open");
        rects.borrow_mut().2.clear();
        frame(vec![egui::Event::PointerMoved(egui::pos2(700.0, 500.0))]);
        frame(vec![]);
        assert!(rects.borrow().2.is_empty(), "the list is closed");
    }

    #[test]
    fn the_search_of_a_property_looks_at_its_title_and_its_id() {
        assert!(super::matches_search("", "Nom", "file.name"));
        assert!(super::matches_search("nom", "Nom sans extension", "file.stem"));
        assert!(super::matches_search("mtime", "Modifié", "file.mtime"));
        assert!(!super::matches_search("pdf", "Nom", "file.name"));
    }
}
