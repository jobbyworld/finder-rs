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
    /// the address a line of `fields` opens (`https://…`, `mailto:…`, `tel:…`), same index; a button with its mark is drawn after the text.
    /// Missing or empty: plain text. One address for a text, one for each chip of a list.
    pub links: Vec<Vec<String>>,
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
    /// a card chosen with the keyboard, scrolled into view at the next frame
    reveal: Option<String>,
}

/// The card a key of the keyboard goes to: ↓ ↑ the next and the previous card of the column, → ← the same line of the
/// next and of the previous column that has cards, Home and End the first and the last card of the column. With nothing
/// selected the first card of the board. None when no such key was pressed (a key is consumed only when it is one of
/// these) or when the card does not change.
fn keyboard_target(ui: &Ui, selected: Option<&str>, columns: &[KanbanColumn], cards: &[KanbanCard]) -> Option<String> {
    use egui::{Key, Modifiers};
    let key = ui.input_mut(|i| [Key::ArrowDown, Key::ArrowUp, Key::ArrowRight, Key::ArrowLeft, Key::Home, Key::End].into_iter().find(|k| i.consume_key(Modifiers::NONE, *k)))?;
    // the columns that have cards, with their cards in order
    let grid: Vec<Vec<&str>> = columns.iter().map(|c| cards.iter().filter(|k| k.column == c.key).map(|k| k.id.as_str()).collect::<Vec<_>>()).filter(|v| !v.is_empty()).collect();
    let at = selected.and_then(|s| grid.iter().enumerate().find_map(|(c, col)| col.iter().position(|id| *id == s).map(|r| (c, r))));
    let Some((c, r)) = at else {
        return grid.first().map(|col| col[0].to_owned());
    };
    let (c, r) = match key {
        Key::ArrowDown => (c, (r + 1).min(grid[c].len() - 1)),
        Key::ArrowUp => (c, r.saturating_sub(1)),
        Key::ArrowRight => {
            let n = (c + 1).min(grid.len() - 1);
            (n, r.min(grid[n].len() - 1))
        }
        Key::ArrowLeft => {
            let n = c.saturating_sub(1);
            (n, r.min(grid[n].len() - 1))
        }
        Key::Home => (c, 0),
        _ => (c, grid[c].len() - 1),
    };
    let id = grid[c][r];
    (Some(id) != selected).then(|| id.to_owned())
}

/// What is being dragged (the payload of the drag and drop of egui)
#[derive(Clone, Debug)]
struct Dragged {
    board: String,
    card: String,
    from: String,
    title: String,
}

/// Draws a card; the places of its links (the rectangle, the address) are added to `links`: the interaction of the card
/// covers the whole card, so the caller gives them the click
fn draw_card(ui: &mut Ui, card: &KanbanCard, selected: bool, faded: bool, o: &KanbanOptions, links: &mut Vec<(Rect, String)>) -> Rect {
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
                            ui.allocate_ui(vec2(room, 0.0), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(crate::icons::Glyph::Alert.image(ui.visuals().warn_fg_color, 12.0));
                                    ui.colored_label(ui.visuals().warn_fg_color, RichText::new(e.to_string()).small());
                                })
                            });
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
                                let hrefs = card.links.get(n).map(Vec::as_slice).unwrap_or_default();
                                match hrefs.first() {
                                    // an address: the text is underlined, in the color of the links
                                    Some(href) => {
                                        let r = ui.label(RichText::new(text).small().underline().color(ui.visuals().hyperlink_color));
                                        links.push((r.rect, href.clone()));
                                    }
                                    None => {
                                        ui.label(RichText::new(text).small());
                                    }
                                }
                            }
                        }
                        // the chips of a list cannot be underlined: a mark after them for each address
                        if chips.is_some() {
                            for href in card.links.get(n).map(Vec::as_slice).unwrap_or_default() {
                                let glyph = if href.starts_with("mailto:") {
                                    crate::icons::Glyph::Mail
                                } else if href.starts_with("tel:") {
                                    crate::icons::Glyph::Phone
                                } else {
                                    crate::icons::Glyph::External
                                };
                                let r = ui.add(glyph.image(ui.visuals().hyperlink_color, 12.0));
                                links.push((r.rect, href.clone()));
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
    let area = ScrollArea::horizontal().id_salt(("finder-kanban", &o.id)).auto_shrink([false, true]).show(ui, |ui| {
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
                                let mut links: Vec<(Rect, String)> = vec![];
                                let rect = draw_card(ui, card, state.selected.as_deref() == Some(card.id.as_str()), being_dragged, o, &mut links);
                                let sense = if o.draggable { Sense::click_and_drag() } else { Sense::click() };
                                let r = ui.interact(rect, egui::Id::unique(("finder-kanban-card", &o.id, &card.id)), sense);
                                // the card covers its links: a click on one opens it, and neither selects nor drags the card
                                let pointer = ui.input(|i| i.pointer.interact_pos());
                                let over = pointer.and_then(|p| links.iter().find(|(lr, _)| lr.contains(p)));
                                if let Some((_, href)) = over {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    if r.clicked() {
                                        finder_style::links::open_link(ui.ctx(), href);
                                    }
                                }
                                if over.is_none() && o.draggable && r.drag_started() {
                                    egui::DragAndDrop::set_payload(ui.ctx(), Dragged { board: o.id.clone(), card: card.id.clone(), from: col.key.clone(), title: card.title.clone() });
                                }
                                if over.is_none() && r.clicked() {
                                    state.selected = Some(card.id.clone());
                                    out.clicked = Some(card.id.clone());
                                }
                                if over.is_none() && r.double_clicked() {
                                    out.opened = Some(card.id.clone());
                                }
                                if state.reveal.as_deref() == Some(card.id.as_str()) {
                                    state.reveal = None;
                                    ui.scroll_to_rect(rect, None);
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
    // the keyboard, while the pointer is over the board and no field has the focus (the lanes of a view are boards of their
    // own: the one that holds the selected card, or the one under the pointer, answers)
    if dragged.is_none() && !ui.ctx().egui_wants_keyboard_input() && ui.rect_contains_pointer(area.inner_rect) {
        let mine = state.selected.as_deref().is_none_or(|s| cards.iter().any(|c| c.id == s));
        if mine {
            if let Some(id) = keyboard_target(ui, state.selected.as_deref(), columns, cards) {
                state.selected = Some(id.clone());
                state.reveal = Some(id.clone());
                out.clicked = Some(id);
                ui.ctx().request_repaint();
            }
        }
    }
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

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Default::default() }
    }

    #[test]
    fn the_arrows_home_and_end_move_the_selection() {
        let columns = vec![KanbanColumn::new("a", "A"), KanbanColumn::new("e", "Vide"), KanbanColumn::new("b", "B")];
        let card = |id: &str, col: &str| KanbanCard { id: id.into(), column: col.into(), title: id.into(), ..Default::default() };
        let cards = vec![card("x", "a"), card("y", "a"), card("z", "a"), card("u", "b"), card("v", "b")];
        let ctx = egui::Context::default();
        let mut state = KanbanState::default();
        let out = run(&ctx, &mut state, &columns, &cards, 0.0, vec![]);
        let inside = out.card_rects[0].1.center();
        let mut t = 0.0;
        let mut step = |events: Vec<egui::Event>| {
            t += 0.05;
            run(&ctx, &mut state, &columns, &cards, t, events)
        };
        // the pointer is over the board: a first key selects the first card
        step(vec![egui::Event::PointerMoved(inside)]);
        assert_eq!(step(vec![key(egui::Key::ArrowDown)]).clicked.as_deref(), Some("x"));
        assert_eq!(step(vec![key(egui::Key::ArrowDown)]).clicked.as_deref(), Some("y"));
        assert_eq!(step(vec![key(egui::Key::End)]).clicked.as_deref(), Some("z"));
        assert_eq!(step(vec![key(egui::Key::ArrowDown)]).clicked, None, "the last card stays");
        assert_eq!(step(vec![key(egui::Key::ArrowRight)]).clicked.as_deref(), Some("v"), "the next column that has cards, the same line or the last");
        assert_eq!(step(vec![key(egui::Key::ArrowUp)]).clicked.as_deref(), Some("u"));
        assert_eq!(step(vec![key(egui::Key::ArrowLeft)]).clicked.as_deref(), Some("x"));
        assert_eq!(step(vec![key(egui::Key::Home)]).clicked, None);
        // the pointer is away: the keys are left to others
        step(vec![egui::Event::PointerGone]);
        assert_eq!(step(vec![key(egui::Key::ArrowDown)]).clicked, None);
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
