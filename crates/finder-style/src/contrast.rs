//! The contrast of two colors as WCAG 2 measures it, and the color one sees of a translucent color over another.
//! The style sheets are checked with it (the test of `finder-shell`), and the chips pick their ink with it.

use egui::Color32;

/// The relative luminance of a color (its alpha left out), between 0 (black) and 1 (white)
pub fn luminance(c: Color32) -> f32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// The contrast ratio of two opaque colors, from 1 (the same) to 21 (black on white). WCAG asks 4.5 for a text,
/// 3 for a large text or a mark that is not text
pub fn ratio(a: Color32, b: Color32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

/// The opaque color seen of `top` (translucent) over `under` (opaque)
pub fn over(top: Color32, under: Color32) -> Color32 {
    let [r, g, b, a] = top.to_srgba_unmultiplied();
    let [ur, ug, ub, _] = under.to_srgba_unmultiplied();
    let t = a as f32 / 255.0;
    let mix = |x: u8, y: u8| (x as f32 * t + y as f32 * (1.0 - t)).round() as u8;
    Color32::from_rgb(mix(r, ur), mix(g, ug), mix(b, ub))
}

/// The worst contrast of `text` over `surface` (translucent) whatever is behind the window: over black and over white
pub fn worst_over_any(text: Color32, surface: Color32) -> f32 {
    [Color32::BLACK, Color32::WHITE]
        .into_iter()
        .map(|behind| {
            let ground = over(surface, behind);
            ratio(over(text, ground), ground)
        })
        .fold(f32::MAX, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ratios_of_wcag() {
        assert!((ratio(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        assert!((ratio(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 0.01);
        // #767676 on white is the lightest grey that passes 4.5
        assert!(ratio(Color32::from_rgb(0x76, 0x76, 0x76), Color32::WHITE) > 4.5);
        assert!(ratio(Color32::from_rgb(0x78, 0x78, 0x78), Color32::WHITE) < 4.5);
    }

    #[test]
    fn a_clear_surface_fails_and_a_floor_passes() {
        let ink = Color32::from_rgb(28, 28, 30);
        assert!(worst_over_any(ink, Color32::from_rgba_unmultiplied(250, 250, 255, 0)) < 2.0);
        assert!(worst_over_any(ink, Color32::from_rgba_unmultiplied(250, 250, 255, 153)) > 4.5);
    }
}
