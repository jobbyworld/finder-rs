//! Accessibility: the name a screen reader gives to a control that shows only an icon. egui reads the text of a
//! button, not its tooltip: a button of an icon has no name unless it is given one here.

use egui::{Response, Role, WidgetInfo};

/// Names the control of an icon (a button) with `label`, and shows `label` as its tooltip
pub fn tip(response: Response, label: &str) -> Response {
    let response = name(response, label);
    if label.is_empty() { response } else { response.on_hover_text(label) }
}

/// Names the control of an icon (a button) with `label`, without a tooltip
pub fn name(response: Response, label: &str) -> Response {
    if !label.is_empty() {
        let enabled = response.enabled();
        let label = label.to_owned();
        response.widget_info(move || WidgetInfo::labeled(Role::Button, enabled, &label));
    }
    response
}

/// Names a button of an icon that is on or off (a toggle): the screen reader says its state
pub fn toggle(response: Response, label: &str, on: bool) -> Response {
    if !label.is_empty() {
        let enabled = response.enabled();
        let label = label.to_owned();
        response.widget_info(move || WidgetInfo::selected(Role::Button, enabled, on, &label));
    }
    if label.is_empty() { response } else { response.on_hover_text(label) }
}
