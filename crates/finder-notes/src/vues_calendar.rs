//! The calendar view of a `.vues` (see `docs/vues-format.md`, § 6.2): the rows of [`crate::vues_query`] as the
//! events of [`finder_widgets::calendar`], on the day of the field `date` (to the day of `end` when it is given), with the
//! title, the color and the fields of the view.
//!
//! [`calendar_view`] **writes nothing**. An event dropped on another day gives the [`CellEdit`]s of `date` and of
//! `end` moved by the same number of days, for the app to write in `meta_values`; only an event whose `date` (and
//! `end`, when it has one) are `meta.*` properties of type date can be dragged. A change of mode gives a
//! [`VuesEdit::SetCalendarMode`] for the file. The event shows its new days at once, until the next version of the
//! rows. The rows without a date are counted under the calendar.
//!
//! With a `groupBy` the events are colored by group (unless the view has a `color`) and a legend above the calendar
//! shows the groups with their count: a click on one hides or shows its events (kept in the state, not in the file).

use std::collections::{HashMap, HashSet};

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use egui::{Color32, Ui};

use crate::base_expr::V;
use finder_widgets::calendar::{self, CalEvent, CalendarMode as Mode, CalendarOptions, CalendarState};
use crate::meta::{MetaDef, MetaType};
use crate::vues::{field, CalendarLayout, CalendarMode, Field, Layout, Vues, VuesEdit};
use crate::vues_group::{group_of_rows, groups_of, Group};
use crate::vues_query::{Evaluator, RowData};
use crate::vues_table::{cell_text, fill, CellEdit, VuesTexts};

/// What the calendar draws
pub struct CalendarInput<'a> {
    pub vues: &'a Vues,
    pub view: usize,
    /// the rows of `Query::finish`
    pub rows: &'a [RowData],
    pub ev: &'a Evaluator,
    pub defs: &'a [MetaDef],
    /// changes when the rows or the definitions change
    pub version: u64,
    pub now: NaiveDateTime,
    /// the events can be moved (false for a file of a newer version)
    pub editable: bool,
    /// the mode chosen is written to the file (false in a note: the calendar keeps the mode chosen by itself)
    pub configurable: bool,
    pub id: &'a str,
    pub max_height: Option<f32>,
    pub texts: &'a VuesTexts,
    /// the colors of the color rules of the view, by path (`crate::vues_rules`)
    pub row_colors: Option<&'a std::collections::HashMap<String, egui::Color32>>,
}

#[derive(Default, Debug)]
pub struct CalendarViewOutput {
    pub edits: Vec<CellEdit>,
    pub config: Vec<VuesEdit>,
    /// the paths double clicked
    pub opened: Vec<String>,
    pub clicked: Option<String>,
}

/// The state of a calendar view: the calendar, the events computed, the events moved and not read again yet
#[derive(Default)]
pub struct CalendarViewState {
    cal: CalendarState,
    computed: Option<(u64, usize)>,
    events: Vec<CalEvent>,
    undated: usize,
    /// event to its new (start, end), until the next version of the rows
    moved: HashMap<String, (NaiveDate, Option<NaiveDate>)>,
    /// the groups of the rows (`groupBy`), the group of each event (an index in `groups`) and the ones hidden
    groups: Vec<Group>,
    event_group: Vec<usize>,
    hidden: HashSet<String>,
}

impl CalendarViewState {
    pub fn new() -> Self {
        Self::default()
    }
}

fn def_of<'a>(defs: &'a [MetaDef], id: &str) -> Option<&'a MetaDef> {
    let Field::Meta(name) = field(id) else { return None };
    defs.iter().find(|d| d.name == name).or_else(|| defs.iter().find(|d| d.name.to_lowercase() == name.to_lowercase()))
}

/// The meta property of type date a field id names, if it is one (a date that can be written)
pub fn date_def<'a>(defs: &'a [MetaDef], id: &str) -> Option<&'a MetaDef> {
    def_of(defs, id).filter(|d| d.ty == MetaType::Date)
}

pub(crate) fn day_of(v: &V) -> Option<NaiveDate> {
    match v {
        V::Date(d, _) => Some(d.date()),
        V::Str(s) => crate::base_expr::parse_date(s).map(|(d, _)| d.date()),
        _ => None,
    }
}

/// The start and the end of the value of a date field: a date, or a range (a property of type date with the option
/// `range` gives a list of two dates)
fn range_of(v: &V) -> Option<(NaiveDateTime, Option<NaiveDateTime>)> {
    match v {
        V::Date(d, _) => Some((*d, None)),
        V::List(l) => match l.as_slice() {
            [V::Date(a, _), V::Date(b, _)] => Some((*a, Some(*b))),
            _ => None,
        },
        V::Str(s) => crate::base_expr::parse_date(s).map(|(d, _)| (d, None)),
        _ => None,
    }
}

/// The color of an event: the color of the option of a choice, or a `#rrggbb` text
fn color_of(v: &V, def: Option<&MetaDef>) -> Option<Color32> {
    let label = match v {
        V::Str(s) => s.clone(),
        V::List(l) => l.first()?.show(),
        _ => return None,
    };
    if let Some(d) = def.filter(|d| d.ty == MetaType::Choice) {
        if let Some(o) = d.config.options.iter().find(|o| o.label == label) {
            return Color32::from_hex(&o.color).ok();
        }
    }
    Color32::from_hex(label.trim()).ok()
}

/// The color of a group in a calendar grouped by a field: the palette of the tags, by the place of the group
pub fn group_color(group: usize) -> Color32 {
    crate::tags::hex(crate::tags::PALETTE[group % crate::tags::PALETTE.len()])
}

/// The events of the rows, how many rows have no date, and the index of the row of each event
pub fn events_of(input: &CalendarInput, layout: &CalendarLayout) -> (Vec<CalEvent>, usize, Vec<usize>) {
    let Some(date) = &layout.date else { return (vec![], input.rows.len(), vec![]) };
    // a range property holds both ends: no `end` field is needed to move it
    let movable = input.editable && date_def(input.defs, date).is_some_and(|d| d.config.range || layout.end.as_deref().is_none_or(|e| date_def(input.defs, e).is_some()));
    let color_def = layout.color.as_deref().and_then(|c| def_of(input.defs, c));
    let mut events = vec![];
    let mut event_rows = vec![];
    let mut undated = 0;
    for (r, row) in input.rows.iter().enumerate() {
        let note = input.ev.note(row);
        let value = |id: &str| input.ev.value(&note, id).unwrap_or(V::Null);
        let Some((from, until)) = range_of(&value(date)) else {
            undated += 1;
            continue;
        };
        let start = from.date();
        let text = |id: &str| match input.ev.value(&note, id) {
            Ok(v) => cell_text(&v, input.vues.format_of(id), input.now, input.texts),
            Err(e) => format!("⚠ {e}"),
        };
        let mut title = text(&layout.title);
        if title.is_empty() {
            title = row.name.clone();
        }
        events.push(CalEvent {
            id: row.path.clone(),
            title,
            start,
            end: until.map(|u| u.date()).or_else(|| layout.end.as_deref().and_then(|e| day_of(&value(e)))).filter(|e| *e >= start),
            color: input.row_colors.and_then(|m| m.get(&row.path)).copied().or_else(|| layout.color.as_deref().and_then(|c| color_of(&value(c), color_def))),
            // "Name: value", nothing for a field without a value
            fields: layout.fields.iter().filter(|f| f.as_str() != "file.icon").map(|f| Some(text(f)).filter(|t| !t.is_empty()).map(|t| format!("{}: {t}", input.vues.title_of(f))).unwrap_or_default()).collect(),
            movable,
            // the field "icon" is not a line: it draws the icon of the file before the title
            icon: layout.fields.iter().any(|f| f == "file.icon").then(|| (row.path.clone(), row.is_dir)),
        });
        event_rows.push(r);
    }
    (events, undated, event_rows)
}

fn stored_at(day: NaiveDate, time: NaiveTime) -> i64 {
    day.and_time(time).and_utc().timestamp()
}

/// The edits of an event moved by `days` days: its `date`, and its `end` when it has one. A property with the
/// option `range` holds both ends in one value.
pub fn move_edits(layout: &CalendarLayout, defs: &[MetaDef], e: &CalEvent, days: i64) -> Vec<CellEdit> {
    move_edits_at(layout, defs, e, days, (NaiveTime::MIN, NaiveTime::MIN))
}

/// The same, each end keeping its time of day (`times`: the one of the start and the one of the end)
pub fn move_edits_at(layout: &CalendarLayout, defs: &[MetaDef], e: &CalEvent, days: i64, times: (NaiveTime, NaiveTime)) -> Vec<CellEdit> {
    let mut out = vec![];
    let delta = Duration::days(days);
    let start = stored_at(e.start + delta, times.0);
    let end = e.end.map(|d| stored_at(d + delta, times.1));
    if let Some(d) = layout.date.as_deref().and_then(|id| date_def(defs, id)) {
        let value = if d.config.range { crate::meta::encode_date(start, end) } else { start.to_string() };
        out.push(CellEdit { path: e.id.clone(), def_id: d.id, name: d.name.clone(), value: Some(value), new_def: None });
        if d.config.range {
            return out;
        }
    }
    if let (Some(end), Some(d)) = (end, layout.end.as_deref().and_then(|id| date_def(defs, id))) {
        out.push(CellEdit { path: e.id.clone(), def_id: d.id, name: d.name.clone(), value: Some(end.to_string()), new_def: None });
    }
    out
}

/// The time of day of the start and of the end of the event of a row, to keep them when it is moved
pub(crate) fn times_of(input: &CalendarInput, layout: &CalendarLayout, path: &str) -> (NaiveTime, NaiveTime) {
    let Some(row) = input.rows.iter().find(|r| r.path == path) else { return (NaiveTime::MIN, NaiveTime::MIN) };
    let note = input.ev.note(row);
    let value = |id: &str| input.ev.value(&note, id).unwrap_or(V::Null);
    let (from, until) = layout.date.as_deref().and_then(|d| range_of(&value(d))).unzip();
    let end = until.flatten().or_else(|| layout.end.as_deref().and_then(|e| range_of(&value(e))).map(|(a, _)| a));
    (from.map_or(NaiveTime::MIN, |d| d.time()), end.map_or(NaiveTime::MIN, |d| d.time()))
}

fn mode_to(m: CalendarMode) -> Mode {
    match m {
        CalendarMode::Month => Mode::Month,
        CalendarMode::Week => Mode::Week,
        CalendarMode::Agenda => Mode::Agenda,
    }
}

fn mode_from(m: Mode) -> CalendarMode {
    match m {
        Mode::Month => CalendarMode::Month,
        Mode::Week => CalendarMode::Week,
        Mode::Agenda => CalendarMode::Agenda,
    }
}

/// Draws the calendar view. See the module
pub fn calendar_view(ui: &mut Ui, state: &mut CalendarViewState, input: &CalendarInput) -> CalendarViewOutput {
    let mut out = CalendarViewOutput::default();
    let Some(view) = input.vues.views.get(input.view) else { return out };
    let layout = match &view.layout {
        Layout::Calendar(c) => c.clone(),
        _ => CalendarLayout::default(),
    };
    if layout.date.is_none() {
        ui.colored_label(ui.visuals().warn_fg_color, &input.texts.no_date);
        return out;
    }
    if state.computed != Some((input.version, input.view)) {
        if state.computed.map(|c| c.1) != Some(input.view) {
            state.cal = CalendarState::default();
        }
        let (events, undated, event_rows) = events_of(input, &layout);
        (state.events, state.undated) = (events, undated);
        state.groups = match view.group_by.as_ref() {
            Some(key) => groups_of(input.rows, input.ev, key, input.vues, input.defs, input.now, input.texts),
            None => vec![],
        };
        let of_row = group_of_rows(input.rows.len(), &state.groups);
        state.event_group = event_rows.iter().map(|&r| of_row.get(r).copied().unwrap_or(0)).collect();
        // colored by group, unless the view has a color of its own
        if layout.color.is_none() && !state.groups.is_empty() {
            for (e, g) in state.events.iter_mut().zip(&state.event_group) {
                if input.row_colors.is_some_and(|m| m.contains_key(&e.id)) {
                    continue;
                }
                e.color = Some(group_color(*g));
            }
        }
        state.hidden.retain(|h| state.groups.iter().any(|g| g.label == *h));
        state.moved.clear();
        state.computed = Some((input.version, input.view));
    }
    let events: Vec<CalEvent> = state
        .events
        .iter()
        .zip(state.event_group.iter().chain(std::iter::repeat(&0)))
        .filter(|(_, g)| state.groups.get(**g).is_none_or(|g| !state.hidden.contains(&g.label)))
        .map(|(e, _)| match state.moved.get(&e.id) {
            Some((start, end)) => CalEvent { start: *start, end: *end, ..e.clone() },
            None => e.clone(),
        })
        .collect();
    // the legend of the groups: a click hides or shows one
    if !state.groups.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (g, group) in state.groups.iter().enumerate() {
                let mut shown = !state.hidden.contains(&group.label);
                let color = if layout.color.is_none() { group_color(g) } else { ui.visuals().text_color() };
                let label = egui::RichText::new(format!("{} ({})", group.label, group.rows.len())).color(color);
                if ui.checkbox(&mut shown, label).changed() {
                    if shown {
                        state.hidden.remove(&group.label);
                    } else {
                        state.hidden.insert(group.label.clone());
                    }
                }
            }
        });
    }
    let mut o = CalendarOptions::new(&format!("{}-{}", input.id, input.view), input.now.date());
    o.mode = mode_to(layout.mode);
    o.sunday_first = layout.sunday_first;
    o.draggable = input.editable;
    o.max_height = input.max_height.map(|h| h - if state.undated > 0 { 20.0 } else { 0.0 } - if state.groups.is_empty() { 0.0 } else { 30.0 });
    o.texts = input.texts.calendar.clone();
    let c = calendar::calendar(ui, &mut state.cal, &events, &o);
    if let Some(m) = c.mode_changed {
        out.config.push(VuesEdit::SetCalendarMode { view: input.view, mode: mode_from(m) });
    }
    if input.configurable {
        // the file is the truth: the mode chosen is written (and shown at once by the model of the view), so the
        // calendar does not keep one of its own that the file would not have
        state.cal.mode = None;
    }
    out.clicked = c.clicked;
    out.opened.extend(c.opened);
    if let Some(m) = c.moved {
        if let Some(e) = events.iter().find(|e| e.id == m.event) {
            let days = m.days();
            out.edits = move_edits_at(&layout, input.defs, e, days, times_of(input, &layout, &e.id));
            state.moved.insert(e.id.clone(), (e.start + Duration::days(days), e.end.map(|d| d + Duration::days(days))));
        }
    }
    if state.undated > 0 {
        ui.weak(fill(&input.texts.undated, &[("count", &state.undated.to_string())]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::{ChoiceOption, Config};
    use crate::vues_query::{day, Ctx, TagNode};

    fn defs() -> Vec<MetaDef> {
        let d = |id, name: &str, ty, config| MetaDef { id, name: name.into(), ty, description: String::new(), config };
        vec![
            d(1, "Échéance", MetaType::Date, Config::default()),
            d(2, "Fin", MetaType::Date, Config::default()),
            d(3, "Statut", MetaType::Choice, Config { options: vec![ChoiceOption { id: 1, label: "Fini".into(), color: "#22aa55".into() }], ..Default::default() }),
            d(4, "Client", MetaType::Text, Config::default()),
        ]
    }

    fn secs(y: i32, m: u32, dd: u32) -> f64 {
        NaiveDate::from_ymd_opt(y, m, dd).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp() as f64
    }

    #[test]
    fn a_range_property_is_an_event_of_several_days_and_moves_whole() {
        let v = Vues::parse("version: 1\nviews:\n  - type: calendar\n    date: meta.Période\n").unwrap();
        let mut d = defs();
        d.push(MetaDef { id: 5, name: "Période".into(), ty: MetaType::Date, description: String::new(), config: Config { range: true, time: true, ..Default::default() } });
        let tags: Vec<TagNode> = vec![];
        let now = NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let ctx_q = Ctx { file: std::path::Path::new("/r/t.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now, force_residual: false };
        let ev = Evaluator::new(&v, &ctx_q);
        let at = |y, m, dd, h| NaiveDate::from_ymd_opt(y, m, dd).unwrap().and_hms_opt(h, 30, 0).unwrap();
        let range = V::List(vec![V::Date(at(2025, 12, 3, 9), true), V::Date(at(2025, 12, 5, 17), true)]);
        let row = |path: &str, v: V| RowData { path: path.into(), name: path.rsplit('/').next().unwrap().into(), metas: vec![("Période".into(), v)], ..Default::default() };
        let rows = vec![row("/r/a.pdf", range), row("/r/b.pdf", V::Date(at(2025, 12, 9, 8), true)), row("/r/c.pdf", V::Null)];
        let texts = VuesTexts::default();
        let input = CalendarInput { vues: &v, view: 0, rows: &rows, ev: &ev, defs: &d, version: 1, now, editable: true, configurable: true, id: "p", max_height: None, texts: &texts, row_colors: None };
        let layout = match &v.views[0].layout {
            Layout::Calendar(c) => c.clone(),
            _ => unreachable!(),
        };
        let (events, undated, _) = events_of(&input, &layout);
        assert_eq!((events.len(), undated), (2, 1));
        assert_eq!((events[0].start, events[0].end), (NaiveDate::from_ymd_opt(2025, 12, 3).unwrap(), NaiveDate::from_ymd_opt(2025, 12, 5)));
        assert_eq!(events[1].end, None, "one date is one day");
        assert!(events[0].movable, "no end field is needed");
        // moved two days: one value with both ends, each keeping its time of day
        let times = times_of(&input, &layout, "/r/a.pdf");
        assert_eq!(times, (NaiveTime::from_hms_opt(9, 30, 0).unwrap(), NaiveTime::from_hms_opt(17, 30, 0).unwrap()));
        let edits = move_edits_at(&layout, &d, &events[0], 2, times);
        assert_eq!(edits.len(), 1);
        let secs = |dt: NaiveDateTime| dt.and_utc().timestamp();
        assert_eq!((edits[0].def_id, edits[0].value.clone()), (5, Some(format!("{}..{}", secs(at(2025, 12, 5, 9)), secs(at(2025, 12, 7, 17))))));
        // a single date of a range property stays a single value
        let one = move_edits_at(&layout, &d, &events[1], 1, times_of(&input, &layout, "/r/b.pdf"));
        assert_eq!(one[0].value, Some(secs(at(2025, 12, 10, 8)).to_string()));
    }

    #[test]
    fn events_moves_and_drawing() {
        let v = Vues::parse("version: 1\nviews:\n  - type: calendar\n    date: meta.Échéance\n    end: Fin\n    color: Statut\n    fields: [Client]\n  - type: calendar\n    date: file.mtime\n  - type: calendar\n").unwrap();
        let d = defs();
        let tags: Vec<TagNode> = vec![];
        let now = NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let ctx_q = Ctx { file: std::path::Path::new("/r/t.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now, force_residual: false };
        let ev = Evaluator::new(&v, &ctx_q);
        let row = |path: &str, metas: Vec<(&str, V)>| RowData { path: path.into(), name: path.rsplit('/').next().unwrap().into(), modified: Some(secs(2025, 11, 20) + 3600.0), metas: metas.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(), ..Default::default() };
        let rows = vec![
            row("/r/a.pdf", vec![("Échéance", day(secs(2025, 12, 3))), ("Fin", day(secs(2025, 12, 5))), ("Statut", V::Str("Fini".into())), ("Client", V::Str("Dupont".into()))]),
            row("/r/b.pdf", vec![("Échéance", day(secs(2025, 12, 9))), ("Fin", day(secs(2025, 12, 1)))]),
            row("/r/c.pdf", vec![]),
        ];
        let texts = VuesTexts::default();
        let input = CalendarInput { vues: &v, view: 0, rows: &rows, ev: &ev, defs: &d, version: 1, now, editable: true, configurable: true, id: "c", max_height: None, texts: &texts, row_colors: None };
        let layout = |i: usize| match &v.views[i].layout {
            Layout::Calendar(c) => c.clone(),
            _ => unreachable!(),
        };
        let (events, undated, rows) = events_of(&input, &layout(0));
        assert_eq!(rows, [0, 1]);
        assert_eq!(undated, 1);
        assert_eq!(events.len(), 2);
        let a = &events[0];
        assert_eq!((a.title.as_str(), a.start, a.end), ("a", NaiveDate::from_ymd_opt(2025, 12, 3).unwrap(), NaiveDate::from_ymd_opt(2025, 12, 5)));
        assert_eq!(a.color, Color32::from_hex("#22aa55").ok());
        assert_eq!(a.fields, ["Client: Dupont"]);
        assert!(a.movable);
        assert_eq!(events[1].end, None, "an end before the start is left out");
        let edits = move_edits(&layout(0), &d, a, 2);
        assert_eq!(edits.iter().map(|e| (e.def_id, e.value.clone().unwrap())).collect::<Vec<_>>(), [(1, (secs(2025, 12, 5) as i64).to_string()), (2, (secs(2025, 12, 7) as i64).to_string())]);
        assert_eq!(move_edits(&layout(0), &d, &events[1], -1).len(), 1);
        // a date of the index: shown, not movable
        let (events, undated, _) = events_of(&CalendarInput { view: 1, ..input }, &layout(1));
        assert_eq!((events.len(), undated), (3, 0));
        assert!(!events[0].movable && events[0].start == NaiveDate::from_ymd_opt(2025, 11, 20).unwrap());

        let ctx = egui::Context::default();
        // the mode of the file wins over the one the calendar was left in
        let mut state = CalendarViewState::new();
        state.cal.mode = Some(Mode::Agenda);
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))), ..Default::default() };
        let mut o = ctx.run_ui(raw, |ui| {
            calendar_view(ui, &mut state, &input);
        });
        o.textures_delta.clear();
        assert_eq!(state.cal.mode, None);
        for view in 0..3 {
            let mut state = CalendarViewState::new();
            for n in 0..3 {
                let mut out = CalendarViewOutput::default();
                let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))), time: Some(n as f64 * 0.1), ..Default::default() };
                let mut o = ctx.run_ui(raw, |ui| out = calendar_view(ui, &mut state, &CalendarInput { view, ..input }));
                o.textures_delta.clear();
                assert!(out.edits.is_empty() && out.config.is_empty() && out.opened.is_empty() && out.clicked.is_none());
            }
        }
    }
}
