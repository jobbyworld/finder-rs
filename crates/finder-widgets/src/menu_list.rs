//! The pieces of the menus of the bars (the bar of a `.vues`, the bar of the file views): a list of choices that opens
//! inside its menu (`MenuCombo`), a search field, the height of a list, a switch.

use egui::{pos2, vec2, Color32, Sense, Stroke, StrokeKind, TextEdit, Ui};

/// The height of the lists of properties of the menus, before they scroll
pub const LIST_HEIGHT: f32 = 520.0;

/// The height of a list in a menu: as tall as `LIST_HEIGHT`, but never more than what is left of the window under
/// the place where the list starts (a taller popup is moved up and covers its button)
pub fn list_height(ui: &Ui) -> f32 {
    (ui.ctx().content_rect().bottom() - ui.next_widget_position().y - 24.0).clamp(140.0, LIST_HEIGHT)
}

/// The width of the lists of choices of the menus: the one of the settings of the columns
pub const LIST_WIDTH: f32 = 260.0;

/// A search field kept by its `id` (the text lives in the memory of egui, so it is still there at the next frame);
/// returns what is typed, in lower case. Drawn as in the settings of the columns: the magnifier, then a framed field,
/// with the look of the fields of the app (a menu draws its widgets flat, and a flat field is lost on a white menu)
pub fn search_box(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, hint: &str) -> String {
    let id = ui.make_persistent_id(("finder-search", id));
    let mut text: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    // a finite width: in a popup the room left is the whole screen, and the menu would grow to it
    let width = ui.available_width().clamp(120.0, LIST_WIDTH);
    let widgets = ui.ctx().global_style().visuals.widgets.clone();
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.style_mut().visuals.widgets = widgets;
        ui.add(crate::icons::Glyph::Search.image(ui.visuals().weak_text_color(), 14.0));
        ui.add(TextEdit::singleline(&mut text).hint_text(hint).desired_width((width - 24.0).max(80.0)));
    });
    ui.add_space(2.0);
    ui.data_mut(|d| d.insert_temp(id, text.clone()));
    text.trim().to_lowercase()
}

/// Whether a property (its title or its id) answers the search typed in a [`search_box`]
pub fn matches_search(query: &str, title: &str, id: &str) -> bool {
    query.is_empty() || title.to_lowercase().contains(query) || id.to_lowercase().contains(query)
}

/// A choice of a [`sectioned_list`]: its key, its title and its section (a group of properties; empty: the first one)
pub struct PickItem<'a> {
    pub key: &'a str,
    pub title: &'a str,
    pub section: &'a str,
}

/// The sections of the items: the empty one first, then the others in the order of their first item
fn sections_of<'a>(items: &[PickItem<'a>]) -> Vec<&'a str> {
    let mut sections: Vec<&str> = vec![];
    for item in items {
        if !sections.contains(&item.section) {
            sections.push(item.section);
        }
    }
    sections.sort_by_key(|s| !s.is_empty());
    sections
}

/// The choices of a menu under the titles of their sections, drawn as the settings of the columns (without their
/// grip, eye and pin): the items that answer `query` (the title, the key or the section contain it; see
/// [`search_box`]), a title over each section when there are several (`first` names the empty section) with a chevron
/// that folds it and the count of its items, the one `selected` lit; the key of the item clicked
pub fn sectioned_list(ui: &mut Ui, query: &str, items: &[PickItem], first: &str, selected: Option<&str>) -> Option<String> {
    let mut picked = None;
    let sections = sections_of(items);
    let titled = sections.len() > 1;
    let mut any = false;
    let width = ui.available_width().min(LIST_WIDTH);
    let ink = ui.visuals().text_color();
    let weak = ink.gamma_multiply(0.45);
    let hover = ui.visuals().widgets.hovered.weak_bg_fill;
    let lit = ui.visuals().selection.bg_fill.gamma_multiply(0.35);
    let radius = finder_style::style::fit_radius(ui.visuals(), 5.0);
    let folds = ui.make_persistent_id(("finder-pick-folded", first));
    let mut folded: Vec<String> = ui.data_mut(|d| d.get_temp(folds)).unwrap_or_default();
    ui.spacing_mut().item_spacing.y = 0.0;
    for section in sections {
        let rows: Vec<&PickItem> = items.iter().filter(|i| i.section == section && (matches_search(query, i.title, i.key) || matches_search(query, section, ""))).collect();
        if rows.is_empty() {
            continue;
        }
        any = true;
        let is_folded = query.is_empty() && folded.iter().any(|f| f == section);
        if titled {
            let (row, response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(row, radius, hover);
            }
            let glyph = if is_folded { crate::icons::Glyph::ChevronRight } else { crate::icons::Glyph::ChevronDown };
            glyph.image(weak, 10.0).paint_at(ui, egui::Rect::from_center_size(pos2(row.left() + 11.0, row.center().y), vec2(10.0, 10.0)));
            let name = if section.is_empty() { first } else { section };
            ui.painter().text(pos2(row.left() + 24.0, row.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(finder_style::scale::text::M), weak);
            ui.painter().text(pos2(row.right() - 8.0, row.center().y), egui::Align2::RIGHT_CENTER, rows.len().to_string(), egui::FontId::proportional(finder_style::scale::text::S), weak);
            if response.on_hover_text(if is_folded { "Déplier" } else { "Replier" }).clicked() && query.is_empty() {
                if is_folded {
                    folded.retain(|f| f != section);
                } else {
                    folded.push(section.to_owned());
                }
            }
        }
        if is_folded {
            continue;
        }
        for item in rows {
            let (row, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
            let is_selected = selected == Some(item.key);
            if is_selected {
                ui.painter().rect_filled(row, radius, lit);
            } else if response.hovered() {
                ui.painter().rect_filled(row, radius, hover);
            }
            let text = egui::Rect::from_min_max(pos2(row.left() + 24.0, row.top()), pos2(row.right() - 8.0, row.bottom()));
            let galley = ui.painter().layout_no_wrap(item.title.to_owned(), egui::FontId::proportional(finder_style::scale::text::M), ink);
            let cut = galley.size().x > text.width();
            ui.painter().with_clip_rect(text).galley(pos2(text.left(), row.center().y - galley.size().y / 2.0), galley, ink);
            let response = if cut { response.on_hover_text(item.title) } else { response };
            if response.clicked() {
                picked = Some(item.key.to_owned());
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(folds, folded));
    if !any {
        ui.weak("Aucun résultat");
    }
    picked
}

/// A list of choices for the content of a menu. egui's `ComboBox` opens its list in a layer of its own, and for the menu
/// around it a click on a choice is a click elsewhere: the menu closes. This one opens its list in the menu itself, under
/// its button (one list at a time), keeps it open while its search field is used and closes it when a choice is clicked;
/// the calls are the ones of `ComboBox`.
pub struct MenuCombo {
    id: egui::Id,
    text: String,
    width: f32,
}

impl MenuCombo {
    pub fn new(id: impl std::hash::Hash + std::fmt::Debug) -> Self {
        MenuCombo { id: egui::Id::unique(id), text: String::new(), width: 200.0 }
    }

    pub fn selected_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn show_ui(self, ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
        let width = self.width;
        // a sub menu of the menu: its list is a child of the menu, so a click in it keeps the menu open
        let button = egui::Button::new(self.text).min_size(egui::vec2(width, 0.0)).right_text(egui::containers::menu::SubMenuButton::arrow_atom(None));
        let config = finder_style::style::menu_config().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        use egui::containers::menu::MenuState;
        let parent = MenuState::from_ui(ui, |_, stack| stack.unique_id);
        // the list is closed one frame after the click: closed in the frame of the click, the menu would take it for a
        // click outside and close too
        let flag = parent.with(("finder-combo-choice", self.id));
        if ui.data_mut(|d| d.remove_temp::<bool>(flag)).is_some() {
            MenuState::from_id(ui.ctx(), parent, |state| state.open_item = None);
        }
        egui::containers::menu::SubMenuButton::from_button(button).config(config).ui(ui, |ui| {
            // as wide as the list of the settings of the columns, whatever the width of its button: a list in a popup
            // would take the width of the screen
            let list = LIST_WIDTH;
            ui.set_min_width(list);
            ui.set_max_width(list);
            content(ui);
            // a click on a choice closes the list, not the menu (`ui.close()` would close both); a click in the search
            // field keeps it open
            if ui.input(|i| i.pointer.any_click()) && ui.rect_contains_pointer(ui.min_rect()) && !ui.ctx().text_edit_focused() {
                ui.data_mut(|d| d.insert_temp(flag, true));
                ui.ctx().request_repaint();
            }
        });
    }
}

/// A switch (the one of the lists of fields and of the chips); `label` is its name for the screen readers
pub fn toggle(ui: &mut Ui, on: &mut bool) -> egui::Response {
    toggle_named(ui, on, "")
}

pub fn toggle_named(ui: &mut Ui, on: &mut bool, label: &str) -> egui::Response {
    let h = (ui.spacing().interact_size.y * 0.62).round();
    let (rect, mut resp) = ui.allocate_exact_size(vec2(h * 1.75, h), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let state = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, state, label));
    if ui.is_rect_visible(rect) {
        let how = ui.ctx().animate_bool_responsive(resp.id, *on);
        let v = ui.visuals();
        let fill = if *on { v.selection.bg_fill } else { v.widgets.inactive.bg_fill };
        let r = rect.height() / 2.0;
        ui.painter().rect(rect, r, fill, Stroke::new(1.0, if *on { v.selection.bg_fill } else { v.widgets.noninteractive.bg_stroke.color }), StrokeKind::Inside);
        let x = egui::lerp((rect.left() + r)..=(rect.right() - r), how);
        ui.painter().circle_filled(pos2(x, rect.center().y), r - 2.0, if *on || v.dark_mode { Color32::WHITE } else { Color32::from_gray(250) });
    }
    resp
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_empty_section_comes_first_then_the_order_of_the_first_item() {
        let items = [
            PickItem { key: "a", title: "A", section: "Livres" },
            PickItem { key: "b", title: "B", section: "" },
            PickItem { key: "c", title: "C", section: "Divers" },
            PickItem { key: "d", title: "D", section: "Livres" },
        ];
        assert_eq!(sections_of(&items), vec!["", "Livres", "Divers"]);
    }
}
