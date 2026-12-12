//! Settings window: the frame shared by the configuration windows of an application. A title with its close
//! cross, a list at the left (like a sidebar: rows that can be moved by drag and drop, a splitter to resize
//! it, a button at its foot to add one; a field to search or create, and sections that fold), the panel of the item chosen at the right, and a foot with the buttons
//! of the window always in the same place. The content of the panel and of the foot is given by the caller.

use egui::{
    self, pos2, vec2, Align, Align2, Color32, Context, CursorIcon, FontId, Frame, Id, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder,
};

/// A row of the list
#[derive(Clone, Debug, Default)]
pub struct SettingsItem {
    pub id: String,
    pub label: String,
    /// a small text at the right of the row (a type, a count...)
    pub hint: String,
    /// the section of the row: the rows are shown under their section, in the order the sections first come;
    /// when every row has the same one, no title is drawn
    pub section: String,
}

/// What lives between two frames: the width of the list and the row being moved
#[derive(Clone, Debug)]
pub struct SettingsState {
    pub list_width: f32,
    dragging: Option<usize>,
    /// what the panel showed at the last frame: it starts again from its top when that changes
    shown: Option<(Option<String>, bool)>,
    /// the text of the search field
    pub query: String,
    /// the sections folded
    pub folded: Vec<String>,
}

impl Default for SettingsState {
    fn default() -> Self {
        SettingsState { list_width: 210.0, dragging: None, shown: None, query: String::new(), folded: Vec::new() }
    }
}

#[derive(Clone, Debug)]
pub struct SettingsOptions {
    pub id: Id,
    pub title: String,
    /// a line under the title
    pub subtitle: String,
    /// the small heading over the list
    pub list_title: String,
    /// the button at the foot of the list ("＋ " is put before it)
    pub add_label: String,
    pub close_label: String,
    pub empty_text: String,
    /// the size of the window: nothing inside may ask for more
    pub width: f32,
    /// the height of the list and of the panel
    pub height: f32,
    /// the rows can be moved by drag and drop
    pub reorderable: bool,
    /// the panel is the one of a new item: the add button is lit
    pub adding: bool,
    /// the look of the window, for the apps that have their own popups
    pub frame: Option<Frame>,
    /// the hint of the search field over the list; empty: no field
    pub search_hint: String,
    /// a search that names no row offers to create it ([`SettingsEvent::Create`])
    pub create_from_search: bool,
}

impl SettingsOptions {
    pub fn new(id: Id) -> Self {
        SettingsOptions {
            id,
            title: String::new(),
            subtitle: String::new(),
            list_title: String::new(),
            add_label: "Nouveau".into(),
            close_label: "Fermer".into(),
            empty_text: "Aucun élément".into(),
            width: 720.0,
            height: 400.0,
            reorderable: true,
            adding: false,
            frame: None,
            search_hint: String::new(),
            create_from_search: false,
        }
    }
}

/// What happened in the window
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsEvent {
    /// a row was clicked (or taken to be moved)
    Select(String),
    /// the row at `from` goes to `to`: the caller reorders its items
    Move { from: usize, to: usize },
    /// the add button was clicked: the panel shows an item to create
    Add,
    /// a row was dropped in another section: the caller gives it that section (and moves it, by the `Move` sent
    /// with it)
    Regroup { id: String, section: String },
    /// "Créer « … »" under a search (or Enter when no row matches): an item of that name
    Create(String),
    /// the cross, the close button or Escape
    Close,
}

const ROW_H: f32 = 32.0;
const SPLIT_W: f32 = 9.0;
const HEAD_H: f32 = 56.0;
const FOOT_H: f32 = 46.0;

/// Draws the window (a modal one) and returns what happened. `detail` fills the panel at the right (the item
/// chosen, or the form of a new one), `footer` the left of the foot; the close button is at its right.
pub fn settings_window(
    ctx: &Context,
    state: &mut SettingsState,
    o: &SettingsOptions,
    items: &[SettingsItem],
    selected: Option<&str>,
    detail: impl FnOnce(&mut Ui),
    footer: impl FnOnce(&mut Ui),
) -> Vec<SettingsEvent> {
    let mut events = Vec::new();
    let style = ctx.global_style();
    let frame = o.frame.unwrap_or_else(|| Frame::popup(&style));
    let modal = egui::Modal::new(o.id).frame(frame).show(ctx, |ui| {
        crate::context_style::apply_ui(ui, crate::context_style::Context::Window);
        ui.set_width(o.width);
        ui.set_max_width(o.width);
        // the head: the title and its cross
        ui.allocate_ui(vec2(o.width, HEAD_H), |ui| {
            ui.horizontal(|ui| {
                ui.heading(&o.title);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let cross = ui.add(egui::Button::new(RichText::new("×").size(crate::scale::text::L)).frame(false).min_size(vec2(26.0, 26.0)));
                    if cross.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Fermer (Échap)").clicked() {
                        events.push(SettingsEvent::Close);
                    }
                });
            });
            if !o.subtitle.is_empty() {
                ui.add(egui::Label::new(RichText::new(&o.subtitle).weak().small()).wrap());
            }
        });
        ui.add_space(2.0);
        ui.separator();
        body(ui, state, o, items, selected, detail, &mut events, o.width, o.height);

        // the foot: what the window needs at the left, the close button at the right
        ui.separator();
        ui.allocate_ui(vec2(o.width, FOOT_H - 8.0), |ui| {
            ui.horizontal_centered(|ui| {
                footer(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(&o.close_label).min_size(vec2(92.0, 28.0))).clicked() {
                        events.push(SettingsEvent::Close);
                    }
                });
            });
        });
    });
    if modal.should_close() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        events.push(SettingsEvent::Close);
    }
    events
}

/// The list, the splitter and the panel, in a rectangle of `width` × `height` taken from `ui`
#[allow(clippy::too_many_arguments)]
fn body(ui: &mut Ui, state: &mut SettingsState, o: &SettingsOptions, items: &[SettingsItem], selected: Option<&str>, detail: impl FnOnce(&mut Ui), events: &mut Vec<SettingsEvent>, width: f32, height: f32) {
    // the body: the list, the splitter, the panel
    let max_list = (width * 0.5).max(160.0);
    state.list_width = state.list_width.clamp(150.0, max_list);
    let (_, body) = ui.allocate_space(vec2(width, height));
    let list = Rect::from_min_size(body.min, vec2(state.list_width, height));
    let split = Rect::from_min_size(pos2(list.right(), body.top()), vec2(SPLIT_W, height));
    let panel = Rect::from_min_max(pos2(split.right(), body.top()), body.max);

    ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
        list_ui(ui, state, o, items, selected, events);
    });

    let grip = ui.interact(split, o.id.with("split"), Sense::drag());
    if grip.hovered() || grip.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if grip.dragged() {
        state.list_width = (state.list_width + grip.drag_delta().x).clamp(150.0, max_list);
    }
    let line = if grip.hovered() || grip.dragged() { ui.visuals().selection.bg_fill } else { ui.visuals().widgets.noninteractive.bg_stroke.color };
    let x = split.center().x;
    ui.painter().line_segment([pos2(x, split.top() + 2.0), pos2(x, split.bottom() - 2.0)], Stroke::new(if grip.dragged() { 2.0 } else { 1.0 }, line));

    ui.scope_builder(UiBuilder::new().max_rect(panel.shrink2(vec2(6.0, 0.0))), |ui| {
        let now = (selected.map(str::to_owned), o.adding);
        let changed = state.shown.as_ref() != Some(&now);
        state.shown = Some(now);
        let mut area = ScrollArea::vertical().id_salt(o.id.with("detail")).auto_shrink([false, false]);
        if changed {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(ui, |ui| {
            ui.set_width(ui.available_width());
            detail(ui);
        });
    });
}

/// The same list and panel drawn in a page (a page of the settings of the app) instead of a window of their own:
/// no title, no close button; they take the room of `ui`, the foot under them. `SettingsEvent::Close` never comes
pub fn settings_embedded(ui: &mut Ui, state: &mut SettingsState, o: &SettingsOptions, items: &[SettingsItem], selected: Option<&str>, detail: impl FnOnce(&mut Ui), footer: impl FnOnce(&mut Ui)) -> Vec<SettingsEvent> {
    let mut events = Vec::new();
    let width = ui.available_width();
    let height = (ui.available_height() - FOOT_H).max(240.0);
    body(ui, state, o, items, selected, detail, &mut events, width, height);
    ui.separator();
    ui.allocate_ui(vec2(width, FOOT_H - 8.0), |ui| {
        ui.horizontal_centered(footer);
    });
    events
}

/// The rows a search keeps: the label, the hint or the section contain it (case ignored)
pub fn matches(item: &SettingsItem, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty() || item.label.to_lowercase().contains(&q) || item.hint.to_lowercase().contains(&q) || item.section.to_lowercase().contains(&q)
}

/// The sections in the order they first come
fn sections_of(items: &[SettingsItem]) -> Vec<&str> {
    let mut sections: Vec<&str> = Vec::new();
    for item in items {
        if !sections.contains(&item.section.as_str()) {
            sections.push(&item.section);
        }
    }
    sections
}

fn list_ui(ui: &mut Ui, state: &mut SettingsState, o: &SettingsOptions, items: &[SettingsItem], selected: Option<&str>, events: &mut Vec<SettingsEvent>) {
    let add_h = 34.0;
    let head_h = if o.list_title.is_empty() { 0.0 } else { 22.0 };
    if head_h > 0.0 {
        ui.allocate_ui(vec2(ui.available_width(), head_h), |ui| {
            ui.label(RichText::new(o.list_title.to_uppercase()).weak().small());
        });
    }
    let query = state.query.trim().to_owned();
    let searching = !query.is_empty();
    // the create row: a search that is not the name of a row
    let creatable = o.create_from_search && searching && !items.iter().any(|i| i.label.trim().to_lowercase() == query.to_lowercase());
    if !o.search_hint.is_empty() {
        let field = ui.add(egui::TextEdit::singleline(&mut state.query).id(o.id.with("search")).hint_text(&o.search_hint).desired_width(f32::INFINITY));
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let found: Vec<&SettingsItem> = items.iter().filter(|i| matches(i, &query)).collect();
            if let [one] = found.as_slice() {
                events.push(SettingsEvent::Select(one.id.clone()));
            } else if creatable {
                events.push(SettingsEvent::Create(query.clone()));
            }
        }
        ui.add_space(4.0);
    }
    let sections = sections_of(items);
    let titled = sections.len() > 1 || sections.first().is_some_and(|s| !s.is_empty());
    // a row moves by drag and drop in the whole list only: not while a search hides rows
    let reorderable = o.reorderable && !searching;
    let rows_h = (ui.available_height() - add_h - 6.0).max(40.0);
    // the rows drawn, with their index in `items`
    let mut rects: Vec<(Rect, usize)> = Vec::with_capacity(items.len());
    // the titles of the sections drawn, with their section
    let mut heads: Vec<(Rect, String)> = Vec::new();
    ui.allocate_ui(vec2(ui.available_width(), rows_h), |ui| {
        ScrollArea::vertical().id_salt(o.id.with("list")).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if items.is_empty() {
                ui.add_space(6.0);
                ui.weak(&o.empty_text);
            }
            let mut any = false;
            for section in &sections {
                let rows: Vec<usize> = (0..items.len()).filter(|i| items[*i].section == *section && matches(&items[*i], &query)).collect();
                if rows.is_empty() {
                    continue;
                }
                any = true;
                let folded = !searching && state.folded.iter().any(|f| f == section);
                if titled {
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                    heads.push((rect, (*section).to_owned()));
                    // a row dragged over another section: its title is lit, the drop goes there
                    let target = state.dragging.is_some_and(|d| items.get(d).is_some_and(|f| f.section != *section))
                        && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| rect.y_range().contains(p.y));
                    if target {
                        ui.painter().rect_filled(rect, crate::style::fit_radius(ui.visuals(), 5.0), ui.visuals().selection.bg_fill.gamma_multiply(0.35));
                    }
                    let visuals = ui.visuals();
                    let weak = visuals.weak_text_color();
                    if response.hovered() {
                        ui.painter().rect_filled(rect, crate::style::fit_radius(visuals, 5.0), visuals.widgets.hovered.weak_bg_fill);
                    }
                    // the chevron: right when folded, down when open
                    let c = pos2(rect.left() + 11.0, rect.center().y);
                    let points = if folded {
                        vec![c + vec2(-2.0, -4.0), c + vec2(2.5, 0.0), c + vec2(-2.0, 4.0)]
                    } else {
                        vec![c + vec2(-4.0, -2.0), c + vec2(0.0, 2.5), c + vec2(4.0, -2.0)]
                    };
                    ui.painter().add(egui::Shape::line(points, Stroke::new(1.4, weak)));
                    let name = if section.is_empty() { "Divers" } else { section };
                    ui.painter().text(pos2(rect.left() + 24.0, rect.center().y), Align2::LEFT_CENTER, name, FontId::proportional(crate::scale::text::M), weak);
                    ui.painter().text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, rows.len().to_string(), FontId::proportional(crate::scale::text::S), weak);
                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() && !searching {
                        if folded {
                            state.folded.retain(|f| f != section);
                        } else {
                            state.folded.push((*section).to_owned());
                        }
                    }
                }
                if folded {
                    continue;
                }
                for i in rows {
                    let item = &items[i];
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click_and_drag());
                    rects.push((rect, i));
                    let is_selected = !o.adding && selected == Some(item.id.as_str());
                    let moving = state.dragging == Some(i);
                    let visuals = ui.visuals();
                    let painter = ui.painter();
                    if is_selected || moving {
                        painter.rect_filled(rect, 7.0, visuals.selection.bg_fill.gamma_multiply(if moving { 0.9 } else { 0.6 }));
                    } else if response.hovered() && state.dragging.is_none() {
                        painter.rect_filled(rect, 7.0, visuals.widgets.hovered.weak_bg_fill);
                    }
                    let weak = visuals.weak_text_color();
                    let mut left = rect.left() + 10.0;
                    if reorderable {
                        let c = pos2(rect.left() + 11.0, rect.center().y);
                        let dots = if response.hovered() || moving { weak } else { weak.gamma_multiply(0.45) };
                        for dx in [-2.5f32, 2.5] {
                            for dy in [-4.5f32, 0.0, 4.5] {
                                painter.circle_filled(c + vec2(dx, dy), 1.3, dots);
                            }
                        }
                        left = rect.left() + 24.0;
                    }
                    let hint = painter.layout_no_wrap(item.hint.clone(), FontId::proportional(crate::scale::text::XS), weak);
                    let hint_w = if item.hint.is_empty() { 0.0 } else { hint.size().x + 12.0 };
                    let color = if is_selected { visuals.strong_text_color() } else { visuals.text_color() };
                    let label = painter.layout_no_wrap(item.label.clone(), FontId::proportional(crate::scale::text::BODY), color);
                    let clip = Rect::from_min_max(pos2(left, rect.top()), pos2(rect.right() - hint_w - 4.0, rect.bottom()));
                    painter.with_clip_rect(clip).galley(pos2(left, rect.center().y - label.size().y / 2.0), label, color);
                    if hint_w > 0.0 {
                        painter.galley(pos2(rect.right() - hint_w + 2.0, rect.center().y - hint.size().y / 2.0), hint, weak);
                    }
                    if reorderable && (response.hovered() || moving) {
                        ui.ctx().set_cursor_icon(if moving { CursorIcon::Grabbing } else { CursorIcon::Grab });
                    }
                    if response.drag_started() && reorderable {
                        state.dragging = Some(i);
                        events.push(SettingsEvent::Select(item.id.clone()));
                    } else if response.clicked() {
                        events.push(SettingsEvent::Select(item.id.clone()));
                    }
                }
            }
            if searching && !any && !creatable {
                ui.add_space(6.0);
                ui.weak("Aucun élément ne correspond.");
            }
            if creatable {
                ui.add_space(4.0);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                let visuals = ui.visuals();
                if response.hovered() {
                    ui.painter().rect_filled(rect, 7.0, visuals.widgets.hovered.weak_bg_fill);
                }
                let clip = rect.shrink2(vec2(10.0, 0.0));
                ui.painter().with_clip_rect(clip).text(pos2(clip.left(), rect.center().y), Align2::LEFT_CENTER, format!("+  Créer « {query} »"), FontId::proportional(crate::scale::text::BODY), visuals.text_color());
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    events.push(SettingsEvent::Create(query.clone()));
                }
            }
        });
    });
    // the row follows the pointer: among the rows of its section, or into another one, over one of its rows or its title
    if let Some(from) = state.dragging {
        if ui.input(|i| i.pointer.any_down()) {
            if let (Some(p), Some(dragged)) = (ui.input(|i| i.pointer.interact_pos()), items.get(from)) {
                let over_row = rects.iter().find(|(r, _)| r.y_range().contains(p.y)).map(|(_, i)| *i);
                let over_head = heads.iter().find(|(r, _)| r.y_range().contains(p.y)).map(|(_, s)| s.clone());
                // another section: the row goes to the place of the row under the pointer, or first under the title
                let other = match (over_row, &over_head) {
                    (Some(i), _) if items[i].section != dragged.section => Some((items[i].section.clone(), Some(i))),
                    (_, Some(section)) if *section != dragged.section => {
                        state.folded.retain(|f| f != section);
                        Some((section.clone(), rects.iter().find(|(_, i)| items[*i].section == *section).map(|(_, i)| *i)))
                    }
                    _ => None,
                };
                if let Some((section, to)) = other {
                    events.push(SettingsEvent::Regroup { id: dragged.id.clone(), section });
                    if let Some(to) = to.filter(|to| *to != from) {
                        events.push(SettingsEvent::Move { from, to });
                        state.dragging = Some(to);
                    }
                } else {
                    let same: Vec<(Rect, usize)> = rects.iter().copied().filter(|(_, i)| items[*i].section == dragged.section).collect();
                    if let (Some(first), Some(last)) = (same.first(), same.last()) {
                        let to = if p.y < first.0.top() {
                            first.1
                        } else if p.y > last.0.bottom() {
                            last.1
                        } else {
                            same.iter().find(|(r, _)| r.y_range().contains(p.y)).map_or(from, |(_, i)| *i)
                        };
                        if to != from && to < items.len() {
                            events.push(SettingsEvent::Move { from, to });
                            state.dragging = Some(to);
                        }
                    }
                }
            }
            ui.ctx().request_repaint();
        } else {
            state.dragging = None;
        }
    }
    ui.add_space(6.0);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), add_h - 4.0), Sense::click());
    let visuals = ui.visuals();
    if o.adding {
        ui.painter().rect_filled(rect, crate::style::fit_radius(ui.visuals(), 7.0), visuals.selection.bg_fill.gamma_multiply(0.6));
    } else if response.hovered() {
        ui.painter().rect_filled(rect, crate::style::fit_radius(ui.visuals(), 7.0), visuals.widgets.hovered.weak_bg_fill);
    }
    ui.painter().rect_stroke(rect, crate::style::fit_radius(ui.visuals(), 7.0), Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color), StrokeKind::Inside);
    let color: Color32 = if o.adding { visuals.strong_text_color() } else { visuals.text_color() };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, format!("+  {}", o.add_label), FontId::proportional(crate::scale::text::BODY), color);
    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        events.push(SettingsEvent::Add);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, hint: &str, section: &str) -> SettingsItem {
        SettingsItem { id: label.into(), label: label.into(), hint: hint.into(), section: section.into() }
    }

    #[test]
    fn the_search_reads_the_label_the_hint_and_the_section_case_ignored() {
        let it = item("Auteur", "Texte", "Livres");
        assert!(matches(&it, ""));
        assert!(matches(&it, " aut "));
        assert!(matches(&it, "TEXTE"));
        assert!(matches(&it, "livr"));
        assert!(!matches(&it, "date"));
    }

    #[test]
    fn the_sections_come_in_the_order_of_their_first_row() {
        let items = [item("a", "", "B"), item("b", "", ""), item("c", "", "B"), item("d", "", "A")];
        assert_eq!(sections_of(&items), vec!["B", "", "A"]);
    }
}
