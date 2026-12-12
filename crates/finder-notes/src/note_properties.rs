//! The "Properties" block of a markdown note, as Obsidian shows it above the text: a folding block with one row
//! per key of the front matter, an editor chosen by the type of the property (text, number, check box, date,
//! date and time, lists as chips), a menu on each name (rename, type, remove) and a row to add a property.
//!
//! It is built on [`property_set`](crate::property_set) (the rows, the editors, the chips) and keeps no value and
//! writes no file: it is given what [`frontmatter::read`] found and returns what the person changed
//! ([`NoteChange`]). The caller turns the changes into edits with [`edits`], applies them to the text of the note
//! with [`frontmatter::apply`] and saves it; a [`NoteChange::SetType`] goes to `<vault>/.obsidian/types.json`
//! ([`frontmatter::types_set`]).

use std::collections::HashMap;

use egui::{Id, Ui};

use crate::frontmatter::{self, Edit, Entry, Frontmatter, PropType, Value};
use crate::property_set::{Change, Kind, MenuItem, PropOption, Property, PropertySetOptions, PropertySetState};

/// What the person changed in the block
#[derive(Clone, PartialEq, Debug)]
pub enum NoteChange {
    /// a new value of a property (or a new, empty property)
    Set { key: String, value: Value },
    Remove { key: String },
    Rename { from: String, to: String },
    /// the type of a property changed: it belongs to the vault (`types.json`), not to the note. The value, if it changes
    /// shape, comes as a `Set` just before
    SetType { key: String, ty: PropType },
}

/// The edits of the text of the note for these changes (the `SetType` ones are not about the note)
pub fn edits(changes: &[NoteChange]) -> Vec<Edit> {
    changes
        .iter()
        .filter_map(|c| match c {
            NoteChange::Set { key, value } => Some(Edit::Set { key: key.clone(), value: value.clone() }),
            NoteChange::Remove { key } => Some(Edit::Remove { key: key.clone() }),
            NoteChange::Rename { from, to } => Some(Edit::Rename { from: from.clone(), to: to.clone() }),
            NoteChange::SetType { .. } => None,
        })
        .collect()
}

/// The type changes, for `types.json`
pub fn type_changes(changes: &[NoteChange]) -> Vec<(String, PropType)> {
    changes
        .iter()
        .filter_map(|c| match c {
            NoteChange::SetType { key, ty } => Some((key.clone(), *ty)),
            _ => None,
        })
        .collect()
}

/// What is only about the look of the block: kept between frames, create it once
pub struct NotePropertiesState {
    /// the block is open
    pub open: bool,
    set: PropertySetState,
    adding: bool,
    new_name: String,
    new_type: PropType,
    renaming: Option<(String, String)>,
    refused: Option<String>,
    /// why a rename was refused (the name is taken), shown under the rename row until it is typed again or cancelled
    rename_refused: Option<String>,
    key: String,
    /// the block was drawn once, and what it was given the last time: a frame where it appears or where the note changes
    /// is not the person's
    last: Option<Frontmatter>,
}

impl NotePropertiesState {
    pub fn new(open: bool) -> Self {
        NotePropertiesState { open, ..Default::default() }
    }
}

impl Default for NotePropertiesState {
    fn default() -> Self {
        NotePropertiesState { open: true, set: PropertySetState::new(false), adding: false, new_name: String::new(), new_type: PropType::Text, renaming: None, refused: None, rename_refused: None, key: String::new(), last: None }
    }
}

/// How the block is drawn
pub struct NotePropertiesOptions {
    /// tells two blocks in one ui apart
    pub id: Id,
    /// what the properties are about (the path of the note): when it changes, what was being typed is dropped
    pub key: String,
    pub title: String,
    /// False to show the properties without editing them
    pub editable: bool,
    pub row_height: f32,
    /// the rows scroll beyond this height
    pub max_height: f32,
    /// the options offered to a list, by key (the tags of the vault for `tags`): the values of the note come first
    pub suggestions: HashMap<String, Vec<String>>,
    /// the names of the types, in the order of [`PropType::ALL`]
    pub type_labels: [String; 8],
    pub add_label: String,
    pub name_hint: String,
    pub rename_label: String,
    pub remove_label: String,
    pub type_menu_label: String,
    pub empty_text: String,
    pub invalid_text: String,
    pub exists_text: String,
    pub date_hint: String,
    pub datetime_hint: String,
    pub list_hint: String,
}

impl NotePropertiesOptions {
    pub fn new(id: Id) -> Self {
        NotePropertiesOptions {
            id,
            key: String::new(),
            title: "Properties".to_owned(),
            editable: true,
            row_height: 28.0,
            max_height: 360.0,
            suggestions: HashMap::new(),
            type_labels: ["Text", "List", "Number", "Checkbox", "Date", "Date & time", "Tags", "Aliases"].map(str::to_owned),
            add_label: "Add property".to_owned(),
            name_hint: "Property name".to_owned(),
            rename_label: "Rename".to_owned(),
            remove_label: "Remove".to_owned(),
            type_menu_label: "Property type".to_owned(),
            empty_text: "No properties".to_owned(),
            invalid_text: "The properties are not valid YAML".to_owned(),
            exists_text: "This property already exists".to_owned(),
            date_hint: "YYYY-MM-DD".to_owned(),
            datetime_hint: "YYYY-MM-DD HH:MM".to_owned(),
            list_hint: "Add a value".to_owned(),
        }
    }

    fn label(&self, ty: PropType) -> &str {
        &self.type_labels[PropType::ALL.iter().position(|t| *t == ty).unwrap_or(0)]
    }
}

/// A tag as the properties keep it: no `#`, no space
pub fn clean_tag(text: &str) -> String {
    text.trim().trim_start_matches('#').split_whitespace().collect::<Vec<_>>().join("-")
}

fn menu(ty: PropType, o: &NotePropertiesOptions) -> Vec<MenuItem> {
    let mut types = MenuItem::new("", &o.type_menu_label);
    types.separator = true;
    types.children = PropType::ALL
        .iter()
        .map(|t| {
            let mut item = MenuItem::new(&format!("type:{}", t.name()), o.label(*t));
            item.checked = *t == ty;
            item
        })
        .collect();
    let mut remove = MenuItem::new("remove", &o.remove_label);
    remove.separator = true;
    vec![MenuItem::new("rename", &o.rename_label), types, remove]
}

/// The row of one key
pub fn row(entry: &Entry, ty: PropType, o: &NotePropertiesOptions) -> Property {
    let key = &entry.key;
    let kind = match (&entry.value, ty) {
        (Value::Other(_), _) => Kind::Readonly,
        (_, t) if t.is_list() => {
            let mut items = entry.value.to_list();
            for extra in o.suggestions.get(key).into_iter().flatten() {
                if !items.contains(extra) {
                    items.push(extra.clone());
                }
            }
            Kind::Choice { options: items.into_iter().map(|i| PropOption { label: i.clone(), id: i, color: None }).collect(), multiple: true, open: true }
        }
        (_, PropType::Number) => Kind::Number,
        (_, PropType::Checkbox) => Kind::Bool,
        (_, PropType::Date | PropType::DateTime) => Kind::Date,
        _ => Kind::Text,
    };
    let mut p = Property::new(key, key, kind);
    p.readonly = !o.editable || matches!(entry.value, Value::Other(_));
    match &p.kind {
        Kind::Choice { .. } => p.selected = entry.value.to_list(),
        Kind::Bool => {
            p.value = match entry.value {
                Value::Bool(true) => "1",
                Value::Bool(false) => "0",
                _ => "",
            }
            .to_owned()
        }
        Kind::Readonly => p.value = match &entry.value { Value::Other(raw) => raw.lines().skip(1).map(str::trim).collect::<Vec<_>>().join(" "), v => v.to_text() },
        _ => p.value = entry.value.to_text(),
    }
    p.hint = match ty {
        PropType::Date => o.date_hint.clone(),
        PropType::DateTime => o.datetime_hint.clone(),
        _ => String::new(),
    };
    if !p.readonly {
        p.menu = menu(ty, o);
    }
    p
}

/// What a change of the property set means for the note, None when it is not a change (a text that is not a number,
/// a date that is not understood) or when the value stays what it is
pub fn translate(change: &Change, entry: &Entry, ty: PropType, now: chrono::NaiveDateTime) -> Option<NoteChange> {
    let key = entry.key.clone();
    let value = match change {
        Change::Clear { .. } => Value::Empty,
        Change::Choose { ids, .. } => Value::List(if ty == PropType::Tags { ids.iter().map(|t| clean_tag(t)).collect() } else { ids.clone() }),
        Change::AddOption { label, .. } => {
            let label = if ty == PropType::Tags { clean_tag(label) } else { label.trim().to_owned() };
            let mut items = entry.value.to_list();
            if label.is_empty() || items.contains(&label) {
                return None;
            }
            items.push(label);
            Value::List(items)
        }
        Change::Set { value, .. } => typed(value, ty, now)?,
    };
    (value != entry.value).then_some(NoteChange::Set { key, value })
}

/// A text typed in the editor of a type, as a value
fn typed(text: &str, ty: PropType, now: chrono::NaiveDateTime) -> Option<Value> {
    let t = text.trim();
    Some(match ty {
        PropType::Text => {
            if text.is_empty() {
                Value::Empty
            } else {
                Value::Text(text.to_owned())
            }
        }
        PropType::Number => {
            if t.is_empty() {
                Value::Empty
            } else {
                Value::Number(t.parse::<f64>().ok().filter(|n| n.is_finite())?)
            }
        }
        PropType::Checkbox => Value::Bool(text == "1"),
        PropType::Date => {
            if t.is_empty() {
                Value::Empty
            } else if frontmatter::is_date(t) {
                Value::Date(t.to_owned())
            } else {
                Value::Date(finder_widgets::date_input::parse_date(t, now.date())?.format("%Y-%m-%d").to_string())
            }
        }
        PropType::DateTime => {
            if t.is_empty() {
                Value::Empty
            } else if frontmatter::is_datetime(t) {
                Value::DateTime(t.replace(' ', "T"))
            } else {
                let input = finder_widgets::date_input::parse_datetime(t, now)?;
                let time = input.time.unwrap_or_default();
                Value::DateTime(format!("{}T{}", input.date.format("%Y-%m-%d"), time.format("%H:%M")))
            }
        }
        // the lists are changed by Choose and AddOption
        _ => return None,
    })
}

/// The value a new property starts with
fn initial(ty: PropType) -> Value {
    if ty == PropType::Checkbox {
        Value::Bool(false)
    } else {
        Value::Empty
    }
}

/// Draws the block and returns what the person changed in this frame. The rows come from `fm`, the types from
/// `types` (`frontmatter::read_types`, with the type of the value as a fallback).
pub fn note_properties(ui: &mut Ui, state: &mut NotePropertiesState, fm: &Frontmatter, types: &HashMap<String, PropType>, o: &NotePropertiesOptions) -> Vec<NoteChange> {
    let mut out = Vec::new();
    // the first frame of a note (or of the block) and a frame where the text changed under it emit no change of a list
    let mut fresh = state.last.is_none() || state.last.as_ref() != Some(fm);
    if state.key != o.key {
        state.key = o.key.clone();
        state.adding = false;
        state.new_name.clear();
        state.renaming = None;
        state.refused = None;
        state.rename_refused = None;
        state.last = None;
        fresh = true;
    }
    let first = state.last.is_none();
    state.last = Some(fm.clone());
    let top = ui.cursor().top();
    let popup_before = egui::Popup::is_any_open(ui.ctx());
    let mut open = state.open;
    finder_widgets::section::show(ui, &mut open, &o.title, |ui| body(ui, state, fm, types, o, &mut out, Guard { top, popup_before, fresh, first }));
    state.open = open;
    out
}

/// What `body` needs to tell the person's changes from the ones that come by themselves
#[derive(Clone, Copy)]
struct Guard {
    /// where the block starts
    top: f32,
    /// a popup was open when the frame began
    popup_before: bool,
    /// the text under the block is not the one of the last frame (or it is the first frame of a note)
    fresh: bool,
    /// the first frame of a note: nothing at all is emitted
    first: bool,
}

/// The list of a property changes only by a click or a key (a check box, the cross, a field) in the block: the pointer is
/// over it or one of its popups is open. A list change that comes without it is not the person's and is dropped
fn user_acted(ui: &Ui, block: egui::Rect, popup_open: bool) -> bool {
    let input = ui.input(|i| {
        i.pointer.any_click() || i.pointer.any_released() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_) | egui::Event::Paste(_)))
    });
    let inside = ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| block.contains(p));
    input && (inside || popup_open)
}

fn body(ui: &mut Ui, state: &mut NotePropertiesState, fm: &Frontmatter, types: &HashMap<String, PropType>, o: &NotePropertiesOptions, out: &mut Vec<NoteChange>, guard: Guard) {
    let now = chrono::Local::now().naive_local();
    if fm.error.is_some() {
        let text = egui::RichText::new(&o.invalid_text).color(ui.visuals().warn_fg_color);
        ui.label(text).on_hover_text(fm.error.clone().unwrap_or_default());
    }
    let shown: Vec<&Entry> = fm.entries.iter().filter(|e| !e.duplicate).collect();
    let type_of = |e: &Entry| frontmatter::type_of(types, &e.key, &e.value);
    let rows: Vec<Property> = shown.iter().map(|e| row(e, type_of(e), o)).collect();
    if rows.is_empty() {
        ui.weak(&o.empty_text);
    } else {
        let mut options = PropertySetOptions::new(o.id.with("set"));
        options.key = o.key.clone();
        options.toolbar = false;
        options.description = false;
        options.flat = true;
        options.fit = true;
        options.max_height = o.max_height;
        options.row_height = o.row_height;
        options.add_hint = o.list_hint.clone();
        let changes = crate::property_set::property_set(ui, &mut state.set, &rows, &options);
        let area = ui.max_rect();
        let block = egui::Rect::from_min_max(egui::pos2(area.left(), guard.top), egui::pos2(area.right(), ui.min_rect().bottom()));
        let popup_open = guard.popup_before || egui::Popup::is_any_open(ui.ctx());
        // a list or a menu changes only by a click or a key of the person, never on the frame where the block appears
        let acted = !guard.fresh && user_acted(ui, block, popup_open);
        for change in &changes {
            if guard.first || (!acted && matches!(change, Change::Clear { .. } | Change::Choose { .. } | Change::AddOption { .. })) {
                continue;
            }
            let id = match change {
                Change::Set { id, .. } | Change::Clear { id } | Change::Choose { id, .. } | Change::AddOption { id, .. } => id,
            };
            if let Some(entry) = shown.iter().find(|e| &e.key == id) {
                out.extend(translate(change, entry, type_of(entry), now));
            }
        }
        for (id, item) in state.set.take_menu_choices() {
            if !acted {
                continue;
            }
            let Some(entry) = shown.iter().find(|e| e.key == id) else { continue };
            match item.as_str() {
                "rename" => state.renaming = Some((id.clone(), id)),
                "remove" => out.push(NoteChange::Remove { key: id }),
                other => {
                    if let Some(ty) = other.strip_prefix("type:").and_then(PropType::parse) {
                        let converted = frontmatter::convert(&entry.value, ty);
                        if converted != entry.value {
                            out.push(NoteChange::Set { key: id.clone(), value: converted });
                        }
                        out.push(NoteChange::SetType { key: id, ty });
                    }
                }
            }
        }
    }
    if !o.editable {
        return;
    }
    rename_bar(ui, state, fm, o, out);
    add_bar(ui, state, fm, types, o, out);
}

/// What is typed in a one line field, `Some(text)` on Enter, and whether Escape was pressed
fn name_field(ui: &mut Ui, buffer: &mut String, hint: &str, focus: bool) -> (bool, bool) {
    let response = ui.add(egui::TextEdit::singleline(buffer).hint_text(hint).desired_width(180.0));
    if focus {
        response.request_focus();
    }
    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let escape = response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
    (enter, escape)
}

fn rename_bar(ui: &mut Ui, state: &mut NotePropertiesState, fm: &Frontmatter, o: &NotePropertiesOptions, out: &mut Vec<NoteChange>) {
    let Some((from, mut buffer)) = state.renaming.clone() else {
        state.rename_refused = None;
        return;
    };
    let first = state.rename_refused.is_none() && buffer == from;
    let before = buffer.clone();
    let mut done = false;
    ui.horizontal(|ui| {
        ui.label(format!("{} {}", o.rename_label, from));
        let (enter, escape) = name_field(ui, &mut buffer, &o.name_hint, first);
        let to = buffer.trim().to_owned();
        let ok = ui.add(finder_widgets::button::button(finder_widgets::button::Role::Primary, "OK")).clicked() || enter;
        if escape || finder_widgets::icons::close_button(ui).clicked() {
            done = true;
        } else if ok && !to.is_empty() && to != from {
            if fm.get(&to).is_some() {
                state.rename_refused = Some(format!("{}: {}", o.exists_text, to));
            } else {
                out.push(NoteChange::Rename { from: from.clone(), to });
                done = true;
            }
        } else if ok {
            done = true;
        }
    });
    if buffer != before && state.rename_refused.as_deref().is_some_and(|m| !m.ends_with(buffer.trim())) {
        state.rename_refused = None;
    }
    if let Some(why) = &state.rename_refused {
        ui.label(egui::RichText::new(why).color(ui.visuals().warn_fg_color));
    }
    if done {
        state.rename_refused = None;
    }
    state.renaming = if done { None } else { Some((from, buffer)) };
}

fn add_bar(ui: &mut Ui, state: &mut NotePropertiesState, fm: &Frontmatter, types: &HashMap<String, PropType>, o: &NotePropertiesOptions, out: &mut Vec<NoteChange>) {
    if !state.adding {
        if ui.button(format!("+ {}", o.add_label)).clicked() {
            state.adding = true;
            state.new_name.clear();
            state.refused = None;
        }
        return;
    }
    let mut cancel = false;
    ui.horizontal(|ui| {
        let focus = state.new_name.is_empty() && state.refused.is_none();
        let (enter, escape) = name_field(ui, &mut state.new_name, &o.name_hint, focus);
        egui::ComboBox::from_id_salt(o.id.with("new type")).selected_text(o.label(state.new_type)).show_ui(ui, |ui| {
            for t in PropType::ALL {
                ui.selectable_value(&mut state.new_type, t, o.label(t));
            }
        });
        let name = state.new_name.trim().to_owned();
        let add = ui.button(&o.add_label).clicked() || enter;
        if escape || finder_widgets::icons::close_button(ui).clicked() {
            cancel = true;
        } else if add && !name.is_empty() {
            if fm.get(&name).is_some() {
                state.refused = Some(o.exists_text.clone());
            } else {
                let ty = state.new_type;
                out.push(NoteChange::Set { key: name.clone(), value: initial(ty) });
                if frontmatter::type_of(types, &name, &Value::Empty) != ty {
                    out.push(NoteChange::SetType { key: name, ty });
                }
                cancel = true;
            }
        }
        if let Some(why) = &state.refused {
            ui.label(egui::RichText::new(why).color(ui.visuals().warn_fg_color));
        }
    });
    if cancel {
        state.adding = false;
        state.refused = None;
        state.new_type = PropType::Text;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> chrono::NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 3, 10).unwrap().and_hms_opt(9, 0, 0).unwrap()
    }

    fn entry(text: &str, key: &str) -> Entry {
        frontmatter::read(text).get(key).cloned().unwrap()
    }

    fn set(id: &str, value: &str) -> Change {
        Change::Set { id: id.into(), value: value.into() }
    }

    const NOTE: &str = "---\ntags:\n  - a\nn: 3\nflag: true\nwhen: 2024-01-31\nt: hello\nempty:\n---\n";

    #[test]
    fn rows_follow_the_types_and_the_order_of_the_file() {
        let fm = frontmatter::read(NOTE);
        let o = NotePropertiesOptions::new(Id::unique("t"));
        let types = HashMap::new();
        let rows: Vec<Property> = fm.entries.iter().map(|e| row(e, frontmatter::type_of(&types, &e.key, &e.value), &o)).collect();
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["tags", "n", "flag", "when", "t", "empty"]);
        assert!(matches!(rows[0].kind, Kind::Choice { multiple: true, open: true, .. }) && rows[0].selected == ["a"]);
        assert_eq!(rows[1].kind, Kind::Number);
        assert_eq!((rows[2].kind.clone(), rows[2].value.as_str()), (Kind::Bool, "1"));
        assert_eq!((rows[3].kind.clone(), rows[3].value.as_str()), (Kind::Date, "2024-01-31"));
        assert_eq!(rows[5].kind, Kind::Text);
        // the types of the vault win over the value
        let types = HashMap::from([("empty".to_owned(), PropType::Checkbox), ("t".to_owned(), PropType::Aliases)]);
        assert_eq!(row(&entry(NOTE, "empty"), PropType::Checkbox, &o).kind, Kind::Bool);
        assert!(matches!(row(&entry(NOTE, "t"), types["t"], &o).kind, Kind::Choice { .. }));
        assert_eq!(row(&entry(NOTE, "t"), types["t"], &o).selected, ["hello"]);
    }

    #[test]
    fn typed_text_becomes_the_value_of_the_type() {
        let e = entry(NOTE, "n");
        assert_eq!(translate(&set("n", "4.5"), &e, PropType::Number, now()), Some(NoteChange::Set { key: "n".into(), value: Value::Number(4.5) }));
        assert_eq!(translate(&set("n", "-"), &e, PropType::Number, now()), None, "not a number yet");
        assert_eq!(translate(&set("n", "3"), &e, PropType::Number, now()), None, "no change");
        assert_eq!(translate(&set("n", ""), &e, PropType::Number, now()), Some(NoteChange::Set { key: "n".into(), value: Value::Empty }));
        let f = entry(NOTE, "flag");
        assert_eq!(translate(&set("flag", "0"), &f, PropType::Checkbox, now()), Some(NoteChange::Set { key: "flag".into(), value: Value::Bool(false) }));
        let d = entry(NOTE, "when");
        assert_eq!(translate(&set("when", "2025-02-03"), &d, PropType::Date, now()), Some(NoteChange::Set { key: "when".into(), value: Value::Date("2025-02-03".into()) }));
        assert_eq!(translate(&set("when", "12/03/2026"), &d, PropType::Date, now()), Some(NoteChange::Set { key: "when".into(), value: Value::Date("2026-03-12".into()) }));
        assert_eq!(translate(&set("when", "demain"), &d, PropType::Date, now()), Some(NoteChange::Set { key: "when".into(), value: Value::Date("2026-03-11".into()) }));
        assert_eq!(translate(&set("when", "blah"), &d, PropType::Date, now()), None);
        assert_eq!(translate(&set("when", "2025-02-03 10:30"), &d, PropType::DateTime, now()), Some(NoteChange::Set { key: "when".into(), value: Value::DateTime("2025-02-03T10:30".into()) }));
        assert_eq!(translate(&Change::Clear { id: "when".into() }, &d, PropType::Date, now()), Some(NoteChange::Set { key: "when".into(), value: Value::Empty }));
    }

    #[test]
    fn lists_add_remove_and_clean_the_tags() {
        let e = entry(NOTE, "tags");
        let add = |label: &str| translate(&Change::AddOption { id: "tags".into(), label: label.into() }, &e, PropType::Tags, now());
        assert_eq!(add("#new tag"), Some(NoteChange::Set { key: "tags".into(), value: Value::List(vec!["a".into(), "new-tag".into()]) }));
        assert_eq!(add("a"), None);
        assert_eq!(add("  "), None);
        let none = translate(&Change::Choose { id: "tags".into(), ids: vec![] }, &e, PropType::Tags, now());
        assert_eq!(none, Some(NoteChange::Set { key: "tags".into(), value: Value::List(vec![]) }));
    }

    #[test]
    fn changes_become_edits_that_keep_the_rest_of_the_note() {
        let changes = vec![
            NoteChange::Set { key: "n".into(), value: Value::Number(9.0) },
            NoteChange::SetType { key: "n".into(), ty: PropType::Number },
            NoteChange::Rename { from: "t".into(), to: "title".into() },
            NoteChange::Remove { key: "empty".into() },
        ];
        assert_eq!(type_changes(&changes), vec![("n".to_owned(), PropType::Number)]);
        let out = frontmatter::apply(NOTE, &edits(&changes)).unwrap();
        assert_eq!(out, "---\ntags:\n  - a\nn: 9\nflag: true\nwhen: 2024-01-31\ntitle: hello\n---\n");
    }

    #[test]
    fn the_block_draws_and_takes_a_menu_choice() {
        let ctx = egui::Context::default();
        let fm = frontmatter::read(NOTE);
        let o = NotePropertiesOptions::new(Id::unique("block"));
        let mut state = NotePropertiesState::default();
        let types = HashMap::new();
        let mut out = vec![];
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 400.0))), ..Default::default() }, |ui| {
                out = note_properties(ui, &mut state, &fm, &types, &o);
            });
            output.textures_delta.clear();
        }
        assert!(out.is_empty());
        assert!(state.open);
    }

    const WELCOME: &str = "---\ntags:\n  - encours\ncssclasses:\naliases:\nrelu: true\ntest:\n  - un\n  - deux\n  - trois\n---\nVoici votre nouveau *coffre*.\n";

    /// Draws frames of the block over `texts` (one text per frame) and returns every change emitted
    fn run_frames(frames: &[(&str, &str, Vec<egui::Event>)], types: &HashMap<String, PropType>) -> Vec<NoteChange> {
        let ctx = egui::Context::default();
        let mut state = NotePropertiesState::default();
        let mut all = vec![];
        let mut time = 0.0;
        for (text, key, events) in frames {
            time += 0.016;
            let fm = frontmatter::read(text);
            let mut o = NotePropertiesOptions::new(Id::unique("block"));
            o.key = (*key).to_owned();
            o.suggestions.insert("tags".into(), vec!["encours".into(), "terminé".into()]);
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 500.0))), time: Some(time), events: events.clone(), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                all.extend(note_properties(ui, &mut state, &fm, types, &o));
            });
            output.textures_delta.clear();
        }
        all
    }

    #[test]
    fn nothing_is_emitted_without_an_action_of_the_person() {
        let hover = |x: f32, y: f32| vec![egui::Event::PointerMoved(egui::pos2(x, y))];
        let types = HashMap::from([("tags".to_owned(), PropType::Tags), ("aliases".to_owned(), PropType::Aliases), ("cssclasses".to_owned(), PropType::MultiText), ("test".to_owned(), PropType::MultiText)]);
        let other = "---\ntags:\n  - a\nn: 3\n---\n";
        let mut frames: Vec<(&str, &str, Vec<egui::Event>)> = vec![(WELCOME, "a.md", vec![]); 4];
        // the pointer goes over the block, row after row, and leaves it
        for y in (20..260).step_by(10) {
            for x in [10.0, 100.0, 250.0, 400.0, 490.0] {
                frames.push((WELCOME, "a.md", hover(x, y as f32)));
            }
        }
        // the note changes (another key, another text), the text changes under the same key, the text is empty a frame
        frames.extend([(other, "b.md", vec![]), (other, "b.md", vec![]), (WELCOME, "a.md", vec![]), ("", "a.md", vec![]), (WELCOME, "a.md", vec![]), (other, "a.md", vec![]), (WELCOME, "a.md", vec![]), (WELCOME, "a.md", vec![])]);
        for t in [&types, &HashMap::new()] {
            let changes = run_frames(&frames, t);
            assert!(changes.is_empty(), "{changes:?}");
        }
        // a click released or a key outside the block, on the first frames and on the frame where the key changes
        let outside = [click(250.0, 480.0), key_down(egui::Key::Enter), vec![egui::Event::Text("x".into())]].concat();
        let on_block = click(300.0, 40.0).into_iter().chain(click(480.0, 40.0)).collect::<Vec<_>>();
        let mut frames: Vec<(&str, &str, Vec<egui::Event>)> = vec![(WELCOME, "a.md", outside.clone()), (WELCOME, "a.md", outside.clone()), (WELCOME, "a.md", vec![])];
        frames.extend([(other, "b.md", outside.clone()), (other, "b.md", vec![]), (WELCOME, "a.md", outside.clone())]);
        // the click that opens the note falls on the block, on the frame where it appears or where the note changes
        frames.extend([(other, "c.md", on_block.clone()), (WELCOME, "c.md", on_block.clone()), (other, "d.md", on_block.clone())]);
        for t in [&types, &HashMap::new()] {
            let changes = run_frames(&frames, t);
            assert!(changes.is_empty(), "{changes:?}");
        }
        let first_click = run_frames(&[(WELCOME, "a.md", on_block)], &types);
        assert!(first_click.is_empty(), "{first_click:?}");
    }

    fn click(x: f32, y: f32) -> Vec<egui::Event> {
        let button = |pressed| egui::Event::PointerButton { pos: egui::pos2(x, y), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        vec![egui::Event::PointerMoved(egui::pos2(x, y)), button(true), button(false)]
    }

    fn key_down(key: egui::Key) -> Vec<egui::Event> {
        vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]
    }

    /// Frames with the pointer moved to the point, then a press, then a release, one event per frame
    fn real_click(x: f32, y: f32) -> Vec<(&'static str, &'static str, Vec<egui::Event>)> {
        let at = egui::pos2(x, y);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        vec![(WELCOME, "a.md", vec![egui::Event::PointerMoved(at)]), (WELCOME, "a.md", vec![button(true)]), (WELCOME, "a.md", vec![button(false)]), (WELCOME, "a.md", vec![])]
    }

    #[test]
    fn a_click_on_the_cross_or_on_a_box_of_the_popup_is_a_change() {
        let types = HashMap::new();
        let settle: Vec<(&str, &str, Vec<egui::Event>)> = vec![(WELCOME, "a.md", vec![]); 3];
        // the cross of the first list (tags) clears it
        let mut found = vec![];
        for x in (440..498).step_by(4) {
            for y in (28..56).step_by(4) {
                let mut frames = settle.clone();
                frames.extend(real_click(x as f32, y as f32));
                found.extend(run_frames(&frames, &types));
            }
        }
        assert!(found.iter().any(|c| matches!(c, NoteChange::Set { key, value: Value::Empty } if key == "tags")), "{found:?}");
        // a click on the chips opens the popup, a click on its box for "encours" unchecks it
        let mut found = vec![];
        for x in (215..300).step_by(10) {
            for y in (28..56).step_by(4) {
                for by in (40..140).step_by(5) {
                    let mut frames = settle.clone();
                    frames.extend(real_click(x as f32, y as f32));
                    frames.extend(vec![(WELCOME, "a.md", vec![]); 2]);
                    frames.extend(real_click(235.0, by as f32));
                    found.extend(run_frames(&frames, &types));
                }
            }
        }
        assert!(found.iter().any(|c| matches!(c, NoteChange::Set { key, .. } if key == "tags")), "{found:?}");
    }

    #[test]
    fn a_refused_rename_shows_why() {
        let ctx = egui::Context::default();
        let fm = frontmatter::read(WELCOME);
        let o = NotePropertiesOptions::new(Id::unique("block"));
        let mut state = NotePropertiesState::default();
        state.renaming = Some(("test".into(), "test".into()));
        let mut out = vec![];
        let key = |pressed| egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        // the field has the focus on the first frames; Enter is sent once it does
        let select_all = egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
        for events in [vec![], vec![], vec![select_all], vec![egui::Event::Text("relu".into())], vec![key(true)], vec![key(false)], vec![]] {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 500.0))), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| out.extend(note_properties(ui, &mut state, &fm, &HashMap::new(), &o)));
            output.textures_delta.clear();
        }
        assert!(!out.iter().any(|c| matches!(c, NoteChange::Rename { .. })), "{out:?}");
        assert!(state.rename_refused.as_deref().is_some_and(|m| m.contains("relu")), "{:?}", state.rename_refused);
    }
}
