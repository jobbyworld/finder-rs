//! The panel on the right of the window: the panes that are neither folders, files nor terminals (preview, tags,
//! properties, recents, searches, index, activity...) stacked in sections that fold. The folders and the terminals
//! stay in the dock (`dock.rs`). The sections present and the width are saved with the layout; whether a section is
//! open is kept with the sections of the sidebar (`FinderApp::keep_section`).

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::app::FinderApp;
use crate::dock::{self, Pane};

/// The narrowest and the widest the panel gets (the widest is a share of the room, see [`split`])
const MIN_WIDTH: f32 = 200.0;
const DEFAULT_WIDTH: f32 = 320.0;
const DEFAULT_HEIGHT: f32 = 220.0;
/// The room of the body that stays for the dock at least
const DOCK_MIN_SHARE: f32 = 0.35;
/// The width of the handle that resizes the panel, on the gap between the dock and the panel
const HANDLE: f32 = 8.0;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SidePanel {
    /// the panes that have a section, from the top
    pub panes: Vec<Pane>,
    pub width: f32,
    /// the height of the open sections that were resized
    pub heights: Vec<(Pane, f32)>,
    /// the sections pinned: at the top of the panel and always open
    pub pinned: Vec<Pane>,
    /// the section whose title is being dragged
    #[serde(skip)]
    pub dragging: Option<Pane>,
}

impl Default for SidePanel {
    fn default() -> Self {
        SidePanel { panes: dock::SIDE.to_vec(), width: DEFAULT_WIDTH, heights: Vec::new(), pinned: Vec::new(), dragging: None }
    }
}

impl SidePanel {
    /// The height of the content of a section
    pub fn height(&self, pane: Pane) -> f32 {
        self.heights.iter().find(|(p, _)| *p == pane).map_or(DEFAULT_HEIGHT, |(_, h)| *h)
    }

    pub fn set_height(&mut self, pane: Pane, height: f32) {
        let height = height.clamp(MIN_HEIGHT, MAX_HEIGHT);
        match self.heights.iter_mut().find(|(p, _)| *p == pane) {
            Some(entry) => entry.1 = height,
            None => self.heights.push((pane, height)),
        }
    }

    pub fn is_pinned(&self, pane: Pane) -> bool {
        self.pinned.contains(&pane)
    }

    /// Pins a section (it goes under the ones pinned before) or unpins it (it goes under the pinned ones)
    pub fn toggle_pin(&mut self, pane: Pane) {
        let Some(from) = self.panes.iter().position(|p| *p == pane) else { return };
        self.panes.remove(from);
        if let Some(at) = self.pinned.iter().position(|p| *p == pane) {
            self.pinned.remove(at);
        } else {
            self.pinned.push(pane);
        }
        self.panes.insert(self.pinned.iter().filter(|p| self.panes.contains(p)).count(), pane);
    }

    /// The pinned sections first, in the order of the list
    fn sort_pinned(&mut self) {
        self.pinned.retain(|p| self.panes.contains(p));
        let pinned = self.pinned.clone();
        self.panes.sort_by_key(|p| !pinned.contains(p));
    }

    /// Moves the section of `pane` so that it is at rank `target` of the list as it was before the move
    pub fn move_to(&mut self, pane: Pane, target: usize) {
        let Some(from) = self.panes.iter().position(|p| *p == pane) else { return };
        self.panes.remove(from);
        let to = if from < target { target - 1 } else { target };
        // a pinned section stays among the pinned ones, the others under them
        let count = self.pinned.iter().filter(|p| self.panes.contains(p)).count();
        let to = if self.is_pinned(pane) { to.min(count) } else { to.max(count.min(self.panes.len())) };
        self.panes.insert(to.min(self.panes.len()), pane);
    }

    /// The panel saved, or the default one when there is none or it does not read
    pub fn restore(saved: Option<&str>) -> SidePanel {
        let Some(mut panel) = saved.and_then(|s| serde_json::from_str::<SidePanel>(s).ok()) else { return SidePanel::default() };
        let mut kept: Vec<Pane> = Vec::new();
        for pane in panel.panes.drain(..) {
            if pane.is_side() && !kept.contains(&pane) {
                kept.push(pane);
            }
        }
        panel.panes = kept;
        panel.sort_pinned();
        panel.width = if panel.width.is_finite() { panel.width.max(MIN_WIDTH) } else { DEFAULT_WIDTH };
        panel
    }

    /// The key under which the folding of a section is kept: apart from the sections of the sidebar
    pub fn key(pane: Pane) -> String {
        format!("volet:{}", pane.title())
    }

    /// A section for `pane`, at the end when it had none
    pub fn add(&mut self, pane: Pane) {
        if !self.panes.contains(&pane) {
            self.panes.push(pane);
        }
    }

    /// The menu of the panes of the panel: a check box for each, to give it a section or take it away
    pub fn menu(&mut self, ui: &mut egui::Ui) {
        for pane in dock::MENU {
            let mut on = self.panes.contains(&pane);
            if ui.checkbox(&mut on, pane.title()).changed() {
                if on {
                    self.add(pane);
                } else {
                    self.panes.retain(|p| *p != pane);
                    self.pinned.retain(|p| *p != pane);
                }
            }
        }
    }
}

/// The rectangle of the dock and the one of the panel in `area` (the body). The panel has the room of the dock
/// beyond its margin, so that both keep the same margin around them.
pub fn split(ui: &mut egui::Ui, area: egui::Rect, panel: &mut SidePanel) -> (egui::Rect, Option<egui::Rect>) {
    if panel.panes.is_empty() {
        return (area, None);
    }
    let grow = finder_shell::layout::dock_growth().unwrap_or([0.0; 4]);
    let width = panel.width.clamp(MIN_WIDTH.min(area.width() * 0.5), (area.width() * (1.0 - DOCK_MIN_SHARE)).max(MIN_WIDTH));
    let edge = area.right() - width;
    // the dock grows by `grow` itself (see `dock::show`): its right side is brought back so that it ends at the edge
    let dock = egui::Rect::from_min_max(area.min, egui::pos2(edge - grow[1], area.max.y));
    let rect = egui::Rect::from_min_max(egui::pos2(edge, area.min.y - grow[2]), egui::pos2(area.right() + grow[1], area.max.y + grow[3]));
    // the handle sits on the gap between them
    let handle = egui::Rect::from_center_size(egui::pos2(edge, area.center().y), egui::vec2(HANDLE, area.height()));
    let response = ui.interact(handle, ui.make_persistent_id("side-panel-handle"), egui::Sense::drag());
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if response.dragged() {
        panel.width = (width - response.drag_delta().x).max(MIN_WIDTH);
    }
    (dock, Some(rect))
}

/// The height of a row of title
const HEADER_H: f32 = 32.0;
/// The room between two sections
const SECTION_GAP: f32 = 8.0;
/// The height of the grip under an open section, and the least and the most a section gets
const GRIP_H: f32 = 8.0;
const MIN_HEIGHT: f32 = 60.0;
const MAX_HEIGHT: f32 = 2000.0;

/// The sections of the panel, in `ui` whose rectangle is the one given by [`split`]
pub fn show(app: &mut FinderApp, ui: &mut egui::Ui) {
    let visuals = ui.visuals().clone();
    let gap = finder_shell::layout::dock_gap().unwrap_or(0.0);
    // the sheet and its outline are the ones of a pane of the dock
    let rect = egui::Rect::from_min_max(egui::pos2(ui.max_rect().left() + gap, ui.max_rect().top()), ui.max_rect().max);
    let radius = dock::pane_radius(visuals.dark_mode);
    let (width, color) = app.outline(&visuals, false);
    ui.painter().rect_filled(rect, radius, dock::sheet(&visuals));
    ui.painter().rect_stroke(rect, radius, egui::Stroke::new(width, color), egui::StrokeKind::Inside);
    let panes = app.side.panes.clone();
    // the titles of this frame, to know where a section dragged is dropped
    let mut titles: Vec<(Pane, egui::Rect)> = Vec::new();
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect);
        egui::Frame::NONE.inner_margin(egui::Margin::same(dock::pane_margin(visuals.dark_mode))).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("side-panel").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut drawn = 0;
                for pane in panes.iter().copied() {
                    // the preview has a section only while the selection is a file it shows (a PDF, a note, a
                    // picture): else it is hidden, title included, and keeps its height for the next time
                    if pane == Pane::Preview && app.preview_target().is_none() {
                        continue;
                    }
                    let key = SidePanel::key(pane);
                    let open = app.section_open(&key);
                    // the titles are bands: only some room between two sections
                    if drawn > 0 {
                        ui.add_space(SECTION_GAP);
                    }
                    drawn += 1;
                    let (title, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), HEADER_H), egui::Sense::click_and_drag());
                    titles.push((pane, title));
                    // for a screen reader: the title of a section that folds, and whether it is open
                    let shown = app.side.is_pinned(pane) || open;
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, shown, pane.title()));
                    let dragged = app.side.dragging == Some(pane);
                    // the title is a band of its own, a little lighter when the pointer is on it
                    let band = if dragged || response.hovered() { visuals.widgets.hovered.weak_bg_fill } else { visuals.widgets.inactive.weak_bg_fill };
                    ui.painter().rect_filled(title, 5.0, band);
                    let accent = visuals.strong_text_color();
                    let icon = egui::Rect::from_center_size(egui::pos2(title.left() + 15.0, title.center().y), egui::vec2(16.0, 16.0));
                    crate::glyphs::image(pane.icon(app), 16.0, accent).paint_at(ui, icon);
                    let font = egui::FontId::new(egui::TextStyle::Body.resolve(ui.style()).size, egui::TextStyle::Body.resolve(ui.style()).family);
                    ui.painter().text(egui::pos2(title.left() + 32.0, title.center().y), egui::Align2::LEFT_CENTER, pane.title(), font, accent);
                    let pinned = app.side.is_pinned(pane);
                    // a pinned section is always open
                    let open = pinned || open;
                    let hovered = ui.rect_contains_pointer(title);
                    // at the end of the title: the pin (always for a pinned section, else when the pointer is on the title)
                    // and, for the others, the chevron
                    let slot = |n: f32| egui::Rect::from_center_size(egui::pos2(title.right() - 12.0 - 22.0 * n, title.center().y), egui::vec2(14.0, 14.0));
                    let pin = slot(if pinned { 0.0 } else { 1.0 });
                    if !pinned {
                        let glyph = if open { crate::glyphs::CHEVRON_DOWN } else { crate::glyphs::CHEVRON_RIGHT };
                        crate::glyphs::image(glyph, 12.0, visuals.weak_text_color()).paint_at(ui, slot(0.0));
                    }
                    let mut toggle_pin = false;
                    if pinned || hovered {
                        let button = ui.interact(pin.expand(4.0), ui.make_persistent_id(("side-pin", pane.title())), egui::Sense::click());
                        let tint = if pinned || button.hovered() { accent } else { visuals.weak_text_color() };
                        crate::glyphs::image(crate::glyphs::PIN, 14.0, tint).paint_at(ui, pin);
                        toggle_pin = finder_widgets::a11y::toggle(button, if pinned { "Désépingler" } else { "Épingler : en haut et toujours ouverte" }, pinned).clicked();
                    }
                    if toggle_pin {
                        app.side.toggle_pin(pane);
                    } else if response.clicked() {
                        if ui.input(|i| i.modifiers.shift) {
                            // shift + click: this section folds or opens, the others stay as they are
                            if !pinned {
                                app.keep_section(&key, !open);
                            }
                        } else if open {
                            // a click on an open section folds it
                            if !pinned {
                                app.keep_section(&key, false);
                            }
                        } else {
                            // a click on a closed section opens it and closes the others (the pinned ones stay open)
                            for other in panes.iter().copied() {
                                app.keep_section(&SidePanel::key(other), other == pane || app.side.is_pinned(other));
                            }
                        }
                    }
                    if response.drag_started() {
                        app.side.dragging = Some(pane);
                    }
                    if response.hovered() || dragged {
                        ui.ctx().set_cursor_icon(if dragged { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                    }
                    if !open {
                        continue;
                    }
                    // the content has the height of the section; the grip under it resizes it
                    let height = app.side.height(pane);
                    ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
                        ui.set_height(height);
                        if pane == Pane::Preview {
                            // the preview fits its content in the height of the section (a note scrolls by itself)
                            ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                            dock::side_content(app, ui, pane);
                        } else {
                            egui::ScrollArea::vertical().id_salt(("side-body", pane.title())).auto_shrink([false, false]).show(ui, |ui| dock::side_content(app, ui, pane));
                        }
                    });
                    let (grip, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), GRIP_H), egui::Sense::drag());
                    if response.hovered() || response.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                        ui.painter().hline(grip.center().x - 16.0..=grip.center().x + 16.0, grip.center().y, egui::Stroke::new(2.0, visuals.weak_text_color()));
                    }
                    if response.dragged() {
                        app.side.set_height(pane, height + response.drag_delta().y);
                    }
                }
                // a section dragged: a line shows where it goes, and it goes there when the button is released
                if let Some(dragged) = app.side.dragging {
                    ui.ctx().request_repaint();
                    if let Some(pointer) = ui.ctx().pointer_latest_pos() {
                        let target = titles.iter().filter(|(_, r)| r.center().y < pointer.y).count();
                        let y = match titles.get(target) {
                            Some((_, r)) => r.top(),
                            None => titles.last().map_or(rect.top(), |(_, r)| r.bottom()),
                        };
                        ui.painter().hline(rect.x_range(), y, egui::Stroke::new(2.0, visuals.selection.bg_fill));
                        if !ui.input(|i| i.pointer.any_down()) {
                            app.side.dragging = None;
                            // the rank among the sections drawn is turned into the rank of the list (the preview may be hidden)
                            let rank = titles.get(target).and_then(|(p, _)| app.side.panes.iter().position(|q| q == p)).unwrap_or(app.side.panes.len());
                            app.side.move_to(dragged, rank);
                        }
                    } else {
                        app.side.dragging = None;
                    }
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pinned_section_goes_to_the_top_and_stays_among_the_pinned_ones() {
        let mut panel = SidePanel::default();
        panel.toggle_pin(Pane::Properties);
        panel.toggle_pin(Pane::Tags);
        assert_eq!(&panel.panes[..2], &[Pane::Properties, Pane::Tags]);
        // dragged to the bottom, a pinned section stays under the pinned ones only
        panel.move_to(Pane::Properties, panel.panes.len());
        assert_eq!(&panel.panes[..2], &[Pane::Tags, Pane::Properties]);
        // an unpinned section dragged to the top goes under the pinned ones
        panel.move_to(Pane::Actions, 0);
        assert_eq!(panel.panes[2], Pane::Actions);
        panel.toggle_pin(Pane::Tags);
        assert_eq!(panel.panes[0], Pane::Properties);
        assert_eq!(panel.panes[1], Pane::Tags);
        assert!(!panel.is_pinned(Pane::Tags));
    }
}
