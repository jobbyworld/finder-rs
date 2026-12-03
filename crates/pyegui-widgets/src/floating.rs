//! A widget that floats over the current ui, anchored to one of its corners or sides: a segmented control of the
//! modes of a note at the top right of its area, a "back to top" button, a zoom bar. It is an `egui::Area` of the
//! foreground, so it takes no room in the flow, stays where it is when the content under it scrolls, and takes the
//! pointer (clicks and the mouse wheel) only inside its own rectangle.
//!
//! The rectangle it is anchored to is the visible part of the ui that calls [`floating`]: the ui of a panel, or the
//! ui inside a scroll area (the viewport, not the whole content). Call it before the scroll area or inside it, it
//! is the same.
//!
//! The look is the one of the popups: the frame of the menus (fill token `popups.menu_fill`, the stroke and the
//! shadow of the theme). `frame: false` draws the content alone.

use egui::{Align2, InnerResponse, Order, Ui, Vec2};

/// What [`floating`] takes
#[derive(Clone, Debug)]
pub struct FloatingOptions {
    /// tells two floating widgets of one ui apart
    pub id: String,
    pub anchor: Align2,
    /// the distance from the anchor, toward the inside of the ui (`(8, 8)` at `TOP_RIGHT` is 8 left of the right
    /// edge and 8 below the top edge)
    pub offset: Vec2,
    /// the frame of a popup around the content
    pub frame: bool,
}

impl FloatingOptions {
    pub fn new(id: impl Into<String>) -> Self {
        FloatingOptions { id: id.into(), anchor: Align2::RIGHT_TOP, offset: Vec2::splat(8.0), frame: true }
    }
}

/// `top_left`, `top_center`, `top_right`, `center_left`, `center`, `center_right`, `bottom_left`, `bottom_center`,
/// `bottom_right` (`left_top`, `right_top`... are accepted too)
pub fn parse_anchor(name: &str) -> Option<Align2> {
    Some(match name {
        "top_left" | "left_top" => Align2::LEFT_TOP,
        "top_center" | "center_top" => Align2::CENTER_TOP,
        "top_right" | "right_top" => Align2::RIGHT_TOP,
        "center_left" | "left_center" => Align2::LEFT_CENTER,
        "center" | "center_center" => Align2::CENTER_CENTER,
        "center_right" | "right_center" => Align2::RIGHT_CENTER,
        "bottom_left" | "left_bottom" => Align2::LEFT_BOTTOM,
        "bottom_center" | "center_bottom" => Align2::CENTER_BOTTOM,
        "bottom_right" | "right_bottom" => Align2::RIGHT_BOTTOM,
        _ => return None,
    })
}

/// The point the area is placed at: the anchor of the rectangle, moved `offset` toward the inside
pub fn anchor_pos(rect: egui::Rect, anchor: Align2, offset: Vec2) -> egui::Pos2 {
    let sign = |a: egui::Align| match a {
        egui::Align::Min => 1.0,
        egui::Align::Center => 0.0,
        egui::Align::Max => -1.0,
    };
    anchor.pos_in_rect(&rect) + Vec2::new(offset.x * sign(anchor.x()), offset.y * sign(anchor.y()))
}

/// Draws `add_contents` floating over the visible part of `ui`, anchored as `o` says
pub fn floating<R>(ui: &mut Ui, o: &FloatingOptions, add_contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    let rect = ui.clip_rect().intersect(ui.max_rect());
    let pos = anchor_pos(rect, o.anchor, o.offset);
    let frame = o.frame.then(|| pyegui_style::popup_style::menu_frame(ui));
    let id = ui.scope_id().with(("pyegui-floating", &o.id));
    egui::Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(pos)
        .pivot(o.anchor)
        .constrain(false)
        .show(ui.ctx(), |ui| match frame {
            Some(frame) => frame.show(ui, add_contents).inner,
            None => add_contents(ui),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offset_goes_toward_the_inside() {
        let r = egui::Rect::from_min_max(egui::pos2(100.0, 50.0), egui::pos2(500.0, 350.0));
        let o = Vec2::new(8.0, 10.0);
        assert_eq!(anchor_pos(r, Align2::RIGHT_TOP, o), egui::pos2(492.0, 60.0));
        assert_eq!(anchor_pos(r, Align2::LEFT_BOTTOM, o), egui::pos2(108.0, 340.0));
        assert_eq!(anchor_pos(r, Align2::CENTER_CENTER, o), egui::pos2(300.0, 200.0));
        assert_eq!(parse_anchor("top_right"), Some(Align2::RIGHT_TOP));
        assert_eq!(parse_anchor("nope"), None);
    }

    #[test]
    fn floats_at_the_corner_and_does_not_take_room() {
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))), ..Default::default() };
        let mut area = None;
        let mut after = None;
        for _ in 0..3 {
            let mut output = ctx.run_ui(input.clone(), |ui| {
                let o = FloatingOptions::new("modes");
                let r = floating(ui, &o, |ui| ui.label("Vue Édition Source"));
                area = Some(r.response.rect);
                after = Some(ui.cursor().min);
            });
            output.textures_delta.clear();
        }
        let (area, after) = (area.unwrap(), after.unwrap());
        // the right and top edges are 8 in from the corner of the ui, and the flow did not move
        assert!((area.max.x - 592.0).abs() < 12.0 && area.min.y < 40.0 && area.min.y > 0.0, "{area:?}");
        assert_eq!(after.y, 0.0);
    }
}
