//! The bar of a file view (the list, the tree): the rules of the view that the header does not show.
//!
//! ```text
//! [Lignes] [Champs] [Filtre •] [Tri] [Couleur]  │  (● Taille ≥ 1 Mo ×)  (Tri : Type ↑, Nom ↑ ×)  (■ Couleur : 2 règles ×)   ×
//! ```
//!
//! * Nothing applies and the bar was not asked for: no band at all, the header does what it does (a click sorts, the
//!   funnel filters, a right click opens the columns).
//! * Something applies (a filter, a second key of sort, a group, a color) or a filter is pinned: a thin band under the
//!   header shows it as chips. A click on a chip opens its menu, its cross removes it, the switch of a filter turns it
//!   on or off; the band goes once nothing applies.
//! * The bar asked for (`ColumnsState::bar`, the action *Barre de vue* or the right click on the header): the buttons
//!   of the menus come before the chips, and a cross at the right end hides it.
//!
//! The filters and the colors are written like the quick filters of a `.vues`: *Où [colonne] [opérateur] [valeur]*, a
//! switch and a pin for a filter, a color for a rule of color. The menus are menus of egui: the lists of columns, of
//! operators and of values open inside them ([`MenuCombo`]).

use egui::containers::menu::SubMenuButton;
use egui::{self, pos2, vec2, Align, Color32, Id, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Stroke};

use crate::columns::{parse_number, ColumnsState, DataType, Filter, HeaderOptions, Value};
use crate::menu_list::{list_height, matches_search, search_box, toggle, MenuCombo};

/// A menu of the bar
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarMenu {
    /// the groups of the rows
    Lines,
    Filter,
    Sort,
    Color,
}

/// What a condition asks of the value of a column
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Contains,
    NotContains,
    Is,
    IsNot,
    Lt,
    Le,
    Gt,
    Ge,
    AnyOf,
    NoneOf,
    Empty,
    NotEmpty,
}

impl Op {
    /// The operators of a type of column, the first one is the one a new condition gets
    pub fn ops(ty: DataType) -> &'static [Op] {
        use Op::*;
        match ty {
            DataType::Text => &[Contains, NotContains, Is, IsNot, Empty, NotEmpty],
            DataType::Number => &[Ge, Le, Gt, Lt, Is, IsNot, Empty, NotEmpty],
            DataType::Date => &[Ge, Le, Is, Gt, Lt, Empty, NotEmpty],
            DataType::Choice => &[AnyOf, NoneOf, Contains, Empty, NotEmpty],
        }
    }

    pub fn label(self, ty: DataType) -> &'static str {
        use Op::*;
        match (self, ty) {
            (Contains, _) => "contient",
            (NotContains, _) => "ne contient pas",
            (Empty, _) => "est vide",
            (NotEmpty, _) => "n’est pas vide",
            (AnyOf, _) => "est l’un de",
            (NoneOf, _) => "n’est aucun de",
            (Is, DataType::Date) => "est le",
            (Lt, DataType::Date) => "avant le",
            (Le, DataType::Date) => "jusqu’au",
            (Gt, DataType::Date) => "après le",
            (Ge, DataType::Date) => "à partir du",
            (Is, DataType::Number) => "est égal à",
            (IsNot, DataType::Number) => "est différent de",
            (Is, _) => "est",
            (IsNot, _) => "n’est pas",
            (Lt, _) => "est inférieur à",
            (Le, _) => "est au plus",
            (Gt, _) => "est supérieur à",
            (Ge, _) => "est au moins",
        }
    }

    pub fn needs_value(self) -> bool {
        !matches!(self, Op::Empty | Op::NotEmpty)
    }

    /// The value is a list (one item to a line)
    pub fn is_list(self) -> bool {
        matches!(self, Op::AnyOf | Op::NoneOf)
    }
}

/// *[colonne] [opérateur] [valeur]*
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub key: String,
    pub op: Op,
    /// the value typed or picked; the items of a list one to a line
    pub value: String,
}

/// A day, a date or a date and time typed in a condition, as (start, end) in seconds since 1970
fn date_bounds(text: &str) -> Option<(f64, f64)> {
    use chrono::TimeZone;
    let today = chrono::Local::now().date_naive();
    if let Some(day) = crate::date_input::parse_date(text, today) {
        let start = chrono::Local.from_local_datetime(&day.and_hms_opt(0, 0, 0)?).earliest()?.timestamp() as f64;
        return Some((start, start + 86_400.0));
    }
    let (t, day) = crate::columns::parse_date(text)?;
    Some((t, if day { t + 86_400.0 } else { t + 60.0 }))
}

impl Condition {
    pub fn new(key: &str, ty: DataType) -> Self {
        Condition { key: key.to_owned(), op: Op::ops(ty)[0], value: String::new() }
    }

    /// The items of a list
    pub fn items(&self) -> Vec<String> {
        self.value.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
    }

    /// The condition says something: its value is given when it needs one
    pub fn complete(&self) -> bool {
        !self.op.needs_value() || !self.value.trim().is_empty()
    }

    /// Why the value cannot be read (a number or a date that is not one)
    pub fn invalid(&self, ty: DataType) -> Option<&'static str> {
        if !self.op.needs_value() || self.value.trim().is_empty() || matches!(self.op, Op::Contains | Op::NotContains) || self.op.is_list() {
            return None;
        }
        match ty {
            DataType::Number if parse_number(&self.value).is_none() => Some("Nombre non reconnu (ex. 10, 1,5 Mo)"),
            DataType::Date if date_bounds(&self.value).is_none() => Some("Date non reconnue (ex. 01/05/2026, hier, lundi)"),
            _ => None,
        }
    }

    /// Whether a value answers the condition. A condition that says nothing (no value, a value that cannot be read)
    /// keeps everything
    pub fn matches(&self, ty: DataType, value: &Value) -> bool {
        let empty = match value {
            Value::None => true,
            Value::Text(t) => t.trim().is_empty(),
            Value::Num(_) => false,
        };
        match self.op {
            Op::Empty => return empty,
            Op::NotEmpty => return !empty,
            _ if !self.complete() || self.invalid(ty).is_some() => return true,
            _ => {}
        }
        let text = match value {
            Value::Text(t) => t.to_lowercase(),
            Value::Num(n) => n.to_string(),
            Value::None => String::new(),
        };
        // a value made of several (the tags: "a, b") answers for each of its parts
        let is = |wanted: &str| {
            let wanted = wanted.trim().to_lowercase();
            text == wanted || text.split(", ").any(|part| part == wanted)
        };
        let number = match value {
            Value::Num(n) => Some(*n),
            _ => None,
        };
        let compare = |op: Op| -> bool {
            let Some(n) = number else { return false };
            let (low, high) = match ty {
                DataType::Date => match date_bounds(&self.value) {
                    Some(b) => b,
                    None => return true,
                },
                _ => match parse_number(&self.value) {
                    Some(x) => (x, x),
                    None => return true,
                },
            };
            let exact = ty != DataType::Date;
            match op {
                Op::Is if exact => (n - low).abs() < 1e-9,
                Op::IsNot if exact => (n - low).abs() >= 1e-9,
                Op::Is => n >= low && n < high,
                Op::IsNot => !(n >= low && n < high),
                Op::Lt => n < low,
                Op::Ge => n >= low,
                Op::Gt if exact => n > low,
                Op::Le if exact => n <= low,
                Op::Gt => n >= high,
                Op::Le => n < high,
                _ => true,
            }
        };
        match (self.op, ty) {
            (Op::Contains, _) => text.contains(&self.value.trim().to_lowercase()),
            (Op::NotContains, _) => !text.contains(&self.value.trim().to_lowercase()),
            (Op::AnyOf, _) => self.items().iter().any(|i| is(i)),
            (Op::NoneOf, _) => !self.items().iter().any(|i| is(i)),
            (op, DataType::Number | DataType::Date) => compare(op),
            (Op::Is, _) => is(&self.value),
            (Op::IsNot, _) => !is(&self.value),
            _ => true,
        }
    }

    /// The condition in words: "Taille est au moins 1 Mo"
    pub fn describe(&self, title: &str, ty: DataType) -> String {
        let op = self.op.label(ty);
        if !self.op.needs_value() {
            return format!("{title} {op}");
        }
        let value = if self.op.is_list() { self.items().join(", ") } else { self.value.trim().to_owned() };
        let value = if value.is_empty() { "…".to_owned() } else { value };
        let value = if value.chars().count() > 28 { format!("{}…", value.chars().take(27).collect::<String>()) } else { value };
        format!("{title} {op} {value}")
    }
}

/// A filter of the bar: a condition, switched on or off, pinned under the header or not
#[derive(Clone, Debug, PartialEq)]
pub struct QuickFilter {
    pub cond: Condition,
    pub active: bool,
    /// shown as a chip under the header even when it is off
    pub pinned: bool,
}

impl QuickFilter {
    /// It keeps only the rows that answer it
    pub fn applies(&self) -> bool {
        self.active && self.cond.complete()
    }
}

/// A rule that colors the rows that answer its condition
#[derive(Clone, Debug, PartialEq)]
pub struct ColorRule {
    pub cond: Condition,
    pub color: Color32,
}

/// The colors a rule can take
pub const PALETTE: [Color32; 8] = [
    Color32::from_rgb(0xe5, 0x48, 0x4d),
    Color32::from_rgb(0xf0, 0x8c, 0x2e),
    Color32::from_rgb(0xe8, 0xc5, 0x2a),
    Color32::from_rgb(0x46, 0xa7, 0x58),
    Color32::from_rgb(0x2a, 0xa5, 0xa0),
    Color32::from_rgb(0x3e, 0x7b, 0xe6),
    Color32::from_rgb(0x8e, 0x5b, 0xd9),
    Color32::from_rgb(0xd9, 0x5b, 0xa6),
];

/// The height of the band under the header
pub const BAND_H: f32 = 30.0;

/// Something of the bar applies to the view (a filter, a second key of sort, a group, a color) or a filter is pinned
pub fn active(state: &ColumnsState) -> bool {
    state.filters.values().any(|f| !f.is_empty())
        || state.quick.iter().any(|q| q.applies() || q.pinned)
        || !state.then_by.is_empty()
        || !state.group.is_empty()
        || !state.colors.is_empty()
}

/// The band is shown: something applies, or the bar was asked for
pub fn shown(state: &ColumnsState) -> bool {
    state.bar || active(state)
}

/// The room of the band under the header (0 when it is not shown)
pub fn band_height(state: &ColumnsState) -> f32 {
    if shown(state) {
        BAND_H
    } else {
        0.0
    }
}

/// The title of a column of the view
pub fn title_of(state: &ColumnsState, key: &str) -> String {
    match state.catalog.iter().find(|(k, _)| k == key) {
        Some((_, title)) => title.clone(),
        None if key == "name" => "Nom".to_owned(),
        None => key.to_owned(),
    }
}

/// A column that sorts, filters and colors
#[derive(Clone)]
struct Col {
    key: String,
    title: String,
    ty: DataType,
}

/// The columns that sort, filter and color, in the order of the catalog
fn columns(state: &ColumnsState) -> Vec<Col> {
    let mut out: Vec<Col> = vec![];
    if state.catalog_types.contains_key("name") && !state.catalog.iter().any(|(k, _)| k == "name") {
        out.push(Col { key: "name".to_owned(), title: title_of(state, "name"), ty: DataType::Text });
    }
    out.extend(state.catalog.iter().filter_map(|(k, t)| Some(Col { key: k.clone(), title: t.clone(), ty: *state.catalog_types.get(k)? })));
    out
}

fn col<'a>(cols: &'a [Col], key: &str) -> Option<&'a Col> {
    cols.iter().find(|c| c.key == key)
}

/// The rows kept by the filters of the bar that apply. `value` gives the value of the row in a column
pub fn keeps(state: &ColumnsState, value: &mut dyn FnMut(&str) -> Value) -> bool {
    state.quick.iter().filter(|q| q.applies()).all(|q| match state.catalog_types.get(&q.cond.key) {
        Some(ty) => q.cond.matches(*ty, &value(&q.cond.key)),
        None => true,
    })
}

/// The color of a row: the one of the first rule that it answers (a rule that says nothing colors nothing)
pub fn color_of(state: &ColumnsState, value: &mut dyn FnMut(&str) -> Value) -> Option<Color32> {
    state.colors.iter().filter(|r| r.cond.complete()).find_map(|r| {
        let ty = state.catalog_types.get(&r.cond.key)?;
        if r.cond.invalid(*ty).is_some() {
            return None;
        }
        r.cond.matches(*ty, &value(&r.cond.key)).then_some(r.color)
    })
}

/// Paints the color of a row: a light fill and a line at its left
pub fn paint_row_color(painter: &egui::Painter, row: Rect, color: Color32) {
    painter.rect_filled(row, 0.0, color.gamma_multiply(0.16));
    painter.rect_filled(Rect::from_min_size(row.min, vec2(3.0, row.height())), 0.0, color);
}

/// What a filter of a header keeps, in a few words
fn summary(ty: DataType, f: &Filter) -> String {
    match ty {
        DataType::Text => format!("contient « {} »", f.text.trim()),
        DataType::Choice => match &f.choices {
            None => "tout".to_owned(),
            Some(set) if set.is_empty() => "aucun".to_owned(),
            Some(set) => {
                let mut values: Vec<&String> = set.iter().collect();
                let more = values.len().saturating_sub(2);
                values.truncate(2);
                let mut text = values.iter().map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                if more > 0 {
                    text.push_str(&format!(" +{more}"));
                }
                text
            }
        },
        DataType::Number | DataType::Date => match (f.min.trim(), f.max.trim()) {
            (min, "") => format!("≥ {min}"),
            ("", max) => format!("≤ {max}"),
            (min, max) => format!("{min} – {max}"),
        },
    }
}

fn arrow(ascending: bool) -> &'static str {
    if ascending {
        "↑"
    } else {
        "↓"
    }
}

/// What was done on a chip
struct ChipOut {
    clicked: bool,
    removed: bool,
    switched: bool,
    rect: Rect,
}

/// A chip of the band: a switch (a filter), a swatch (a color), its text, a cross
fn chip(ui: &mut egui::Ui, id: Id, switch: Option<bool>, swatch: Option<Color32>, text: &str, tip: &str) -> ChipOut {
    let font = egui::TextStyle::Small.resolve(ui.style());
    let on = switch.unwrap_or(true);
    let ink = if on { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let lead = if switch.is_some() { 26.0 } else if swatch.is_some() { 14.0 } else { 0.0 };
    let size = vec2(8.0 + lead + galley.size().x + 6.0 + 14.0 + 6.0, 22.0);
    let (rect, body) = ui.allocate_exact_size(size, Sense::click());
    let cross = Rect::from_center_size(pos2(rect.right() - 6.0 - 7.0, rect.center().y), vec2(14.0, 14.0));
    let cross_hit = ui.interact(cross, id.with("cross"), Sense::click());
    let knob = Rect::from_min_size(pos2(rect.left() + 8.0, rect.center().y - 6.0), vec2(21.0, 12.0));
    let knob_hit = switch.map(|_| ui.interact(knob.expand(2.0), id.with("switch"), Sense::click()));
    let accent = ui.visuals().selection.bg_fill;
    let over_part = cross_hit.hovered() || knob_hit.as_ref().is_some_and(|k| k.hovered());
    let (fill, stroke) = if on {
        (if body.hovered() && !over_part { accent.gamma_multiply(0.28) } else { accent.gamma_multiply(0.16) }, accent.gamma_multiply(0.45))
    } else {
        (if body.hovered() && !over_part { ui.visuals().widgets.hovered.weak_bg_fill } else { Color32::TRANSPARENT }, ui.visuals().widgets.noninteractive.bg_stroke.color)
    };
    ui.painter().rect(rect, rect.height() / 2.0, fill, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    let mut x = rect.left() + 8.0;
    if switch.is_some() {
        let v = ui.visuals();
        let r = knob.height() / 2.0;
        ui.painter().rect_filled(knob, r, if on { v.selection.bg_fill } else { v.widgets.inactive.bg_fill });
        let cx = if on { knob.right() - r } else { knob.left() + r };
        ui.painter().circle_filled(pos2(cx, knob.center().y), r - 2.0, Color32::WHITE);
        x += lead;
    } else if let Some(color) = swatch {
        ui.painter().circle_filled(pos2(x + 4.0, rect.center().y), 4.0, color);
        x += lead;
    }
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    let cross_ink = if cross_hit.hovered() { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    if cross_hit.hovered() {
        ui.painter().circle_filled(cross.center(), 7.0, ui.visuals().text_color().gamma_multiply(0.12));
    }
    let (d, c) = (3.0, cross.center());
    ui.painter().line_segment([c + vec2(-d, -d), c + vec2(d, d)], Stroke::new(1.2, cross_ink));
    ui.painter().line_segment([c + vec2(-d, d), c + vec2(d, -d)], Stroke::new(1.2, cross_ink));
    let removed = cross_hit.on_hover_text("Retirer").clicked();
    let switched = knob_hit.is_some_and(|k| k.on_hover_text(if on { "Désactiver" } else { "Activer" }).clicked());
    let body = body.on_hover_text(tip);
    if body.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ChipOut { clicked: body.clicked() && !over_part, removed, switched, rect }
}

/// A flat button of the bar; `active`: something of its menu applies
fn bar_button(ui: &mut egui::Ui, title: &str, active: bool, open: bool) -> egui::Response {
    let color = if active { ui.visuals().hyperlink_color } else { ui.visuals().text_color() };
    let text = RichText::new(if active { format!("{title} •") } else { title.to_owned() }).color(color);
    ui.add(egui::Button::new(text).frame(open).small())
}

/// The band under the header (in `rect`, when it is shown) and the menu of the bar that is open. Called at every frame
/// by the views, after the header; `choices` gives the values of a column of choices
pub fn band(ui: &mut egui::Ui, id: Id, rect: Rect, state: &mut ColumnsState, opts: HeaderOptions, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    let id = id.with("view-bar");
    let mut toggle_menu: Option<(BarMenu, Pos2)> = None;
    let open = state.bar_popup.map(|(m, _)| m);
    if shown(state) && rect.height() > 0.0 {
        let mut band_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
        band_ui.shrink_clip_rect(rect);
        let ui = &mut band_ui;
        ui.spacing_mut().item_spacing.x = 6.0;
        if state.bar {
            if !opts.groups.is_empty() {
                let b = bar_button(ui, "Lignes", !state.group.is_empty(), open == Some(BarMenu::Lines));
                if b.clicked() {
                    toggle_menu = Some((BarMenu::Lines, b.rect.left_bottom()));
                }
            }
            if opts.settings && !state.catalog.is_empty() {
                let b = bar_button(ui, "Champs", false, state.settings_at.is_some());
                if b.clicked() {
                    state.settings_at = Some(b.rect.left_bottom() + vec2(0.0, 2.0));
                }
            }
            let filters = state.filters.values().any(|f| !f.is_empty()) || state.quick.iter().any(|q| q.applies());
            let b = bar_button(ui, "Filtre", filters, open == Some(BarMenu::Filter));
            if b.clicked() {
                toggle_menu = Some((BarMenu::Filter, b.rect.left_bottom()));
            }
            let b = bar_button(ui, "Tri", !state.then_by.is_empty(), open == Some(BarMenu::Sort));
            if b.clicked() {
                toggle_menu = Some((BarMenu::Sort, b.rect.left_bottom()));
            }
            let b = bar_button(ui, "Couleur", !state.colors.is_empty(), open == Some(BarMenu::Color));
            if b.clicked() {
                toggle_menu = Some((BarMenu::Color, b.rect.left_bottom()));
            }
            if active(state) {
                ui.add_space(2.0);
                let x = ui.cursor().left();
                ui.painter().vline(x, rect.y_range().shrink(8.0), Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));
                ui.add_space(6.0);
            }
        }
        // the chips: what applies, and the filters pinned
        if !state.group.is_empty() {
            let title = opts.groups.iter().find(|(k, _)| *k == state.group).map_or(state.group.as_str(), |(_, t)| t).to_owned();
            let c = chip(ui, id.with("chip-group"), None, None, &format!("Groupé par {}", title.to_lowercase()), "Grouper les lignes");
            if c.clicked {
                toggle_menu = Some((BarMenu::Lines, c.rect.left_bottom()));
            }
            if c.removed {
                state.group.clear();
            }
        }
        let mut removed = None;
        for n in 0..state.quick.len() {
            let q = &state.quick[n];
            if !(q.pinned || q.applies()) {
                continue;
            }
            let ty = state.catalog_types.get(&q.cond.key).copied().unwrap_or(DataType::Text);
            let text = q.cond.describe(&title_of(state, &q.cond.key), ty);
            let c = chip(ui, id.with(("chip-quick", n)), Some(q.active), None, &text, "Modifier les filtres");
            if c.clicked {
                toggle_menu = Some((BarMenu::Filter, c.rect.left_bottom()));
            }
            if c.switched {
                state.quick[n].active = !state.quick[n].active;
            }
            if c.removed {
                removed = Some(n);
            }
        }
        if let Some(n) = removed {
            state.quick.remove(n);
        }
        let keys: Vec<String> = state.filters.iter().filter(|(_, f)| !f.is_empty()).map(|(k, _)| k.clone()).collect();
        for key in keys {
            let ty = state.catalog_types.get(&key).copied().unwrap_or(DataType::Text);
            let text = format!("{} : {}", title_of(state, &key), summary(ty, &state.filters[&key]));
            let c = chip(ui, id.with(("chip-filter", &key)), None, None, &text, "Filtre de l’en-tête : modifiable par l’entonnoir de la colonne");
            if c.clicked {
                toggle_menu = Some((BarMenu::Filter, c.rect.left_bottom()));
            }
            if c.removed {
                state.filters.remove(&key);
            }
        }
        if !state.then_by.is_empty() {
            let first = if state.sort_key.is_empty() { "name".to_owned() } else { state.sort_key.clone() };
            let mut parts = vec![format!("{} {}", title_of(state, &first), arrow(state.ascending))];
            parts.extend(state.then_by.iter().map(|(k, asc)| format!("{} {}", title_of(state, k), arrow(*asc))));
            let c = chip(ui, id.with("chip-sort"), None, None, &format!("Tri : {}", parts.join(", ")), "Modifier le tri");
            if c.clicked {
                toggle_menu = Some((BarMenu::Sort, c.rect.left_bottom()));
            }
            if c.removed {
                state.then_by.clear();
            }
        }
        if !state.colors.is_empty() {
            let n = state.colors.len();
            let text = if n == 1 {
                let ty = state.catalog_types.get(&state.colors[0].cond.key).copied().unwrap_or(DataType::Text);
                state.colors[0].cond.describe(&title_of(state, &state.colors[0].cond.key), ty)
            } else {
                format!("Couleur : {n} règles")
            };
            let c = chip(ui, id.with("chip-color"), None, Some(state.colors[0].color), &text, "Modifier les couleurs");
            if c.clicked {
                toggle_menu = Some((BarMenu::Color, c.rect.left_bottom()));
            }
            if c.removed {
                state.colors.clear();
            }
        }
        if state.bar {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if crate::icons::close_button(ui).on_hover_text("Masquer la barre de vue").clicked() {
                    state.bar = false;
                }
            });
        }
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));
    }
    let popup_id = id.with("popup");
    if let Some((menu, at)) = toggle_menu {
        if open == Some(menu) {
            state.bar_popup = None;
            egui::Popup::close_id(ui.ctx(), popup_id);
        } else {
            state.bar_popup = Some((menu, at + vec2(0.0, 4.0)));
            state.bar_popup_new = true;
        }
    }
    popup(ui, id, popup_id, state, opts, choices);
}

/// The menu of the bar that is open: a menu of egui, so the lists that open inside it keep it open
fn popup(ui: &mut egui::Ui, id: Id, popup_id: Id, state: &mut ColumnsState, opts: HeaderOptions, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    let Some((menu, at)) = state.bar_popup else { return };
    // the widgets of the menu have the look of the app (framed lists), not the flat one of the items of a menu
    let widgets = ui.ctx().global_style().visuals.widgets.clone();
    let command = std::mem::take(&mut state.bar_popup_new).then_some(egui::SetOpenCommand::Bool(true));
    egui::Popup::new(popup_id, ui.ctx().clone(), egui::PopupAnchor::Position(at), ui.layer_id())
        .kind(egui::PopupKind::Menu)
        .layout(Layout::top_down_justified(Align::Min))
        .style(finder_style::style::menu_style())
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .open_memory(command)
        .show(|ui| {
            ui.style_mut().visuals.widgets = widgets;
            // compact, like the menus of the bar of a `.vues`
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.min(20.0);
            match menu {
                BarMenu::Lines => lines_menu(ui, state, opts),
                BarMenu::Filter => filter_menu(ui, id, state, choices),
                BarMenu::Sort => sort_menu(ui, id, state),
                BarMenu::Color => color_menu(ui, id, state, choices),
            }
        });
    if !egui::Popup::is_id_open(ui.ctx(), popup_id) {
        state.bar_popup = None;
    }
}

/// A list of the columns that opens in the menu; the column picked
fn pick_column(ui: &mut egui::Ui, id: Id, shown: &str, cols: &[Col], skip: &[String], width: f32) -> Option<String> {
    let mut picked = None;
    MenuCombo::new(id).selected_text(shown).width(width).show_ui(ui, |ui| {
        let q = search_box(ui, id.with("search"), "Chercher une colonne…");
        ScrollArea::vertical().id_salt(id.with("list")).max_height(list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
            for c in cols.iter().filter(|c| !skip.contains(&c.key) && matches_search(&q, &c.title, &c.key)) {
                if ui.selectable_label(false, &c.title).clicked() {
                    picked = Some(c.key.clone());
                }
            }
        });
    });
    picked
}

/// A title of a menu with its button *+ Ajouter* at the right: the column picked
fn section_head(ui: &mut egui::Ui, id: Id, title: &str, tip: &str, cols: &[Col]) -> Option<String> {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong()).on_hover_text(tip);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| pick_column(ui, id.with("add"), "+ Ajouter", cols, &[], 100.0)).inner
    })
    .inner
}

/// The value of a condition: the values of a column of choices (one, or a list of boxes), else a text
fn value_ui(ui: &mut egui::Ui, id: Id, cond: &mut Condition, ty: DataType, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    // a value made of several (the tags of an item: "a, b") gives each of its parts once
    let mut options: Vec<String> = vec![];
    if ty == DataType::Choice && !matches!(cond.op, Op::Contains | Op::NotContains) {
        for value in choices(&cond.key) {
            for part in value.split(", ").map(str::trim).filter(|p| !p.is_empty()) {
                if !options.iter().any(|o| o == part) {
                    options.push(part.to_owned());
                }
            }
        }
    }
    if !options.is_empty() && cond.op.is_list() {
        let current = cond.items();
        let shown = if current.is_empty() { "Choisir…".to_owned() } else { current.join(", ") };
        let shown = if shown.chars().count() > 24 { format!("{}…", shown.chars().take(23).collect::<String>()) } else { shown };
        let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        SubMenuButton::from_button(egui::Button::new(shown).min_size(vec2(140.0, 0.0)).right_text(SubMenuButton::arrow_atom(None))).config(config).ui(ui, |ui| {
            let q = search_box(ui, id.with("search"), "Chercher…");
            ScrollArea::vertical().id_salt(id.with("list")).max_height(list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
                for o in options.iter().filter(|o| matches_search(&q, o, o)) {
                    let mut on = current.contains(o);
                    if ui.checkbox(&mut on, o).changed() {
                        let mut next: Vec<&String> = options.iter().filter(|x| if *x == o { on } else { current.contains(*x) }).collect();
                        next.extend(current.iter().filter(|c| !options.contains(c)));
                        cond.value = next.into_iter().cloned().collect::<Vec<_>>().join("\n");
                    }
                }
            });
        });
        return;
    }
    let hint = match ty {
        DataType::Number => "ex. 10 Ko",
        DataType::Date => "ex. 01/05/2026, hier",
        _ => "Valeur…",
    };
    ui.add(egui::TextEdit::singleline(&mut cond.value).hint_text(hint).desired_width(140.0));
}

/// What a row of conditions asked
enum RowAction {
    Remove,
}

/// A row: `[switch] Où [colonne] [opérateur] [valeur] [📌] [✕]` for a filter, `[●] Si [colonne] …` for a color
fn rule_row(
    ui: &mut egui::Ui,
    id: Id,
    n: usize,
    cols: &[Col],
    cond: &mut Condition,
    flags: Option<(&mut bool, &mut bool)>,
    color: Option<&mut Color32>,
    choices: &mut dyn FnMut(&str) -> Vec<String>,
) -> Option<RowAction> {
    let mut action = None;
    let ty = col(cols, &cond.key).map_or(DataType::Text, |c| c.ty);
    let title = col(cols, &cond.key).map_or_else(|| cond.key.clone(), |c| c.title.clone());
    ui.horizontal(|ui| {
        let mut pinned = None;
        if let Some((active, pin)) = flags {
            toggle(ui, active).on_hover_text(if *active { "Désactiver ce filtre" } else { "Activer ce filtre" });
            ui.label(if n == 0 { "Où" } else { "et" });
            pinned = Some(pin);
        }
        if let Some(color) = color {
            color_swatch(ui, color);
            ui.label("Si");
        }
        if let Some(key) = pick_column(ui, id.with(("field", n)), &title, cols, &[], 130.0) {
            if key != cond.key {
                let ty = col(cols, &key).map_or(DataType::Text, |c| c.ty);
                *cond = Condition::new(&key, ty);
            }
        }
        let op_label = cond.op.label(ty);
        MenuCombo::new(id.with(("op", n))).selected_text(op_label).width(120.0).show_ui(ui, |ui| {
            for op in Op::ops(ty) {
                if ui.selectable_label(cond.op == *op, op.label(ty)).clicked() && cond.op != *op {
                    // a list becomes its first item for an operator of one value
                    if cond.op.is_list() && !op.is_list() {
                        cond.value = cond.items().into_iter().next().unwrap_or_default();
                    }
                    cond.op = *op;
                }
            }
        });
        if cond.op.needs_value() {
            value_ui(ui, id.with(("value", n)), cond, ty, choices);
        }
        if let Some(pin) = pinned {
            let side = ui.text_style_height(&egui::TextStyle::Body);
            let tint = if *pin { ui.visuals().hyperlink_color } else { ui.visuals().weak_text_color() };
            let image = egui::Image::from_bytes("bytes://finder-columns-pin.svg", ICON_PIN).tint(tint).fit_to_exact_size(vec2(side, side));
            if ui.add(egui::Button::image(image).frame(false)).on_hover_text(if *pin { "Désépingler (ne plus montrer sous l’en-tête)" } else { "Épingler sous l’en-tête" }).clicked() {
                *pin = !*pin;
            }
        }
        if crate::icons::close_button(ui).on_hover_text("Supprimer").clicked() {
            action = Some(RowAction::Remove);
        }
    });
    if let Some(error) = cond.invalid(ty) {
        ui.colored_label(ui.visuals().error_fg_color, RichText::new(error).small());
    }
    action
}

const ICON_PIN: &[u8] = include_bytes!("../../../assets/icons/pin.svg");

/// The color of a rule: a swatch that opens the palette
fn color_swatch(ui: &mut egui::Ui, current: &mut Color32) {
    let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let r = SubMenuButton::from_button(egui::Button::new("    ").frame(false)).config(config).ui(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(100.0);
            for color in PALETTE {
                let (rect, response) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                ui.painter().circle_filled(rect.center(), 8.0, color);
                if color == *current {
                    ui.painter().circle_stroke(rect.center(), 9.5, Stroke::new(1.5, ui.visuals().strong_text_color()));
                }
                if response.clicked() {
                    *current = color;
                }
            }
        });
    });
    ui.painter().circle_filled(r.0.rect.center(), 7.0, *current);
    r.0.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Couleur de la règle"));
}

fn lines_menu(ui: &mut egui::Ui, state: &mut ColumnsState, opts: HeaderOptions) {
    ui.label(RichText::new("Grouper par").strong());
    ui.selectable_value(&mut state.group, String::new(), "Aucun groupe");
    for (key, title) in opts.groups {
        ui.selectable_value(&mut state.group, (*key).to_owned(), *title);
    }
}

fn filter_menu(ui: &mut egui::Ui, id: Id, state: &mut ColumnsState, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    ui.set_min_width(520.0);
    let cols = columns(state);
    let tip = "Les filtres ne gardent que les lignes qui y répondent. Un filtre épinglé reste sous l’en-tête : un clic sur son interrupteur l’active ou le désactive";
    if let Some(key) = section_head(ui, id.with("filters"), "Filtres", tip, &cols) {
        let ty = col(&cols, &key).map_or(DataType::Text, |c| c.ty);
        state.quick.push(QuickFilter { cond: Condition::new(&key, ty), active: true, pinned: false });
    }
    if state.quick.is_empty() {
        ui.label(RichText::new("Aucun filtre : « + Ajouter » en choisit la colonne.").weak());
    }
    let mut remove = None;
    for (n, q) in state.quick.iter_mut().enumerate() {
        let QuickFilter { cond, active, pinned } = q;
        if let Some(RowAction::Remove) = rule_row(ui, id.with("quick"), n, &cols, cond, Some((active, pinned)), None, choices) {
            remove = Some(n);
        }
    }
    if let Some(n) = remove {
        state.quick.remove(n);
    }
    // the filters of the funnels of the header: shown here, changed there
    let keys: Vec<String> = state.filters.iter().filter(|(_, f)| !f.is_empty()).map(|(k, _)| k.clone()).collect();
    if !keys.is_empty() {
        ui.separator();
        ui.label(RichText::new("Filtres des en-têtes").strong()).on_hover_text("Posés par l’entonnoir d’une colonne, qui les modifie");
        for key in keys {
            let ty = state.catalog_types.get(&key).copied().unwrap_or(DataType::Text);
            let text = format!("{} : {}", title_of(state, &key), summary(ty, &state.filters[&key]));
            ui.horizontal(|ui| {
                ui.label(text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if crate::icons::close_button(ui).on_hover_text("Retirer ce filtre").clicked() {
                        state.filters.remove(&key);
                    }
                });
            });
        }
    }
}

fn sort_menu(ui: &mut egui::Ui, id: Id, state: &mut ColumnsState) {
    ui.set_min_width(360.0);
    let cols = columns(state);
    if state.sort_key.is_empty() {
        state.sort_key = "name".to_owned();
    }
    let taken: Vec<String> = std::iter::once(state.sort_key.clone()).chain(state.then_by.iter().map(|(k, _)| k.clone())).collect();
    let tip = "Les critères suivants départagent les lignes que les premiers laissent égales. Le clic sur un titre de colonne change le premier";
    if let Some(key) = section_head(ui, id.with("sort"), "Trier", tip, &cols.iter().filter(|c| !taken.contains(&c.key)).cloned().collect::<Vec<_>>()) {
        state.then_by.push((key, true));
    }
    let mut removed = None;
    for row in 0..1 + state.then_by.len() {
        let (key, ascending) = if row == 0 { (state.sort_key.clone(), state.ascending) } else { state.then_by[row - 1].clone() };
        let title = col(&cols, &key).map_or_else(|| title_of(state, &key), |c| c.title.clone());
        let others: Vec<String> = taken.iter().filter(|k| **k != key).cloned().collect();
        ui.horizontal(|ui| {
            ui.add_sized(vec2(52.0, 20.0), egui::Label::new(if row == 0 { "Par" } else { "puis par" }));
            if let Some(picked) = pick_column(ui, id.with(("sort-field", row)), &title, &cols, &others, 140.0) {
                if row == 0 {
                    state.sort_key = picked;
                } else {
                    state.then_by[row - 1].0 = picked;
                }
            }
            let direction = if ascending { "↑ Croissant" } else { "↓ Décroissant" };
            if ui.add(egui::Button::new(direction).min_size(vec2(110.0, 0.0))).clicked() {
                if row == 0 {
                    state.ascending = !state.ascending;
                } else {
                    state.then_by[row - 1].1 = !ascending;
                }
            }
            if row > 0 && crate::icons::close_button(ui).on_hover_text("Retirer ce critère").clicked() {
                removed = Some(row - 1);
            }
        });
    }
    if let Some(i) = removed {
        state.then_by.remove(i);
    }
}

fn color_menu(ui: &mut egui::Ui, id: Id, state: &mut ColumnsState, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    ui.set_min_width(500.0);
    let cols = columns(state);
    let tip = "Une règle colore les lignes qui répondent à sa condition ; la première qui répond donne sa couleur";
    if let Some(key) = section_head(ui, id.with("colors"), "Couleurs", tip, &cols) {
        let ty = col(&cols, &key).map_or(DataType::Text, |c| c.ty);
        let color = PALETTE[state.colors.len() % PALETTE.len()];
        state.colors.push(ColorRule { cond: Condition::new(&key, ty), color });
    }
    if state.colors.is_empty() {
        ui.label(RichText::new("Aucune règle : « + Ajouter » en choisit la colonne.").weak());
    }
    let mut remove = None;
    for (n, rule) in state.colors.iter_mut().enumerate() {
        let ColorRule { cond, color } = rule;
        if let Some(RowAction::Remove) = rule_row(ui, id.with("color"), n, &cols, cond, None, Some(color), choices) {
            remove = Some(n);
        }
    }
    if let Some(n) = remove {
        state.colors.remove(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cond(op: Op, value: &str) -> Condition {
        Condition { key: "k".into(), op, value: value.into() }
    }

    #[test]
    fn a_condition_reads_its_value_by_the_type_of_the_column() {
        let text = Value::Text("Rapport final.pdf".into());
        assert!(cond(Op::Contains, "final").matches(DataType::Text, &text));
        assert!(!cond(Op::NotContains, "FINAL").matches(DataType::Text, &text));
        assert!(cond(Op::Is, "rapport final.pdf").matches(DataType::Text, &text));
        let size = Value::Num(2_000_000.0);
        assert!(cond(Op::Ge, "1 Mo").matches(DataType::Number, &size));
        assert!(!cond(Op::Lt, "1 Mo").matches(DataType::Number, &size));
        assert!(cond(Op::Is, "2 Mo").matches(DataType::Number, &size));
        // the tags: a value made of several answers for each of them
        let tags = Value::Text("Urgent, Client".into());
        assert!(cond(Op::AnyOf, "Client\nAutre").matches(DataType::Choice, &tags));
        assert!(!cond(Op::NoneOf, "client").matches(DataType::Choice, &tags));
        assert!(cond(Op::Empty, "").matches(DataType::Choice, &Value::None));
        assert!(cond(Op::NotEmpty, "").matches(DataType::Choice, &tags));
    }

    #[test]
    fn a_day_keeps_its_whole_day() {
        let (start, end) = date_bounds("01/05/2026").expect("a day");
        let noon = Value::Num(start + 12.0 * 3600.0);
        assert!(cond(Op::Is, "01/05/2026").matches(DataType::Date, &noon));
        assert!(cond(Op::Le, "01/05/2026").matches(DataType::Date, &noon));
        assert!(!cond(Op::Gt, "01/05/2026").matches(DataType::Date, &noon));
        assert!(cond(Op::Gt, "01/05/2026").matches(DataType::Date, &Value::Num(end)));
        assert!(cond(Op::Lt, "01/05/2026").matches(DataType::Date, &Value::Num(start - 1.0)));
    }

    #[test]
    fn a_condition_that_says_nothing_keeps_everything() {
        let v = Value::Num(3.0);
        assert!(cond(Op::Ge, "").matches(DataType::Number, &v));
        assert!(cond(Op::Ge, "beaucoup").matches(DataType::Number, &v));
        assert!(cond(Op::Ge, "beaucoup").invalid(DataType::Number).is_some());
        assert!(!cond(Op::Ge, "").complete());
    }
}
