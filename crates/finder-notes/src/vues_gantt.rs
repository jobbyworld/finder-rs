//! The gantt view of a `.vues` (see `docs/vues-format.md`, § 6.5): a row per path, its name on the left, and on a
//! time line a bar from the day of `date` to the day of `end` (one day without `end`), with the color of the color
//! rules, of `color` or of its group.
//!
//! The keys are the ones of a calendar (`date`, `end`, `title`, `color`, `fields`) and `scale` (`day`, `week`,
//! `month`: the width of a day). The header goes to the previous or next page, back to today, and changes the scale,
//! which is written back into the file. A bar is dragged to other days (its `date` and its `end` move together) and its
//! right end is dragged to change `end`, when they are `meta.*` properties of type date, like in the calendar.
//!
//! [`gantt_view`] **writes nothing**: it gives the [`CellEdit`]s of the days moved, the [`VuesEdit`] of the scale, the
//! path clicked and the paths opened. A bar moved shows its new days at once, until the next version of the rows.

use std::collections::HashMap;

use chrono::{Datelike, Duration, NaiveDate, NaiveTime};
use egui::{Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};

use finder_widgets::calendar::CalEvent;
use crate::vues::{CalendarLayout, GanttScale, Layout, VuesEdit};
use crate::vues_calendar::{date_def, events_of, group_color, move_edits_at, times_of, CalendarInput};
use crate::vues_group::{group_of_rows, groups_of, Group};
use crate::vues_table::{fill, CellEdit};

const CHEVRON_LEFT: &[u8] = include_bytes!("../../../assets/icons/chevron-left.svg");
const CHEVRON_RIGHT: &[u8] = include_bytes!("../../../assets/icons/chevron-right.svg");

/// The height of a row and of the header
const ROW: f32 = 28.0;
const HEADER: f32 = 40.0;
/// The width of the names on the left to start with, and the least and the most (a share of the width) it is dragged to
const NAMES: f32 = 220.0;
const NAMES_MIN: f32 = 100.0;
const NAMES_MAX_SHARE: f32 = 0.7;
/// The width of the place that is grabbed to resize the names
const GRIP: f32 = 8.0;
/// The part of the right end of a bar that changes its end
const HANDLE: f32 = 7.0;

/// The width of a day
fn day_width(s: GanttScale) -> f32 {
    match s {
        GanttScale::Day => 34.0,
        GanttScale::Week => 14.0,
        GanttScale::Month => 4.0,
    }
}

#[derive(Default, Debug)]
pub struct GanttViewOutput {
    pub edits: Vec<CellEdit>,
    pub config: Vec<VuesEdit>,
    pub opened: Vec<String>,
    pub clicked: Option<String>,
}

#[derive(Clone)]
struct Drag {
    id: String,
    /// the right end is dragged (else the whole bar)
    resize: bool,
    /// where the pointer was pressed
    from_x: f32,
}

/// What a gantt keeps between frames
#[derive(Default)]
pub struct GanttViewState {
    /// the first day shown
    origin: Option<NaiveDate>,
    computed: Option<(u64, usize)>,
    events: Vec<CalEvent>,
    event_rows: Vec<usize>,
    undated: usize,
    groups: Vec<Group>,
    drag: Option<Drag>,
    /// bar to its new days, until the next version of the rows
    moved: HashMap<String, (NaiveDate, Option<NaiveDate>)>,
    selected: Option<String>,
    /// the pixels of a wheel turn not yet a whole day
    pan: f32,
    /// the width of the column of the names, dragged by its right edge (None: `NAMES`; kept for the session, not in the file)
    names: Option<f32>,
    /// the groups folded, by label
    collapsed: std::collections::HashSet<String>,
}

impl GanttViewState {
    pub fn new() -> Self {
        Self::default()
    }
}

/// A line of the gantt: the header of a group, or a bar (an index in the events)
enum Line {
    Group(usize),
    Bar(usize),
}

const MONTHS: [&str; 12] = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
const DAYS: [&str; 7] = ["L", "M", "M", "J", "V", "S", "D"];

/// Draws the gantt of the view. See the module
pub fn gantt_view(ui: &mut Ui, state: &mut GanttViewState, input: &CalendarInput) -> GanttViewOutput {
    let mut out = GanttViewOutput::default();
    let Some(view) = input.vues.views.get(input.view) else { return out };
    let layout = match &view.layout {
        Layout::Gantt(c) | Layout::Calendar(c) => c.clone(),
        _ => CalendarLayout::default(),
    };
    if layout.date.is_none() {
        ui.colored_label(ui.visuals().warn_fg_color, &input.texts.no_date);
        return out;
    }
    let today = input.now.date();
    if state.computed != Some((input.version, input.view)) {
        let (mut events, undated, rows) = events_of(input, &layout);
        state.groups = match view.group_by.as_ref() {
            Some(key) => groups_of(input.rows, input.ev, key, input.vues, input.defs, input.now, input.texts),
            None => vec![],
        };
        if layout.color.is_none() && !state.groups.is_empty() {
            let of_row = group_of_rows(input.rows.len(), &state.groups);
            for (e, r) in events.iter_mut().zip(&rows) {
                if e.color.is_none() {
                    e.color = Some(group_color(of_row.get(*r).copied().unwrap_or(0)));
                }
            }
        }
        if state.origin.is_none() || state.computed.map(|c| c.1) != Some(input.view) {
            state.origin = None;
        }
        (state.events, state.event_rows, state.undated) = (events, rows, undated);
        state.moved.clear();
        state.computed = Some((input.version, input.view));
    }
    let scale = layout.scale;
    let dw = day_width(scale);

    // the header: previous, today, next, the scale
    let width = ui.available_width();
    let names = state.names.unwrap_or(NAMES).clamp(NAMES_MIN, (width * NAMES_MAX_SHARE).max(NAMES_MIN));
    let shown_days = (((width - names).max(dw * 7.0)) / dw).floor() as i64;
    let origin = *state.origin.get_or_insert_with(|| {
        // today a fifth into the time line, or the first bar if every bar is in the future
        let first = state.events.iter().map(|e| e.start).min();
        let start = today - Duration::days(shown_days / 5);
        match first {
            Some(f) if f > today + Duration::days(shown_days) => f - Duration::days(2),
            _ => start,
        }
    });
    ui.horizontal(|ui| {
        let page = Duration::days((shown_days * 3 / 4).max(1));
        let side = ui.text_style_height(&egui::TextStyle::Button);
        let icon = |name: &str, bytes: &'static [u8], ui: &Ui| egui::Image::from_bytes(format!("bytes://glyph/{name}.svg"), bytes).tint(ui.visuals().text_color()).fit_to_exact_size(vec2(side, side));
        if finder_widgets::a11y::tip(ui.add(egui::Button::image(icon("chevron-left", CHEVRON_LEFT, ui))), "Plus tôt").clicked() {
            state.origin = Some(origin - page);
        }
        if ui.button("Aujourd’hui").clicked() {
            state.origin = Some(today - Duration::days(shown_days / 5));
        }
        if finder_widgets::a11y::tip(ui.add(egui::Button::image(icon("chevron-right", CHEVRON_RIGHT, ui))), "Plus tard").clicked() {
            state.origin = Some(origin + page);
        }
        ui.add_space(8.0);
        let last = origin + Duration::days(shown_days);
        ui.strong(format!("{} {} – {} {}", MONTHS[origin.month0() as usize], origin.year(), MONTHS[last.month0() as usize], last.year()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for (s, label) in [(GanttScale::Month, "Mois"), (GanttScale::Week, "Semaine"), (GanttScale::Day, "Jour")] {
                if ui.selectable_label(scale == s, label).clicked() && scale != s {
                    out.config.push(VuesEdit::SetGanttScale { view: input.view, scale: s });
                }
            }
        });
    });

    // the lines: the groups and their bars, or the bars in the order of the rows
    let mut lines: Vec<Line> = vec![];
    if state.groups.is_empty() {
        lines.extend((0..state.events.len()).map(Line::Bar));
    } else {
        let mut by_row: HashMap<usize, usize> = HashMap::new();
        for (e, r) in state.event_rows.iter().enumerate() {
            by_row.insert(*r, e);
        }
        for (g, group) in state.groups.iter().enumerate() {
            let bars: Vec<usize> = group.rows.iter().filter_map(|r| by_row.get(r).copied()).collect();
            if bars.is_empty() {
                continue;
            }
            lines.push(Line::Group(g));
            if !state.collapsed.contains(&group.label) {
                lines.extend(bars.into_iter().map(Line::Bar));
            }
        }
    }

    let v = ui.visuals().clone();
    let font = FontId::proportional(finder_style::scale::text::S);
    let small = FontId::proportional(finder_style::scale::text::XS);
    let accent = v.selection.bg_fill;
    let grid = v.widgets.noninteractive.bg_stroke.color.gamma_multiply(0.6);
    let date_movable = layout.date.as_deref().and_then(|d| date_def(input.defs, d)).is_some();
    let end_def = layout.end.as_deref().and_then(|e| date_def(input.defs, e)).or_else(|| layout.date.as_deref().and_then(|d| date_def(input.defs, d)).filter(|d| d.config.range));
    let can_resize = input.editable && end_def.is_some();

    // the header of the time line, over the lines
    let (head, _) = ui.allocate_exact_size(vec2(width, HEADER), Sense::hover());
    let x_of = |d: NaiveDate, left: f32| left + (d - origin).num_days() as f32 * dw;
    let painter = ui.painter_at(head);
    let left = head.left() + names;
    painter.rect_filled(head, 0.0, v.faint_bg_color);
    painter.text(pos2(head.left() + 8.0, head.center().y), Align2::LEFT_CENTER, input.vues.title_of(&layout.title), small.clone(), v.weak_text_color());
    let mid = head.top() + HEADER / 2.0;
    for n in 0..=shown_days {
        let d = origin + Duration::days(n);
        let x = x_of(d, left);
        // the months on the first line, the days or the weeks on the second
        if d.day() == 1 || n == 0 {
            painter.vline(x, head.y_range(), Stroke::new(1.0, grid));
            painter.text(pos2(x + 4.0, head.top() + 10.0), Align2::LEFT_CENTER, format!("{} {}", MONTHS[d.month0() as usize], d.year()), small.clone(), v.text_color());
        }
        match scale {
            GanttScale::Day => {
                let weekend = d.weekday().num_days_from_monday() >= 5;
                painter.text(pos2(x + dw / 2.0, mid + 10.0), Align2::CENTER_CENTER, format!("{} {}", DAYS[d.weekday().num_days_from_monday() as usize], d.day()), small.clone(), if d == today { accent } else if weekend { v.weak_text_color() } else { v.text_color() });
            }
            GanttScale::Week if d.weekday().num_days_from_monday() == 0 => {
                painter.vline(x, mid..=head.bottom(), Stroke::new(1.0, grid));
                painter.text(pos2(x + 3.0, mid + 10.0), Align2::LEFT_CENTER, format!("S{} · {}", d.iso_week().week(), d.day()), small.clone(), v.weak_text_color());
            }
            _ => {}
        }
    }
    painter.hline(head.x_range(), head.bottom(), Stroke::new(1.0, grid));
    // the right edge of the names is dragged to give them more or less room (the grip goes down the lines too)
    let mut grip = |ui: &mut Ui, rect: Rect, id: &str| {
        let r = ui.interact(rect, egui::Id::unique(("gantt-names-grip", input.id, input.view, id)), Sense::drag());
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if r.dragged() {
            let next = (names + r.drag_delta().x).clamp(NAMES_MIN, (width * NAMES_MAX_SHARE).max(NAMES_MIN));
            state.names = Some(next);
            ui.ctx().request_repaint();
        }
        if r.double_clicked() {
            state.names = None;
        }
    };
    grip(ui, Rect::from_min_max(pos2(left - GRIP / 2.0, head.top()), pos2(left + GRIP / 2.0, head.bottom())), "head");

    // the lines, in a vertical scroll; a horizontal wheel (or shift + wheel) moves the time line
    let room = input.max_height.map(|h| (h - HEADER - 40.0 - if state.undated > 0 { 20.0 } else { 0.0 }).max(80.0));
    let mut scroll = egui::ScrollArea::vertical().id_salt(("vues-gantt", input.id, input.view)).auto_shrink([false, true]);
    if let Some(h) = room {
        scroll = scroll.max_height(h);
    }
    let pointer = ui.ctx().pointer_interact_pos();
    let mut drop: Option<(String, i64, bool)> = None;
    scroll.show(ui, |ui| {
        let (area, _) = ui.allocate_exact_size(vec2(width, (lines.len().max(1)) as f32 * ROW), Sense::hover());
        let painter = ui.painter_at(area);
        let left = area.left() + names;
        let right = area.right();
        // the weekends (day scale), the weeks or the months, and today
        for n in 0..=shown_days {
            let d = origin + Duration::days(n);
            let x = x_of(d, left);
            if scale == GanttScale::Day && d.weekday().num_days_from_monday() >= 5 {
                painter.rect_filled(Rect::from_min_max(pos2(x, area.top()), pos2(x + dw, area.bottom())), 0.0, v.faint_bg_color);
            }
            let line = match scale {
                GanttScale::Day => true,
                GanttScale::Week => d.weekday().num_days_from_monday() == 0,
                GanttScale::Month => d.day() == 1,
            };
            if line {
                painter.vline(x, area.y_range(), Stroke::new(0.5, grid));
            }
        }
        let tx = x_of(today, left) + dw / 2.0;
        if (left..right).contains(&tx) {
            painter.vline(tx, area.y_range(), Stroke::new(1.5, accent));
        }
        painter.vline(left, area.y_range(), Stroke::new(1.0, grid));
        grip(ui, Rect::from_min_max(pos2(left - GRIP / 2.0, area.top()), pos2(left + GRIP / 2.0, area.bottom())), "body");
        if lines.is_empty() {
            painter.text(area.left_top() + vec2(8.0, ROW / 2.0), Align2::LEFT_CENTER, &input.texts.empty, font.clone(), v.weak_text_color());
        }
        for (i, line) in lines.iter().enumerate() {
            let row = Rect::from_min_size(pos2(area.left(), area.top() + i as f32 * ROW), vec2(width, ROW));
            if !ui.is_rect_visible(row) {
                continue;
            }
            painter.hline(row.x_range(), row.bottom(), Stroke::new(0.5, grid));
            let e = match line {
                Line::Group(g) => {
                    let group = &state.groups[*g];
                    let folded = state.collapsed.contains(&group.label);
                    // the header folds and opens its group: a click anywhere on its line but the grip
                    let header = ui.interact(Rect::from_min_max(row.min, pos2(left - GRIP / 2.0, row.max.y)), egui::Id::unique(("gantt-group", input.id, input.view, &group.label)), Sense::click());
                    painter.rect_filled(row, 0.0, if header.hovered() { v.widgets.hovered.weak_bg_fill } else { v.faint_bg_color });
                    // a chevron: pointing right when folded, down when open
                    let c = pos2(row.left() + 12.0, row.center().y);
                    let points = if folded { vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)] } else { vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)] };
                    painter.add(egui::Shape::convex_polygon(points, v.weak_text_color(), Stroke::NONE));
                    painter.with_clip_rect(Rect::from_min_max(row.min, pos2(left - 6.0, row.max.y))).text(pos2(row.left() + 22.0, row.center().y), Align2::LEFT_CENTER, format!("{} ({})", group.label, group.rows.len()), font.clone(), v.strong_text_color());
                    if header.clicked() && !state.collapsed.remove(&group.label) {
                        state.collapsed.insert(group.label.clone());
                    }
                    continue;
                }
                Line::Bar(e) => &state.events[*e],
            };
            let (start, end) = state.moved.get(&e.id).copied().unwrap_or((e.start, e.end));
            let last = end.filter(|x| *x >= start).unwrap_or(start);
            let selected = state.selected.as_deref() == Some(e.id.as_str());
            if selected {
                painter.rect_filled(row, 0.0, v.selection.bg_fill.gamma_multiply(0.25));
            }
            // the name
            let name_rect = Rect::from_min_max(row.min, pos2(left - GRIP / 2.0, row.max.y));
            let name = ui.interact(name_rect, egui::Id::unique(("gantt-name", input.id, &e.id)), Sense::click());
            let name_painter = painter.with_clip_rect(name_rect);
            name_painter.text(pos2(row.left() + 8.0 + if state.groups.is_empty() { 0.0 } else { 10.0 }, row.center().y), Align2::LEFT_CENTER, &e.title, font.clone(), v.text_color());
            if name.clicked() {
                state.selected = Some(e.id.clone());
                out.clicked = Some(e.id.clone());
            }
            if name.double_clicked() {
                out.opened.push(e.id.clone());
            }
            // the bar, moved by the drag that holds it
            let (mut a, mut b) = (start, last);
            if let (Some(d), Some(p)) = (&state.drag, pointer) {
                if d.id == e.id {
                    let days = ((p.x - d.from_x) / dw).round() as i64;
                    if d.resize {
                        b = (last + Duration::days(days)).max(start);
                    } else {
                        a = start + Duration::days(days);
                        b = last + Duration::days(days);
                    }
                }
            }
            let x0 = x_of(a, left).max(left);
            let x1 = (x_of(b, left) + dw).min(right);
            let color = e.color.unwrap_or(accent);
            let pad = 5.0;
            if x1 > left && x0 < right {
                let bar = Rect::from_min_max(pos2(x0, row.top() + pad), pos2(x1.max(x0 + 4.0), row.bottom() - pad));
                let r = CornerRadius::same(4);
                painter.rect_filled(bar, r, color.gamma_multiply(if v.dark_mode { 0.85 } else { 0.9 }));
                if selected {
                    painter.rect_stroke(bar, r, Stroke::new(1.5, v.strong_text_color()), egui::StrokeKind::Outside);
                }
                // the title in the bar when it fits, after it otherwise
                let text_color = if color.intensity() > 0.6 { Color32::from_gray(20) } else { Color32::WHITE };
                let galley = painter.layout_no_wrap(e.title.clone(), small.clone(), text_color);
                if galley.size().x + 10.0 < bar.width() {
                    painter.galley(pos2(bar.left() + 5.0, bar.center().y - galley.size().y / 2.0), galley, text_color);
                } else {
                    painter.text(pos2(bar.right() + 5.0, bar.center().y), Align2::LEFT_CENTER, &e.title, small.clone(), v.text_color());
                }
                let resp = ui.interact(bar, egui::Id::unique(("gantt-bar", input.id, &e.id)), if input.editable && (e.movable || date_movable) { Sense::click_and_drag() } else { Sense::click() });
                let over_end = pointer.is_some_and(|p| p.x > bar.right() - HANDLE) && can_resize;
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(if over_end { egui::CursorIcon::ResizeHorizontal } else if resp.sense.senses_drag() { egui::CursorIcon::Grab } else { egui::CursorIcon::PointingHand });
                }
                let tip = {
                    let mut t = format!("{}\n{} → {}", e.title, start.format("%d/%m/%Y"), last.format("%d/%m/%Y"));
                    for f in e.fields.iter().filter(|f| !f.is_empty()) {
                        t.push('\n');
                        t.push_str(f);
                    }
                    t
                };
                let resp = resp.on_hover_text(tip);
                if resp.drag_started() {
                    if let Some(p) = pointer {
                        state.drag = Some(Drag { id: e.id.clone(), resize: over_end, from_x: p.x });
                    }
                }
                if resp.drag_stopped() {
                    if let (Some(d), Some(p)) = (state.drag.take(), pointer) {
                        let days = ((p.x - d.from_x) / dw).round() as i64;
                        if days != 0 {
                            drop = Some((d.id, days, d.resize));
                        }
                    }
                }
                if resp.clicked() {
                    state.selected = Some(e.id.clone());
                    out.clicked = Some(e.id.clone());
                }
                if resp.double_clicked() {
                    out.opened.push(e.id.clone());
                }
            } else {
                // the bar is out of the page: an arrow on the side it is
                let (x, dir) = if x1 <= left { (left + 8.0, -1.0) } else { (right - 8.0, 1.0) };
                let y = row.center().y;
                painter.add(egui::Shape::convex_polygon(vec![pos2(x + 4.0 * dir, y), pos2(x - 3.0 * dir, y - 5.0), pos2(x - 3.0 * dir, y + 5.0)], color, Stroke::NONE));
            }
        }
        // the wheel: sideways, or with shift, moves the time line by days
        if ui.rect_contains_pointer(area) {
            let delta = ui.input(|i| if i.modifiers.shift { i.smooth_scroll_delta.y + i.smooth_scroll_delta.x } else { i.smooth_scroll_delta.x });
            if delta != 0.0 {
                state.pan -= delta;
                let days = (state.pan / dw).trunc();
                if days != 0.0 {
                    state.pan -= days * dw;
                    state.origin = Some(origin + Duration::days(days as i64));
                }
            }
        }
    });
    if state.drag.is_some() && !ui.input(|i| i.pointer.any_down()) {
        state.drag = None;
    }
    if state.drag.is_some() {
        ui.ctx().request_repaint();
    }
    if let Some((id, days, resize)) = drop {
        if let Some(e) = state.events.iter().find(|e| e.id == id) {
            let (start, end) = state.moved.get(&id).copied().unwrap_or((e.start, e.end));
            let shown = CalEvent { start, end, ..e.clone() };
            let times = times_of(input, &layout, &id);
            if resize {
                let new_end = (shown.last() + Duration::days(days)).max(start);
                out.edits = end_edits(&layout, input, &shown, new_end, times);
                state.moved.insert(id, (start, Some(new_end)));
            } else {
                out.edits = move_edits_at(&layout, input.defs, &shown, days, times);
                state.moved.insert(id, (start + Duration::days(days), end.map(|d| d + Duration::days(days))));
            }
        }
    }
    if state.undated > 0 {
        ui.weak(fill(&input.texts.undated, &[("count", &state.undated.to_string())]));
    }
    out
}

/// The edits of a bar whose last day becomes `end`: the `end` property, or the range of `date`
fn end_edits(layout: &CalendarLayout, input: &CalendarInput, e: &CalEvent, end: NaiveDate, times: (NaiveTime, NaiveTime)) -> Vec<CellEdit> {
    let at = |d: NaiveDate, t: NaiveTime| d.and_time(t).and_utc().timestamp();
    if let Some(d) = layout.date.as_deref().and_then(|id| date_def(input.defs, id)).filter(|d| d.config.range) {
        let value = crate::meta::encode_date(at(e.start, times.0), Some(at(end, times.1)));
        return vec![CellEdit { path: e.id.clone(), def_id: d.id, name: d.name.clone(), value: Some(value), new_def: None }];
    }
    match layout.end.as_deref().and_then(|id| date_def(input.defs, id)) {
        Some(d) => vec![CellEdit { path: e.id.clone(), def_id: d.id, name: d.name.clone(), value: Some(at(end, times.1).to_string()), new_def: None }],
        None => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base_expr::V;
    use crate::meta::{Config, MetaDef, MetaType};
    use crate::vues::Vues;
    use crate::vues_query::{Ctx, Evaluator, RowData, TagNode};
    use crate::vues_table::VuesTexts;

    fn defs() -> Vec<MetaDef> {
        let d = |id, name: &str, ty| MetaDef { id, name: name.into(), ty, description: String::new(), config: Config::default() };
        vec![d(1, "Début", MetaType::Date), d(2, "Fin", MetaType::Date)]
    }

    #[test]
    fn a_gantt_draws_its_bars_and_a_drop_moves_both_ends() {
        let d = defs();
        let tags: Vec<TagNode> = vec![];
        let now = NaiveDate::from_ymd_opt(2025, 12, 10).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let v = Vues::parse("version: 1\nviews:\n  - type: gantt\n    name: G\n    date: Début\n    end: Fin\n    scale: day\n").unwrap();
        assert!(matches!(&v.views[0].layout, Layout::Gantt(c) if c.scale == GanttScale::Day && c.end.as_deref() == Some("Fin")), "{:?}", v.views[0].layout);
        let q = Ctx { file: std::path::Path::new("/r/v.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now, force_residual: false };
        let ev = Evaluator::new(&v, &q);
        let day = |n: i64| crate::vues_query::day(1_765_324_800.0 + n as f64 * 86_400.0);
        let rows: Vec<RowData> = (0..4)
            .map(|i| RowData { path: format!("/r/{i}.md"), name: format!("{i}.md"), metas: if i == 3 { vec![] } else { vec![("Début".into(), day(i)), ("Fin".into(), day(i + 2))] }, ..Default::default() })
            .collect();
        let texts = VuesTexts::default();
        let input = CalendarInput { vues: &v, view: 0, rows: &rows, ev: &ev, defs: &d, version: 1, now, editable: true, configurable: true, id: "g", max_height: Some(500.0), texts: &texts, row_colors: None };
        let (events, undated, _) = events_of(&input, &match &v.views[0].layout {
            Layout::Gantt(c) => c.clone(),
            _ => unreachable!(),
        });
        assert_eq!((events.len(), undated), (3, 1));
        assert_eq!(events[0].end, Some(events[0].start + Duration::days(2)));
        let ctx = egui::Context::default();
        let mut state = GanttViewState::new();
        for n in 0..3 {
            let mut out = GanttViewOutput::default();
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 600.0))), time: Some(n as f64 * 0.1), ..Default::default() };
            let mut o = ctx.run_ui(raw, |ui| out = gantt_view(ui, &mut state, &input));
            o.textures_delta.clear();
            assert!(out.edits.is_empty() && out.config.is_empty() && out.opened.is_empty(), "{out:?}");
        }
        // the names resized and the groups folded: still draws, still changes nothing
        state.names = Some(150.0);
        state.collapsed.insert("x".into());
        for n in 3..5 {
            let mut out = GanttViewOutput::default();
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 600.0))), time: Some(n as f64 * 0.1), ..Default::default() };
            let mut o = ctx.run_ui(raw, |ui| out = gantt_view(ui, &mut state, &input));
            o.textures_delta.clear();
            assert!(out.edits.is_empty() && out.config.is_empty() && out.opened.is_empty(), "{out:?}");
        }
        // a resize writes the end only
        let layout = match &v.views[0].layout {
            Layout::Gantt(c) => c.clone(),
            _ => unreachable!(),
        };
        let e = &state.events[0];
        let edits = end_edits(&layout, &input, e, e.start + Duration::days(5), (NaiveTime::MIN, NaiveTime::MIN));
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].name, "Fin");
        assert!(matches!(rows[0].metas[0].1, V::Date(..)));
    }
}
