//! The look of tabs, and a tab view. The values that give the look of a tab (the fills, the outlines, the title
//! colors, the spacing) are tokens kept for each theme and for each style of tab (classic, joined to its pane,
//! or pill, a capsule in the bar). The dock, the `TabView` and the style sheet read the
//! same tokens: a token given once is the look of every tab of the app, and an option given to a dock or a
//! tab view still wins over it.
//!
//! The order of lookup is: the option of the call, then the token of the theme, then the class of the ui
//! ([`crate::tab_style`]), then the default. [`crate::tab_style::TabStyle`] computes the style of one tab in one state.

use std::sync::RwLock;

use egui::{Color32, CornerRadius, Rect, Sense, Stroke, TextStyle, Ui, Vec2};

use crate::dock_draw::{pane_outline, tab_foot, tab_outline};
use crate::tab_style::{TabArgs, TabState, TabStyle};

/// What gives the look of the tabs of one style in one theme; nothing set means the default.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct TabSet {
    /// background of the bar the tabs are in
    pub bar_fill: Option<Color32>,
    pub active_fill: Option<Color32>,
    pub inactive_fill: Option<Color32>,
    pub hovered_fill: Option<Color32>,
    /// color of the title of the active tab and of the others
    pub active_text: Option<Color32>,
    pub inactive_text: Option<Color32>,
    pub active_stroke: Option<Stroke>,
    pub inactive_stroke: Option<Stroke>,
    /// space between two tabs
    pub spacing: Option<f32>,
    /// space between the side of a tab and its title
    pub title_spacing: Option<f32>,
    pub bar_height: Option<f32>,
    /// how the outline of a tab meets its pane: see [`TabOutline`]
    pub outline: Option<TabOutline>,
    /// radius of the top corners of a tab
    pub radius: Option<f32>,
    /// radius of the concave feet that join an active tab to its pane (`Joined`); none: from the radius
    pub foot: Option<f32>,
    /// space between the top of the bar and the top of the tabs
    pub top_gap: Option<f32>,
    /// size of the icon before the title
    pub icon_size: Option<f32>,
    /// font size of the title
    pub font_size: Option<f32>,
    /// the cross of a closable tab when the mouse is not on it
    pub close_stroke: Option<Stroke>,
    /// fill of the scroll arrows of a bar too narrow for its tabs, under the mouse and pressed
    pub arrow_hovered_fill: Option<Color32>,
    pub arrow_active_fill: Option<Color32>,
}

/// How the outline of a tab meets the outline of its pane
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TabOutline {
    /// two open lines that meet at the bottom of the bar, the sides of the tab going straight down (the first look of the dock)
    #[default]
    Separate,
    /// one line around the active tab and its pane, joined by concave feet, the corners smoothed over a pixel
    /// (the dock of finder-rs)
    Joined,
}

impl TabOutline {
    /// "separate" or "joined"
    pub fn parse(name: &str) -> Option<TabOutline> {
        match name {
            "separate" => Some(TabOutline::Separate),
            "joined" => Some(TabOutline::Joined),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TabOutline::Separate => "separate",
            TabOutline::Joined => "joined",
        }
    }
}

/// `[theme][style]`: theme 0 is light, 1 dark; style 0 is classic, 1 pill
static TOKENS: RwLock<[[TabSet; 2]; 2]> = RwLock::new([[TabSet::none(); 2]; 2]);

impl TabSet {
    const fn none() -> TabSet {
        TabSet {
            bar_fill: None,
            active_fill: None,
            inactive_fill: None,
            hovered_fill: None,
            active_text: None,
            inactive_text: None,
            active_stroke: None,
            inactive_stroke: None,
            spacing: None,
            title_spacing: None,
            bar_height: None,
            outline: None,
            radius: None,
            foot: None,
            top_gap: None,
            icon_size: None,
            font_size: None,
            close_stroke: None,
            arrow_hovered_fill: None,
            arrow_active_fill: None,
        }
    }

    /// This set, the fields it does not give taken from `fallback`
    pub fn or(self, fallback: TabSet) -> TabSet {
        TabSet {
            bar_fill: self.bar_fill.or(fallback.bar_fill),
            active_fill: self.active_fill.or(fallback.active_fill),
            inactive_fill: self.inactive_fill.or(fallback.inactive_fill),
            hovered_fill: self.hovered_fill.or(fallback.hovered_fill),
            active_text: self.active_text.or(fallback.active_text),
            inactive_text: self.inactive_text.or(fallback.inactive_text),
            active_stroke: self.active_stroke.or(fallback.active_stroke),
            inactive_stroke: self.inactive_stroke.or(fallback.inactive_stroke),
            spacing: self.spacing.or(fallback.spacing),
            title_spacing: self.title_spacing.or(fallback.title_spacing),
            bar_height: self.bar_height.or(fallback.bar_height),
            outline: self.outline.or(fallback.outline),
            radius: self.radius.or(fallback.radius),
            foot: self.foot.or(fallback.foot),
            top_gap: self.top_gap.or(fallback.top_gap),
            icon_size: self.icon_size.or(fallback.icon_size),
            font_size: self.font_size.or(fallback.font_size),
            close_stroke: self.close_stroke.or(fallback.close_stroke),
            arrow_hovered_fill: self.arrow_hovered_fill.or(fallback.arrow_hovered_fill),
            arrow_active_fill: self.arrow_active_fill.or(fallback.arrow_active_fill),
        }
    }
}

fn index(dark: bool, pill: bool) -> (usize, usize) {
    (usize::from(dark), usize::from(pill))
}

/// The tokens given for a theme and a style of tab (nothing set where none was given)
pub fn tokens(dark: bool, pill: bool) -> TabSet {
    let (t, s) = index(dark, pill);
    TOKENS.read().unwrap_or_else(|e| e.into_inner())[t][s]
}

/// Changes the tokens of a theme and a style of tab
pub fn update_tokens(dark: bool, pill: bool, change: impl FnOnce(&mut TabSet)) {
    let (t, s) = index(dark, pill);
    let mut all = TOKENS.write().unwrap_or_else(|e| e.into_inner());
    change(&mut all[t][s]);
}

/// Forgets every token
pub fn reset_tokens() {
    *TOKENS.write().unwrap_or_else(|e| e.into_inner()) = [[TabSet::none(); 2]; 2];
}

/// What the user did in a tab view during the frame
#[derive(Default, Clone, Debug, PartialEq)]
pub struct TabEvents {
    /// a tab was clicked (the index of the tab)
    pub selected: Option<usize>,
    /// the cross of a tab was clicked, or the middle button on a closable tab
    pub closed: Option<usize>,
    /// the "+" button was clicked
    pub added: bool,
    /// a tab was dragged to another place and dropped (`TabViewOptions::reorderable`): its index, and the index it has
    /// once moved (the other tabs shift)
    pub moved: Option<(usize, usize)>,
    /// a tab was renamed in place (`TabViewOptions::renamable`): its index and the new title, trimmed, not empty and
    /// not the old one
    pub renamed: Option<(usize, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct TabViewOptions {
    pub closable: bool,
    /// show a "+" after the last tab
    pub add_button: bool,
    /// the tabs can be dragged to another place (told in `TabEvents::moved`, the caller reorders its titles)
    pub reorderable: bool,
    /// a double click on a tab edits its title in the tab: Enter or a click elsewhere keeps it, Escape gives it up (told
    /// in `TabEvents::renamed`, the caller changes its titles)
    pub renamable: bool,
    /// the options of the call, that win over the tokens
    pub given: TabSet,
    /// space inside the pane around the content
    pub margin: f32,
}

/// Draws a bar of tabs and, under it, the pane with the content of the active tab. `active` is the index of the
/// active tab. Returns what was done; the caller changes `active`, adds or removes titles. The classes of `ui`
/// ([`crate::tab_style`]) choose the style: pill tabs (`PILL`), the outline.
pub fn tab_view(ui: &mut Ui, titles: &[String], active: usize, opts: &TabViewOptions, content: impl FnOnce(&mut Ui)) -> TabEvents {
    // the style of a tab in each of its three states: only the colors and the outline of the tab differ
    let (idle, hover, selected) = {
        let args = TabArgs::in_ui(ui).given(opts.given);
        let of = |state| TabStyle::resolve(&args.clone().state(state));
        (of(TabState::default()), of(TabState { hovered: true, ..Default::default() }), of(TabState { active: true, ..Default::default() }))
    };
    let pill = idle.pill;
    let mut events = TabEvents::default();
    let width = ui.available_width();
    let (bar, _) = ui.allocate_exact_size(Vec2::new(width, idle.bar_height), Sense::hover());
    let painter = ui.painter().clone();
    if idle.bar_fill.a() > 0 {
        painter.rect_filled(bar, 0.0, idle.bar_fill);
    }
    let mut font = TextStyle::Button.resolve(ui.style());
    if let Some(size) = idle.font_size {
        font.size = size;
    }
    let radius = if pill { 0 } else { ui.visuals().widgets.inactive.corner_radius.nw };
    let x_margin = if pill { idle.title_spacing } else { idle.title_spacing.max(f32::from(radius) * 0.6) + selected.stroke.width };
    let cross = 14.0;
    let mut x = bar.left();
    let mut active_rect = None;
    let mut rects: Vec<Rect> = Vec::with_capacity(titles.len());
    let drag_id = ui.auto_id_with("tab-drag");
    // the tab whose title is being typed: (its index, the text typed, the field has had the focus)
    let rename_id = ui.auto_id_with("tab-rename");
    let mut renaming: Option<(usize, String, bool)> = if opts.renamable { ui.data(|d| d.get_temp(rename_id)) } else { None };
    if renaming.as_ref().is_some_and(|r| r.0 >= titles.len()) {
        renaming = None;
    }
    // a rename started or ended in the loop, applied after it (the field borrows `renaming` while it is drawn)
    let mut start_rename: Option<usize> = None;
    let mut end_rename = false;
    for (i, title) in titles.iter().enumerate() {
        let is_active = i == active;
        let style = |hovered: bool| if is_active { &selected } else if hovered { &hover } else { &idle };
        let color = style(false).text;
        let editing = renaming.as_mut().filter(|r| r.0 == i);
        let shown = editing.as_ref().map_or(title.as_str(), |r| r.1.as_str());
        let galley = painter.layout_no_wrap(shown.to_owned(), font.clone(), color);
        // the field being typed in keeps room for the cursor and for a short title
        let text_w = if editing.is_some() { galley.size().x.max(40.0) + 6.0 } else { galley.size().x };
        let w = text_w + 2.0 * x_margin + if opts.closable { 4.0 + cross } else { 0.0 };
        let tab = Rect::from_min_size(egui::pos2(x, bar.top()), Vec2::new(w, bar.height()));
        x += w + idle.spacing;
        rects.push(tab);
        let sense = if editing.is_some() { Sense::hover() } else if opts.reorderable { Sense::click_and_drag() } else { Sense::click() };
        let response = ui.interact(tab, ui.auto_id_with(("tab", i)), sense);
        if opts.renamable && editing.is_none() && response.double_clicked() {
            start_rename = Some(i);
            ui.data_mut(|d| d.remove::<usize>(drag_id));
            ui.ctx().request_repaint();
        }
        if opts.reorderable && editing.is_none() && response.drag_started() {
            ui.data_mut(|d| d.insert_temp(drag_id, i));
        }
        let hovered = response.hovered();
        let (fill, stroke) = (style(hovered).fill, style(hovered).stroke);
        if pill {
            let pill = tab.shrink2(Vec2::new(0.0, 3.0));
            let r = (pill.height() / 2.0).min(255.0) as u8;
            painter.rect(pill, CornerRadius::same(r), fill, stroke, egui::StrokeKind::Inside);
        } else {
            let r = f32::from(radius).min(tab.width() / 2.0).min(tab.height() / 2.0).floor() as u8;
            painter.rect_filled(tab, CornerRadius { nw: r, ne: r, sw: 0, se: 0 }, fill);
            if stroke.width > 0.0 {
                // the active tab joins its pane (the outline of the pane goes around it): only the others have one here
                if !is_active {
                    painter.add(egui::Shape::line(tab_outline(tab.shrink(stroke.width / 2.0), (f32::from(r) - stroke.width / 2.0).max(0.0), 0.0), stroke));
                }
            }
            if is_active {
                active_rect = Some((tab, r));
            }
        }
        let text_pos = egui::Align2::LEFT_CENTER.align_size_within_rect(galley.size(), tab.shrink(x_margin)).min;
        if let Some((_, text, focused)) = editing {
            let field = Rect::from_min_size(egui::pos2(text_pos.x, text_pos.y - 1.0), Vec2::new(text_w, galley.size().y + 2.0));
            let edit = ui.put(field, egui::TextEdit::singleline(text).font(font.clone()).text_color(color).frame(egui::Frame::NONE).margin(Vec2::ZERO).desired_width(text_w).id(ui.auto_id_with(("tab-title", i))));
            if !*focused {
                // the focus and the whole title selected, once the field has a state to hold the selection
                edit.request_focus();
                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), edit.id) {
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
                    st.store(ui.ctx(), edit.id);
                    *focused = true;
                }
                ui.ctx().request_repaint();
            } else if edit.lost_focus() || !edit.has_focus() {
                let name = text.trim();
                if !ui.input(|inp| inp.key_pressed(egui::Key::Escape)) && !name.is_empty() && name != title {
                    events.renamed = Some((i, name.to_owned()));
                }
                end_rename = true;
            }
        } else {
            painter.galley(text_pos, galley, color);
        }
        if opts.closable {
            let c = egui::Align2::RIGHT_CENTER.align_size_within_rect(Vec2::splat(cross), tab.shrink(x_margin));
            let hit = crate::a11y::name(ui.interact(c, ui.auto_id_with(("close", i)), Sense::click()), &format!("Fermer l'onglet {}", titles.get(i).map_or("", |t| t.as_str())));
            let ink = if hit.hovered() { ui.visuals().widgets.hovered.fg_stroke } else { Stroke::new(1.0, color) };
            let mark = c.shrink(4.0);
            painter.line_segment([mark.left_top(), mark.right_bottom()], ink);
            painter.line_segment([mark.right_top(), mark.left_bottom()], ink);
            if hit.clicked() || response.clicked_by(egui::PointerButton::Middle) {
                events.closed = Some(i);
                continue;
            }
        }
        if response.clicked() && !is_active {
            events.selected = Some(i);
        }
    }
    // a tab dragged: a mark where it would go, and the move when the button is let go
    if opts.reorderable {
        if let Some(from) = ui.data(|d| d.get_temp::<usize>(drag_id)) {
            let pointer = ui.input(|i| i.pointer.interact_pos());
            if let (Some(p), true) = (pointer, !rects.is_empty()) {
                let slot = rects.iter().filter(|r| r.center().x < p.x).count();
                if ui.input(|i| i.pointer.any_down()) {
                    let at = if slot == 0 { rects[0].left() } else { rects[slot - 1].right() + idle.spacing / 2.0 };
                    painter.line_segment([egui::pos2(at, bar.top() + 3.0), egui::pos2(at, bar.bottom() - 3.0)], Stroke::new(2.0, ui.visuals().selection.stroke.color));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    ui.ctx().request_repaint();
                } else {
                    ui.data_mut(|d| d.remove::<usize>(drag_id));
                    let to = if slot > from { slot - 1 } else { slot };
                    if to != from {
                        events.moved = Some((from, to));
                    }
                }
            } else {
                ui.data_mut(|d| d.remove::<usize>(drag_id));
            }
        }
    }
    if end_rename {
        renaming = None;
    }
    if let Some(i) = start_rename {
        renaming = Some((i, titles[i].clone(), false));
    }
    if opts.renamable {
        ui.data_mut(|d| match &renaming {
            Some(r) => { d.insert_temp(rename_id, r.clone()); }
            None => d.remove::<(usize, String, bool)>(rename_id),
        });
    }
    if opts.add_button {
        let size = idle.bar_height - 6.0;
        let rect = Rect::from_min_size(egui::pos2(x + 2.0, bar.top() + 3.0), Vec2::splat(size));
        let response = crate::a11y::name(ui.interact(rect, ui.auto_id_with("add"), Sense::click()), "Nouvel onglet");
        if response.hovered() {
            painter.rect_filled(rect, CornerRadius::same((size / 2.0) as u8), hover.fill);
        }
        let c = rect.center();
        let ink = Stroke::new(1.0, idle.text);
        painter.line_segment([c - Vec2::new(4.0, 0.0), c + Vec2::new(4.0, 0.0)], ink);
        painter.line_segment([c - Vec2::new(0.0, 4.0), c + Vec2::new(0.0, 4.0)], ink);
        events.added = response.clicked();
    }

    // the pane under the bar, with the content of the active tab
    let inner_width = (width - 2.0 * opts.margin).max(0.0);
    let inner = egui::Frame::new().inner_margin(opts.margin).show(ui, |ui| {
        ui.set_min_width(inner_width);
        content(ui);
    });
    let area = inner.response.rect;
    if !pill {
        let rr = f32::from(radius).max(4.0);
        let tab = active_rect.filter(|(t, _)| t.min.x >= area.left() && t.max.x <= area.right()).map(|(t, r)| (t, r));
        let stroke = selected.stroke;
        if stroke.width > 0.0 {
            // the outline runs half its width inside the area
            let pts = pane_outline(area.shrink(stroke.width / 2.0), tab.map(|(t, r)| (Rect::from_min_max(egui::pos2(t.min.x, area.top() - t.height()), egui::pos2(t.max.x, area.top())), r)), true, rr);
            let _ = tab_foot; // the feet of the tabs are given by the outline of the pane
            ui.painter().add(egui::Shape::closed_line(pts, stroke));
        }
    } else if selected.stroke.width > 0.0 {
        ui.painter().rect_stroke(area, CornerRadius::same(radius), selected.stroke, egui::StrokeKind::Inside);
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the tokens are global: the tests that change them run one after the other
    use finder_style::TOKENS_TEST_LOCK as ONE_AT_A_TIME;

    fn run(ctx: &egui::Context, opts: &TabViewOptions, time: f64, events: Vec<egui::Event>) -> TabEvents {
        let mut out = TabEvents::default();
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(600.0, 300.0))), events, time: Some(time), ..Default::default() };
        let titles: Vec<String> = ["Un", "Deux", "Trois"].iter().map(|s| s.to_string()).collect();
        let mut o = ctx.run_ui(raw, |ui| out = tab_view(ui, &titles, 0, opts, |_| {}));
        o.textures_delta.clear();
        out
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    #[test]
    fn a_tab_dragged_to_another_place_is_told_once_and_only_when_asked() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        reset_tokens();
        for reorderable in [true, false] {
            let opts = TabViewOptions { reorderable, ..Default::default() };
            let ctx = egui::Context::default();
            // the bar is at the top: the first tab near the left, the last one near the middle of the width
            let (first, far) = (egui::pos2(20.0, 12.0), egui::pos2(300.0, 12.0));
            let mut t = 0.0;
            let mut step = |events: Vec<egui::Event>| {
                t += 0.05;
                run(&ctx, &opts, t, events)
            };
            step(vec![]);
            step(vec![egui::Event::PointerMoved(first), button(first, true)]);
            let mut moved = None;
            for k in 1..=10 {
                moved = moved.or(step(vec![egui::Event::PointerMoved(first + (far - first) * (k as f32 / 10.0))]).moved);
            }
            assert!(moved.is_none(), "nothing is moved before the button is let go");
            let out = step(vec![button(far, false)]);
            assert_eq!(out.moved, reorderable.then_some((0, 2)), "reorderable: {reorderable}");
            assert!(step(vec![]).moved.is_none(), "told once");
        }
    }

    #[test]
    fn a_double_click_renames_a_tab_in_place() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        reset_tokens();
        let key = |key, pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        for (renamable, cancel) in [(true, false), (true, true), (false, false)] {
            let opts = TabViewOptions { renamable, reorderable: true, ..Default::default() };
            let ctx = egui::Context::default();
            let second = egui::pos2(70.0, 12.0);
            let mut t = 0.0;
            let mut step = |events: Vec<egui::Event>| {
                t += 0.05;
                run(&ctx, &opts, t, events)
            };
            step(vec![]);
            let mut renamed = None;
            for _ in 0..2 {
                renamed = renamed.or(step(vec![egui::Event::PointerMoved(second), button(second, true)]).renamed);
                renamed = renamed.or(step(vec![button(second, false)]).renamed);
            }
            for _ in 0..3 {
                renamed = renamed.or(step(vec![]).renamed);
            }
            // the title is selected: what is typed replaces it
            renamed = renamed.or(step(vec![egui::Event::Text("Quatre".into())]).renamed);
            let end = if cancel { egui::Key::Escape } else { egui::Key::Enter };
            renamed = renamed.or(step(vec![key(end, true), key(end, false)]).renamed);
            renamed = renamed.or(step(vec![]).renamed);
            let want = (renamable && !cancel).then(|| (1, "Quatre".to_owned()));
            assert_eq!(renamed, want, "renamable: {renamable}, cancel: {cancel}");
        }
    }

    #[test]
    fn tokens_are_per_theme_and_style() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        reset_tokens();
        update_tokens(true, false, |t| t.spacing = Some(9.0));
        assert_eq!(tokens(true, false).spacing, Some(9.0));
        assert_eq!(tokens(false, false).spacing, None);
        assert_eq!(tokens(true, true).spacing, None);
        reset_tokens();
    }
}
