//! The editor of a list of texts as chips: each item is a chip with a cross that removes it, and a field adds one
//! (Enter). The colors are those of the theme (the weak fill and the rounding of the widgets).

use egui::{Frame, RichText, TextEdit, Ui};

/// Draws the items as chips and the field to add one. `buffer` is the text being typed (keep it between frames).
/// Returns the new list when the person removed an item (the cross) or added one (Enter), else None: the list is
/// never given back for a frame in which nothing was done.
pub fn chips_edit(ui: &mut Ui, id: egui::Id, items: &[String], buffer: &mut String, hint: &str, remove_tip: &str) -> Option<Vec<String>> {
    let mut result = None;
    ui.horizontal_wrapped(|ui| {
        for (n, item) in items.iter().enumerate() {
            let fill = ui.visuals().widgets.inactive.weak_bg_fill;
            let radius = ui.visuals().widgets.inactive.corner_radius;
            Frame::new().fill(fill).corner_radius(radius).inner_margin(egui::Margin::symmetric(6, 2)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(item);
                    if ui.add(egui::Button::new(RichText::new("×").color(ui.visuals().weak_text_color())).frame(false).small()).on_hover_text(remove_tip).clicked() {
                        let mut v = items.to_vec();
                        v.remove(n);
                        result = Some(v);
                    }
                });
            });
        }
        let field = ui.add(TextEdit::singleline(buffer).id(id.with("add")).hint_text(hint).desired_width(120.0));
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let text = buffer.trim().to_owned();
            if !text.is_empty() && !items.contains(&text) {
                let mut v = items.to_vec();
                v.push(text);
                result = Some(v);
            }
            buffer.clear();
            field.request_focus();
        }
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_returned_while_nothing_is_done() {
        let ctx = egui::Context::default();
        let mut buffer = String::new();
        for n in 0..3 {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0))), time: Some(n as f64 * 0.1), ..Default::default() };
            let mut got = Some(vec![]);
            let mut output = ctx.run_ui(input, |ui| {
                got = chips_edit(ui, egui::Id::new("c"), &["a".into(), "b".into()], &mut buffer, "add", "remove");
            });
            output.textures_delta.clear();
            assert!(got.is_none());
        }
    }
}
