//! The picker of a date value: one date or a range of dates, with or without a time of day. The same calendar as
//! the range filter (`date_range`), a field that says the value in French ("demain à 15h", "12/03 au 20/03"), and
//! one field per end for the time.
//!
//! - `date_picker`: a button that shows the value and opens the calendar under it;
//! - `date_picker_at`: the same calendar with no button, under a rectangle (a cell of a table that was clicked);
//! - `date_picker_inline`: the calendar where it is, for a place that is already a popup.
//!
//! The value is a [`DateTimeRange`]: for one date only `start` is used. A date with no time (`time` off) is at 00:00.

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use egui::{Id, Rect, Response, Ui};

use crate::date_range::{calendar_with, CalendarOptions, DateRange, Popup};

/// A date or a range of dates, each end with its time. `end` is None for a single date.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DateTimeRange {
    pub start: Option<NaiveDateTime>,
    pub end: Option<NaiveDateTime>,
}

/// What the picker asks for
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DatePickOptions {
    /// a start and an end, not one date
    pub range: bool,
    /// a time of day for each date
    pub time: bool,
}

impl DateTimeRange {
    pub fn single(at: Option<NaiveDateTime>) -> Self {
        DateTimeRange { start: at, end: None }
    }

    pub fn is_empty(&self) -> bool {
        self.start.is_none() && self.end.is_none()
    }

    /// The ends in the right order
    pub fn ordered(self) -> Self {
        match (self.start, self.end) {
            (Some(s), Some(e)) if s > e => DateTimeRange { start: Some(e), end: Some(s) },
            _ => self,
        }
    }

    /// "12/03/2026", "12/03/2026 14:30", "12/03/2026 → 20/03/2026" (the time of each end when `time`), "—" when empty
    pub fn label(&self, o: &DatePickOptions) -> String {
        let one = |d: NaiveDateTime| if o.time { d.format("%d/%m/%Y %H:%M").to_string() } else { d.format("%d/%m/%Y").to_string() };
        match (self.start, self.end) {
            (None, None) => "—".to_owned(),
            (Some(s), None) | (None, Some(s)) => one(s),
            (Some(s), Some(e)) if !o.range => {
                let _ = e;
                one(s)
            }
            (Some(s), Some(e)) => format!("{} → {}", one(s), one(e)),
        }
    }
}

/// What a label (or anything typed: "demain", "12/03/2026 14:30 → 20/03/2026") says, by the options. Empty when it is not understood.
pub fn parse_label(text: &str, o: &DatePickOptions, today: NaiveDate) -> DateTimeRange {
    let midnight = today.and_time(NaiveTime::MIN);
    let side = |t: &str| -> Option<NaiveDateTime> {
        let t = t.trim();
        if o.time {
            let d = crate::date_input::parse_datetime(t, midnight)?;
            Some(d.date.and_time(d.time.unwrap_or(NaiveTime::MIN)))
        } else {
            crate::date_input::parse_date(t, today).map(|d| d.and_time(NaiveTime::MIN))
        }
    };
    match text.split_once('→') {
        Some((a, b)) if o.range => DateTimeRange { start: side(a), end: side(b) }.ordered(),
        _ => DateTimeRange::single(side(text)),
    }
}

/// The time said as "9h", "9h30", "09:30", "930" is not understood. None when it is not a time
pub fn parse_clock(text: &str) -> Option<NaiveTime> {
    let t = text.trim().to_lowercase().replace(' ', "");
    let (h, m) = match t.split_once([':', 'h']) {
        Some((h, m)) => (h, m.trim_end_matches('h')),
        None => return None,
    };
    let hour: u32 = h.parse().ok()?;
    let minute: u32 = if m.is_empty() { 0 } else { m.parse().ok()? };
    NaiveTime::from_hms_opt(hour, minute, 0)
}

/// The days of the value, for the calendar
fn days_of(v: &DateTimeRange, o: &DatePickOptions) -> DateRange {
    DateRange { start: v.start.map(|d| d.date()), end: if o.range { v.end.map(|d| d.date()) } else { v.start.map(|d| d.date()) } }
}

/// The value with the days the calendar gave, each end keeping its time
fn with_days(v: &DateTimeRange, days: DateRange, o: &DatePickOptions) -> DateTimeRange {
    let put = |old: Option<NaiveDateTime>, day: Option<NaiveDate>| day.map(|d| d.and_time(old.map_or(NaiveTime::MIN, |t| t.time())));
    let start = put(v.start, days.start);
    DateTimeRange { start, end: if o.range { put(v.end, days.end) } else { None } }.ordered()
}

/// What a typed text says, as a value: one date with its time ("demain à 15h"), or a range of days
fn understood(text: &str, now: NaiveDateTime, o: &DatePickOptions, old: &DateTimeRange) -> Option<DateTimeRange> {
    if text.trim().is_empty() {
        return None;
    }
    if o.range {
        let (s, e) = crate::date_input::parse_any_range(text, now.date())?;
        let day = |d: NaiveDate, old: Option<NaiveDateTime>| d.and_time(old.map_or(NaiveTime::MIN, |t| t.time()));
        return Some(DateTimeRange { start: s.map(|d| day(d, old.start)), end: e.map(|d| day(d, old.end)) }.ordered());
    }
    if o.time {
        let d = crate::date_input::parse_datetime(text, now)?;
        return Some(DateTimeRange::single(Some(d.date.and_time(d.time.unwrap_or_else(|| old.start.map_or(NaiveTime::MIN, |t| t.time()))))));
    }
    crate::date_input::parse_date(text, now.date()).map(|d| DateTimeRange::single(Some(d.and_time(NaiveTime::MIN))))
}

#[derive(Clone, Default)]
struct PickState {
    popup: Popup,
    /// the text of the field that says the value
    text: String,
    /// the texts of the two time fields while they are being typed (None: show the time of the value)
    start_time: Option<String>,
    end_time: Option<String>,
}

fn time_field(ui: &mut Ui, id: Id, typed: &mut Option<String>, at: &mut Option<NaiveDateTime>) -> bool {
    let Some(d) = *at else { return false };
    let shown = d.format("%H:%M").to_string();
    let mut text = typed.clone().unwrap_or_else(|| shown.clone());
    let r = ui.add(egui::TextEdit::singleline(&mut text).id(id).desired_width(56.0).hint_text("HH:MM"));
    let mut changed = false;
    if r.has_focus() || r.changed() {
        *typed = Some(text.clone());
    }
    if let Some(t) = parse_clock(&text) {
        if t.hour() != d.hour() || t.minute() != d.minute() {
            *at = Some(d.date().and_time(t));
            changed = true;
        }
    }
    if r.lost_focus() {
        *typed = None;
    }
    changed
}

/// The calendar, its field and its time fields, where they are. Returns true when the value changed in this frame.
pub fn date_picker_inline(ui: &mut Ui, id: &str, value: &mut DateTimeRange, o: &DatePickOptions) -> bool {
    let id = Id::unique(("date_picker", id));
    let mut state: PickState = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let changed = body(ui, id, &mut state, value, o).0;
    ui.data_mut(|d| d.insert_temp(id, state));
    changed
}

/// (changed, done): `done` when a click on a day finished the value (a single date with no time)
fn body(ui: &mut Ui, id: Id, st: &mut PickState, value: &mut DateTimeRange, o: &DatePickOptions) -> (bool, bool) {
    let before = *value;
    let now = chrono::Local::now().naive_local();
    ui.set_width(250.0);

    // the field: the value said in French, applied with Enter
    let hint = if o.range { "ex : cette semaine, 12/03 au 20/03" } else if o.time { "ex : demain à 15h" } else { "ex : demain, 12 mars" };
    let typed = ui.add(egui::TextEdit::singleline(&mut st.text).hint_text(hint).desired_width(f32::INFINITY));
    let said = understood(&st.text, now, o, value);
    if !st.text.trim().is_empty() {
        match said {
            Some(v) => {
                ui.weak(format!("↵  {}", v.label(o)));
            }
            None => {
                ui.colored_label(ui.visuals().error_fg_color, "Date non comprise");
            }
        }
    }
    if typed.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        if let Some(v) = said {
            *value = v;
            st.text.clear();
            st.popup.pending = None;
            st.popup.month = None;
        }
    }
    ui.add_space(4.0);

    // the calendar works on days; the times are kept
    let mut days = days_of(value, o);
    let days_before = days;
    calendar_with(ui, &mut st.popup, &mut days, CalendarOptions { field: false, modes: false, single: !o.range });
    if days != days_before {
        *value = with_days(value, days, o);
    }

    if o.time {
        ui.horizontal(|ui| {
            ui.label("Heure");
            if time_field(ui, id.with("start-time"), &mut st.start_time, &mut value.start) {
                *value = value.ordered();
            }
            if o.range {
                ui.label("→");
                if time_field(ui, id.with("end-time"), &mut st.end_time, &mut value.end) {
                    *value = value.ordered();
                }
            }
        });
    }
    let cleared = value.is_empty() && !before.is_empty();
    let day_picked = days != days_before && !days.is_empty();
    (*value != before, !o.time && !o.range && (day_picked || cleared))
}

/// The button of the value and its calendar under it. `changed()` on the response when the value changed.
pub fn date_picker(ui: &mut Ui, id: &str, value: &mut DateTimeRange, o: &DatePickOptions) -> Response {
    let id = Id::unique(("date_picker", id));
    let mut response = ui.add(egui::Button::image_and_text(crate::icons::Glyph::Calendar.image(ui.visuals().text_color(), 14.0), value.label(o)));
    let open_id = id.with("open");
    if response.clicked() {
        let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        ui.data_mut(|d| d.insert_temp(open_id, !open));
        ui.data_mut(|d| d.remove::<PickState>(id));
    }
    if ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false) {
        let mut state: PickState = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let mut changed = false;
        let area = egui::Area::new(id.with("area")).order(egui::Order::Foreground).fixed_pos(response.rect.left_bottom() + egui::vec2(0.0, 2.0)).show(ui.ctx(), |ui| {
            finder_style::popup_style::menu_frame(ui).show(ui, |ui| {
                changed = body(ui, id, &mut state, value, o).0;
            });
        });
        ui.data_mut(|d| d.insert_temp(id, state));
        if changed {
            response.mark_changed();
        }
        if area.response.clicked_elsewhere() && !response.clicked() {
            ui.data_mut(|d| d.insert_temp(open_id, false));
        }
    }
    response
}

/// What `date_picker_at` tells in a frame
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PickAt {
    /// the value changed
    pub changed: bool,
    /// the picker should be closed (a day picked for a single date with no time, Escape, a click outside)
    pub closed: bool,
}

/// The calendar under `anchor` (the cell that was clicked), with no button: the caller draws the cell, opens the
/// picker when it is clicked and stops calling this when `closed` is told. A value changed is told as it is made.
pub fn date_picker_at(ctx: &egui::Context, id: &str, anchor: Rect, value: &mut DateTimeRange, o: &DatePickOptions) -> PickAt {
    let id = Id::unique(("date_picker_at", id));
    let mut state: PickState = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let mut out = PickAt::default();
    let area = egui::Area::new(id.with("area")).order(egui::Order::Foreground).fixed_pos(anchor.left_bottom()).constrain(true).show(ctx, |ui| {
        finder_style::popup_style::menu_frame(ui).show(ui, |ui| {
            let (changed, done) = body(ui, id, &mut state, value, o);
            out.changed = changed;
            out.closed = done;
        });
    });
    ctx.data_mut(|d| d.insert_temp(id, state));
    let inside = ctx.pointer_interact_pos().is_some_and(|p| area.response.rect.contains(p));
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) || (ctx.input(|i| i.pointer.any_pressed()) && !inside) {
        out.closed = true;
    }
    if out.closed {
        ctx.data_mut(|d| d.remove::<PickState>(id));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap()
    }

    #[test]
    fn a_label_is_read_back_by_the_options() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        let o = DatePickOptions { range: true, time: true };
        let r = DateTimeRange { start: Some(at(2026, 3, 12, 9, 30)), end: Some(at(2026, 3, 20, 18, 0)) };
        assert_eq!(parse_label(&r.label(&o), &o, today), r);
        let one = DatePickOptions::default();
        let d = DateTimeRange::single(Some(at(2026, 3, 12, 0, 0)));
        assert_eq!(parse_label(&d.label(&one), &one, today), d);
        assert!(parse_label("n'importe quoi", &one, today).is_empty());
    }

    #[test]
    fn a_time_is_read_in_the_usual_ways() {
        assert_eq!(parse_clock("9h30"), NaiveTime::from_hms_opt(9, 30, 0));
        assert_eq!(parse_clock("09:05"), NaiveTime::from_hms_opt(9, 5, 0));
        assert_eq!(parse_clock("14h"), NaiveTime::from_hms_opt(14, 0, 0));
        assert_eq!(parse_clock("25:00"), None);
        assert_eq!(parse_clock("930"), None);
        assert_eq!(parse_clock(""), None);
    }

    #[test]
    fn the_label_follows_the_options() {
        let v = DateTimeRange { start: Some(at(2026, 3, 12, 14, 30)), end: Some(at(2026, 3, 20, 9, 0)) };
        assert_eq!(v.label(&DatePickOptions::default()), "12/03/2026");
        assert_eq!(v.label(&DatePickOptions { time: true, ..Default::default() }), "12/03/2026 14:30");
        assert_eq!(v.label(&DatePickOptions { range: true, time: false }), "12/03/2026 → 20/03/2026");
        assert_eq!(v.label(&DatePickOptions { range: true, time: true }), "12/03/2026 14:30 → 20/03/2026 09:00");
        assert_eq!(DateTimeRange::default().label(&DatePickOptions::default()), "—");
    }

    #[test]
    fn a_new_day_keeps_the_time() {
        let o = DatePickOptions { range: false, time: true };
        let v = DateTimeRange::single(Some(at(2026, 3, 12, 14, 30)));
        let days = DateRange { start: NaiveDate::from_ymd_opt(2026, 4, 2), end: NaiveDate::from_ymd_opt(2026, 4, 2) };
        assert_eq!(with_days(&v, days, &o), DateTimeRange::single(Some(at(2026, 4, 2, 14, 30))));
    }

    #[test]
    fn a_range_is_put_in_order() {
        let o = DatePickOptions { range: true, time: true };
        let v = DateTimeRange { start: Some(at(2026, 3, 12, 8, 0)), end: Some(at(2026, 3, 12, 18, 0)) };
        let days = DateRange { start: NaiveDate::from_ymd_opt(2026, 3, 20), end: NaiveDate::from_ymd_opt(2026, 3, 14) };
        let got = with_days(&v, days, &o);
        assert_eq!((got.start, got.end), (Some(at(2026, 3, 14, 18, 0)), Some(at(2026, 3, 20, 8, 0))));
    }

    #[test]
    fn a_typed_text_makes_a_value() {
        let now = at(2026, 3, 12, 10, 0);
        let one = DatePickOptions::default();
        assert_eq!(understood("15/03/2026", now, &one, &DateTimeRange::default()), Some(DateTimeRange::single(Some(at(2026, 3, 15, 0, 0)))));
        let timed = DatePickOptions { range: false, time: true };
        assert_eq!(understood("15/03/2026 à 14:00", now, &timed, &DateTimeRange::default()), Some(DateTimeRange::single(Some(at(2026, 3, 15, 14, 0)))));
        assert_eq!(understood("n'importe quoi", now, &one, &DateTimeRange::default()), None);
        assert_eq!(understood("", now, &one, &DateTimeRange::default()), None);
        let range = DatePickOptions { range: true, time: false };
        let got = understood("12/03/2026 au 20/03/2026", now, &range, &DateTimeRange::default()).unwrap();
        assert_eq!((got.start, got.end), (Some(at(2026, 3, 12, 0, 0)), Some(at(2026, 3, 20, 0, 0))));
    }

    #[test]
    fn nothing_changes_while_nothing_is_done() {
        let ctx = egui::Context::default();
        let mut value = DateTimeRange::single(Some(at(2026, 3, 12, 14, 30)));
        for n in 0..3 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 500.0))), time: Some(n as f64 * 0.1), ..Default::default() };
            let mut got = PickAt::default();
            let mut output = ctx.run_ui(input, |ui| {
                got = date_picker_at(ui.ctx(), "t", Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(100.0, 20.0)), &mut value, &DatePickOptions { range: false, time: true });
            });
            output.textures_delta.clear();
            assert!(!got.changed && !got.closed, "frame {n}: {got:?}");
        }
        assert_eq!(value, DateTimeRange::single(Some(at(2026, 3, 12, 14, 30))));
    }
}
