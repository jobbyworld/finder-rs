//! The bar of a file view (the list, the tree): the rules of the view that the header does not show.
//!
//! ```text
//! (# Taille est au moins 1 Mo)  (⇅ Type ↑, Nom ↑)  (● Couleur : 2 règles)     [≡ Lignes] [◐ Champs] [⏷ Filtre •] [⇅ Tri] [🎨 Couleur]  ×
//! ```
//!
//! * Nothing applies and the bar was not asked for: no band at all, the header does what it does (a click sorts, the
//!   funnel filters, a right click opens the columns).
//! * Something applies (a filter, a second key of sort, a group, a color) or a filter is pinned: a thin band above the
//!   header shows it as chips (the icon of the type of the column, the condition). A click on a chip opens its menu, a
//!   cross shows under the pointer that removes it, a pinned filter has a small switch at its left that turns it on or
//!   off (a pinned filter switched off is grey); the band goes once nothing applies.
//! * The bar asked for (`ColumnsState::bar`, the action *Barre de vue* or the right click on the header): the buttons
//!   of the menus (an SVG icon and a title, in the accent with a dot when something of theirs applies) are at the
//!   right, and a cross at the right end hides it.
//!
//! The filters and the colors are written like the quick filters of a `.vues`: *Où [colonne] [opérateur] [valeur]*, a
//! switch and a pin for a filter, a color for a rule of color. The menus are menus of egui: the lists of columns, of
//! operators and of values open inside them ([`MenuCombo`]).

use egui::containers::menu::SubMenuButton;
use egui::{self, pos2, vec2, Align, Color32, Id, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Stroke};

use crate::columns::{parse_number, ColumnsState, DataType, Filter, HeaderOptions, Value};
use crate::menu_list::{list_height, matches_search, search_box, sectioned_list, toggle, MenuCombo, PickItem};

/// A menu of the bar
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarMenu {
    /// the groups of the rows
    Lines,
    Filter,
    Sort,
    Color,
    /// the value of a pinned filter (its index in `quick`): only the control of the value
    Value(usize),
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

    /// Every operator, in the order of [`Op::key`]
    pub const ALL: [Op; 12] =
        [Op::Contains, Op::NotContains, Op::Is, Op::IsNot, Op::Lt, Op::Le, Op::Gt, Op::Ge, Op::AnyOf, Op::NoneOf, Op::Empty, Op::NotEmpty];

    /// The name of the operator kept between two runs
    pub fn key(self) -> &'static str {
        use Op::*;
        match self {
            Contains => "contains",
            NotContains => "not_contains",
            Is => "is",
            IsNot => "is_not",
            Lt => "lt",
            Le => "le",
            Gt => "gt",
            Ge => "ge",
            AnyOf => "any_of",
            NoneOf => "none_of",
            Empty => "empty",
            NotEmpty => "not_empty",
        }
    }

    pub fn from_key(key: &str) -> Option<Op> {
        Op::ALL.into_iter().find(|op| op.key() == key)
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

/// A filter of the bar: a condition, switched on or off, pinned above the header or not
#[derive(Clone, Debug, PartialEq)]
pub struct QuickFilter {
    pub cond: Condition,
    pub active: bool,
    /// shown as a chip above the header even when it is off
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

/// The height of the band above the header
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

/// The room of the band above the header (0 when it is not shown)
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
    /// the group of a property; empty for the columns of the files
    section: String,
}

/// The columns that sort, filter and color, in the order of the catalog
fn columns(state: &ColumnsState) -> Vec<Col> {
    let mut out: Vec<Col> = vec![];
    if state.catalog_types.contains_key("name") && !state.catalog.iter().any(|(k, _)| k == "name") {
        out.push(Col { key: "name".to_owned(), title: title_of(state, "name"), ty: DataType::Text, section: String::new() });
    }
    out.extend(state.catalog.iter().filter_map(|(k, t)| Some(Col { key: k.clone(), title: t.clone(), ty: *state.catalog_types.get(k)?, section: state.catalog_groups.get(k).cloned().unwrap_or_default() })));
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
/// The color of a rule on a tile of the icon view: a light fill and a thin frame of the color
pub fn paint_tile_color(painter: &egui::Painter, tile: Rect, radius: f32, color: Color32) {
    let r = tile.shrink(2.0);
    painter.rect_filled(r, radius, color.gamma_multiply(0.16));
    painter.rect_stroke(r, radius, Stroke::new(1.5, color.gamma_multiply(0.8)), egui::StrokeKind::Inside);
}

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

/// An icon of the bar (`assets/icons`, white strokes tinted at the drawing)
type Icon = (&'static str, &'static [u8]);

const ICON_ROWS: Icon = ("bytes://view-bar/rows.svg", include_bytes!("../../../assets/icons/rows.svg"));
const ICON_FIELDS: Icon = ("bytes://view-bar/toggle.svg", include_bytes!("../../../assets/icons/toggle.svg"));
const ICON_FILTER: Icon = ("bytes://view-bar/filter.svg", include_bytes!("../../../assets/icons/filter.svg"));
const ICON_SORT: Icon = ("bytes://view-bar/sort.svg", include_bytes!("../../../assets/icons/sort.svg"));
const ICON_COLOR: Icon = ("bytes://view-bar/palette.svg", include_bytes!("../../../assets/icons/palette.svg"));
const ICON_GROUP: Icon = ("bytes://view-bar/group.svg", include_bytes!("../../../assets/icons/group.svg"));
const ICON_TEXT: Icon = ("bytes://view-bar/text-type.svg", include_bytes!("../../../assets/icons/text-type.svg"));
const ICON_NUMBER: Icon = ("bytes://view-bar/hash.svg", include_bytes!("../../../assets/icons/hash.svg"));
const ICON_DATE: Icon = ("bytes://view-bar/calendar.svg", include_bytes!("../../../assets/icons/calendar.svg"));
const ICON_CHOICE: Icon = ("bytes://view-bar/select.svg", include_bytes!("../../../assets/icons/select.svg"));
const ICON_CLOSE: Icon = ("bytes://view-bar/close.svg", include_bytes!("../../../assets/icons/close.svg"));

/// The icon of a type of column: Tt, #, a calendar, a list of choices
fn type_icon(ty: DataType) -> Icon {
    match ty {
        DataType::Text => ICON_TEXT,
        DataType::Number => ICON_NUMBER,
        DataType::Date => ICON_DATE,
        DataType::Choice => ICON_CHOICE,
    }
}

fn paint_icon(ui: &egui::Ui, icon: Icon, center: Pos2, side: f32, tint: Color32) {
    let rect = Rect::from_center_size(center, vec2(side, side));
    egui::Image::from_bytes(icon.0, icon.1).tint(tint).fit_to_exact_size(rect.size()).paint_at(ui, rect);
}

/// What leads the text of a chip
enum Lead {
    Icon(Icon),
    Swatch(Color32),
}

/// What was done on a chip
struct ChipOut {
    clicked: bool,
    removed: bool,
    /// its switch was clicked
    switched: bool,
    rect: Rect,
}

/// A chip of the band: `[icone] Nom contient test`, framed in the accent when it applies, grey when it is off (a
/// pinned filter switched off). `switch`: a pinned filter has a small switch at its left that turns it on or off. Under
/// the pointer a cross at its right removes it
fn chip(ui: &mut egui::Ui, id: Id, switch: Option<bool>, lead: Lead, text: &str, on: bool, tip: &str) -> ChipOut {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let accent = ui.visuals().hyperlink_color;
    let ink = if on { accent } else { ui.visuals().weak_text_color() };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let (pad, icon, gap, end) = (8.0, 14.0, 5.0, 14.0);
    let knob_w = if switch.is_some() { 18.0 + gap } else { 0.0 };
    let size = vec2(pad + knob_w + icon + gap + galley.size().x + gap + end + pad - 2.0, 24.0);
    let (rect, body) = ui.allocate_exact_size(size, Sense::click());
    let cross = Rect::from_center_size(pos2(rect.right() - pad + 2.0 - end / 2.0, rect.center().y), vec2(end + 2.0, end + 2.0));
    let cross_hit = crate::a11y::name(ui.interact(cross, id.with("cross"), Sense::click()), &format!("Retirer {text}"));
    let knob = Rect::from_min_size(pos2(rect.left() + pad, rect.center().y - 5.0), vec2(18.0, 10.0));
    let knob_hit = switch.map(|state| {
        let label = format!("Activer {text}");
        let hit = ui.interact(knob.expand(3.0), id.with("switch"), Sense::click());
        hit.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, state, &label));
        hit
    });
    let over_part = cross_hit.hovered() || knob_hit.as_ref().is_some_and(|k| k.hovered());
    let over = ui.rect_contains_pointer(rect);
    let v = ui.visuals();
    let (fill, stroke) = if on {
        (accent.gamma_multiply(if over && !over_part { 0.18 } else { 0.10 }), accent.gamma_multiply(0.75))
    } else {
        (if over { v.widgets.hovered.weak_bg_fill } else { Color32::TRANSPARENT }, v.widgets.noninteractive.bg_stroke.color)
    };
    let radius = finder_style::style::fit_radius(v, 8.0);
    ui.painter().rect(rect, radius, fill, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    let mut x = rect.left() + pad;
    if let Some(active) = switch {
        let r = knob.height() / 2.0;
        let track = if active { accent } else { v.widgets.inactive.bg_fill };
        ui.painter().rect_filled(knob, r, track);
        let cx = if active { knob.right() - r } else { knob.left() + r };
        ui.painter().circle_filled(pos2(cx, knob.center().y), r - 1.5, Color32::WHITE);
        x += knob_w;
    }
    match lead {
        Lead::Icon(i) => paint_icon(ui, i, pos2(x + icon / 2.0, rect.center().y), icon, ink),
        Lead::Swatch(color) => {
            ui.painter().circle_filled(pos2(x + icon / 2.0, rect.center().y), 4.5, color);
        }
    }
    x += icon + gap;
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    if over {
        if cross_hit.hovered() {
            ui.painter().rect_filled(cross, radius.min(4.0), ink.gamma_multiply(0.15));
        }
        paint_icon(ui, ICON_CLOSE, cross.center(), 11.0, ink);
    }
    let removed = cross_hit.on_hover_text("Retirer").clicked();
    let switched = knob_hit.is_some_and(|k| k.on_hover_text(if switch == Some(true) { "Désactiver" } else { "Activer" }).clicked());
    let body = body.on_hover_text(tip);
    if over {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ChipOut { clicked: body.clicked() && !over_part, removed, switched, rect }
}

/// A flat button of the bar: `[icone] Filtre`. `active`: something of its menu applies (the accent and a dot);
/// `open`: its menu is open (a light fill)
fn bar_button(ui: &mut egui::Ui, icon: Icon, title: &str, active: bool, open: bool) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let v = ui.visuals();
    let ink = if active { v.hyperlink_color } else { v.text_color() };
    let galley = ui.painter().layout_no_wrap(title.to_owned(), font, ink);
    let (pad, side, gap, dot) = (7.0, 15.0, 5.0, if active { 9.0 } else { 0.0 });
    let size = vec2(pad + side + gap + galley.size().x + dot + pad, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let v = ui.visuals();
    let radius = finder_style::style::fit_radius(v, 6.0);
    if active || open || response.hovered() {
        let fill = if active {
            v.hyperlink_color.gamma_multiply(if response.hovered() || open { 0.20 } else { 0.12 })
        } else {
            v.widgets.hovered.weak_bg_fill
        };
        ui.painter().rect_filled(rect, radius, fill);
    }
    let mut x = rect.left() + pad;
    paint_icon(ui, icon, pos2(x + side / 2.0, rect.center().y), side, ink);
    x += side + gap;
    let text_w = galley.size().x;
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    if active {
        ui.painter().circle_filled(pos2(x + text_w + 5.0, rect.center().y), 2.0, ink);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The band above the header (in `rect`, when it is shown) and the menu of the bar that is open. Called at every frame
/// by the views, after the header; `choices` gives the values of a column of choices.
///
/// The chips of what applies are at the left; when the bar is asked for, its buttons (Lignes, Champs, Filtre, Tri,
/// Couleur) and a cross that hides it are at the right
pub fn band(ui: &mut egui::Ui, id: Id, rect: Rect, state: &mut ColumnsState, opts: HeaderOptions, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    let id = id.with("view-bar");
    let mut toggle_menu: Option<(BarMenu, egui::Rect)> = None;
    let open = state.bar_popup.map(|(m, _)| m);
    if shown(state) && rect.height() > 0.0 {
        let inner = rect.shrink2(vec2(8.0, 0.0));
        let mut chips_right = inner.right();
        if state.bar {
            let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
            buttons.shrink_clip_rect(rect);
            let ui = &mut buttons;
            ui.spacing_mut().item_spacing.x = 2.0;
            if crate::icons::close_button(ui).on_hover_text("Masquer la barre de vue").clicked() {
                state.bar = false;
            }
            ui.add_space(4.0);
            let b = bar_button(ui, ICON_COLOR, "Couleur", !state.colors.is_empty(), open == Some(BarMenu::Color));
            if b.clicked() {
                toggle_menu = Some((BarMenu::Color, b.rect));
            }
            let b = bar_button(ui, ICON_SORT, "Tri", !state.then_by.is_empty(), open == Some(BarMenu::Sort));
            if b.clicked() {
                toggle_menu = Some((BarMenu::Sort, b.rect));
            }
            let filters = state.filters.values().any(|f| !f.is_empty()) || state.quick.iter().any(|q| q.applies());
            let b = bar_button(ui, ICON_FILTER, "Filtre", filters, open == Some(BarMenu::Filter));
            if b.clicked() {
                toggle_menu = Some((BarMenu::Filter, b.rect));
            }
            if opts.settings && !state.catalog.is_empty() {
                let b = bar_button(ui, ICON_FIELDS, "Champs", false, state.settings_at.is_some());
                if b.clicked() {
                    // the corner of the button on the side the panel opens to (see `settings_popup`)
                    let corner = if b.rect.center().x > ui.ctx().content_rect().center().x { b.rect.right_bottom() } else { b.rect.left_bottom() };
                    state.settings_at = Some(corner + vec2(0.0, 4.0));
                }
            }
            if !opts.groups.is_empty() {
                let b = bar_button(ui, ICON_ROWS, "Lignes", !state.group.is_empty(), open == Some(BarMenu::Lines));
                if b.clicked() {
                    toggle_menu = Some((BarMenu::Lines, b.rect));
                }
            }
            chips_right = ui.min_rect().left() - 8.0;
        }
        let chips_rect = Rect::from_min_max(inner.min, pos2(chips_right.max(inner.left()), inner.bottom()));
        let mut band_ui = ui.new_child(egui::UiBuilder::new().max_rect(chips_rect).layout(Layout::left_to_right(Align::Center)));
        band_ui.shrink_clip_rect(chips_rect.with_min_x(rect.left()).with_min_y(rect.top()).with_max_y(rect.bottom()));
        let ui = &mut band_ui;
        ui.spacing_mut().item_spacing.x = 6.0;
        // the chips: what applies, and the filters pinned
        if !state.group.is_empty() {
            let title = group_title(state, opts);
            let c = chip(ui, id.with("chip-group"), None, Lead::Icon(ICON_GROUP), &format!("Groupé par {}", title.to_lowercase()), true, "Grouper les lignes");
            if c.clicked {
                toggle_menu = Some((BarMenu::Lines, c.rect));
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
            let c = chip(ui, id.with(("chip-quick", n)), q.pinned.then_some(q.active), Lead::Icon(type_icon(ty)), &text, q.applies(), if q.pinned && q.cond.op.needs_value() { "Modifier la valeur" } else { "Modifier les filtres" });
            if c.clicked {
                // a pinned filter with a value opens the control of its value only
                let menu = if q.pinned && q.cond.op.needs_value() { BarMenu::Value(n) } else { BarMenu::Filter };
                toggle_menu = Some((menu, c.rect));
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
            let c = chip(ui, id.with(("chip-filter", &key)), None, Lead::Icon(type_icon(ty)), &text, true, "Filtre de l’en-tête : modifiable par l’entonnoir de la colonne");
            if c.clicked {
                toggle_menu = Some((BarMenu::Filter, c.rect));
            }
            if c.removed {
                state.filters.remove(&key);
            }
        }
        if !state.then_by.is_empty() {
            let first = if state.sort_key.is_empty() { "name".to_owned() } else { state.sort_key.clone() };
            let mut parts = vec![format!("{} {}", title_of(state, &first), arrow(state.ascending))];
            parts.extend(state.then_by.iter().map(|(k, asc)| format!("{} {}", title_of(state, k), arrow(*asc))));
            let c = chip(ui, id.with("chip-sort"), None, Lead::Icon(ICON_SORT), &parts.join(", "), true, "Modifier le tri");
            if c.clicked {
                toggle_menu = Some((BarMenu::Sort, c.rect));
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
            let c = chip(ui, id.with("chip-color"), None, Lead::Swatch(state.colors[0].color), &text, true, "Modifier les couleurs");
            if c.clicked {
                toggle_menu = Some((BarMenu::Color, c.rect));
            }
            if c.removed {
                state.colors.clear();
            }
        }
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));
    }
    let popup_id = id.with("popup");
    if let Some((menu, at)) = toggle_menu {
        if open == Some(menu) {
            state.bar_popup = None;
            egui::Popup::close_id(ui.ctx(), popup_id);
        } else {
            state.bar_popup = Some((menu, at));
            state.bar_popup_new = true;
        }
    }
    popup(ui, id, popup_id, state, opts, choices);
}

/// The widths of the menus of the bar: the one of their rows of rules (the toggle, the pin, the column, the operator,
/// the value and the cross for a filter), fixed so that a wrapped explanation or the button that adds a rule, which
/// take the width they are given, do not widen the menu; *Lignes* is the width of a list of choices
const MENU_FILTER_WIDTH: f32 = 470.0;
const MENU_COLOR_WIDTH: f32 = 420.0;
const MENU_SORT_WIDTH: f32 = 340.0;
const MENU_LINES_WIDTH: f32 = crate::menu_list::LIST_WIDTH + 20.0;

/// The menu of the bar that is open: a menu of egui, so the lists that open inside it keep it open
fn popup(ui: &mut egui::Ui, id: Id, popup_id: Id, state: &mut ColumnsState, opts: HeaderOptions, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    let Some((menu, at)) = state.bar_popup else { return };
    // the widgets of the menu have the look of the app (framed lists), not the flat one of the items of a menu
    let widgets = ui.ctx().global_style().visuals.widgets.clone();
    let command = std::mem::take(&mut state.bar_popup_new).then_some(egui::SetOpenCommand::Bool(true));
    let opened = command.is_some();
    // under its button, on the side of the button: a button of the right of the window opens its menu to the left
    // (its right edge on the one of the button), one of the left to the right; the other side, or above, when there
    // is no room
    let align = if at.center().x > ui.ctx().content_rect().center().x { egui::RectAlign::BOTTOM_END } else { egui::RectAlign::BOTTOM_START };
    egui::Popup::new(popup_id, ui.ctx().clone(), egui::PopupAnchor::ParentRect(at), ui.layer_id())
        .align(align)
        .align_alternatives(&[egui::RectAlign::BOTTOM_START, egui::RectAlign::BOTTOM_END, egui::RectAlign::TOP_START, egui::RectAlign::TOP_END])
        .gap(4.0)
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
                BarMenu::Value(n) => value_menu(ui, id, state, n, opened, choices),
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
            let items: Vec<PickItem> = cols.iter().filter(|c| !skip.contains(&c.key)).map(|c| PickItem { key: &c.key, title: &c.title, section: &c.section }).collect();
            picked = sectioned_list(ui, &q, &items, "Fichier", None);
        });
    });
    picked
}

/// The title of a menu. Its explanation is a weak text under it while the menu has no rule (a tooltip over an empty
/// menu covered it), then the tooltip of the title
fn section_title(ui: &mut egui::Ui, title: &str, tip: &str, empty: Option<&str>) {
    let title = ui.label(RichText::new(title).strong());
    match empty {
        Some(none) => {
            ui.label(RichText::new(none).weak());
            ui.add(egui::Label::new(RichText::new(tip).small().weak()).wrap());
        }
        None => {
            title.on_hover_text(tip);
        }
    }
}

/// The button that adds a rule, under the rules of a menu and as wide as it: the column picked
fn add_rule(ui: &mut egui::Ui, id: Id, label: &str, cols: &[Col]) -> Option<String> {
    ui.add_space(finder_style::scale::space(1));
    let width = ui.available_width();
    pick_column(ui, id.with("add"), label, cols, &[], width)
}

/// The value of a condition: the values of a column of choices (one, or a list of boxes), else a text
/// The values a list condition offers: those of a column of choices, each part of a value made of several once
fn value_options(cond: &Condition, ty: DataType, choices: &mut dyn FnMut(&str) -> Vec<String>) -> Vec<String> {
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
    options
}

/// The boxes of the values of a list condition, with a search
fn value_list(ui: &mut egui::Ui, id: Id, cond: &mut Condition, options: &[String]) {
    let current = cond.items();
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
}

/// The field of the value of a condition that is not a list
fn value_field(ui: &mut egui::Ui, cond: &mut Condition, ty: DataType) -> egui::Response {
    let hint = match ty {
        DataType::Number => "ex. 10 Ko",
        DataType::Date => "ex. 01/05/2026, hier",
        _ => "Valeur…",
    };
    ui.add(egui::TextEdit::singleline(&mut cond.value).hint_text(hint).desired_width(140.0))
}

/// The value of a condition: the values of a column of choices (one, or a list of boxes), else a text
fn value_ui(ui: &mut egui::Ui, id: Id, cond: &mut Condition, ty: DataType, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    let options = value_options(cond, ty, choices);
    if !options.is_empty() && cond.op.is_list() {
        let current = cond.items();
        let shown = if current.is_empty() { "Choisir…".to_owned() } else { current.join(", ") };
        let shown = if shown.chars().count() > 24 { format!("{}…", shown.chars().take(23).collect::<String>()) } else { shown };
        let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        SubMenuButton::from_button(egui::Button::new(shown).min_size(vec2(140.0, 0.0)).right_text(SubMenuButton::arrow_atom(None))).config(config).ui(ui, |ui| {
            value_list(ui, id, cond, &options);
        });
        return;
    }
    value_field(ui, cond, ty);
}

/// The menu of a pinned filter: only the control of its value (the boxes of a list, else the field, which takes the
/// focus when the menu opens)
fn value_menu(ui: &mut egui::Ui, id: Id, state: &mut ColumnsState, n: usize, opened: bool, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    let Some(q) = state.quick.get_mut(n) else { return };
    let ty = state.catalog_types.get(&q.cond.key).copied().unwrap_or(DataType::Text);
    let options = value_options(&q.cond, ty, choices);
    if !options.is_empty() && q.cond.op.is_list() {
        ui.set_min_width(200.0);
        value_list(ui, id.with(("value", n)), &mut q.cond, &options);
    } else {
        let field = value_field(ui, &mut q.cond, ty);
        if opened {
            field.request_focus();
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            ui.close();
        }
    }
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
            if crate::a11y::tip(ui.add(egui::Button::image(image).frame(false)), if *pin { "Désépingler (ne plus montrer au-dessus du tableau)" } else { "Épingler au-dessus du tableau" }).clicked() {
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
    ui.set_width(MENU_LINES_WIDTH);
    ui.label(RichText::new("Grouper par").strong());
    ui.selectable_value(&mut state.group, String::new(), "Aucun groupe");
    // the groups of the view (the files), then the meta properties of choices under their groups
    let props: Vec<(String, String, String)> = state
        .group_columns
        .iter()
        .filter(|k| !opts.groups.iter().any(|(g, _)| g == *k))
        .map(|k| (k.clone(), title_of(state, k), state.catalog_groups.get(k).cloned().unwrap_or_else(|| "Propriétés".to_owned())))
        .collect();
    let mut items: Vec<PickItem> = opts.groups.iter().map(|(key, title)| PickItem { key, title, section: "" }).collect();
    items.extend(props.iter().map(|(key, title, section)| PickItem { key, title, section }));
    let q = if items.len() > 6 { search_box(ui, "view-bar-group-search", "Chercher un champ…") } else { String::new() };
    let current = state.group.clone();
    ScrollArea::vertical().id_salt("group-list").max_height(list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
        if let Some(key) = sectioned_list(ui, &q, &items, "Fichier", Some(current.as_str())) {
            state.group = key;
        }
    });
    if !state.group.is_empty() {
        ui.separator();
        ui.horizontal(|ui| {
            toggle(ui, &mut state.group_hide_empty);
            if ui.add(egui::Label::new("Masquer les sans valeur").sense(Sense::click())).clicked() {
                state.group_hide_empty = !state.group_hide_empty;
            }
        })
        .response
        .on_hover_text("Les lignes sans valeur dans ce qui les groupe (« Sans valeur », « Sans date ») ne sont pas montrées");
    }
}

/// The title of a group of the rows: a group of the view or a meta property
fn group_title(state: &ColumnsState, opts: HeaderOptions) -> String {
    match opts.groups.iter().find(|(k, _)| *k == state.group) {
        Some((_, t)) => (*t).to_owned(),
        None => title_of(state, &state.group),
    }
}

fn filter_menu(ui: &mut egui::Ui, id: Id, state: &mut ColumnsState, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    ui.set_width(MENU_FILTER_WIDTH);
    let cols = columns(state);
    let tip = "Les filtres ne gardent que les lignes qui y répondent. Un filtre épinglé reste au-dessus du tableau : un clic sur son interrupteur l’active ou le désactive";
    section_title(ui, "Filtres", tip, state.quick.is_empty().then_some("Aucun filtre"));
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
    if let Some(key) = add_rule(ui, id.with("filters"), "+ Ajouter un filtre", &cols) {
        let ty = col(&cols, &key).map_or(DataType::Text, |c| c.ty);
        state.quick.push(QuickFilter { cond: Condition::new(&key, ty), active: true, pinned: false });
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
    ui.set_width(MENU_SORT_WIDTH);
    let cols = columns(state);
    if state.sort_key.is_empty() {
        state.sort_key = "name".to_owned();
    }
    let taken: Vec<String> = std::iter::once(state.sort_key.clone()).chain(state.then_by.iter().map(|(k, _)| k.clone())).collect();
    let tip = "Les critères suivants départagent les lignes que les premiers laissent égales. Le clic sur un titre de colonne change le premier";
    section_title(ui, "Trier", tip, None);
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
    if let Some(key) = add_rule(ui, id.with("sort"), "+ Ajouter un critère", &cols.iter().filter(|c| !taken.contains(&c.key)).cloned().collect::<Vec<_>>()) {
        state.then_by.push((key, true));
    }
}

fn color_menu(ui: &mut egui::Ui, id: Id, state: &mut ColumnsState, choices: &mut dyn FnMut(&str) -> Vec<String>) {
    ui.set_width(MENU_COLOR_WIDTH);
    let cols = columns(state);
    let tip = "Une règle colore les lignes qui répondent à sa condition ; la première qui répond donne sa couleur";
    section_title(ui, "Couleurs", tip, state.colors.is_empty().then_some("Aucune règle"));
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
    if let Some(key) = add_rule(ui, id.with("colors"), "+ Ajouter une couleur", &cols) {
        let ty = col(&cols, &key).map_or(DataType::Text, |c| c.ty);
        let color = PALETTE[state.colors.len() % PALETTE.len()];
        state.colors.push(ColorRule { cond: Condition::new(&key, ty), color });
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
    fn every_operator_reads_back_from_its_key() {
        for op in Op::ALL {
            assert_eq!(Op::from_key(op.key()), Some(op));
        }
        assert_eq!(Op::from_key("autre"), None);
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
