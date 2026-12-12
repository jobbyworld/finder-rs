//! The editor of a list of texts as chips: each item is a chip with a cross that removes it, and a field adds one
//! (Enter). The colors are those of the theme (the weak fill and the rounding of the widgets).

use egui::{Color32, Frame, RichText, TextEdit, Ui};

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

/// The three colors of a chip, derived from the base color of the tag in HSL: the outline and the
/// dot keep the hue with a lightness kept in a range that reads on the theme, the fill is the same
/// color with an alpha (so it follows the surface behind the chip), the text is the same hue pulled
/// to a dark (light theme) or a pale (dark theme) lightness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChipColors {
    pub edge: Color32,
    pub fill: Color32,
    pub text: Color32,
}

fn to_hsl(c: Color32) -> (f32, f32, f32) {
    let (r, g, b) = (c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    if (mx - mn).abs() < f32::EPSILON {
        return (0.0, 0.0, l);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32, alpha: f32) -> Color32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(byte(r), byte(g), byte(b), (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The colors of a tag chip: a solid fill (a pale or deep shade of the tag), so that the chip reads the same over
/// any glass or image, an outline of the tag's color, and an ink that keeps at least 4.5:1 on the fill
pub fn chip_colors(color: Color32, dark: bool, hovered: bool) -> ChipColors {
    let (h, s, l) = to_hsl(color);
    let hover = if hovered { 0.04 } else { 0.0 };
    if dark {
        let edge_l = l.clamp(0.58, 0.72);
        let fill = from_hsl(h, s * 0.55, 0.20 + hover, 1.0);
        ChipColors { edge: from_hsl(h, s, edge_l, 1.0), fill, text: ink_on(fill, from_hsl(h, s * 0.8, 0.86, 1.0)) }
    } else {
        let edge_l = l.clamp(0.36, 0.50);
        let fill = from_hsl(h, s * 0.8, 0.92 - hover, 1.0);
        ChipColors { edge: from_hsl(h, s, edge_l, 1.0), fill, text: ink_on(fill, from_hsl(h, s * 0.9, 0.22, 1.0)) }
    }
}

/// `ink`, or black or white when it reads worse than 4.5:1 on `fill`
fn ink_on(fill: Color32, ink: Color32) -> Color32 {
    use finder_style::contrast::ratio;
    if ratio(ink, fill) >= 4.5 {
        return ink;
    }
    if ratio(Color32::BLACK, fill) >= ratio(Color32::WHITE, fill) { Color32::BLACK } else { Color32::WHITE }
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
                got = chips_edit(ui, egui::Id::unique("c"), &["a".into(), "b".into()], &mut buffer, "add", "remove");
            });
            output.textures_delta.clear();
            assert!(got.is_none());
        }
    }

    #[test]
    fn chip_colors_follow_the_theme() {
        let tag = Color32::from_rgb(59, 130, 246);
        let light = chip_colors(tag, false, false);
        let dark = chip_colors(tag, true, false);
        let (_, _, l_edge_light) = to_hsl(light.edge);
        let (_, _, l_edge_dark) = to_hsl(dark.edge);
        let (_, _, l_text_light) = to_hsl(light.text);
        let (_, _, l_text_dark) = to_hsl(dark.text);
        // outline: darker in the light theme, paler in the dark one
        assert!(l_edge_light <= 0.51 && l_edge_dark >= 0.57);
        // text: dark on the light theme, pale on the dark one
        assert!(l_text_light < 0.3 && l_text_dark > 0.8);
        // fill: solid, pale in the light theme and deep in the dark one, and the ink reads on it
        assert_eq!(light.fill.a(), 255);
        assert_eq!(dark.fill.a(), 255);
        assert!(to_hsl(light.fill).2 > 0.85 && to_hsl(dark.fill).2 < 0.3);
        for (c, dark) in [(light, false), (dark, true)] {
            assert!(finder_style::contrast::ratio(c.text, c.fill) >= 4.5, "dark {dark}");
        }
        for tag in [Color32::from_rgb(255, 212, 0), Color32::from_rgb(254, 0, 0), Color32::from_rgb(27, 21, 223)] {
            for dark in [false, true] {
                let c = chip_colors(tag, dark, true);
                assert!(finder_style::contrast::ratio(c.text, c.fill) >= 4.5, "{tag:?} dark {dark}");
            }
        }
        assert_ne!(chip_colors(tag, false, true).fill, light.fill);
    }

    #[test]
    fn hsl_round_trip_keeps_the_color() {
        for c in [Color32::from_rgb(239, 68, 68), Color32::from_rgb(34, 197, 94), Color32::from_rgb(120, 120, 120)] {
            let (h, s, l) = to_hsl(c);
            let back = from_hsl(h, s, l, 1.0);
            assert!((back.r() as i32 - c.r() as i32).abs() <= 1);
            assert!((back.g() as i32 - c.g() as i32).abs() <= 1);
            assert!((back.b() as i32 - c.b() as i32).abs() <= 1);
        }
    }
}
