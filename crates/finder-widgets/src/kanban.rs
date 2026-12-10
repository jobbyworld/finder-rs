//! A kanban board: columns side by side, cards in them, a card dragged from one column to another. It is not tied
//! to files nor to the `.vues` files ([`finder_notes::vues_kanban`] feeds it from a view): give the columns and the cards at
//! every frame, and apply what the output tells.
//!
//! The board **moves nothing**: a card dropped on another column is told in [`KanbanOutput::moved`] and stays where
//! it is until the caller gives it in its new column. A column can refuse the drops ([`KanbanColumn::accepts`]), and
//! a column with a [`KanbanColumn::limit`] shows its count in the error color above it. The look is the one of the
//! theme: the columns on the faint background, the cards on the fill of the windows with the stroke of the widgets,
//! the selection and the drop target in the colors of the selection.

use egui::{vec2, Align, Color32, Frame, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};

/// A column of the board
#[derive(Clone, Debug, PartialEq)]
pub struct KanbanColumn {
    /// what the cards and the output name the column by (all different)
    pub key: String,
    pub title: String,
    /// a dot before the title
    pub color: Option<Color32>,
    /// the most cards wanted: the count turns to the error color above it
    pub limit: Option<usize>,
    /// a card can be dropped on it
    pub accepts: bool,
}

impl KanbanColumn {
    pub fn new(key: &str, title: &str) -> Self {
        KanbanColumn { key: key.into(), title: title.into(), color: None, limit: None, accepts: true }
    }
}

/// A card
#[derive(Clone, Debug, PartialEq, Default)]
pub struct KanbanCard {
    /// all different
    pub id: String,
    /// the key of its column; a card of a column that is not given is not drawn
    pub column: String,
    pub title: String,
    /// (label, text) lines under the title; an empty text is left out
    pub fields: Vec<(String, String)>,
    /// the chips of a line of `fields`, same index (the tags, the options of a list): (text, color, is a tag), drawn by
    /// `KanbanOptions::chip` in place of its text
    pub chips: Vec<Vec<(String, Color32, bool)>>,
    /// an image (an uri of the loaders of egui) above the title
    pub image: Option<String>,
    /// a band at the left of the card
    pub color: Option<Color32>,
    /// a file (its path, and whether it is a folder) whose icon of the system is drawn before the title
    pub icon: Option<(String, bool)>,
}

#[derive(Clone, Debug)]
pub struct KanbanOptions {
    /// tells the boards of a ui apart
    pub id: String,
    pub column_width: f32,
    /// the cards can be dragged
    pub draggable: bool,
    /// shown in a column without cards
    pub empty_text: String,
    pub max_height: Option<f32>,
    pub image_height: f32,
    /// the rounding of a card
    pub card_radius: u8,
    /// draws a chip of `KanbanCard::chips` (the app gives the one of its tags); None: the lines keep their text
    pub chip: Option<fn(&mut Ui, &str, Color32, bool)>,
}

impl Default for KanbanOptions {
    fn default() -> Self {
        KanbanOptions { id: "kanban".into(), column_width: 260.0, draggable: true, empty_text: String::new(), max_height: None, image_height: 90.0, card_radius: 8, chip: None }
    }
}

/// A card dropped on another column
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub card: String,
    pub from: String,
    pub to: String,
}

#[derive(Default, Debug)]
pub struct KanbanOutput {
    pub moved: Option<Move>,
    pub clicked: Option<String>,
    /// double clicked
    pub opened: Option<String>,
    /// the rectangles of the cards and of the columns drawn this frame
    pub card_rects: Vec<(String, Rect)>,
    pub column_rects: Vec<(String, Rect)>,
}

#[derive(Default, Debug)]
pub struct KanbanState {
    pub selected: Option<String>,
}

/// What is being dragged (the payload of the drag and drop of egui)
#[derive(Clone, Debug)]
struct Dragged {
    board: String,
    card: String,
    from: String,
    title: String,
}

fn draw_card(ui: &mut Ui, card: &KanbanCard, selected: bool, faded: bool, o: &KanbanOptions) -> Rect {
    let v = ui.visuals().clone();
    let stroke = if selected { v.selection.stroke } else { v.widgets.noninteractive.bg_stroke };
    let shadow = egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: egui::Color32::from_black_alpha(if v.dark_mode { 90 } else { 38 }) };
    let frame = Frame::new().fill(v.window_fill).stroke(stroke).corner_radius(o.card_radius).shadow(shadow).inner_margin(egui::Margin::symmetric(10, 8));
    let r = ui.scope(|ui| {
        if faded {
            ui.multiply_opacity(0.4);
        }
        frame
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(uri) = &card.image {
                    // asked here, not only when drawn: a card below the visible part of its column is not drawn, and its
                    // image would never be read. While it is read, its place is kept.
                    let room = ui.available_width();
                    match ui.ctx().try_load_texture(uri, egui::TextureOptions::default(), egui::SizeHint::default()) {
                        Ok(egui::load::TexturePoll::Ready { texture }) => {
                            let scale = (room / texture.size.x).min(o.image_height / texture.size.y).min(1.0);
                            ui.add(egui::Image::new(uri.clone()).fit_to_exact_size(texture.size * scale).corner_radius(4));
                        }
                        Ok(egui::load::TexturePoll::Pending { .. }) => {
                            ui.allocate_exact_size(vec2(room, o.image_height), Sense::hover());
                            ui.ctx().request_repaint();
                        }
                        Err(e) => {
                            ui.allocate_ui(vec2(room, 0.0), |ui| ui.colored_label(ui.visuals().warn_fg_color, RichText::new(format!("⚠ {e}")).small()));
                        }
                    }
                }
                ui.horizontal(|ui| {
                    if let Some(uri) = card.icon.as_ref().and_then(|(path, dir)| crate::icons::entry_icon_uri(ui.ctx(), std::path::Path::new(path), *dir, 16.0)) {
                        ui.add(egui::Image::new(uri).fit_to_exact_size(egui::vec2(16.0, 16.0)));
                    }
                    ui.add(egui::Label::new(RichText::new(&card.title).strong()).wrap());
                });
                for (n, (label, text)) in card.fields.iter().enumerate() {
                    if text.is_empty() {
                        continue;
                    }
                    let chips = card.chips.get(n).filter(|c| !c.is_empty()).zip(o.chip);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new(format!("{label} :")).small().weak());
                        match chips {
                            Some((chips, draw)) => {
                                for (text, color, tag) in chips {
                                    draw(ui, text, *color, *tag);
                                }
                            }
                            None => {
                                ui.label(RichText::new(text).small());
                            }
                        }
                    });
                }
            })
            .response
            .rect
    });
    let rect = r.inner;
    if let Some(c) = card.color {
        let band = Rect::from_min_max(rect.min, egui::pos2(rect.left() + 3.0, rect.bottom()));
        ui.painter().rect_filled(band, egui::CornerRadius { nw: o.card_radius, sw: o.card_radius, ne: 0, se: 0 }, c);
    }
    rect
}

/// A card of the board `id` (the `KanbanOptions::id`, or the start of the ids of the lanes of a view) is being dragged
pub fn dragging(ctx: &egui::Context, id: &str) -> bool {
    egui::DragAndDrop::payload::<Dragged>(ctx).is_some_and(|d| d.board.starts_with(id))
}

/// Draws the board. See the module
pub fn kanban(ui: &mut Ui, state: &mut KanbanState, columns: &[KanbanColumn], cards: &[KanbanCard], o: &KanbanOptions) -> KanbanOutput {
    let mut out = KanbanOutput::default();
    let dragged = egui::DragAndDrop::payload::<Dragged>(ui.ctx()).filter(|d| d.board == o.id);
    let height = o.max_height.unwrap_or_else(|| ui.available_height()).max(120.0);
    // an infinite height is automatic: the lanes are as tall as their cards
    let auto = height.is_infinite();
    // what a column is given to start with (the lanes of an automatic height grow with their cards)
    let start = if auto { 120.0 } else { height };
    let v = ui.visuals().clone();
    ScrollArea::horizontal().id_salt(("finder-kanban", &o.id)).auto_shrink([false, true]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            for col in columns {
                let in_col: Vec<&KanbanCard> = cards.iter().filter(|c| c.column == col.key).collect();
                let resp = ui.allocate_ui_with_layout(vec2(o.column_width, start), Layout::top_down(Align::Min), |ui| {
                    Frame::new().fill(v.faint_bg_color).corner_radius(v.widgets.noninteractive.corner_radius).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                        ui.set_width(o.column_width - 12.0);
                        ui.set_min_height(start - 12.0);
                        // the title: a dot, the name, the count (and the limit)
                        ui.horizontal(|ui| {
                            if let Some(c) = col.color {
                                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 4.0, c);
                            }
                            ui.label(RichText::new(&col.title).strong());
                            let count = match col.limit {
                                Some(l) => format!("{} / {l}", in_col.len()),
                                None => in_col.len().to_string(),
                            };
                            let over = col.limit.is_some_and(|l| in_col.len() > l);
                            ui.label(if over { RichText::new(count).color(v.error_fg_color) } else { RichText::new(count).weak() });
                        });
                        ui.add_space(4.0);
                        ScrollArea::vertical().id_salt(("finder-kanban-col", &o.id, &col.key)).auto_shrink([false, auto]).max_height(height - 48.0).show(ui, |ui| {
                            if in_col.is_empty() && !o.empty_text.is_empty() {
                                ui.weak(&o.empty_text);
                            }
                            for card in in_col {
                                let being_dragged = dragged.as_ref().is_some_and(|d| d.card == card.id);
                                let rect = draw_card(ui, card, state.selected.as_deref() == Some(card.id.as_str()), being_dragged, o);
                                let sense = if o.draggable { Sense::click_and_drag() } else { Sense::click() };
                                let r = ui.interact(rect, egui::Id::unique(("finder-kanban-card", &o.id, &card.id)), sense);
                                if o.draggable && r.drag_started() {
                                    egui::DragAndDrop::set_payload(ui.ctx(), Dragged { board: o.id.clone(), card: card.id.clone(), from: col.key.clone(), title: card.title.clone() });
                                }
                                if r.clicked() {
                                    state.selected = Some(card.id.clone());
                                    out.clicked = Some(card.id.clone());
                                }
                                if r.double_clicked() {
                                    out.opened = Some(card.id.clone());
                                }
                                out.card_rects.push((card.id.clone(), rect));
                                ui.add_space(6.0);
                            }
                        });
                    })
                    .response
                    .rect
                });
                let rect = resp.inner;
                out.column_rects.push((col.key.clone(), rect));
                let zone = ui.interact(rect, egui::Id::unique(("finder-kanban-zone", &o.id, &col.key)), Sense::hover());
                if zone.dnd_hover_payload::<Dragged>().is_some_and(|d| d.board == o.id && d.from != col.key) {
                    let stroke = if col.accepts { v.selection.stroke } else { Stroke::new(1.0, v.error_fg_color) };
                    ui.painter().rect_stroke(rect, v.widgets.noninteractive.corner_radius, Stroke::new(stroke.width.max(1.5), stroke.color), StrokeKind::Inside);
                }
                if let Some(d) = zone.dnd_release_payload::<Dragged>() {
                    if d.board == o.id && d.from != col.key && col.accepts {
                        out.moved = Some(Move { card: d.card.clone(), from: d.from.clone(), to: col.key.clone() });
                    }
                }
            }
        });
    });
    // the card under the pointer while it is dragged
    if let (Some(d), Some(pos)) = (dragged, ui.ctx().pointer_interact_pos()) {
        if ui.input(|i| i.pointer.any_down()) {
            egui::Area::new(egui::Id::unique(("finder-kanban-ghost", &o.id))).order(egui::Order::Tooltip).fixed_pos(pos + vec2(8.0, 8.0)).interactable(false).show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(o.column_width - 24.0);
                    ui.add(egui::Label::new(RichText::new(&d.title).strong()).truncate());
                });
            });
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(ctx: &egui::Context, state: &mut KanbanState, columns: &[KanbanColumn], cards: &[KanbanCard], time: f64, events: Vec<egui::Event>) -> KanbanOutput {
        let mut out = KanbanOutput::default();
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 500.0))), events, time: Some(time), ..Default::default() };
        let mut output = ctx.run_ui(raw, |ui| {
            out = kanban(ui, state, columns, cards, &KanbanOptions { id: "k".into(), ..Default::default() });
        });
        output.textures_delta.clear();
        out
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    #[test]
    fn a_card_dragged_to_another_column_is_told_once() {
        let mut columns = vec![KanbanColumn::new("a", "À faire"), KanbanColumn::new("b", "En cours"), KanbanColumn::new("c", "Fini")];
        columns[2].accepts = false;
        columns[1].limit = Some(0);
        let card = |id: &str, col: &str| KanbanCard { id: id.into(), column: col.into(), title: id.to_uppercase(), fields: vec![("Client".into(), "Dupont".into()), ("Vide".into(), String::new())], ..Default::default() };
        let cards = vec![card("x", "a"), card("y", "a"), card("z", "b"), card("w", "nowhere")];
        let ctx = egui::Context::default();
        let mut state = KanbanState::default();
        let out = run(&ctx, &mut state, &columns, &cards, 0.0, vec![]);
        assert!(out.moved.is_none() && out.clicked.is_none());
        assert_eq!(out.card_rects.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["x", "y", "z"]);
        let from = out.card_rects[0].1.center();
        let to = out.column_rects[1].1.center();
        let refused = out.column_rects[2].1.center();
        let mut t = 0.1;
        let mut step = |events: Vec<egui::Event>| {
            t += 0.05;
            run(&ctx, &mut state, &columns, &cards, t, events)
        };
        // a click selects
        step(vec![egui::Event::PointerMoved(from), button(from, true)]);
        let out = step(vec![button(from, false)]);
        assert_eq!(out.clicked.as_deref(), Some("x"));
        // a drag to a column that refuses: nothing
        step(vec![egui::Event::PointerMoved(from), button(from, true)]);
        for k in 1..=10 {
            step(vec![egui::Event::PointerMoved(from + (refused - from) * (k as f32 / 10.0))]);
        }
        let out = step(vec![button(refused, false)]);
        assert!(out.moved.is_none());
        step(vec![]);
        // a drag to the second column
        step(vec![egui::Event::PointerMoved(from), button(from, true)]);
        for k in 1..=10 {
            step(vec![egui::Event::PointerMoved(from + (to - from) * (k as f32 / 10.0))]);
        }
        let out = step(vec![button(to, false)]);
        assert_eq!(out.moved, Some(Move { card: "x".into(), from: "a".into(), to: "b".into() }));
        let out = step(vec![]);
        assert!(out.moved.is_none(), "told once");
    }
}
