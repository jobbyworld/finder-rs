//! The calendar view of a `.vues` (see `docs/vues-format.md`, § 6.2): the rows of [`crate::vues_query`] as the
//! events of [`crate::calendar`], on the day of the field `date` (to the day of `end` when it is given), with the
//! title, the color and the fields of the view.
//!
//! [`calendar_view`] **writes nothing**. An event dropped on another day gives the [`CellEdit`]s of `date` and of
//! `end` moved by the same number of days, for the app to write in `meta_values`; only an event whose `date` (and
//! `end`, when it has one) are `meta.*` properties of type date can be dragged. A change of mode gives a
//! [`VuesEdit::SetCalendarMode`] for the file. The event shows its new days at once, until the next version of the
//! rows. The rows without a date are counted under the calendar.

use std::collections::HashMap;

use chrono::{Duration, NaiveDate, NaiveDateTime};
use egui::{Color32, Ui};

use crate::base_expr::V;
use crate::calendar::{self, CalEvent, CalendarMode as Mode, CalendarOptions, CalendarState};
use crate::meta::{MetaDef, MetaType};
use crate::vues::{field, CalendarLayout, CalendarMode, Field, Layout, Vues, VuesEdit};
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
    pub id: &'a str,
    pub max_height: Option<f32>,
    pub texts: &'a VuesTexts,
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

fn day_of(v: &V) -> Option<NaiveDate> {
    match v {
        V::Date(d, _) => Some(d.date()),
        V::Str(s) => crate::base_expr::parse_date(s).map(|(d, _)| d.date()),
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

/// The events of the rows, and how many rows have no date
pub fn events_of(input: &CalendarInput, layout: &CalendarLayout) -> (Vec<CalEvent>, usize) {
    let Some(date) = &layout.date else { return (vec![], input.rows.len()) };
    let movable = input.editable && date_def(input.defs, date).is_some() && layout.end.as_deref().is_none_or(|e| date_def(input.defs, e).is_some());
    let color_def = layout.color.as_deref().and_then(|c| def_of(input.defs, c));
    let mut events = vec![];
    let mut undated = 0;
    for row in input.rows {
        let note = input.ev.note(row);
        let value = |id: &str| input.ev.value(&note, id).unwrap_or(V::Null);
        let Some(start) = day_of(&value(date)) else {
            undated += 1;
            continue;
        };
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
            end: layout.end.as_deref().and_then(|e| day_of(&value(e))).filter(|e| *e >= start),
            color: layout.color.as_deref().and_then(|c| color_of(&value(c), color_def)),
            fields: layout.fields.iter().map(|f| text(f)).collect(),
            movable,
        });
    }
    (events, undated)
}

fn stored_day(day: NaiveDate) -> String {
    day.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc().timestamp().to_string()
}

/// The edits of an event moved by `days` days: its `date`, and its `end` when it has one
pub fn move_edits(layout: &CalendarLayout, defs: &[MetaDef], e: &CalEvent, days: i64) -> Vec<CellEdit> {
    let mut out = vec![];
    let delta = Duration::days(days);
    if let Some(d) = layout.date.as_deref().and_then(|id| date_def(defs, id)) {
        out.push(CellEdit { path: e.id.clone(), def_id: d.id, name: d.name.clone(), value: Some(stored_day(e.start + delta)), new_def: None });
    }
    if let (Some(end), Some(d)) = (e.end, layout.end.as_deref().and_then(|id| date_def(defs, id))) {
        out.push(CellEdit { path: e.id.clone(), def_id: d.id, name: d.name.clone(), value: Some(stored_day(end + delta)), new_def: None });
    }
    out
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
        (state.events, state.undated) = events_of(input, &layout);
        state.moved.clear();
        state.computed = Some((input.version, input.view));
    }
    let events: Vec<CalEvent> = state
        .events
        .iter()
        .map(|e| match state.moved.get(&e.id) {
            Some((start, end)) => CalEvent { start: *start, end: *end, ..e.clone() },
            None => e.clone(),
        })
        .collect();
    let mut o = CalendarOptions::new(&format!("{}-{}", input.id, input.view), input.now.date());
    o.mode = mode_to(layout.mode);
    o.sunday_first = layout.sunday_first;
    o.draggable = input.editable;
    o.max_height = input.max_height.map(|h| h - if state.undated > 0 { 20.0 } else { 0.0 });
    o.texts = input.texts.calendar.clone();
    let c = calendar::calendar(ui, &mut state.cal, &events, &o);
    if let Some(m) = c.mode_changed {
        out.config.push(VuesEdit::SetCalendarMode { view: input.view, mode: mode_from(m) });
    }
    if input.editable {
        // the file is the truth: the mode chosen is written (and shown at once by the model of the view), so the
        // calendar does not keep one of its own that the file would not have
        state.cal.mode = None;
    }
    out.clicked = c.clicked;
    out.opened.extend(c.opened);
    if let Some(m) = c.moved {
        if let Some(e) = events.iter().find(|e| e.id == m.event) {
            let days = m.days();
            out.edits = move_edits(&layout, input.defs, e, days);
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
        let input = CalendarInput { vues: &v, view: 0, rows: &rows, ev: &ev, defs: &d, version: 1, now, editable: true, id: "c", max_height: None, texts: &texts };
        let layout = |i: usize| match &v.views[i].layout {
            Layout::Calendar(c) => c.clone(),
            _ => unreachable!(),
        };
        let (events, undated) = events_of(&input, &layout(0));
        assert_eq!(undated, 1);
        assert_eq!(events.len(), 2);
        let a = &events[0];
        assert_eq!((a.title.as_str(), a.start, a.end), ("a", NaiveDate::from_ymd_opt(2025, 12, 3).unwrap(), NaiveDate::from_ymd_opt(2025, 12, 5)));
        assert_eq!(a.color, Color32::from_hex("#22aa55").ok());
        assert_eq!(a.fields, ["Dupont"]);
        assert!(a.movable);
        assert_eq!(events[1].end, None, "an end before the start is left out");
        let edits = move_edits(&layout(0), &d, a, 2);
        assert_eq!(edits.iter().map(|e| (e.def_id, e.value.clone().unwrap())).collect::<Vec<_>>(), [(1, (secs(2025, 12, 5) as i64).to_string()), (2, (secs(2025, 12, 7) as i64).to_string())]);
        assert_eq!(move_edits(&layout(0), &d, &events[1], -1).len(), 1);
        // a date of the index: shown, not movable
        let (events, undated) = events_of(&CalendarInput { view: 1, ..input }, &layout(1));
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
