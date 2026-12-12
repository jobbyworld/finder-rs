//! Buttons by role, so that a dialog says by its look which button acts, which one only leaves and which one
//! destroys: [`Role::Primary`] (the accent filled, one per dialog), [`Role::Secondary`] (the button of the theme),
//! [`Role::Danger`] (a deletion that cannot be undone), [`Role::Icon`] (no frame until the pointer is on it) and
//! [`Role::Toggle`] (the selected look while it is on). The colors are those of the theme: the accent and its ink
//! are `selection.bg_fill` and `selection.stroke`, the danger is `error_fg_color`.

use egui::{Button, Color32, Response, RichText, Ui, Widget, WidgetText};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Primary,
    Secondary,
    Danger,
    Icon,
    Toggle(bool),
}

/// A button of a role: add it with `ui.add(button(Role::Primary, "Créer"))`
pub fn button<'a>(role: Role, text: impl Into<WidgetText>) -> RoleButton<'a> {
    RoleButton { role, text: text.into(), min: egui::Vec2::ZERO, _life: std::marker::PhantomData }
}

pub struct RoleButton<'a> {
    role: Role,
    text: WidgetText,
    min: egui::Vec2,
    _life: std::marker::PhantomData<&'a ()>,
}

impl RoleButton<'_> {
    pub fn min_size(mut self, min: egui::Vec2) -> Self {
        self.min = min;
        self
    }
}

/// The fill and the ink of a filled role, None for the others
pub fn colors(role: Role, visuals: &egui::Visuals) -> Option<(Color32, Color32)> {
    match role {
        Role::Primary => Some((visuals.selection.bg_fill, visuals.selection.stroke.color)),
        Role::Danger => Some((visuals.error_fg_color, ink_for(visuals.error_fg_color))),
        _ => None,
    }
}

/// White or black, whichever reads better on `fill`
fn ink_for(fill: Color32) -> Color32 {
    use finder_style::contrast::ratio;
    if ratio(Color32::WHITE, fill) >= ratio(Color32::BLACK, fill) { Color32::WHITE } else { Color32::BLACK }
}

impl Widget for RoleButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let RoleButton { role, text, min, .. } = self;
        let button = match colors(role, ui.visuals()) {
            Some((fill, ink)) => {
                let text = match text {
                    WidgetText::RichText(r) => WidgetText::RichText(std::sync::Arc::new((*r).clone().color(ink))),
                    other => WidgetText::from(RichText::new(other.text()).color(ink)),
                };
                Button::new(text).fill(fill)
            }
            None => match role {
                Role::Icon => Button::new(text).frame_when_inactive(false),
                Role::Toggle(on) => Button::selectable(on, text),
                _ => Button::new(text),
            },
        };
        button.min_size(min).ui(ui)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filled_roles_keep_their_ink_readable() {
        for visuals in [egui::Visuals::light(), egui::Visuals::dark()] {
            let (fill, ink) = colors(Role::Danger, &visuals).unwrap();
            assert!(finder_style::contrast::ratio(fill, ink) >= 3.0);
            assert!(colors(Role::Primary, &visuals).is_some());
            assert!(colors(Role::Secondary, &visuals).is_none());
        }
    }
}
