//! A `.vues` file drawn whole (see `docs/vues-format.md`): one tab per view and a "+" that adds one, above the active
//! view a toolbar (the target, the settings of the type of the view, and the menus shared with the bases: columns,
//! sort, filters, formulas, view), the errors of the query, then the table ([`crate::vues_table`]), the calendar
//! ([`crate::vues_calendar`]) or the kanban ([`crate::vues_kanban`]).
//!
//! [`vues_view`] **writes nothing**. It returns the changes of the file ([`VuesEdit`], for
//! [`crate::vues::apply`] on the text the app gave), the cells and the tags changed in the views, the paths opened, and
//! the view shown: when [`VuesViewOutput::view_changed`] is true, or when the file changed, the app builds the query of
//! the view again ([`crate::vues_query::compile`]) and gives its rows. A change of the configuration shows at once (the
//! view draws the file as edited) until the app gives the text it wrote, or for eight seconds.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use chrono::NaiveDateTime;
use egui::{Frame, RichText, ScrollArea, TextEdit, Ui};

use crate::base::{self, Base, ViewResult};
use crate::base_config::{self, ConfigState, MenuCombo, ToolbarInput, ToolbarSlot};
use crate::base_edit::BaseEdit;
use crate::meta::{MetaDef, MetaType};
use finder_widgets::tabs::{self, TabSet, TabViewOptions};
use crate::vues::{self, CalendarKey, CalendarMode, ColumnSource, GanttScale, Layout, TargetKind, Vues, VuesEdit, KNOWN_FIELDS};
use crate::vues_calendar::{self, CalendarInput, CalendarViewState};
use crate::vues_kanban::{self, KanbanInput, KanbanViewState, TagMove};
use crate::vues_query::{Evaluator, RowData, TagNode};
use crate::vues_table::{self, cell_text, fill, CellEdit, Rejected, TableInput, TableState, VuesTexts};

/// The space between the outline of the tabs' pane and what is drawn in it
const PANE_MARGIN: f32 = 8.0;

/// How a `.vues` is shown
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VuesMode {
    /// a `.vues` opened by itself: the toolbar, the tab "+", the columns, the sort
    #[default]
    Edit,
    /// a `.vues` inside a markdown note: the tabs of the views and the cells, no toolbar and no configuration
    Read,
}

/// Which toolbar a `.vues` shows in edit mode
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VuesBar {
    /// search, settings, fields, filters (quick and pinned), sort, color, ⋯ ([`crate::vues_bar`])
    #[default]
    Simple,
    /// the bar of the bases, with the expressions ([`crate::base_config`])
    Classic,
}

/// What the view of a `.vues` draws
pub struct VuesViewInput<'a> {
    /// the text of the file, as the app read it
    pub text: &'a str,
    /// the rows of the active view (`Query::finish`), for the view the state shows
    pub rows: &'a [RowData],
    /// the rows before the limit of the view
    pub total: usize,
    pub ev: &'a Evaluator,
    pub defs: &'a [MetaDef],
    pub tags: &'a [TagNode],
    /// changes when the rows, the definitions or the tags change
    pub version: u64,
    pub now: NaiveDateTime,
    /// the cells, the cards, the events and the configuration can be changed (the app may say no; a file of a newer
    /// version is read only anyway)
    pub editable: bool,
    pub id: &'a str,
    pub max_height: Option<f32>,
    pub texts: &'a VuesTexts,
    /// the errors of the query and of its evaluation, in French
    pub errors: &'a [String],
    /// edit: the file can be configured (toolbar, tab "+", columns); read: only the cells can be typed in, nothing of
    /// the configuration is shown or written (a block embedded in a note)
    pub mode: VuesMode,
    /// a table with no row is replaced by an empty page ("Aucun élément"), without header
    pub empty_page: bool,
    /// the toolbar of the edit mode
    pub bar: VuesBar,
}

#[derive(Default, Debug)]
pub struct VuesViewOutput {
    /// the view shown
    pub view: usize,
    /// another view is shown: the app builds its query
    pub view_changed: bool,
    /// the changes of the file, for `vues::apply`
    pub config: Vec<VuesEdit>,
    pub edits: Vec<CellEdit>,
    pub tag_moves: Vec<TagMove>,
    /// the own tags changed in the cells of the tags of a table
    pub tag_edits: Vec<crate::vues_table::TagEdit>,
    pub rejected: Vec<Rejected>,
    pub opened: Vec<String>,
    pub selection: Option<Vec<String>>,
    /// the file does not read
    pub error: Option<String>,
    /// the person asked for the other toolbar
    pub bar: Option<VuesBar>,
}

/// The state of the view of a `.vues`: the view shown, the states of the table, the calendar and the kanban, the
/// toolbar, the configuration being shown before the app wrote it
#[derive(Default)]
pub struct VuesViewState {
    pub view: usize,
    table: TableState,
    kanban: KanbanViewState,
    calendar: CalendarViewState,
    config: ConfigState,
    parsed: Option<(u64, Result<Vues, String>)>,
    /// (hash of the text of the app it starts from, the text edited, the model, when)
    overlay: Option<(u64, String, Vues, Instant)>,
    bufs: MenuBufs,
    gantt: crate::vues_gantt::GanttViewState,
    bar: crate::vues_bar::BarState,
    /// the rows kept by the search, for (the key of the rows, the view, the text, the fields)
    searched: Option<(u64, Vec<RowData>)>,
    /// the colors of the color rules by path, for (the key of the rows, the rules)
    colored: Option<(u64, HashMap<String, egui::Color32>)>,
}

/// The texts being typed in the menus of the target and of the settings
#[derive(Default)]
pub struct MenuBufs {
    root: String,
    limit: (String, String),
    wip: HashMap<String, String>,
}

impl VuesViewState {
    pub fn new() -> Self {
        Self::default()
    }
}

fn hash_of(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// The model of the `.vues` for the toolbar of the bases: the target filters are the filters of all the views
pub fn as_base(v: &Vues) -> Base {
    Base {
        filters: v.target.filters.clone(),
        formulas: v.formulas.clone(),
        display_names: v.properties.iter().filter_map(|(k, p)| Some((k.clone(), p.display_name.clone()?))).collect(),
        views: v
            .views
            .iter()
            .map(|w| {
                let (order, summaries, column_size) = match &w.layout {
                    Layout::Table(t) => (t.order.clone(), t.summaries.clone(), t.column_size.clone()),
                    _ => (vec![], vec![], vec![]),
                };
                base::View { kind: w.kind.clone(), name: w.name.clone(), filters: w.filters.clone(), order, sort: w.sort.clone(), group_by: w.group_by.clone(), limit: w.limit, summaries, column_size }
            })
            .collect(),
    }
}

/// An edit of the toolbar of the bases as an edit of the `.vues`
pub fn from_base_edit(e: BaseEdit, kinds: &[(String, String)]) -> VuesEdit {
    match e {
        BaseEdit::SetOrder { view, order } => VuesEdit::SetOrder { view, order },
        BaseEdit::SetSort { view, sort } => VuesEdit::SetSort { view, sort },
        BaseEdit::SetGroup { view, group } => VuesEdit::SetGroup { view, group },
        BaseEdit::SetViewFilters { view, filters } => VuesEdit::SetViewFilters { view, filters },
        BaseEdit::SetFilters { filters } => VuesEdit::SetTargetFilters { filters },
        BaseEdit::SetLimit { view, limit } => VuesEdit::SetLimit { view, limit },
        BaseEdit::RenameView { view, name } => VuesEdit::RenameView { view, name },
        BaseEdit::AddView { kind, name } => VuesEdit::AddView { kind: if kinds.iter().any(|(k, _)| *k == kind) { kind } else { "table".into() }, name },
        BaseEdit::DuplicateView { view, name } => VuesEdit::DuplicateView { view, name },
        BaseEdit::DeleteView { view } => VuesEdit::DeleteView { view },
        BaseEdit::SetViewType { view, kind } => VuesEdit::SetViewType { view, kind },
        BaseEdit::SetDisplayName { id, name } => VuesEdit::SetDisplayName { id, name },
        BaseEdit::SetFormula { name, expr } => VuesEdit::SetFormula { name, expr },
        BaseEdit::RenameFormula { from, to } => VuesEdit::RenameFormula { from, to },
    }
}

/// The model with the titles of the fields that the file does not name (`displayName`): what is drawn, never written
pub fn with_titles(mut v: Vues, titles: &[(String, String)]) -> Vues {
    for (id, title) in titles {
        match v.properties.iter_mut().find(|(k, _)| k == id) {
            Some((_, p)) if p.display_name.is_none() => p.display_name = Some(title.clone()),
            Some(_) => {}
            None => v.properties.push((id.clone(), vues::PropDisplay { display_name: Some(title.clone()), format: None })),
        }
    }
    v
}

/// Every field a column, a card or an event can show: the index, the meta properties, the PDF, the formulas
pub fn catalog(v: &Vues, defs: &[MetaDef]) -> Vec<String> {
    let mut out: Vec<String> = KNOWN_FIELDS.iter().filter(|(k, _)| k.starts_with("file.")).map(|(k, _)| (*k).to_owned()).collect();
    out.extend(defs.iter().map(|d| format!("meta.{}", d.name)));
    out.extend(KNOWN_FIELDS.iter().filter(|(k, _)| k.starts_with("pdf.")).map(|(k, _)| (*k).to_owned()));
    out.extend(v.formulas.iter().map(|(k, _)| format!("formula.{k}")));
    out
}

/// The fields that give a date
pub(crate) fn date_fields(v: &Vues, defs: &[MetaDef]) -> Vec<String> {
    let mut out: Vec<String> = defs.iter().filter(|d| d.ty == MetaType::Date).map(|d| format!("meta.{}", d.name)).collect();
    out.extend(["file.mtime", "file.lastOpened", "pdf.created", "pdf.modified"].iter().map(|s| (*s).to_owned()));
    out.extend(v.formulas.iter().map(|(k, _)| format!("formula.{k}")));
    out
}

/// A combo of fields; Some(new value) when one is picked (Some(None): the empty one, offered when `none` is given)
pub(crate) fn field_combo(ui: &mut Ui, id: (&str, usize, &str), current: Option<&str>, choices: &[String], v: &Vues, none: Option<&str>, hint: &str) -> Option<Option<String>> {
    let mut picked = None;
    let shown = current.map(|c| v.title_of(c)).or(none.map(str::to_owned)).unwrap_or_default();
    MenuCombo::new(id).selected_text(shown).width(220.0).show_ui(ui, |ui| {
        let q = base_config::search_box(ui, id, hint);
        ScrollArea::vertical().id_salt((id, "list")).max_height(base_config::list_height(ui)).min_scrolled_height(base_config::list_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
            if let Some(n) = none {
                if ui.selectable_label(current.is_none(), n).clicked() && current.is_some() {
                    picked = Some(None);
                }
            }
            for c in choices.iter().filter(|c| base_config::matches_search(&q, &v.title_of(c), c)) {
                if ui.selectable_label(current == Some(c.as_str()), v.title_of(c)).clicked() && current != Some(c.as_str()) {
                    picked = Some(Some(c.clone()));
                }
            }
        });
    });
    picked
}

/// Boxes for a list of fields; the new list when one is ticked or unticked (the order of the list kept, a new one
/// at the end)
pub(crate) fn fields_check(ui: &mut Ui, current: &[String], choices: &[String], v: &Vues, hint: &str) -> Option<Vec<String>> {
    let mut out = None;
    let q = base_config::search_box(ui, "vues-fields-search", hint);
    // the boxes flow over the whole width of the menu; the list takes the room left in the window under it
    let room = (ui.ctx().content_rect().bottom() - ui.next_widget_position().y - 60.0).clamp(80.0, 600.0);
    ScrollArea::vertical().id_salt(("vues-fields", current.len())).max_height(room).auto_shrink([false, true]).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for c in choices.iter().filter(|c| base_config::matches_search(&q, &v.title_of(c), c)) {
                let mut on = current.contains(c);
                if ui.checkbox(&mut on, v.title_of(c)).changed() {
                    let mut next: Vec<String> = current.iter().filter(|x| *x != c).cloned().collect();
                    if on {
                        next.push(c.clone());
                    }
                    out = Some(next);
                }
            }
        });
    });
    out
}

pub(crate) fn target_menu(ui: &mut Ui, state: &mut MenuBufs, v: &Vues, t: &VuesTexts, out: &mut Vec<VuesEdit>) {
    ui.label(RichText::new(&t.roots).strong());
    if v.target.roots.is_empty() {
        ui.weak(&t.whole_base);
    }
    for (i, r) in v.target.roots.iter().enumerate() {
        ui.horizontal(|ui| {
            if finder_widgets::icons::close_button(ui).on_hover_text(&t.toolbar.remove).clicked() {
                let mut roots = v.target.roots.clone();
                roots.remove(i);
                out.push(VuesEdit::SetRoots { roots });
            }
            ui.label(r);
        });
    }
    ui.horizontal(|ui| {
        let r = ui.add(TextEdit::singleline(&mut state.root).hint_text(&t.add_root_hint).desired_width(220.0));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let ok = !state.root.trim().is_empty();
        if (ui.add_enabled(ok, egui::Button::new(&t.toolbar.add)).clicked() || enter) && ok {
            let mut roots = v.target.roots.clone();
            roots.push(state.root.trim().to_owned());
            out.push(VuesEdit::SetRoots { roots });
            state.root.clear();
        }
    });
    ui.separator();
    ui.horizontal(|ui| {
        for (k, label) in [(TargetKind::Files, &t.kind_files), (TargetKind::Folders, &t.kind_folders), (TargetKind::All, &t.kind_all)] {
            if ui.selectable_label(v.target.kind == k, label).clicked() && v.target.kind != k {
                out.push(VuesEdit::SetTargetKind { kind: k });
            }
        }
    });
    let mut rec = v.target.recursive;
    if ui.checkbox(&mut rec, &t.recursive).changed() {
        out.push(VuesEdit::SetRecursive { recursive: rec });
    }
    ui.horizontal(|ui| {
        ui.label(&t.target_limit);
        let init = v.target.limit.map(|n| n.to_string()).unwrap_or_default();
        if state.limit.0 != init {
            state.limit = (init.clone(), init.clone());
        }
        let r = ui.add(TextEdit::singleline(&mut state.limit.1).hint_text(&t.toolbar.no_limit).desired_width(110.0));
        if r.lost_focus() && state.limit.1 != init {
            match state.limit.1.trim() {
                "" => out.push(VuesEdit::SetTargetLimit { limit: None }),
                s => match s.parse::<usize>() {
                    Ok(n) => out.push(VuesEdit::SetTargetLimit { limit: Some(n) }),
                    Err(_) => state.limit.1 = init,
                },
            }
        }
    });
}

/// What the preview of a formula gives: the name of a row and the value or the error, None while busy
type Preview = Option<Result<Vec<(String, Result<String, String>)>, String>>;

/// The width of the Réglages menu: wide enough for a list of choices and the limit of a column on one line
const SETTINGS_WIDTH: f32 = 400.0;

/// A section of the Réglages menu that folds; the state is kept by its view and its title
fn section(ui: &mut Ui, view: usize, title: &str, open: bool, content: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("vues-section", view, title)).default_open(open).show(ui, content);
}

const SUMMARIES: &[&str] = &["count", "sum", "average", "min", "max", "range", "empty", "filled"];

#[allow(clippy::too_many_arguments)]
pub(crate) fn settings_menu(ui: &mut Ui, state: &mut MenuBufs, v: &Vues, view: usize, defs: &[MetaDef], tags: &[TagNode], t: &VuesTexts, out: &mut Vec<VuesEdit>) {
    let Some(w) = v.views.get(view) else { return };
    ui.set_min_width(SETTINGS_WIDTH);
    let all = catalog(v, defs);
    let grid = |ui: &mut Ui, n: u8, f: &mut dyn FnMut(&mut Ui)| {
        egui::Grid::new(("vues-settings", view, n)).num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| f(ui));
    };
    match &w.layout {
        Layout::Table(tl) => {
            section(ui, view, &t.summaries_title, true, |ui| {
            grid(ui, 1, &mut |ui| {
                for id in &tl.order {
                    ui.label(v.title_of(id));
                    let current = tl.summaries.iter().find(|(k, _)| k == id).map(|(_, s)| s.clone());
                    let label = |s: &str| t.summaries.iter().find(|(k, _)| k == s).map_or(s.to_owned(), |(_, l)| l.clone());
                    MenuCombo::new(("vues-summary", view, id.as_str())).selected_text(current.as_deref().map(label).unwrap_or_else(|| t.toolbar.none.clone())).show_ui(ui, |ui| {
                        if ui.selectable_label(current.is_none(), &t.toolbar.none).clicked() && current.is_some() {
                            out.push(VuesEdit::SetSummary { view, id: id.clone(), summary: None });
                        }
                        for s in SUMMARIES {
                            if ui.selectable_label(current.as_deref() == Some(*s), label(s)).clicked() && current.as_deref() != Some(*s) {
                                out.push(VuesEdit::SetSummary { view, id: id.clone(), summary: Some((*s).to_owned()) });
                            }
                        }
                    });
                    ui.end_row();
                }
            });
            });
        }
        Layout::Calendar(c) | Layout::Gantt(c) => {
            let gantt = matches!(w.layout, Layout::Gantt(_));
            let dates = date_fields(v, defs);
            let colors: Vec<String> = defs.iter().filter(|d| d.ty == MetaType::Choice).map(|d| format!("meta.{}", d.name)).chain(v.formulas.iter().map(|(k, _)| format!("formula.{k}"))).collect();
            grid(ui, 2, &mut |ui| {
                for (key, label, current, choices, none) in [
                    (CalendarKey::Date, &t.date, c.date.as_deref(), &dates, None),
                    (CalendarKey::End, &t.end, c.end.as_deref(), &dates, Some(t.toolbar.none.as_str())),
                    (CalendarKey::Title, &t.title, Some(c.title.as_str()), &all, None),
                    (CalendarKey::Color, &t.color, c.color.as_deref(), &colors, Some(t.toolbar.none.as_str())),
                ] {
                    ui.label(label);
                    if let Some(f) = field_combo(ui, ("vues-cal", view, label), current, choices, v, none, &t.toolbar.search_property) {
                        out.push(VuesEdit::SetCalendarField { view, key, field: f });
                    }
                    ui.end_row();
                }
                if gantt {
                    ui.label("Échelle");
                    ui.horizontal(|ui| {
                        for (s, label) in [(GanttScale::Day, "Jour"), (GanttScale::Week, "Semaine"), (GanttScale::Month, "Mois")] {
                            if ui.selectable_label(c.scale == s, label).clicked() && c.scale != s {
                                out.push(VuesEdit::SetGanttScale { view, scale: s });
                            }
                        }
                    });
                    ui.end_row();
                    return;
                }
                ui.label(&t.mode);
                ui.horizontal(|ui| {
                    for (m, label) in [(CalendarMode::Month, &t.calendar.month), (CalendarMode::Week, &t.calendar.week), (CalendarMode::Agenda, &t.calendar.agenda)] {
                        if ui.selectable_label(c.mode == m, label).clicked() && c.mode != m {
                            out.push(VuesEdit::SetCalendarMode { view, mode: m });
                        }
                    }
                });
                ui.end_row();
                ui.label(&t.week_start);
                ui.horizontal(|ui| {
                    for (sunday, label) in [(false, &t.monday), (true, &t.sunday)] {
                        if ui.selectable_label(c.sunday_first == sunday, label).clicked() && c.sunday_first != sunday {
                            out.push(VuesEdit::SetWeekStart { view, sunday });
                        }
                    }
                });
                ui.end_row();
            });
            ui.separator();
            section(ui, view, &t.fields, false, |ui| {
                if let Some(fields) = fields_check(ui, &c.fields, &all, v, &t.toolbar.search_property) {
                    out.push(VuesEdit::SetCalendarFields { view, fields });
                }
            });
        }
        Layout::Kanban(k) => {
            let mut sources: Vec<(String, String)> = defs.iter().filter(|d| d.ty == MetaType::Choice && !d.is_multiple()).map(|d| (format!("meta.{}", d.name), d.name.clone())).collect();
            for tag in tags.iter().filter(|p| tags.iter().any(|c| c.parent == Some(p.id))) {
                if let Some(path) = vues_kanban::tag_path(tags, tag.id) {
                    let s = ColumnSource::TagChildren(path.clone());
                    sources.push((s.to_text(), fill(&t.tag_children, &[("name", &path)])));
                }
            }
            let current = k.column.as_ref().map(|c| c.to_text());
            let title_of = |key: &str| sources.iter().find(|(s, _)| s == key).map_or_else(|| v.title_of(key), |(_, l)| l.clone());
            grid(ui, 3, &mut |ui| {
                ui.label(&t.columns_by);
                MenuCombo::new(("vues-kanban-col", view)).selected_text(current.as_deref().map(title_of).unwrap_or_default()).width(200.0).show_ui(ui, |ui| {
                    for (s, label) in &sources {
                        if ui.selectable_label(current.as_deref() == Some(s.as_str()), label).clicked() && current.as_deref() != Some(s.as_str()) {
                            out.push(VuesEdit::SetColumnSource { view, source: ColumnSource::parse(s) });
                        }
                    }
                });
                ui.end_row();
                ui.label(&t.title);
                if let Some(Some(f)) = field_combo(ui, ("vues-kanban-title", view, "title"), Some(k.card.title.as_str()), &all, v, None, &t.toolbar.search_property) {
                    out.push(VuesEdit::SetCardTitle { view, title: Some(f) });
                }
                ui.end_row();
            });
            let mut empty = k.show_empty;
            if ui.checkbox(&mut empty, &t.show_empty).changed() {
                out.push(VuesEdit::SetShowEmpty { view, show: empty });
            }
            let mut cover = k.card.cover.is_some();
            if ui.checkbox(&mut cover, &t.cover).changed() {
                out.push(VuesEdit::SetCardCover { view, cover: cover.then(|| "thumbnail".to_owned()) });
            }
            // the columns: the options (or the child tags), ticked when shown, with their limit
            if let Ok(board) = vues_kanban::board_of(k, defs, tags, t) {
                let labels: Vec<String> = vues_kanban::columns_of(&board, &vues::KanbanLayout { columns: None, show_empty: false, ..k.clone() }, defs, t).into_iter().map(|c| c.title).collect();
                ui.separator();
                section(ui, view, &t.shown_columns, true, |ui| {
                let mut all_on = k.columns.is_none();
                if ui.checkbox(&mut all_on, &t.all_columns).changed() {
                    out.push(VuesEdit::SetColumns { view, columns: if all_on { None } else { Some(labels.clone()) } });
                }
                grid(ui, 4, &mut |ui| {
                    for l in &labels {
                        let mut on = k.columns.as_ref().is_none_or(|c| c.iter().any(|x| x.to_lowercase() == l.to_lowercase()));
                        if ui.add_enabled(k.columns.is_some(), egui::Checkbox::new(&mut on, l)).changed() {
                            let next: Vec<String> = labels.iter().filter(|x| if *x == l { on } else { k.columns.as_ref().is_some_and(|c| c.iter().any(|y| y.to_lowercase() == x.to_lowercase())) }).cloned().collect();
                            out.push(VuesEdit::SetColumns { view, columns: Some(next) });
                        }
                        let init = k.wip_limit.iter().find(|(x, _)| x == l).map(|(_, n)| n.to_string()).unwrap_or_default();
                        let buf = state.wip.entry(format!("{view}:{l}:{init}")).or_insert_with(|| init.clone());
                        ui.horizontal(|ui| {
                            ui.weak(&t.wip);
                            let r = ui.add(TextEdit::singleline(buf).desired_width(50.0));
                            if r.lost_focus() && *buf != init {
                                match buf.trim() {
                                    "" => out.push(VuesEdit::SetWipLimit { view, column: l.clone(), limit: None }),
                                    s => match s.parse::<u32>() {
                                        Ok(n) => out.push(VuesEdit::SetWipLimit { view, column: l.clone(), limit: Some(n) }),
                                        Err(_) => *buf = init.clone(),
                                    },
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
                });
            }
            ui.separator();
            section(ui, view, &t.fields, false, |ui| {
                if let Some(fields) = fields_check(ui, &k.card.fields, &all, v, &t.toolbar.search_property) {
                    out.push(VuesEdit::SetCardFields { view, fields });
                }
            });
        }
    }
}

fn parsed<'a>(state: &'a mut VuesViewState, text: &str) -> &'a Result<Vues, String> {
    let h = hash_of(text);
    if state.parsed.as_ref().map(|p| p.0) != Some(h) {
        state.parsed = Some((h, Vues::parse(text)));
    }
    &state.parsed.as_ref().expect("parsed").1
}

/// Draws the `.vues`. See the module
pub fn vues_view(ui: &mut Ui, state: &mut VuesViewState, input: &VuesViewInput) -> VuesViewOutput {
    let mut out = VuesViewOutput::default();
    let t = input.texts;
    let text_hash = hash_of(input.text);
    let from_file = match parsed(state, input.text) {
        Ok(v) => v.clone(),
        Err(e) => {
            out.error = Some(e.clone());
            Frame::group(ui.style()).fill(ui.visuals().faint_bg_color).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
            });
            return out;
        }
    };
    // what the person changed shows until the app gives the text it wrote
    if state.overlay.as_ref().is_some_and(|o| o.0 != text_hash || o.3.elapsed() > Duration::from_secs(8)) {
        state.overlay = None;
    }
    let model = with_titles(state.overlay.as_ref().map_or(from_file.clone(), |o| o.2.clone()), &t.field_titles);
    let editable = input.editable && !model.read_only();
    let count = model.views.len().max(1);
    if state.view >= count {
        state.view = count - 1;
        out.view_changed = true;
    }
    let view = state.view;
    let titles: Vec<String> = model.views.iter().map(|v| v.name.clone()).collect();
    let configurable = editable && input.mode == VuesMode::Edit;
    let opts = TabViewOptions { add_button: configurable, margin: PANE_MARGIN, given: TabSet { title_spacing: Some(14.0), bar_height: Some(30.0), ..Default::default() }, ..Default::default() };
    let mut config: Vec<VuesEdit> = vec![];
    let mut content_out = VuesViewOutput::default();
    ui.push_id(("finder-vues-view", input.id), |ui| {
        let events = tabs::tab_view(ui, &titles, view, &opts, |ui| {
            draw_active(ui, state, &model, view, editable, configurable, input, &mut config, &mut content_out);
        });
        if let Some(i) = events.selected {
            if i != state.view {
                state.view = i;
                out.view_changed = true;
                ui.ctx().request_repaint();
            }
        }
        if events.added && configurable {
            config.push(VuesEdit::AddView { kind: "table".into(), name: format!("{} {}", t.toolbar.new_view_name, model.views.len() + 1) });
            state.view = model.views.len();
            out.view_changed = true;
        }
    });
    // the edits shown at once (none in read mode)
    if input.mode == VuesMode::Read {
        config.clear();
    }
    if !config.is_empty() {
        let base_text = state.overlay.as_ref().filter(|o| o.0 == text_hash).map_or_else(|| input.text.to_owned(), |o| o.1.clone());
        match vues::apply(&base_text, &config) {
            Ok(new_text) => {
                if let Ok(m) = Vues::parse(&new_text) {
                    if m.views.len() != model.views.len() && state.view >= m.views.len() {
                        state.view = m.views.len().saturating_sub(1);
                    }
                    state.overlay = Some((text_hash, new_text, m, Instant::now()));
                }
                out.config = config;
            }
            Err(e) => content_out.rejected.push(Rejected { path: String::new(), field: String::new(), text: String::new(), reason: e.to_string() }),
        }
        ui.ctx().request_repaint();
    }
    out.view = state.view;
    out.edits = content_out.edits;
    out.tag_moves = content_out.tag_moves;
    out.tag_edits = content_out.tag_edits;
    out.rejected = content_out.rejected;
    out.opened = content_out.opened;
    out.selection = content_out.selection;
    out.bar = content_out.bar;
    out
}

/// The fields a view shows, where the search looks
fn searched_fields(w: &vues::View) -> Vec<String> {
    match &w.layout {
        Layout::Table(t) => t.order.clone(),
        Layout::Kanban(k) => std::iter::once(k.card.title.clone()).chain(k.card.fields.iter().cloned()).collect(),
        Layout::Calendar(c) | Layout::Gantt(c) => std::iter::once(c.title.clone()).chain(c.fields.iter().cloned()).collect(),
    }
}

fn key_of(parts: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// The rows whose name or shown fields contain `query` (case ignored)
pub fn search_rows(rows: &[RowData], ev: &Evaluator, fields: &[String], query: &str, model: &Vues, now: NaiveDateTime, t: &VuesTexts) -> Vec<RowData> {
    let q = query.trim().to_lowercase();
    rows.iter()
        .filter(|r| {
            if r.name.to_lowercase().contains(&q) {
                return true;
            }
            let note = ev.note(r);
            fields.iter().filter(|f| f.as_str() != "file.icon").any(|f| ev.value(&note, f).is_ok_and(|v| cell_text(&v, model.format_of(f), now, t).to_lowercase().contains(&q)))
        })
        .cloned()
        .collect()
}

/// The colors of the color rules of a view, by path: the first rule that matches a row gives its color
pub fn rule_colors(rows: &[RowData], ev: &Evaluator, rules: &[crate::vues_rules::Rule], defs: &[MetaDef]) -> HashMap<String, egui::Color32> {
    let compiled: Vec<(String, egui::Color32)> = rules.iter().filter_map(|r| Some((r.to_expr(defs).ok()??, egui::Color32::from_hex(r.color.as_deref()?).ok()?))).collect();
    let mut out = HashMap::new();
    if compiled.is_empty() {
        return out;
    }
    for r in rows {
        let note = ev.note(r);
        if let Some((_, c)) = compiled.iter().find(|(e, _)| ev.value(&note, e).is_ok_and(|v| crate::base_expr::truthy(&v))) {
            out.insert(r.path.clone(), *c);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_active(ui: &mut Ui, state: &mut VuesViewState, model: &Vues, view: usize, editable: bool, configurable: bool, input: &VuesViewInput, config: &mut Vec<VuesEdit>, out: &mut VuesViewOutput) {
    let t = input.texts;
    let Some(w) = model.views.get(view) else { return };
    // the toolbar: the target and the settings first, then the menus of the bases
    let base = as_base(model);
    let result = ViewResult { available: catalog(model, input.defs), total: input.total, ..Default::default() };
    let mut ti = ToolbarInput::new(&base, view, Some(&result), &t.toolbar, false, input.version);
    ti.kinds = Some(&t.kinds);
    ti.group = true;
    ti.columns = matches!(w.layout, Layout::Table(_));
    let rows = input.rows;
    let ev = input.ev;
    let mut preview = |expr: &str| -> Preview {
        crate::base_expr::parse(expr).err().map(Err).or_else(|| {
            Some(Ok(rows.iter().take(5).map(|r| (r.name.clone(), ev.value(&ev.note(r), expr).map(|v| cell_text(&v, None, input.now, t)))).collect()))
        })
    };
    let simple = input.bar == VuesBar::Simple;
    if input.mode == VuesMode::Edit {
        let mut lead_edits: Vec<VuesEdit> = vec![];
        let (cfg, bufs, bar_state) = (&mut state.config, &mut state.bufs, &mut state.bar);
        if simple {
            let bi = crate::vues_bar::BarInput { model, view, defs: input.defs, tags: input.tags, texts: t, toolbar: &ti };
            let o = ui.add_enabled_ui(editable, |ui| crate::vues_bar::bar(ui, bar_state, cfg, bufs, &bi, &mut preview)).inner;
            config.extend(o.edits);
            config.extend(o.base.edits.into_iter().map(|e| from_base_edit(e, &t.kinds)));
            if o.classic {
                out.bar = Some(VuesBar::Classic);
            }
        } else {
            let toolbar = ui
                .add_enabled_ui(editable, |ui| {
                    base_config::toolbar_with(ui, cfg, &ti, &mut preview, &mut |ui, slot| match slot {
                        ToolbarSlot::First => base_config::icon_menu(ui, base_config::ICON_TARGET, "target", &t.target, |ui| target_menu(ui, bufs, model, t, &mut lead_edits)),
                        ToolbarSlot::AfterColumns => base_config::icon_menu(ui, base_config::ICON_SETTINGS, "settings", &t.settings, |ui| settings_menu(ui, bufs, model, view, input.defs, input.tags, t, &mut lead_edits)),
                    })
                })
                .inner;
            config.extend(lead_edits);
            config.extend(toolbar.edits.into_iter().map(|e| from_base_edit(e, &t.kinds)));
        }
        ui.horizontal_wrapped(|ui| {
            // a table says its count at the bottom
            if !matches!(w.layout, Layout::Table(_)) {
                ui.weak(fill(&t.count, &[("n", &input.total.to_string())]));
            }
            if model.read_only() {
                ui.colored_label(ui.visuals().warn_fg_color, &t.read_only);
            }
            for w in &model.warnings {
                ui.colored_label(ui.visuals().warn_fg_color, RichText::new(w).small());
            }
            if !simple && ui.small_button("Barre simple").on_hover_text("Recherche, champs, filtres épinglables, tri et couleurs").clicked() {
                out.bar = Some(VuesBar::Simple);
            }
        });
    }
    for e in input.errors {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    // the search of the simple bar keeps some of the rows; the color rules color them
    let query = if simple && input.mode == VuesMode::Edit { state.bar.search.get(&view).map(|s| s.trim().to_owned()).unwrap_or_default() } else { String::new() };
    let mut version = input.version;
    let shown: &[RowData] = if query.is_empty() {
        state.searched = None;
        input.rows
    } else {
        let fields = searched_fields(w);
        let key = key_of((input.version, view, &query, &fields));
        if state.searched.as_ref().map(|s| s.0) != Some(key) {
            state.searched = Some((key, search_rows(input.rows, input.ev, &fields, &query, model, input.now, t)));
        }
        version = version.wrapping_mul(31).wrapping_add(key);
        &state.searched.as_ref().expect("searched").1
    };
    let colors_key = key_of((version, view, format!("{:?}", w.colors)));
    if !w.colors.is_empty() {
        if state.colored.as_ref().map(|c| c.0) != Some(colors_key) {
            state.colored = Some((colors_key, rule_colors(shown, input.ev, &w.colors, input.defs)));
        }
        version = version.wrapping_mul(31).wrapping_add(colors_key);
    } else {
        state.colored = None;
    }
    let row_colors = state.colored.as_ref().map(|c| &c.1);
    let rows = shown;
    // what is left under the toolbar (and under `max_height`); a table keeps a line for its summaries and its count
    let left = ui.available_height();
    // `max_height` infinite: automatic height, each view takes what its content needs
    // in a note (read mode) the height asked is the height of the view: the note scrolls, what is left of the ui under the
    // text being what the editor gives, not a room to keep to
    let height = Some(match input.max_height {
        Some(h) if h.is_infinite() => f32::INFINITY,
        Some(h) if input.mode == VuesMode::Read => h.max(120.0),
        Some(h) => h.min(left).max(120.0),
        None => left.max(120.0),
    });
    match &w.layout {
        Layout::Table(_) if input.empty_page && input.rows.is_empty() && input.total == 0 => {
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), height.unwrap_or(120.0).min(160.0)), egui::Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
                ui.weak(&t.empty);
            });
        }
        Layout::Table(tl) => {
            let footer = (!tl.summaries.is_empty() as u8 + 1) as f32 * (ui.spacing().interact_size.y + ui.spacing().item_spacing.y);
            let height = height.map(|h| (h - footer).max(100.0));
            let total = if query.is_empty() { input.total } else { rows.len() };
            let ti = TableInput { vues: model, view, rows, total, ev: input.ev, defs: input.defs, tags: input.tags, version, now: input.now, editable, configurable, id: input.id, max_height: height, texts: t, row_colors };
            let o = vues_table::table_view(ui, &mut state.table, &ti);
            out.edits.extend(o.edits);
            out.tag_edits.extend(o.tag_edits);
            out.rejected.extend(o.rejected);
            out.opened.extend(o.opened);
            out.selection = o.selection;
            config.extend(o.config);
        }
        Layout::Calendar(_) => {
            let ci = CalendarInput { vues: model, view, rows, ev: input.ev, defs: input.defs, version, now: input.now, editable, configurable, id: input.id, max_height: height, texts: t, row_colors };
            let o = vues_calendar::calendar_view(ui, &mut state.calendar, &ci);
            out.edits.extend(o.edits);
            out.opened.extend(o.opened);
            out.selection = o.clicked.map(|c| vec![c]);
            config.extend(o.config);
        }
        Layout::Gantt(_) => {
            let ci = CalendarInput { vues: model, view, rows, ev: input.ev, defs: input.defs, version, now: input.now, editable, configurable, id: input.id, max_height: height, texts: t, row_colors };
            let o = crate::vues_gantt::gantt_view(ui, &mut state.gantt, &ci);
            out.edits.extend(o.edits);
            out.opened.extend(o.opened);
            out.selection = o.clicked.map(|c| vec![c]);
            if configurable {
                config.extend(o.config);
            }
        }
        Layout::Kanban(_) => {
            let ki = KanbanInput { vues: model, view, rows, ev: input.ev, defs: input.defs, tags: input.tags, version, now: input.now, editable, id: input.id, max_height: height, texts: t, row_colors };
            let o = vues_kanban::kanban_view(ui, &mut state.kanban, &ki);
            out.edits.extend(o.edits);
            out.tag_moves.extend(o.tag_moves);
            out.opened.extend(o.opened);
            out.selection = o.clicked.map(|c| vec![c]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::{ChoiceOption, Config};
    use crate::vues_query::Ctx;

    const TEXT: &str = "version: 1\ntarget:\n  roots: ['.']\n  filters: 'file.ext == \"pdf\"'\nformulas:\n  f: '1'\nproperties:\n  meta.Statut: {displayName: État}\nviews:\n  - type: table\n    name: T\n    order: [file.name, Statut]\n    columnSize: {file.name: 200}\n  - type: calendar\n    name: C\n    date: Échéance\n  - type: kanban\n    name: K\n    column: Statut\n";

    fn defs() -> Vec<MetaDef> {
        let d = |id, name: &str, ty, config| MetaDef { id, name: name.into(), ty, description: String::new(), config };
        vec![
            d(1, "Statut", MetaType::Choice, Config { options: vec![ChoiceOption { id: 1, label: "Fini".into(), color: String::new() }], ..Default::default() }),
            d(2, "Échéance", MetaType::Date, Config::default()),
        ]
    }

    #[test]
    fn the_model_and_the_edits_of_the_toolbar() {
        let v = Vues::parse(TEXT).unwrap();
        let b = as_base(&v);
        assert_eq!(b.views.len(), 3);
        assert_eq!(b.views[0].order, ["file.name", "Statut"]);
        assert_eq!(b.views[0].column_size, [("file.name".to_owned(), 200.0)]);
        assert!(b.views[1].order.is_empty());
        assert_eq!(b.filters, v.target.filters);
        assert_eq!(b.title_of("meta.Statut"), "État");
        let kinds = VuesTexts::default().kinds;
        assert_eq!(from_base_edit(BaseEdit::SetFilters { filters: None }, &kinds), VuesEdit::SetTargetFilters { filters: None });
        assert_eq!(from_base_edit(BaseEdit::AddView { kind: "cards".into(), name: "X".into() }, &kinds), VuesEdit::AddView { kind: "table".into(), name: "X".into() });
        assert_eq!(from_base_edit(BaseEdit::AddView { kind: "kanban".into(), name: "X".into() }, &kinds), VuesEdit::AddView { kind: "kanban".into(), name: "X".into() });
        let c = catalog(&v, &defs());
        assert!(c.contains(&"file.name".to_owned()) && c.contains(&"meta.Échéance".to_owned()) && c.contains(&"pdf.pages".to_owned()) && c.contains(&"formula.f".to_owned()));
        assert_eq!(date_fields(&v, &defs())[0], "meta.Échéance");
    }

    #[test]
    fn a_group_by_draws_in_the_three_views_and_changes_nothing() {
        use crate::base_expr::V;
        let text = "version: 1
views:
  - type: table
    name: T
    order: [file.name, Statut]
    groupBy: {property: Statut}
  - type: calendar
    name: C
    date: Échéance
    groupBy: {property: Statut}
  - type: kanban
    name: K
    column: Statut
    groupBy: {property: Client, direction: desc}
";
        let d = defs();
        let tags: Vec<TagNode> = vec![];
        let now = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let v = Vues::parse(text).unwrap();
        let q = Ctx { file: std::path::Path::new("/r/v.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now, force_residual: false };
        let ev = Evaluator::new(&v, &q);
        let day = |n: i64| crate::vues_query::day(1_764_547_200.0 + n as f64 * 86_400.0);
        let rows: Vec<RowData> = (0..6)
            .map(|i| RowData {
                path: format!("/r/{i}.pdf"),
                name: format!("{i}.pdf"),
                metas: vec![("Statut".into(), if i % 3 == 0 { V::Null } else { V::Str("Fini".into()) }), ("Échéance".into(), day(i)), ("Client".into(), V::Str(if i % 2 == 0 { "Dupont" } else { "Martin" }.into()))],
                ..Default::default()
            })
            .collect();
        let texts = VuesTexts::default();
        let input = VuesViewInput { text, rows: &rows, total: 6, ev: &ev, defs: &d, tags: &tags, version: 1, now, editable: true, id: "g", max_height: Some(600.0), texts: &texts, errors: &[], mode: VuesMode::Edit, empty_page: false, bar: VuesBar::Simple };
        let ctx = egui::Context::default();
        let mut state = VuesViewState::new();
        for view in 0..3 {
            state.view = view;
            for n in 0..3 {
                let mut out = VuesViewOutput::default();
                let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0))), time: Some(view as f64 + n as f64 * 0.1), ..Default::default() };
                let mut o = ctx.run_ui(raw, |ui| out = vues_view(ui, &mut state, &input));
                o.textures_delta.clear();
                assert!(!out.view_changed && out.config.is_empty() && out.edits.is_empty() && out.tag_moves.is_empty() && out.opened.is_empty() && out.error.is_none(), "view {view}: {out:?}");
            }
        }
    }

    #[test]
    fn every_view_draws_and_nothing_changes_without_an_action() {
        let d = defs();
        let tags: Vec<TagNode> = vec![];
        let now = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let v = Vues::parse(TEXT).unwrap();
        let q = Ctx { file: std::path::Path::new("/r/v.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now, force_residual: false };
        let ev = Evaluator::new(&v, &q);
        let rows = vec![RowData { path: "/r/a.pdf".into(), name: "a.pdf".into(), metas: vec![("Statut".into(), crate::base_expr::V::Str("Fini".into()))], ..Default::default() }];
        let texts = VuesTexts::default();
        let errors = vec!["filtre x : erreur".to_owned()];
        let input = VuesViewInput { text: TEXT, rows: &rows, total: 1, ev: &ev, defs: &d, tags: &tags, version: 1, now, editable: true, id: "v", max_height: Some(500.0), texts: &texts, errors: &errors, mode: VuesMode::Edit, empty_page: false, bar: VuesBar::Simple };
        let ctx = egui::Context::default();
        let mut state = VuesViewState::new();
        for view in 0..3 {
            state.view = view;
            for n in 0..3 {
                let mut out = VuesViewOutput::default();
                let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), time: Some(view as f64 + n as f64 * 0.1), ..Default::default() };
                let mut o = ctx.run_ui(raw, |ui| out = vues_view(ui, &mut state, &input));
                o.textures_delta.clear();
                assert_eq!(out.view, view);
                assert!(!out.view_changed && out.config.is_empty() && out.edits.is_empty() && out.tag_moves.is_empty() && out.rejected.is_empty() && out.error.is_none(), "view {view}: {out:?}");
            }
        }
        // a file that does not read
        let bad = VuesViewInput { text: "a: [", ..input };
        let mut out = VuesViewOutput::default();
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), time: Some(9.0), ..Default::default() };
        let mut o = ctx.run_ui(raw, |ui| out = vues_view(ui, &mut state, &bad));
        o.textures_delta.clear();
        assert!(out.error.is_some());
    }

    #[test]
    fn read_mode_shows_no_toolbar_and_writes_no_configuration() {
        let d = defs();
        let tags: Vec<TagNode> = vec![];
        let now = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let v = Vues::parse(TEXT).unwrap();
        let q = Ctx { file: std::path::Path::new("/r/v.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now, force_residual: false };
        let ev = Evaluator::new(&v, &q);
        let rows = vec![RowData { path: "/r/a.pdf".into(), name: "a.pdf".into(), ..Default::default() }];
        let texts = VuesTexts::default();
        let mut input = VuesViewInput { text: TEXT, rows: &rows, total: 1, ev: &ev, defs: &d, tags: &tags, version: 1, now, editable: true, id: "r", max_height: Some(500.0), texts: &texts, errors: &[], mode: VuesMode::Read, empty_page: false, bar: VuesBar::Simple };
        let ctx = egui::Context::default();
        let mut height = |mode, t: f64| {
            input.mode = mode;
            let mut state = VuesViewState::new();
            let mut used = 0.0;
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), time: Some(t), ..Default::default() };
            let mut o = ctx.run_ui(raw, |ui| {
                let out = vues_view(ui, &mut state, &input);
                assert!(out.config.is_empty());
                used = ui.min_rect().height();
            });
            o.textures_delta.clear();
            used
        };
        // the toolbar takes room in edit mode only
        let edit = height(VuesMode::Edit, 0.0);
        let read = height(VuesMode::Read, 1.0);
        assert!(read < edit, "read {read} edit {edit}");
    }

    #[test]
    fn the_height_asked_bounds_every_view_and_auto_follows_the_content() {
        let d = defs();
        let tags: Vec<TagNode> = vec![];
        let now = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let v = Vues::parse(TEXT).unwrap();
        let q = Ctx { file: std::path::Path::new("/r/v.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now, force_residual: false };
        let ev = Evaluator::new(&v, &q);
        let rows: Vec<RowData> = (0..90).map(|i| RowData { path: format!("/r/{i}.pdf"), name: format!("{i}.pdf"), ..Default::default() }).collect();
        let texts = VuesTexts::default();
        let ctx = egui::Context::default();
        for (view, kind) in ["table", "calendar", "kanban"].iter().enumerate() {
            for (max, limit) in [(Some(400.0), 520.0), (Some(f32::INFINITY), 4000.0)] {
                let input = VuesViewInput { text: TEXT, rows: &rows, total: 90, ev: &ev, defs: &d, tags: &tags, version: 1, now, editable: true, id: "h", max_height: max, texts: &texts, errors: &[], mode: VuesMode::Read, empty_page: false, bar: VuesBar::Simple };
                let mut state = VuesViewState::new();
                state.view = view;
                let mut used = 0.0;
                for n in 0..3 {
                    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), time: Some(n as f64 * 0.1), ..Default::default() };
                    let mut o = ctx.run_ui(raw, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            vues_view(ui, &mut state, &input);
                            used = ui.min_rect().height();
                        });
                    });
                    o.textures_delta.clear();
                }
                assert!(used < limit, "{kind} with {max:?}: {used}");
            }
        }
    }

    #[test]
    fn the_simple_bar_draws_the_four_views_and_the_search_and_the_colors_keep_their_rows() {
        use crate::base_expr::V;
        let text = "version: 1
target:
  roots: ['.']
views:
  - type: table
    name: T
    order: [file.name, Statut]
    quickFilters:
      - property: file.name
        op: contains
        value: pdf
        pinned: true
    colorRules:
      - property: Statut
        op: is
        value: Fini
        color: '#46a758'
  - type: calendar
    name: C
    date: Échéance
  - type: kanban
    name: K
    column: Statut
  - type: gantt
    name: G
    date: Échéance
";
        let d = defs();
        let tags: Vec<TagNode> = vec![];
        let now = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let v = Vues::parse(text).unwrap();
        assert!(v.warnings.is_empty(), "{:?}", v.warnings);
        let q = Ctx { file: std::path::Path::new("/r/v.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now, force_residual: false };
        let ev = Evaluator::new(&v, &q);
        let day = |n: i64| crate::vues_query::day(1_764_547_200.0 + n as f64 * 86_400.0);
        let rows: Vec<RowData> = (0..6)
            .map(|i| RowData { path: format!("/r/{i}.pdf"), name: format!("{i}.pdf"), metas: vec![("Statut".into(), if i % 2 == 0 { V::Str("Fini".into()) } else { V::Null }), ("Échéance".into(), day(i))], ..Default::default() })
            .collect();
        let texts = VuesTexts::default();
        let found = search_rows(&rows, &ev, &["file.name".into(), "Statut".into()], "FINI", &v, now, &texts);
        assert_eq!(found.len(), 3);
        assert_eq!(search_rows(&rows, &ev, &[], "4.p", &v, now, &texts).len(), 1);
        let colors = rule_colors(&rows, &ev, &v.views[0].colors, &d);
        assert_eq!(colors.len(), 3);
        assert_eq!(colors.get("/r/0.pdf"), egui::Color32::from_hex("#46a758").ok().as_ref());
        let input = VuesViewInput { text, rows: &rows, total: 6, ev: &ev, defs: &d, tags: &tags, version: 1, now, editable: true, id: "s", max_height: Some(600.0), texts: &texts, errors: &[], mode: VuesMode::Edit, empty_page: false, bar: VuesBar::Simple };
        let ctx = egui::Context::default();
        let mut state = VuesViewState::new();
        state.bar.search.insert(0, "3".into());
        for view in 0..4 {
            state.view = view;
            for n in 0..3 {
                let mut out = VuesViewOutput::default();
                let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 800.0))), time: Some(view as f64 + n as f64 * 0.1), ..Default::default() };
                let mut o = ctx.run_ui(raw, |ui| out = vues_view(ui, &mut state, &input));
                o.textures_delta.clear();
                assert!(!out.view_changed && out.config.is_empty() && out.edits.is_empty() && out.bar.is_none() && out.error.is_none(), "view {view}: {out:?}");
            }
        }
        // the search of the table kept one row
        assert_eq!(state.searched.as_ref().map(|s| s.1.len()), None, "the search is of the table only");
        state.view = 0;
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 800.0))), time: Some(9.0), ..Default::default() };
        let mut o = ctx.run_ui(raw, |ui| {
            vues_view(ui, &mut state, &input);
        });
        o.textures_delta.clear();
        assert_eq!(state.searched.as_ref().map(|s| s.1.len()), Some(1));
    }
}
