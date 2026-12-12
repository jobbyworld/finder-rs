//! The toolbar of a `.vues` in its **simple** form (the other one is the bar of the bases, [`crate::base_config`]):
//! made to be understood without knowing the expressions.
//!
//! ```text
//!                       🔍 Rechercher dans la vue…   Lignes   Champs   Filtre •   Tri   Couleur   …
//! [● Nom contient test v]  [○ Statut est Fini v]  + Filtre
//! ```
//!
//! * **Rechercher**: a text that keeps the rows whose name or shown fields contain it (in the state, not in the file).
//! * **Lignes / Cartes / Événements / Barres**: the settings of the type of the view, its group and its limit.
//! * **Champs**: the fields shown (the columns of a table, the lines of a card or of an event), a switch each, in their
//!   order, dragged by their handle.
//! * **Filtre**: the quick filters (`quickFilters`, [`crate::vues_rules`]) of every view and of this view, each one
//!   *Où [champ] [opérateur] [valeur]*, switched on or off, pinned or not; and the conditions written as expressions.
//! * **Tri**, **Couleur** (`colorRules`), **…** (the view, the target, the formulas).
//! * Under the bar, the **pinned** quick filters as chips: a click on the switch of a chip turns it on or off, a click
//!   on its text opens it.
//!
//! Like the bar of the bases it writes nothing: it gives [`VuesEdit`]s and [`BaseEdit`]s.

use std::collections::HashMap;

use egui::containers::menu::{MenuButton, SubMenuButton};
use egui::{pos2, vec2, Color32, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui};

use crate::base_config::{self, ConfigState, MenuCombo, ToolbarInput, ToolbarOutput};
use crate::meta::{MetaDef, MetaType};
use crate::vues::{Layout, Vues, VuesEdit};
use crate::vues_query::TagNode;
use crate::vues_rules::{kind_of, Kind, Rule};
use crate::vues_table::VuesTexts;
use crate::vues_view::{catalog, pick_from_sections, MenuBufs};

/// What the simple bar keeps between frames
#[derive(Default)]
pub struct BarState {
    /// the text searched, by view
    pub search: HashMap<usize, String>,
    /// the values being typed in the rules, by (list, place)
    values: HashMap<(String, usize), String>,
}

/// What the simple bar gives back
#[derive(Default, Debug)]
pub struct BarOutput {
    pub edits: Vec<VuesEdit>,
    pub base: ToolbarOutput,
}

/// What the simple bar needs
pub struct BarInput<'a> {
    pub model: &'a Vues,
    pub view: usize,
    pub defs: &'a [MetaDef],
    pub tags: &'a [TagNode],
    pub texts: &'a VuesTexts,
    pub toolbar: &'a ToolbarInput<'a>,
}

const ICON_SEARCH: &[u8] = include_bytes!("../../../assets/icons/search.svg");
const ICON_CHEVRON: &[u8] = include_bytes!("../../../assets/icons/chevron-down.svg");
const ICON_PIN: &[u8] = include_bytes!("../../../assets/icons/pin.svg");
const ICON_SLIDERS: &[u8] = include_bytes!("../../../assets/icons/sliders.svg");

/// The icon of the kind of a field (`assets/icons`), drawn before its title
fn kind_icon(kind: Kind) -> (&'static str, &'static [u8]) {
    match kind {
        Kind::Text => ("text-select", include_bytes!("../../../assets/icons/text-select.svg")),
        Kind::Number => ("property", include_bytes!("../../../assets/icons/property.svg")),
        Kind::Date => ("history", include_bytes!("../../../assets/icons/history.svg")),
        Kind::Bool => ("checkbox-on", include_bytes!("../../../assets/icons/checkbox-on.svg")),
        Kind::Choice { .. } => ("list", include_bytes!("../../../assets/icons/list.svg")),
        Kind::Tags => ("tag", include_bytes!("../../../assets/icons/tag.svg")),
    }
}

/// The icon of the kind of a field, in the weak color of the text
fn field_icon(ui: &mut Ui, kind: Kind) {
    let (name, bytes) = kind_icon(kind);
    let side = ui.text_style_height(&egui::TextStyle::Body) - 1.0;
    ui.add(egui::Image::from_bytes(format!("bytes://glyph/{name}.svg"), bytes).tint(ui.visuals().weak_text_color()).fit_to_exact_size(vec2(side, side)));
}

/// The title of a field after the icon of its kind
fn field_label(ui: &mut Ui, kind: Kind, title: RichText) {
    field_icon(ui, kind);
    ui.label(title);
}

/// A handle to drag a row: two columns of three dots
fn drag_handle(ui: &mut Ui) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, ui.text_style_height(&egui::TextStyle::Body)), Sense::hover());
    let color = ui.visuals().weak_text_color();
    for dx in [2.0, 6.0] {
        for dy in [-4.0, 0.0, 4.0] {
            ui.painter().circle_filled(pos2(rect.left() + dx, rect.center().y + dy), 1.1, color);
        }
    }
    rect
}

pub use finder_widgets::menu_list::{toggle, toggle_named};

/// A button of the bar that opens a menu; `active`: the button says that something applies (filters, sort...)
fn bar_menu(ui: &mut Ui, icon: Option<(&'static [u8], &str)>, title: &str, active: bool, content: impl FnOnce(&mut Ui)) {
    // the buttons of the bar are flat; the widgets of the menu have the look of the app
    let widgets = ui.ctx().global_style().visuals.widgets.clone();
    let content = move |ui: &mut Ui| {
        ui.style_mut().visuals.widgets = widgets;
        // the menus are compact: the button above already names them
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.min(20.0);
        content(ui)
    };
    let color = if active { ui.visuals().hyperlink_color } else { ui.visuals().text_color() };
    let text = RichText::new(if active { format!("{title} •") } else { title.to_owned() }).color(color);
    let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    match icon {
        Some((bytes, name)) => {
            let side = ui.text_style_height(&egui::TextStyle::Button);
            let image = egui::Image::from_bytes(format!("bytes://glyph/{name}.svg"), bytes).tint(color).fit_to_exact_size(vec2(side, side));
            MenuButton::new((image, text)).config(config).ui(ui, content);
        }
        None => {
            MenuButton::new(text).config(config).ui(ui, content);
        }
    }
}

/// The name of the button of the settings of a type of view
fn settings_title(layout: &Layout) -> &'static str {
    match layout {
        Layout::Table(_) => "Lignes",
        Layout::Kanban(_) => "Cartes",
        Layout::Calendar(_) => "Événements",
        Layout::Gantt(_) => "Barres",
    }
}

/// Draws the simple bar and the chips of the pinned filters
#[allow(clippy::too_many_arguments)]
pub fn bar(ui: &mut Ui, state: &mut BarState, cfg: &mut ConfigState, bufs: &mut MenuBufs, i: &BarInput, preview: &mut dyn FnMut(&str) -> Option<Result<Vec<(String, Result<String, String>)>, String>>) -> BarOutput {
    let mut out = BarOutput::default();
    let Some(w) = i.model.views.get(i.view) else { return out };
    let view = i.view;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let s = ui.style_mut();
        s.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        s.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // from the right: ⋯, Couleur, Tri, Filtre, Champs, Lignes, the search
            bar_menu(ui, None, "…", false, |ui| more_menu(ui, cfg, bufs, i, preview, &mut out));
            bar_menu(ui, None, "Couleur", !w.colors.is_empty(), |ui| color_menu(ui, state, i, &mut out));
            bar_menu(ui, Some((ICON_SORT, "sort")), "Tri", !w.sort.is_empty(), |ui| {
                ui.set_min_width(280.0);
                base_config::sort_menu(ui, i.toolbar, &mut out.base);
            });
            let active = i.model.target.quick.iter().chain(&w.quick).filter(|r| r.active).count() + usize::from(w.filters.is_some()) + usize::from(i.model.target.filters.is_some());
            bar_menu(ui, Some((ICON_FILTER, "filter")), "Filtre", active > 0, |ui| filter_menu(ui, state, cfg, i, &mut out));
            bar_menu(ui, Some((ICON_COLUMNS, "columns")), "Champs", false, |ui| fields_menu(ui, i, &mut out));
            bar_menu(ui, Some((ICON_SLIDERS, "sliders")), settings_title(&w.layout), w.group_by.is_some(), |ui| {
                // the settings of the type of the view (a table has none: its summaries are chosen under it), then the
                // group, last
                if !matches!(w.layout, crate::vues::Layout::Table(_)) {
                    crate::vues_view::settings_menu(ui, bufs, i.model, view, i.defs, i.tags, i.texts, &mut out.edits);
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    ui.label("Grouper par");
                    base_config::group_menu(ui, i.toolbar, &mut out.base);
                });
            });
            // the search
            let text = state.search.entry(view).or_default();
            let side = ui.text_style_height(&egui::TextStyle::Body);
            let r = ui.add(TextEdit::singleline(text).hint_text("Rechercher dans la vue…").desired_width(170.0).frame(egui::Frame::NONE));
            let icon = egui::Image::from_bytes("bytes://glyph/search.svg", ICON_SEARCH).tint(ui.visuals().weak_text_color()).fit_to_exact_size(vec2(side, side));
            ui.add(icon);
            if !text.is_empty() && finder_widgets::icons::close_button(ui).on_hover_text("Effacer la recherche").clicked() {
                text.clear();
            }
            if ui.input(|inp| inp.key_pressed(egui::Key::Escape)) && r.has_focus() {
                text.clear();
            }
        });
    });
    chips(ui, state, i, &mut out);
    out
}


/// The icons of the buttons of the bar (`assets/icons`)
const ICON_COLUMNS: &[u8] = include_bytes!("../../../assets/icons/columns.svg");
const ICON_FILTER: &[u8] = include_bytes!("../../../assets/icons/filter.svg");
const ICON_SORT: &[u8] = include_bytes!("../../../assets/icons/sort.svg");

// ---- the rules

/// Where a list of rules lives
#[derive(Clone, Copy, PartialEq)]
enum List {
    /// the quick filters of every view
    Global,
    /// the quick filters of the view
    View(usize),
    /// the color rules of the view
    Colors(usize),
}

impl List {
    fn key(self) -> String {
        match self {
            List::Global => "g".into(),
            List::View(v) => format!("v{v}"),
            List::Colors(v) => format!("c{v}"),
        }
    }

    fn rules(self, m: &Vues) -> Vec<Rule> {
        match self {
            List::Global => m.target.quick.clone(),
            List::View(v) => m.views.get(v).map(|w| w.quick.clone()).unwrap_or_default(),
            List::Colors(v) => m.views.get(v).map(|w| w.colors.clone()).unwrap_or_default(),
        }
    }

    fn edit(self, rules: Vec<Rule>) -> VuesEdit {
        match self {
            List::Global => VuesEdit::SetQuickFilters { view: None, rules },
            List::View(v) => VuesEdit::SetQuickFilters { view: Some(v), rules },
            List::Colors(v) => VuesEdit::SetColorRules { view: v, rules },
        }
    }
}

/// A combo of the fields; the field picked
fn pick_field(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, shown: &str, i: &BarInput, width: f32) -> Option<String> {
    let mut picked = None;
    let all: Vec<String> = catalog(i.model, i.defs).into_iter().filter(|f| f.as_str() != "file.icon").collect();
    MenuCombo::new(("vues-bar-field", &id)).selected_text(shown).width(width).show_ui(ui, |ui| {
        let q = base_config::search_box(ui, ("vues-bar-field-search", &id), "Chercher un champ…");
        ScrollArea::vertical().id_salt(("vues-bar-field-list", &id)).max_height(base_config::list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
            picked = pick_from_sections(ui, &q, &all, i.model, i.defs);
        });
    });
    picked
}

/// The values a rule offers: the options of a property of choices, or the tags
fn value_options(r: &Rule, i: &BarInput) -> Option<Vec<String>> {
    match kind_of(&r.property, i.defs) {
        Kind::Choice { .. } => i.defs.iter().find(|d| d.ty == MetaType::Choice && format!("meta.{}", d.name) == r.property || d.name == r.property).map(|d| d.config.options.iter().map(|o| o.label.clone()).collect()),
        Kind::Tags => Some(i.tags.iter().filter_map(|t| crate::vues_kanban::tag_path(i.tags, t.id)).collect()),
        _ => None,
    }
}

/// The value of a rule: a list of the options of a choice, of the tags, or a text; Some(new value) when it changes
fn value_ui(ui: &mut Ui, state: &mut BarState, list: List, n: usize, r: &Rule, i: &BarInput) -> Option<String> {
    let kind = kind_of(&r.property, i.defs);
    let options = value_options(r, i);
    if let (Some(options), true) = (&options, r.op.is_list()) {
        return multi_ui(ui, list, n, r, options);
    }
    if let Some(options) = options {
        let mut picked = None;
        let shown = if r.value.is_empty() { "Choisir…".to_owned() } else { r.value.clone() };
        MenuCombo::new(("vues-bar-value", list.key(), n)).selected_text(shown).width(130.0).show_ui(ui, |ui| {
            let q = base_config::search_box(ui, ("vues-bar-value-search", list.key(), n), "Chercher…");
            ScrollArea::vertical().id_salt(("vues-bar-value-list", list.key(), n)).max_height(base_config::list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
                for o in options.iter().filter(|o| base_config::matches_search(&q, o, o)) {
                    if ui.selectable_label(r.value == *o, o).clicked() && r.value != *o {
                        picked = Some(o.clone());
                    }
                }
            });
        });
        return picked;
    }
    let key = (list.key(), n);
    let buf = state.values.entry(key.clone()).or_insert_with(|| r.value.clone());
    let resp = ui.add(TextEdit::singleline(buf).hint_text(kind.hint()).desired_width(130.0));
    if resp.lost_focus() {
        let typed = buf.clone();
        state.values.remove(&key);
        return (typed != r.value).then_some(typed);
    }
    if !resp.has_focus() && *buf != r.value {
        *buf = r.value.clone();
    }
    None
}

/// The value of *est l’un de* / *n’est aucun de*: a menu of the options with a box each, that stays open while they are
/// ticked; the value is the labels ticked, one to a line, in the order of the options
fn multi_ui(ui: &mut Ui, list: List, n: usize, r: &Rule, options: &[String]) -> Option<String> {
    let current = r.items();
    let shown = if current.is_empty() { "Choisir…".to_owned() } else { current.join(", ") };
    let shown = if shown.chars().count() > 26 { format!("{}…", shown.chars().take(25).collect::<String>()) } else { shown };
    let mut picked = None;
    let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    SubMenuButton::from_button(egui::Button::new(shown)).config(config).ui(ui, |ui| {
        picked = multi_boxes(ui, list, n, r, options);
    });
    picked
}

/// The boxes of the options, with a search; Some(the labels ticked) when one changes
fn multi_boxes(ui: &mut Ui, list: List, n: usize, r: &Rule, options: &[String]) -> Option<String> {
    let current = r.items();
    let mut picked = None;
    let q = base_config::search_box(ui, ("vues-bar-multi-search", list.key(), n), "Chercher…");
    ScrollArea::vertical().id_salt(("vues-bar-multi-list", list.key(), n)).max_height(base_config::list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
        for o in options.iter().filter(|o| base_config::matches_search(&q, o, o)) {
            let mut on = current.contains(o);
            if ui.checkbox(&mut on, o).changed() {
                // what was ticked and is no longer an option stays: only this box changes
                let mut next: Vec<&String> = options.iter().filter(|x| if *x == o { on } else { current.contains(*x) }).collect();
                next.extend(current.iter().filter(|c| !options.contains(c)));
                picked = Some(next.into_iter().cloned().collect::<Vec<_>>().join("\n"));
            }
        }
    });
    picked
}

/// What a row of the rules asked
enum RowAction {
    Changed(Rule),
    Remove,
}

/// A rule: `[switch] Où [champ] [opérateur] [valeur] [📌] [✕]` (no switch nor pin for a color rule)
fn rule_row(ui: &mut Ui, state: &mut BarState, list: List, n: usize, r: &Rule, i: &BarInput) -> Option<RowAction> {
    let mut action = None;
    let kind = kind_of(&r.property, i.defs);
    let color = matches!(list, List::Colors(_));
    ui.horizontal(|ui| {
        if !color {
            let mut on = r.active;
            if toggle(ui, &mut on).on_hover_text(if on { "Désactiver ce filtre" } else { "Activer ce filtre" }).changed() {
                action = Some(RowAction::Changed(Rule { active: on, ..r.clone() }));
            }
            ui.label(if n == 0 { "Où" } else { "et" });
        } else {
            color_swatch(ui, list, n, r, &mut action);
            ui.label("Si");
        }
        field_icon(ui, kind);
        let title = i.model.title_of(&r.property);
        if let Some(f) = pick_field(ui, (list.key(), n), &title, i, 130.0) {
            if f != r.property {
                let fresh = Rule::new(&f, i.defs);
                action = Some(RowAction::Changed(Rule { property: f, op: fresh.op, value: String::new(), ..r.clone() }));
            }
        }
        MenuCombo::new(("vues-bar-op", list.key(), n)).selected_text(r.op.label(kind)).width(110.0).show_ui(ui, |ui| {
            for op in kind.ops() {
                if ui.selectable_label(r.op == *op, op.label(kind)).clicked() && r.op != *op {
                    // a list becomes its first item for an operator of one value
                    let value = if r.op.is_list() && !op.is_list() { r.items().into_iter().next().unwrap_or_default() } else { r.value.clone() };
                    action = Some(RowAction::Changed(Rule { op: *op, value, ..r.clone() }));
                }
            }
        });
        if r.op.needs_value() {
            if let Some(v) = value_ui(ui, state, list, n, r, i) {
                action = Some(RowAction::Changed(Rule { value: v, ..r.clone() }));
            }
        }
        if !color {
            let side = ui.text_style_height(&egui::TextStyle::Body);
            let tint = if r.pinned { ui.visuals().hyperlink_color } else { ui.visuals().weak_text_color() };
            let pin = egui::Image::from_bytes("bytes://glyph/pin.svg", ICON_PIN).tint(tint).fit_to_exact_size(vec2(side, side));
            if finder_widgets::a11y::tip(ui.add(egui::Button::image(pin).frame(false)), if r.pinned { "Désépingler (ne plus montrer sous la barre)" } else { "Épingler sous la barre" }).clicked() {
                action = Some(RowAction::Changed(Rule { pinned: !r.pinned, ..r.clone() }));
            }
        }
        if finder_widgets::icons::close_button(ui).on_hover_text("Supprimer").clicked() {
            action = Some(RowAction::Remove);
        }
    });
    if let Err(e) = r.to_expr(i.defs) {
        ui.colored_label(ui.visuals().error_fg_color, RichText::new(e).small());
    }
    action
}

/// The color of a color rule: a swatch that opens the palette
fn color_swatch(ui: &mut Ui, list: List, n: usize, r: &Rule, action: &mut Option<RowAction>) {
    let current = r.color.as_deref().and_then(|c| Color32::from_hex(c).ok()).unwrap_or(Color32::GRAY);
    let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let button = egui::Button::new("    ").frame(false);
    let r = SubMenuButton::from_button(button).config(config).ui(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(150.0);
            for c in crate::tags::PALETTE {
                let color = crate::tags::hex(c);
                let (rect, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                ui.painter().circle_filled(rect.center(), 8.0, color);
                if color == current {
                    ui.painter().circle_stroke(rect.center(), 9.5, Stroke::new(1.5, ui.visuals().strong_text_color()));
                }
                if resp.clicked() {
                    *action = Some(RowAction::Changed(Rule { color: Some(format!("#{c:06x}")), ..r.clone() }));
                }
            }
        });
    });
    ui.painter().circle_filled(r.0.rect.center(), 7.0, current);
    r.0.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Couleur de la règle"));
    let _ = (list, n);
}

/// A list of rules under a line with its title (and its tip) and its button "+ Ajouter"
fn rules_ui(ui: &mut Ui, state: &mut BarState, list: List, i: &BarInput, title: &str, tip: &str, out: &mut BarOutput) {
    let rules = list.rules(i.model);
    let mut next = rules.clone();
    let mut changed = false;
    let added = ui
        .horizontal(|ui| {
            ui.label(RichText::new(title).strong()).on_hover_text(tip);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| pick_field(ui, (list.key(), "add"), "+ Ajouter", i, 100.0)).inner
        })
        .inner;
    if let Some(f) = added {
        let mut r = Rule::new(&f, i.defs);
        if let List::Colors(_) = list {
            r.color = Some(format!("#{:06x}", crate::tags::PALETTE[next.len() % crate::tags::PALETTE.len()]));
        }
        next.push(r);
        changed = true;
    }
    let mut remove = None;
    for (n, r) in rules.iter().enumerate() {
        match rule_row(ui, state, list, n, r, i) {
            Some(RowAction::Changed(new)) => {
                next[n] = new;
                changed = true;
            }
            Some(RowAction::Remove) => remove = Some(n),
            None => {}
        }
    }
    if let Some(n) = remove {
        next.remove(n);
        state.values.retain(|k, _| k.0 != list.key());
        changed = true;
    }
    if changed {
        out.edits.push(list.edit(next));
    }
}

fn filter_menu(ui: &mut Ui, state: &mut BarState, cfg: &mut ConfigState, i: &BarInput, out: &mut BarOutput) {
    ui.set_min_width(420.0);
    let pin = "Un filtre épinglé s’affiche sous la barre : un clic sur son interrupteur l’active ou le désactive";
    rules_ui(ui, state, List::Global, i, "Toutes les vues", &format!("Ces filtres s’appliquent à chaque vue du fichier. {pin}"), out);
    ui.separator();
    rules_ui(ui, state, List::View(i.view), i, "Cette vue", &format!("Ces filtres s’appliquent à la vue affichée seulement. {pin}"), out);
    ui.separator();
    egui::CollapsingHeader::new("Conditions avancées (expressions)").id_salt(("vues-bar-advanced", i.view)).default_open(i.model.target.filters.is_some() || i.model.views.get(i.view).is_some_and(|w| w.filters.is_some())).show(ui, |ui| {
        base_config::filters_menu(ui, cfg, i.toolbar, &mut out.base);
    });
}

fn color_menu(ui: &mut Ui, state: &mut BarState, i: &BarInput, out: &mut BarOutput) {
    ui.set_min_width(420.0);
    rules_ui(ui, state, List::Colors(i.view), i, "Règles", "La première règle vérifiée donne sa couleur à la ligne, à la carte, à l’événement ou à la barre", out);
}

// ---- the fields

/// The fields shown by a view, and the edit that changes them
fn shown_fields(w: &crate::vues::View) -> (Vec<String>, Box<dyn Fn(usize, Vec<String>) -> VuesEdit>) {
    match &w.layout {
        Layout::Table(t) => (if t.order.is_empty() { vec!["file.name".into()] } else { t.order.clone() }, Box::new(|view, order| VuesEdit::SetOrder { view, order })),
        Layout::Kanban(k) => (k.card.fields.clone(), Box::new(|view, fields| VuesEdit::SetCardFields { view, fields })),
        Layout::Calendar(c) | Layout::Gantt(c) => (c.fields.clone(), Box::new(|view, fields| VuesEdit::SetCalendarFields { view, fields })),
    }
}

#[derive(Clone)]
struct FieldDrag {
    view: usize,
    id: String,
}

/// The switches of the fields: the ones shown first, in their order (dragged by their handle), then the others
fn field_switches(ui: &mut Ui, i: &BarInput, out: &mut BarOutput) {
    let Some(w) = i.model.views.get(i.view) else { return };
    let (shown, edit) = shown_fields(w);
    let q = base_config::search_box(ui, ("vues-bar-fields-search", i.view), "Filtrer les champs…");
    let all = catalog(i.model, i.defs);
    let mut next = shown.clone();
    let mut changed = false;
    let mut rects = vec![];
    let room = base_config::list_height(ui);
    ScrollArea::vertical().id_salt(("vues-bar-fields", i.view)).max_height(room).auto_shrink([false, true]).show(ui, |ui| {
        for id in shown.iter().filter(|f| base_config::matches_search(&q, &i.model.title_of(f), f)) {
            let row = ui.horizontal(|ui| {
                let drag = ui.dnd_drag_source(egui::Id::unique(("vues-bar-field-drag", i.view, id)), FieldDrag { view: i.view, id: id.clone() }, |ui| {
                    drag_handle(ui);
                });
                drag.response.on_hover_cursor(egui::CursorIcon::Grab);
                let mut on = true;
                if toggle(ui, &mut on).changed() {
                    next.retain(|x| x != id);
                    changed = true;
                }
                field_label(ui, kind_of(id, i.defs), RichText::new(i.model.title_of(id)));
            });
            rects.push((id.clone(), row.response.rect));
        }
        // the drop: a line where the field goes
        if let (Some(d), Some(pos)) = (egui::DragAndDrop::payload::<FieldDrag>(ui.ctx()).filter(|d| d.view == i.view), ui.ctx().pointer_interact_pos()) {
            if let Some(last) = rects.last().map(|r| r.1) {
                let to = rects.iter().position(|r| pos.y < r.1.center().y).unwrap_or(rects.len());
                let y = rects.get(to).map_or(last.bottom() + 1.0, |r| r.1.top() - 1.0);
                ui.painter().hline(ui.min_rect().x_range(), y, ui.visuals().selection.stroke);
                if ui.input(|inp| inp.pointer.any_released()) {
                    egui::DragAndDrop::clear_payload(ui.ctx());
                    let target = rects.get(to).map(|r| r.0.clone());
                    if let Some(from) = next.iter().position(|x| *x == d.id) {
                        let moved = next.remove(from);
                        let at = target.and_then(|t| next.iter().position(|x| *x == t)).unwrap_or(next.len());
                        next.insert(at, moved);
                        changed = next != shown;
                    }
                }
            }
        }
        ui.separator();
        // the fields not shown, under their sections (as in the settings of the columns of the file views)
        let hidden: Vec<&String> = all.iter().filter(|f| !shown.contains(f) && base_config::matches_search(&q, &i.model.title_of(f), f)).collect();
        let section_of = |f: &str| crate::vues_view::field_section(f, i.defs);
        let mut sections: Vec<String> = vec![];
        for f in &hidden {
            let s = section_of(f);
            if !sections.contains(&s) {
                sections.push(s);
            }
        }
        sections.sort_by_key(|s| !s.is_empty());
        let titled = sections.len() > 1;
        let ordered: Vec<(bool, &String)> = sections
            .iter()
            .flat_map(|s| hidden.iter().filter(move |f| section_of(f) == *s).enumerate().map(|(n, f)| (n == 0, *f)))
            .collect();
        for (first, id) in ordered {
            if titled && first {
                let s = section_of(id);
                ui.label(RichText::new(if s.is_empty() { "Fichier".to_owned() } else { s }).small().weak());
            }
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                let mut on = false;
                if toggle(ui, &mut on).changed() {
                    next.push(id.clone());
                    changed = true;
                }
                field_label(ui, kind_of(id, i.defs), RichText::new(i.model.title_of(id)).color(ui.visuals().weak_text_color()));
            });
        }
    });
    if changed {
        out.edits.push(edit(i.view, next));
    }
}

fn fields_menu(ui: &mut Ui, i: &BarInput, out: &mut BarOutput) {
    let Some(w) = i.model.views.get(i.view) else { return };
    ui.set_min_width(280.0);
    ui.set_max_width(340.0);
    let title_combo = |ui: &mut Ui, current: &str, out: &mut BarOutput, make: &dyn Fn(String) -> VuesEdit| {
        ui.horizontal(|ui| {
            ui.label("Titre");
            if let Some(f) = pick_field(ui, ("title", i.view), &i.model.title_of(current), i, 180.0) {
                out.edits.push(make(f));
            }
        });
    };
    // the same menu for every view: the title of a card or of an event (not for a table), then the fields shown; the
    // rest of a view (its columns, its dates) is in the menu of its settings
    let view = i.view;
    match &w.layout {
        Layout::Table(_) => {}
        Layout::Kanban(k) => title_combo(ui, &k.card.title, out, &|f| VuesEdit::SetCardTitle { view, title: Some(f) }),
        Layout::Calendar(c) | Layout::Gantt(c) => title_combo(ui, &c.title, out, &|f| VuesEdit::SetCalendarField { view, key: crate::vues::CalendarKey::Title, field: Some(f) }),
    }
    field_switches(ui, i, out);
}

// ---- ⋯

fn more_menu(ui: &mut Ui, cfg: &mut ConfigState, bufs: &mut MenuBufs, i: &BarInput, preview: &mut dyn FnMut(&str) -> Option<Result<Vec<(String, Result<String, String>)>, String>>, out: &mut BarOutput) {
    ui.set_min_width(300.0);
    base_config::view_menu(ui, cfg, i.toolbar, &mut out.base);
    ui.separator();
    let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    SubMenuButton::new("Cible (dossiers, type, limite)").config(config.clone()).ui(ui, |ui| {
        ui.set_min_width(360.0);
        crate::vues_view::target_menu(ui, bufs, i.model, i.texts, &mut out.edits);
    });
    SubMenuButton::new("Formules").config(config).ui(ui, |ui| {
        base_config::formulas_menu(ui, cfg, i.toolbar, preview, &mut out.base);
    });
}

// ---- the chips

/// The pinned quick filters under the bar: a switch and the rule in words (a click opens it)
fn chips(ui: &mut Ui, state: &mut BarState, i: &BarInput, out: &mut BarOutput) {
    let lists = [List::Global, List::View(i.view)];
    if !lists.iter().any(|l| l.rules(i.model).iter().any(|r| r.pinned)) {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        for list in lists {
            let rules = list.rules(i.model);
            for (n, r) in rules.iter().enumerate().filter(|(_, r)| r.pinned) {
                let v = ui.visuals().clone();
                let accent = v.selection.stroke.color;
                let (fill, stroke, text) = if r.active { (v.selection.bg_fill.gamma_multiply(0.25), accent, v.strong_text_color()) } else { (Color32::TRANSPARENT, v.widgets.noninteractive.bg_stroke.color, v.weak_text_color()) };
                let invalid = r.to_expr(i.defs).is_err();
                egui::Frame::new().fill(fill).stroke(Stroke::new(1.0, if invalid { v.error_fg_color } else { stroke })).corner_radius(8.0).inner_margin(egui::Margin::symmetric(6, 2)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let mut on = r.active;
                        let words = r.describe(&i.model.title_of(&r.property), i.defs);
                        if toggle_named(ui, &mut on, &words).on_hover_text(if on { "Désactiver" } else { "Activer" }).changed() {
                            let mut next = rules.clone();
                            next[n].active = on;
                            out.edits.push(list.edit(next));
                        }
                        let side = ui.text_style_height(&egui::TextStyle::Body) - 2.0;
                        let chevron = egui::Image::from_bytes("bytes://glyph/chevron-down.svg", ICON_CHEVRON).tint(text).fit_to_exact_size(vec2(side, side));
                        let label = (RichText::new(words).color(text), chevron);
                        let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                        let s = ui.style_mut();
                        s.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                        s.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
                        s.spacing.button_padding = vec2(2.0, 0.0);
                        let widgets = ui.ctx().global_style().visuals.widgets.clone();
                        MenuButton::new(label).config(config).ui(ui, |ui| {
                            ui.style_mut().visuals.widgets = widgets;
                            let mut next = rules.clone();
                            // a filter with a value: the control of its value only (as the pinned filters of the file
                            // views), the boxes of a list shown at once
                            if r.op.needs_value() {
                                let new = match value_options(r, i) {
                                    Some(options) if r.op.is_list() => multi_boxes(ui, list, n, r, &options),
                                    _ => value_ui(ui, state, list, n, r, i),
                                };
                                if let Some(value) = new {
                                    next[n].value = value;
                                    out.edits.push(list.edit(next));
                                }
                                return;
                            }
                            ui.label(RichText::new(if list == List::Global { "Filtre de toutes les vues" } else { "Filtre de cette vue" }).strong());
                            match rule_row(ui, state, list, n, r, i) {
                                Some(RowAction::Changed(new)) => {
                                    next[n] = new;
                                    out.edits.push(list.edit(next));
                                }
                                Some(RowAction::Remove) => {
                                    next.remove(n);
                                    out.edits.push(list.edit(next));
                                    ui.close();
                                }
                                None => {}
                            }
                        });
                    });
                });
            }
        }
        // a new pinned filter of the view
        let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        MenuButton::new(RichText::new("+ Filtre").color(ui.visuals().weak_text_color())).config(config).ui(ui, |ui| {
            let q = base_config::search_box(ui, ("vues-bar-chip-add", i.view), "Chercher un champ…");
            ScrollArea::vertical().id_salt(("vues-bar-chip-add-list", i.view)).max_height(base_config::list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
                let all: Vec<String> = catalog(i.model, i.defs).into_iter().filter(|f| f.as_str() != "file.icon").collect();
                if let Some(f) = pick_from_sections(ui, &q, &all, i.model, i.defs) {
                    let mut next = List::View(i.view).rules(i.model);
                    next.push(Rule { pinned: true, ..Rule::new(&f, i.defs) });
                    out.edits.push(List::View(i.view).edit(next));
                    ui.close();
                }
            });
        });
    });
}
