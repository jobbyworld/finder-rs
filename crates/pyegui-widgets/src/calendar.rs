//! A calendar of days: a month (a grid of weeks), a week (seven columns) or an agenda (a list by day), events of one
//! day or of several, an event dragged to another day. It is not tied to files nor to the `.vues` files
//! ([`pyegui_notes::vues_calendar`] feeds it from a view): give the events at every frame, and apply what the output tells.
//!
//! The calendar **moves nothing**: an event dropped on another day is told in [`CalendarOutput::moved`] (the day it
//! was taken from and the day it was dropped on: the caller moves its start and its end by the same number of days)
//! and stays where it is until the caller gives it again. The header goes to the previous or next month (or week),
//! back to today, and changes the mode ([`CalendarOutput::mode_changed`], also kept in the state). The words are in
//! French ([`crate::human_date`]); the colors are the ones of the theme, an event of a color has the colors of the
//! chips of the tags.

use chrono::{Datelike, Duration, NaiveDate};
use egui::{pos2, vec2, Align2, Color32, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextStyle, Ui};

use crate::human_date::{human_full_date, week_start, MONTHS, WEEKDAYS};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CalendarMode {
    #[default]
    Month,
    Week,
    Agenda,
}

/// An event
#[derive(Clone, Debug, PartialEq)]
pub struct CalEvent {
    /// all different
    pub id: String,
    pub title: String,
    pub start: NaiveDate,
    /// the last day, included (None or before `start`: one day)
    pub end: Option<NaiveDate>,
    pub color: Option<Color32>,
    /// lines shown under the title in the week and the agenda
    pub fields: Vec<String>,
    /// it can be dragged to another day
    pub movable: bool,
    /// a file (its path, and whether it is a folder) whose icon of the system is drawn before the title
    pub icon: Option<(String, bool)>,
}

impl CalEvent {
    pub fn new(id: &str, title: &str, start: NaiveDate) -> Self {
        CalEvent { id: id.into(), title: title.into(), start, end: None, color: None, fields: vec![], movable: true, icon: None }
    }

    /// The last day of the event
    pub fn last(&self) -> NaiveDate {
        self.end.filter(|e| *e >= self.start).unwrap_or(self.start)
    }

    pub fn covers(&self, day: NaiveDate) -> bool {
        day >= self.start && day <= self.last()
    }
}

/// The texts of the calendar, in French by default
#[derive(Clone, Debug)]
pub struct CalendarTexts {
    pub today: String,
    pub month: String,
    pub week: String,
    pub agenda: String,
    /// `{day}`: the first day of the week shown
    pub week_title: String,
    pub agenda_empty: String,
    /// `{count}`: the events that do not fit in a day of the month
    pub more: String,
}

impl Default for CalendarTexts {
    fn default() -> Self {
        CalendarTexts {
            today: "Aujourd’hui".into(),
            month: "Mois".into(),
            week: "Semaine".into(),
            agenda: "Agenda".into(),
            week_title: "Semaine du {day}".into(),
            agenda_empty: "Rien de prévu".into(),
            more: "+{count}".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CalendarOptions {
    /// tells the calendars of a ui apart
    pub id: String,
    /// the mode of the first frame (the state keeps the mode chosen after)
    pub mode: CalendarMode,
    pub sunday_first: bool,
    pub today: NaiveDate,
    pub draggable: bool,
    pub max_height: Option<f32>,
    /// how many days the agenda shows from the day shown
    pub agenda_days: i64,
    pub texts: CalendarTexts,
}

impl CalendarOptions {
    pub fn new(id: &str, today: NaiveDate) -> Self {
        CalendarOptions { id: id.into(), mode: CalendarMode::Month, sunday_first: false, today, draggable: true, max_height: None, agenda_days: 62, texts: CalendarTexts::default() }
    }
}

/// An event dropped on another day
#[derive(Clone, Debug, PartialEq)]
pub struct Reschedule {
    pub event: String,
    /// the day it was taken from (a day of a long event is any of its days)
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl Reschedule {
    /// How many days the event moves
    pub fn days(&self) -> i64 {
        (self.to - self.from).num_days()
    }
}

#[derive(Default, Debug)]
pub struct CalendarOutput {
    pub moved: Option<Reschedule>,
    pub clicked: Option<String>,
    /// double clicked
    pub opened: Option<String>,
    pub mode_changed: Option<CalendarMode>,
    /// the rectangles of the days and of the events drawn this frame (an event of several days: one per day)
    pub day_rects: Vec<(NaiveDate, Rect)>,
    pub event_rects: Vec<(String, NaiveDate, Rect)>,
}

#[derive(Default, Debug)]
pub struct CalendarState {
    /// a day of the month or of the week shown (the first day of the agenda); None: today
    pub shown: Option<NaiveDate>,
    /// None: the mode of the options
    pub mode: Option<CalendarMode>,
    pub selected: Option<String>,
}

#[derive(Clone, Debug)]
struct Dragged {
    board: String,
    event: String,
    from: NaiveDate,
    title: String,
}

fn first_of_week(day: NaiveDate, sunday_first: bool) -> NaiveDate {
    if sunday_first {
        day - Duration::days(day.weekday().num_days_from_sunday() as i64)
    } else {
        week_start(day)
    }
}

fn add_months(day: NaiveDate, n: i32) -> NaiveDate {
    let m = day.year() * 12 + day.month0() as i32 + n;
    NaiveDate::from_ymd_opt(m.div_euclid(12), m.rem_euclid(12) as u32 + 1, 1).unwrap_or(day)
}

/// The days of the grid of a month: whole weeks from the one of the 1st to the one of the last day
pub fn month_days(day: NaiveDate, sunday_first: bool) -> Vec<NaiveDate> {
    let first = day.with_day(1).unwrap_or(day);
    let last = add_months(first, 1) - Duration::days(1);
    let mut d = first_of_week(first, sunday_first);
    let end = first_of_week(last, sunday_first) + Duration::days(6);
    let mut out = vec![];
    while d <= end {
        out.push(d);
        d += Duration::days(1);
    }
    out
}

fn fill(template: &str, k: &str, v: &str) -> String {
    template.replace(&format!("{{{k}}}"), v)
}

fn chip_colors(ui: &Ui, c: Option<Color32>) -> (Color32, Color32, Color32) {
    match c {
        Some(c) => {
            let k = crate::chips::chip_colors(c, ui.visuals().dark_mode, false);
            (k.fill, k.edge, k.text)
        }
        None => {
            let v = ui.visuals();
            (v.selection.bg_fill.gamma_multiply(0.35), v.selection.bg_fill, v.text_color())
        }
    }
}

struct Ctx<'a> {
    o: &'a CalendarOptions,
    dragged: Option<Dragged>,
    out: CalendarOutput,
}

/// An event in a day: a chip that can be clicked and dragged
fn chip(ui: &mut Ui, c: &mut Ctx, state: &mut CalendarState, e: &CalEvent, day: NaiveDate, rect: Rect, lines: &[String]) {
    let (fill, edge, text) = chip_colors(ui, e.color);
    let selected = state.selected.as_deref() == Some(e.id.as_str());
    let faded = c.dragged.as_ref().is_some_and(|d| d.event == e.id);
    let painter = ui.painter().with_clip_rect(rect.expand(1.0));
    let alpha = if faded { 0.4 } else { 1.0 };
    let stroke = if selected { ui.visuals().selection.stroke } else { Stroke::new(1.0, edge) };
    painter.rect(rect, 4.0, fill.gamma_multiply(alpha), Stroke::new(stroke.width, stroke.color.gamma_multiply(alpha)), StrokeKind::Inside);
    let inner = painter.with_clip_rect(rect.shrink(1.0));
    let font = TextStyle::Small.resolve(ui.style());
    let title = if e.start == day || day.weekday().num_days_from_monday() == 0 && !c.o.sunday_first || day.weekday().num_days_from_sunday() == 0 && c.o.sunday_first { e.title.as_str() } else { "" };
    let mut left = rect.left() + 5.0;
    if let Some(uri) = e.icon.as_ref().filter(|_| !title.is_empty()).and_then(|(path, dir)| crate::icons::entry_icon_uri(ui.ctx(), std::path::Path::new(path), *dir, 12.0)) {
        let spot = Rect::from_min_size(pos2(left, rect.top() + 2.5), vec2(12.0, 12.0));
        egui::Image::new(uri).fit_to_exact_size(vec2(12.0, 12.0)).tint(egui::Color32::WHITE.gamma_multiply(alpha)).paint_at(ui, spot);
        left += 16.0;
    }
    inner.text(pos2(left, rect.top() + 2.0), Align2::LEFT_TOP, title, font.clone(), text.gamma_multiply(alpha));
    for (i, l) in lines.iter().enumerate() {
        inner.text(pos2(rect.left() + 5.0, rect.top() + 2.0 + (i as f32 + 1.0) * (font.size + 3.0)), Align2::LEFT_TOP, l, font.clone(), ui.visuals().weak_text_color());
    }
    let sense = if c.o.draggable && e.movable { Sense::click_and_drag() } else { Sense::click() };
    let r = ui.interact(rect, egui::Id::unique(("pyegui-cal-event", &c.o.id, &e.id, day)), sense);
    if r.drag_started() && c.o.draggable && e.movable {
        egui::DragAndDrop::set_payload(ui.ctx(), Dragged { board: c.o.id.clone(), event: e.id.clone(), from: day, title: e.title.clone() });
    }
    if r.clicked() {
        state.selected = Some(e.id.clone());
        c.out.clicked = Some(e.id.clone());
    }
    if r.double_clicked() {
        c.out.opened = Some(e.id.clone());
    }
    let tip: Vec<&str> = std::iter::once(e.title.as_str()).chain(e.fields.iter().filter(|f| !f.is_empty()).map(String::as_str)).collect();
    r.on_hover_text(tip.join("\n"));
    c.out.event_rects.push((e.id.clone(), day, rect));
}

/// A day that takes a drop
fn drop_zone(ui: &mut Ui, c: &mut Ctx, day: NaiveDate, rect: Rect) {
    let zone = ui.interact(rect, egui::Id::unique(("pyegui-cal-day", &c.o.id, day)), Sense::hover());
    if zone.dnd_hover_payload::<Dragged>().is_some_and(|d| d.board == c.o.id && d.from != day) {
        ui.painter().rect_stroke(rect.shrink(1.0), 4.0, Stroke::new(1.5, ui.visuals().selection.stroke.color), StrokeKind::Inside);
    }
    if let Some(d) = zone.dnd_release_payload::<Dragged>() {
        if d.board == c.o.id && d.from != day {
            c.out.moved = Some(Reschedule { event: d.event.clone(), from: d.from, to: day });
        }
    }
    c.out.day_rects.push((day, rect));
}

fn header(ui: &mut Ui, state: &mut CalendarState, o: &CalendarOptions, mode: CalendarMode, shown: NaiveDate, out: &mut CalendarOutput) {
    ui.horizontal(|ui| {
        let step = |d: NaiveDate, n: i32| match mode {
            CalendarMode::Month => add_months(d, n),
            CalendarMode::Week => d + Duration::days(7 * n as i64),
            CalendarMode::Agenda => d + Duration::days(o.agenda_days * n as i64),
        };
        if ui.button("‹").clicked() {
            state.shown = Some(step(shown, -1));
        }
        if ui.button(&o.texts.today).clicked() {
            state.shown = Some(o.today);
        }
        if ui.button("›").clicked() {
            state.shown = Some(step(shown, 1));
        }
        let title = match mode {
            CalendarMode::Month => format!("{} {}", MONTHS[shown.month0() as usize], shown.year()),
            CalendarMode::Week => fill(&o.texts.week_title, "day", &human_full_date(first_of_week(shown, o.sunday_first))),
            CalendarMode::Agenda => human_full_date(shown),
        };
        ui.label(RichText::new(title).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for (m, label) in [(CalendarMode::Agenda, &o.texts.agenda), (CalendarMode::Week, &o.texts.week), (CalendarMode::Month, &o.texts.month)] {
                if ui.selectable_label(mode == m, label).clicked() && mode != m {
                    state.mode = Some(m);
                    out.mode_changed = Some(m);
                }
            }
        });
    });
}

fn weekday_names(ui: &mut Ui, left: f32, top: f32, w: f32, sunday_first: bool) {
    let font = TextStyle::Small.resolve(ui.style());
    for i in 0..7 {
        let k = if sunday_first { (i + 6) % 7 } else { i };
        let name: String = WEEKDAYS[k].chars().take(3).collect::<String>() + ".";
        ui.painter().text(pos2(left + w * i as f32 + w / 2.0, top), Align2::CENTER_TOP, name, font.clone(), ui.visuals().weak_text_color());
    }
}

fn day_number(ui: &Ui, rect: Rect, day: NaiveDate, today: NaiveDate, faint: bool) {
    let font = TextStyle::Small.resolve(ui.style());
    let at = pos2(rect.right() - 12.0, rect.top() + 11.0);
    let v = ui.visuals();
    if day == today {
        ui.painter().circle_filled(at, 9.0, v.selection.bg_fill);
        ui.painter().text(at, Align2::CENTER_CENTER, day.day().to_string(), font, v.selection.stroke.color);
    } else {
        ui.painter().text(at, Align2::CENTER_CENTER, day.day().to_string(), font, if faint { v.weak_text_color() } else { v.text_color() });
    }
}

/// Draws the calendar. See the module
pub fn calendar(ui: &mut Ui, state: &mut CalendarState, events: &[CalEvent], o: &CalendarOptions) -> CalendarOutput {
    let mode = state.mode.unwrap_or(o.mode);
    let shown = state.shown.unwrap_or(o.today);
    let mut c = Ctx { o, dragged: egui::DragAndDrop::payload::<Dragged>(ui.ctx()).filter(|d| d.board == o.id).map(|d| (*d).clone()), out: CalendarOutput::default() };
    let mut out_header = CalendarOutput::default();
    header(ui, state, o, mode, shown, &mut out_header);
    c.out.mode_changed = out_header.mode_changed;
    let mode = state.mode.unwrap_or(o.mode);
    let shown = state.shown.unwrap_or(o.today);
    let mut height = o.max_height.unwrap_or_else(|| ui.available_height()).max(200.0);
    // an infinite height is automatic: a month is as tall as its weeks, a week and the agenda have a usual height
    let auto = height.is_infinite();
    if auto {
        height = 46.0 + 340.0;
    }
    let width = ui.available_width().max(280.0);
    let v = ui.visuals().clone();
    let row_h = TextStyle::Small.resolve(ui.style()).size + 6.0;
    match mode {
        CalendarMode::Month => {
            let days = month_days(shown, o.sunday_first);
            let weeks = days.len() / 7;
            // a week is at least 60 high: the room asked is never less than the weeks need, or the grid
            // would be drawn out of its box over what follows
            let (rect, _) = ui.allocate_exact_size(vec2(width, (height - 46.0).max(18.0 + 60.0 * weeks as f32)), Sense::hover());
            let w = rect.width() / 7.0;
            weekday_names(ui, rect.left(), rect.top(), w, o.sunday_first);
            let top = rect.top() + 18.0;
            let h = ((rect.bottom() - top) / weeks as f32).max(60.0);
            for (i, day) in days.iter().enumerate() {
                let cell = Rect::from_min_size(pos2(rect.left() + w * (i % 7) as f32, top + h * (i / 7) as f32), vec2(w, h));
                ui.painter().rect_stroke(cell, 0.0, v.widgets.noninteractive.bg_stroke, StrokeKind::Inside);
                day_number(ui, cell, *day, o.today, day.month() != shown.month());
                let in_day: Vec<&CalEvent> = events.iter().filter(|e| e.covers(*day)).collect();
                // the room under the number of the day, in chips; when they do not all fit, the last place is the "+N"
                let fit = (((h - 22.0) / (row_h + 2.0)).floor() as usize).max(1);
                let shown_n = if in_day.len() > fit { (fit - 1).max(1) } else { in_day.len() };
                // the fields show under the title as far as the room of the day allows, the same number for each event
                // (none when the day has more events than places: the "+N" takes the last one)
                let lines_of = |e: &CalEvent| -> Vec<String> { e.fields.iter().filter(|f| !f.is_empty()).cloned().collect() };
                let extra = if in_day.len() > shown_n {
                    0
                } else {
                    let slot = (h - 22.0) / in_day.len().max(1) as f32 - 2.0;
                    ((slot / row_h).floor() as usize).saturating_sub(1)
                };
                let mut y = cell.top() + 22.0;
                for e in in_day.iter().take(shown_n) {
                    let mut lines = lines_of(e);
                    lines.truncate(extra);
                    let eh = (1 + lines.len()) as f32 * row_h;
                    chip(ui, &mut c, state, e, *day, Rect::from_min_size(pos2(cell.left() + 3.0, y), vec2(w - 6.0, eh)), &lines);
                    y += eh + 2.0;
                }
                if in_day.len() > shown_n {
                    let at = pos2(cell.left() + 6.0, y);
                    ui.painter().text(at, Align2::LEFT_TOP, fill(&o.texts.more, "count", &(in_day.len() - shown_n).to_string()), TextStyle::Small.resolve(ui.style()), v.weak_text_color());
                }
                drop_zone(ui, &mut c, *day, cell);
            }
        }
        CalendarMode::Week => {
            let first = first_of_week(shown, o.sunday_first);
            let (rect, _) = ui.allocate_exact_size(vec2(width, height - 46.0), Sense::hover());
            let w = rect.width() / 7.0;
            weekday_names(ui, rect.left(), rect.top(), w, o.sunday_first);
            let top = rect.top() + 18.0;
            for i in 0..7 {
                let day = first + Duration::days(i);
                let cell = Rect::from_min_max(pos2(rect.left() + w * i as f32, top), pos2(rect.left() + w * (i + 1) as f32, rect.bottom()));
                ui.painter().rect_stroke(cell, 0.0, v.widgets.noninteractive.bg_stroke, StrokeKind::Inside);
                day_number(ui, cell, day, o.today, false);
                let mut y = cell.top() + 24.0;
                for e in events.iter().filter(|e| e.covers(day)) {
                    let lines: Vec<String> = e.fields.iter().filter(|f| !f.is_empty()).cloned().collect();
                    let h = row_h * (1 + lines.len()) as f32;
                    if y + h > cell.bottom() {
                        break;
                    }
                    chip(ui, &mut c, state, e, day, Rect::from_min_size(pos2(cell.left() + 3.0, y), vec2(w - 6.0, h)), &lines);
                    y += h + 3.0;
                }
                drop_zone(ui, &mut c, day, cell);
            }
        }
        CalendarMode::Agenda => {
            let last = shown + Duration::days(o.agenda_days - 1);
            ScrollArea::vertical().id_salt(("pyegui-cal-agenda", &o.id)).max_height(height - 46.0).auto_shrink([false, auto]).show(ui, |ui| {
                let mut any = false;
                let mut day = shown;
                while day <= last {
                    let in_day: Vec<&CalEvent> = events.iter().filter(|e| e.covers(day)).collect();
                    if !in_day.is_empty() {
                        any = true;
                        let title = human_full_date(day);
                        ui.label(if day == o.today { RichText::new(title).strong().color(v.selection.stroke.color) } else { RichText::new(title).strong() });
                        for e in in_day {
                            let lines: Vec<String> = e.fields.iter().filter(|f| !f.is_empty()).cloned().collect();
                            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(520.0), row_h * (1 + lines.len()) as f32), Sense::hover());
                            chip(ui, &mut c, state, e, day, r, &lines);
                            ui.add_space(2.0);
                        }
                        ui.add_space(6.0);
                    }
                    day += Duration::days(1);
                }
                if !any {
                    ui.weak(&o.texts.agenda_empty);
                }
            });
        }
    }
    if let (Some(d), Some(pos)) = (&c.dragged, ui.ctx().pointer_interact_pos()) {
        if ui.input(|i| i.pointer.any_down()) {
            egui::Area::new(egui::Id::unique(("pyegui-cal-ghost", &o.id))).order(egui::Order::Tooltip).fixed_pos(pos + vec2(8.0, 8.0)).interactable(false).show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(RichText::new(&d.title).strong());
                });
            });
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
    }
    c.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn the_grid_of_a_month_is_whole_weeks() {
        let days = month_days(d(2025, 12, 15), false);
        assert_eq!(days.first(), Some(&d(2025, 12, 1)));
        assert_eq!(days.last(), Some(&d(2026, 1, 4)));
        assert_eq!(days.len(), 35);
        let days = month_days(d(2025, 12, 15), true);
        assert_eq!(days.first(), Some(&d(2025, 11, 30)));
        assert_eq!(days.len() % 7, 0);
        assert_eq!(add_months(d(2025, 12, 31), 1), d(2026, 1, 1));
        assert_eq!(add_months(d(2025, 1, 10), -1), d(2024, 12, 1));
        let mut e = CalEvent::new("x", "X", d(2025, 12, 3));
        e.end = Some(d(2025, 12, 5));
        assert!(e.covers(d(2025, 12, 4)) && !e.covers(d(2025, 12, 6)));
        e.end = Some(d(2025, 12, 1));
        assert_eq!(e.last(), d(2025, 12, 3));
    }

    fn run(ctx: &egui::Context, state: &mut CalendarState, events: &[CalEvent], o: &CalendarOptions, time: f64, ev: Vec<egui::Event>) -> CalendarOutput {
        let mut out = CalendarOutput::default();
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0))), events: ev, time: Some(time), ..Default::default() };
        let mut output = ctx.run_ui(raw, |ui| out = calendar(ui, state, events, o));
        output.textures_delta.clear();
        out
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    #[test]
    fn an_event_dragged_to_another_day_is_told_once() {
        let today = d(2025, 12, 10);
        let mut long = CalEvent::new("long", "Long", d(2025, 12, 2));
        long.end = Some(d(2025, 12, 4));
        let mut fixed = CalEvent::new("fixed", "Fixe", d(2025, 12, 9));
        fixed.movable = false;
        let events = vec![CalEvent::new("a", "Devis", d(2025, 12, 15)), long, fixed];
        let ctx = egui::Context::default();
        for mode in [CalendarMode::Month, CalendarMode::Week, CalendarMode::Agenda] {
            let mut state = CalendarState::default();
            let o = CalendarOptions { mode, ..CalendarOptions::new("c", if mode == CalendarMode::Week { d(2025, 12, 15) } else { today }) };
            for n in 0..3 {
                let out = run(&ctx, &mut state, &events, &o, n as f64 * 0.1, vec![]);
                assert!(out.moved.is_none() && out.clicked.is_none() && out.mode_changed.is_none());
            }
        }
        let o = CalendarOptions::new("c", today);
        let mut state = CalendarState::default();
        let out = run(&ctx, &mut state, &events, &o, 0.0, vec![]);
        assert_eq!(out.event_rects.iter().filter(|e| e.0 == "long").count(), 3, "one chip per day");
        let rect_of = |out: &CalendarOutput, id: &str, day: NaiveDate| out.event_rects.iter().find(|e| e.0 == id && e.1 == day).unwrap().2.center();
        let day_of = |out: &CalendarOutput, day: NaiveDate| out.day_rects.iter().find(|r| r.0 == day).unwrap().1.center() + vec2(0.0, 20.0);
        let mut t = 0.1;
        let mut drag = |state: &mut CalendarState, from: egui::Pos2, to: egui::Pos2| {
            t += 0.05;
            run(&ctx, state, &events, &o, t, vec![egui::Event::PointerMoved(from), button(from, true)]);
            for k in 1..=10 {
                t += 0.05;
                run(&ctx, state, &events, &o, t, vec![egui::Event::PointerMoved(from + (to - from) * (k as f32 / 10.0))]);
            }
            t += 0.05;
            let out = run(&ctx, state, &events, &o, t, vec![button(to, false)]);
            t += 0.05;
            let after = run(&ctx, state, &events, &o, t, vec![]);
            assert!(after.moved.is_none(), "told once");
            out
        };
        // the middle day of the long event, dropped two days later: moved by two days
        let out = drag(&mut state, rect_of(&out, "long", d(2025, 12, 3)), day_of(&out, d(2025, 12, 5)));
        assert_eq!(out.moved, Some(Reschedule { event: "long".into(), from: d(2025, 12, 3), to: d(2025, 12, 5) }));
        assert_eq!(out.moved.unwrap().days(), 2);
        let out0 = run(&ctx, &mut state, &events, &o, 50.0, vec![]);
        let out = drag(&mut state, rect_of(&out0, "fixed", d(2025, 12, 9)), day_of(&out0, d(2025, 12, 12)));
        assert!(out.moved.is_none(), "an event that is not movable stays");
    }
}
