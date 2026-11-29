use eframe::egui;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyAny;

use crate::style::extract_color;
use crate::{current_ui, panel_parent_ui, run_nested_call, run_nested_update_func, Bool, Float, Int, UI};

/// Shows a text in the given color.
///
/// Args:
///     color (color): (r, g, b), (r, g, b, a) or "#rrggbb[aa]"
///
///     text (str): the text
///
/// Example::
///
///     colored_label((220, 50, 50), "Error")
///     colored_label("#22c55e", "Saved")
#[pyfunction]
unsafe fn colored_label(color: &Bound<'_, PyAny>, text: &str) -> PyResult<()> {
    let color = extract_color(color)?;
    current_ui(&UI)?.colored_label(color, text);
    Ok(())
}

/// Shows a text that looks selected when selected is True, like a tab or an item of a list.
/// Returns True when it is clicked.
///
/// Example::
///
///     selected = Bool(False)
///     # inside update_func
///     if selectable_label_clicked(selected.value, "Bold"):
///         selected.value = not selected.value
#[pyfunction]
unsafe fn selectable_label_clicked(selected: bool, text: &str) -> PyResult<bool> {
    Ok(current_ui(&UI)?.selectable_label(selected, text).clicked())
}

/// Splits the available width in columns of the same width.
/// update_func is called once for each column, with the index of the column.
///
/// Example::
///
///     def column(i):
///         heading(f"Column {i}")
///         label("Some text")
///
///     columns(3, column)
#[pyfunction]
unsafe fn columns(count: usize, update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    if count == 0 {
        return Err(PyValueError::new_err("columns needs at least one column"));
    }
    current_ui(&UI)?.columns(count, |columns| {
        columns
            .iter_mut()
            .enumerate()
            .try_for_each(|(i, ui)| run_nested_call(ui, &update_fun, (i,)))
    })
}

/// A color with transparency, each channel between 0 and 1
///
/// Usage::
///
///     color = RGBA(0.2, 0.5, 1.0, 0.5)
///     color_edit_button_rgba(color)
// named like RGB, the Python class of the colors without transparency
#[allow(clippy::upper_case_acronyms)]
#[pyclass]
pub(crate) struct RGBA {
    #[pyo3(get, set)]
    r: f32,
    #[pyo3(get, set)]
    g: f32,
    #[pyo3(get, set)]
    b: f32,
    #[pyo3(get, set)]
    a: f32,
}

#[pymethods]
impl RGBA {
    #[new]
    #[pyo3(signature = (r, g, b, a=1.0))]
    fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        RGBA { r, g, b, a }
    }

    /// The color as (r, g, b, a) with channels between 0 and 255, as taken by the style functions
    fn to_tuple(&self) -> (u8, u8, u8, u8) {
        let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        (channel(self.r), channel(self.g), channel(self.b), channel(self.a))
    }

    fn __repr__(&self) -> String {
        // rounded: the f32 channels show noise like 0.23000003
        let channel = |value: f32| {
            let text = format!("{:.3}", value);
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        };
        format!(
            "RGBA({}, {}, {}, {})",
            channel(self.r),
            channel(self.g),
            channel(self.b),
            channel(self.a)
        )
    }
}

/// Shows a button with the given color. If the user clicks the button, a full color picker
/// with an opacity slider is shown.
///
/// Example::
///
///     color = RGBA(0.2, 0.5, 1.0, 0.5)
///     # inside update_func
///     color_edit_button_rgba(color)
///     colored_label(color.to_tuple(), "This text uses the color")
#[pyfunction]
unsafe fn color_edit_button_rgba(rgba: &mut RGBA) -> PyResult<()> {
    let mut tmp = [rgba.r, rgba.g, rgba.b, rgba.a];
    current_ui(&UI)?.color_edit_button_rgba_unmultiplied(&mut tmp);
    [rgba.r, rgba.g, rgba.b, rgba.a] = tmp;
    Ok(())
}

/// Edits an angle by dragging. The value is in radians, it is shown in degrees.
///
/// Example::
///
///     angle = Float(0.0)
///     # inside update_func
///     drag_angle(angle)
///     label(f"{math.degrees(angle.value):.0f}°")
#[pyfunction]
unsafe fn drag_angle(value: &mut Float) -> PyResult<()> {
    current_ui(&UI)?.drag_angle(&mut value.value);
    Ok(())
}

/// The Python object carried by a drag and drop
struct DndPayload(Py<PyAny>);

/// Makes the widgets drawn by update_func draggable. When they are dropped on a dnd_drop_zone,
/// the zone returns payload.
///
/// Args:
///     id (str): unique id of the drag source
///
///     payload (Any): any Python object, returned by the drop zone
///
///     update_func (Callable[[], None]): draws the dragged widgets
///
/// Example::
///
///     for i, fruit in enumerate(fruits):
///         dnd_drag_source(f"fruit {i}", fruit, lambda: label(fruit))
#[pyfunction]
unsafe fn dnd_drag_source(
    id: &str,
    payload: Py<PyAny>,
    update_fun: Bound<'_, PyAny>,
) -> PyResult<()> {
    current_ui(&UI)?
        .dnd_drag_source(egui::Id::unique(("pyegui dnd", id)), DndPayload(payload), |ui| {
            run_nested_update_func(ui, update_fun)
        })
        .inner
}

/// Draws update_func in a frame that lights up when something is dragged over it.
/// Returns the payload of the dnd_drag_source dropped on it this frame, or None.
///
/// Keyword args:
///     frame (bool): draw the group's frame around the drop zone. Default is True
///
/// Example::
///
///     basket = []
///
///     def update_func(ctx):
///         dnd_drag_source("apple", "apple", lambda: label("🍎 apple"))
///         dropped = dnd_drop_zone(lambda: label(f"Basket: {basket}"))
///         if dropped is not None:
///             basket.append(dropped)
#[pyfunction]
#[pyo3(signature = (update_fun, frame=true))]
unsafe fn dnd_drop_zone(
    py: Python<'_>,
    update_fun: Bound<'_, PyAny>,
    frame: bool,
) -> PyResult<Option<Py<PyAny>>> {
    let ui = current_ui(&UI)?;
    let frame = if frame {
        egui::Frame::group(ui.style())
    } else {
        egui::Frame::NONE
    };
    let (response, payload) =
        ui.dnd_drop_zone::<DndPayload, _>(frame, |ui| run_nested_update_func(ui, update_fun));
    response.inner?;
    Ok(payload.map(|payload| payload.0.clone_ref(py)))
}

/// Shows a radio button that looks checked when selected is True. Returns True when it is clicked.
///
/// Example::
///
///     dark = Bool(False)
///     # inside update_func
///     if radio_clicked(not dark.value, "Light"):
///         dark.value = False
///     if radio_clicked(dark.value, "Dark"):
///         dark.value = True
#[pyfunction]
unsafe fn radio_clicked(selected: bool, text: &str) -> PyResult<bool> {
    Ok(current_ui(&UI)?.radio(selected, text).clicked())
}

/// Width left for the next widgets, in points.
///
/// Example::
///
///     if available_width() < 400:
///         label("narrow layout")
#[pyfunction]
unsafe fn available_width() -> PyResult<f32> {
    Ok(current_ui(&UI)?.available_width())
}

/// The width a text takes on one line with the font of the ui, in points: to know whether it fits
/// before drawing it.
///
/// Args:
///     text (str): the text
///
///     size (float): font size of the text. Default is the size of the body text
///
/// Example::
///
///     if text_width(name, size=15) + 60 > available_width():
///         label("…")
#[pyfunction]
#[pyo3(signature = (text, size=None))]
unsafe fn text_width(text: &str, size: Option<f32>) -> PyResult<f32> {
    let ui = current_ui(&UI)?;
    let font = match size {
        Some(size) => egui::FontId::proportional(size),
        None => egui::TextStyle::Body.resolve(ui.style()),
    };
    Ok(ui.painter().layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE).size().x)
}

/// Height left for the next widgets, in points.
#[pyfunction]
unsafe fn available_height() -> PyResult<f32> {
    Ok(current_ui(&UI)?.available_height())
}

/// Sets the width of the current ui: the widgets after it wrap and justify to this width.
///
/// Example::
///
///     def sidebar():
///         set_width(200)
///         label("200 points wide")
///     vertical(sidebar)
#[pyfunction]
unsafe fn set_width(width: f32) -> PyResult<()> {
    current_ui(&UI)?.set_width(width);
    Ok(())
}

/// Sets the minimum width of the current ui
#[pyfunction]
unsafe fn set_min_width(width: f32) -> PyResult<()> {
    current_ui(&UI)?.set_min_width(width);
    Ok(())
}

/// Sets the maximum width of the current ui
#[pyfunction]
unsafe fn set_max_width(width: f32) -> PyResult<()> {
    current_ui(&UI)?.set_max_width(width);
    Ok(())
}

/// Sets the height of the current ui
#[pyfunction]
unsafe fn set_height(height: f32) -> PyResult<()> {
    current_ui(&UI)?.set_height(height);
    Ok(())
}

/// Sets the minimum height of the current ui
#[pyfunction]
unsafe fn set_min_height(height: f32) -> PyResult<()> {
    current_ui(&UI)?.set_min_height(height);
    Ok(())
}

/// Scales the size of every text style (body, button, heading, small, monospace) of the current ui and of the ui
/// it opens, so that a panel can be written smaller than the rest of the window. Call it first in the function
/// of a child ui (`vertical`, `scope`, `window`): the style comes back with the parent.
///
/// Args:
///     factor (float): 1.0 changes nothing, 0.85 shrinks the text by 15%
///
/// Example::
///
///     def settings():
///         set_text_scale(0.85)
///         label("Smaller than the rest")
///
///     window("Settings", settings)
#[pyfunction]
unsafe fn set_text_scale(factor: f32) -> PyResult<()> {
    let ui = current_ui(&UI)?;
    pyegui_core::style::scale_text(ui, factor);
    Ok(())
}

/// Sets the maximum height of the current ui
#[pyfunction]
unsafe fn set_max_height(height: f32) -> PyResult<()> {
    current_ui(&UI)?.set_max_height(height);
    Ok(())
}

/// Scrolls the scroll area the current ui is in, so the next widget is visible.
///
/// Args:
///     align (str): where the next widget goes: "top", "center" or "bottom". Default is the
///         least scrolling that shows it
///
/// Example::
///
///     def log_ui():
///         for line in lines:
///             label(line)
///         if new_line_added:
///             scroll_to_cursor("bottom")
///
///     scroll_area_vertical(log_ui)
#[pyfunction]
#[pyo3(signature = (align=None))]
unsafe fn scroll_to_cursor(align: Option<&str>) -> PyResult<()> {
    let align = match align {
        None => None,
        Some("top") => Some(egui::Align::TOP),
        Some("center") => Some(egui::Align::Center),
        Some("bottom") => Some(egui::Align::BOTTOM),
        Some(other) => {
            return Err(PyValueError::new_err(format!(
                "Unknown align '{}', expected top, center or bottom",
                other
            )))
        }
    };
    current_ui(&UI)?.scroll_to_cursor(align);
    Ok(())
}

/// True if the widgets of the current ui can be interacted with, see disable() and add_enabled()
#[pyfunction]
unsafe fn is_enabled() -> PyResult<bool> {
    Ok(current_ui(&UI)?.is_enabled())
}

/// True if the widgets of the current ui are shown, see set_invisible()
#[pyfunction]
unsafe fn is_visible() -> PyResult<bool> {
    Ok(current_ui(&UI)?.is_visible())
}

/// True if the mouse is over the current ui, e.g. to show buttons on hover.
///
/// It tests the part of the ui drawn so far: at the start of a nested function the ui has no
/// size yet and this is False. To know whether a click fell in a whole area, call it after its
/// widgets.
///
/// Example::
///
///     def row():
///         label(name)
///         if ui_contains_pointer():
///             small_button_clicked("✕")
///     horizontal(row)
#[pyfunction]
unsafe fn ui_contains_pointer() -> PyResult<bool> {
    Ok(current_ui(&UI)?.ui_contains_pointer())
}

/// Number of physical pixels for each point of the ui. 2.0 on most retina screens
#[pyfunction]
unsafe fn pixels_per_point() -> PyResult<f32> {
    Ok(current_ui(&UI)?.pixels_per_point())
}

fn menu_image(source: &str, size: f32, tint: Option<egui::Color32>) -> egui::Image<'_> {
    let image = egui::Image::new(source).fit_to_exact_size(egui::vec2(size, size));
    match tint {
        Some(tint) => image.tint(tint),
        None => image,
    }
}

fn extract_tint(tint: Option<&Bound<'_, PyAny>>) -> PyResult<Option<egui::Color32>> {
    tint.map(extract_color).transpose()
}

/// A button showing an image, and a text if given. Returns True when it is clicked.
///
/// Args:
///     source (str): uri of the image, like for image(). SVG icons stay sharp at any size
///
///     text (str): a text on the right of the image
///
///     size (float): size of the image. Default is 16
///
///     tint (color): multiplies the colors of the image. With a white icon, the icon takes the color
///
///     selected (bool): show the button as selected, like a toggle. Default is False
///
///     frame (bool): draw the background of the button. False shows it only when the button is
///         hovered or selected, like the items of a sidebar. Default is True
///
///     tooltip (str): a text shown when the button is hovered, to keep the button small. Default is none
///
///     menu (Callable[[], None]): draws a menu shown when the button is right-clicked. A left click
///         still returns True. Default is none
///
///     min_width (float): the button is at least this wide, e.g. to give the buttons of a list the
///         same width. Default is 0
///
///     stroke (color): for an SVG file, replaces the color of its strokes, with an RGBA color
///         (`"#ff8800a0"`, the alpha is the opacity of the strokes)
///
/// Example::
///
///     if image_button_clicked("file://icons/list.svg", tooltip="List", selected=view == LIST):
///         view = LIST
#[pyfunction]
#[pyo3(signature = (source, text=None, size=16.0, tint=None, selected=false, frame=true, tooltip=None, menu=None, min_width=0.0, stroke=None))]
#[allow(clippy::too_many_arguments)]
unsafe fn image_button_clicked(
    source: &str,
    text: Option<&str>,
    size: f32,
    tint: Option<&Bound<'_, PyAny>>,
    selected: bool,
    frame: bool,
    tooltip: Option<&str>,
    menu: Option<Bound<'_, PyAny>>,
    min_width: f32,
    stroke: Option<&Bound<'_, PyAny>>,
) -> PyResult<bool> {
    let ui = current_ui(&UI)?;
    let mut image = menu_image(source, size, extract_tint(tint)?);
    if let Some(color) = extract_tint(stroke)? {
        if let Some(src) = pyegui_core::icons::svg_with_stroke(source, color) {
            image = egui::Image::new(src).fit_to_exact_size(egui::vec2(size, size));
        }
    }
    let button = match text {
        Some(text) => egui::Button::image_and_text(image, text),
        None => egui::Button::image(image),
    };
    let button = button.selected(selected).min_size(egui::vec2(min_width.max(0.0), 0.0));
    let button = if frame { button } else { button.frame_when_inactive(selected) };
    let response = ui.add(button);
    let response = match tooltip {
        Some(tip) => pyegui_core::popup_style::with_tooltip_fill(&response.ctx.clone(), || response.on_hover_text(tip)),
        None => response,
    };
    if let Some(menu_fun) = menu {
        let mut result = Ok(());
        egui::Popup::context_menu(&response)
            .style(crate::style::menu_style())
            .show(|ui| {
                result = run_nested_update_func(ui, menu_fun);
            });
        result?;
    }
    Ok(response.clicked())
}

/// A button with an image, showing a menu when clicked. See menu_button.
///
/// Args:
///     source (str): uri of the image, like for image()
///
///     update_func (Callable[[], None]): draws the menu
///
///     size (float): size of the image. Default is 16
///
///     tint (color): multiplies the colors of the image. With a white icon, the icon takes the color
///
/// Example::
///
///     menu_image_button("file://assets/settings.png", settings_menu)
#[pyfunction]
#[pyo3(signature = (source, update_fun, size=16.0, tint=None))]
unsafe fn menu_image_button(
    source: &str,
    update_fun: Bound<'_, PyAny>,
    size: f32,
    tint: Option<&Bound<'_, PyAny>>,
) -> PyResult<()> {
    let ui = current_ui(&UI)?;
    let tint = extract_tint(tint)?;
    if egui::containers::menu::is_in_menu(ui) {
        return ui
            .menu_image_button(menu_image(source, size, tint), |ui| run_nested_update_func(ui, update_fun))
            .inner
            .unwrap_or(Ok(()));
    }
    egui::containers::menu::MenuButton::from_button(egui::Button::image(menu_image(source, size, tint)))
        .config(crate::style::menu_config())
        .ui(ui, |ui| run_nested_update_func(ui, update_fun))
        .1
        .map(|inner| inner.inner)
        .unwrap_or(Ok(()))
}

/// A button with an image and a text, showing a menu when clicked. See menu_button.
///
/// Example::
///
///     menu_image_text_button("file://assets/settings.png", "Settings", settings_menu)
#[pyfunction]
#[pyo3(signature = (source, text, update_fun, size=16.0, tint=None))]
unsafe fn menu_image_text_button(
    source: &str,
    text: &str,
    update_fun: Bound<'_, PyAny>,
    size: f32,
    tint: Option<&Bound<'_, PyAny>>,
) -> PyResult<()> {
    let ui = current_ui(&UI)?;
    let tint = extract_tint(tint)?;
    if egui::containers::menu::is_in_menu(ui) {
        return ui
            .menu_image_text_button(menu_image(source, size, tint), text, |ui| {
                run_nested_update_func(ui, update_fun)
            })
            .inner
            .unwrap_or(Ok(()));
    }
    egui::containers::menu::MenuButton::from_button(egui::Button::image_and_text(
        menu_image(source, size, tint),
        text,
    ))
    .config(crate::style::menu_config())
    .ui(ui, |ui| run_nested_update_func(ui, update_fun))
    .1
    .map(|inner| inner.inner)
    .unwrap_or(Ok(()))
}

/// An on/off switch, the modern look of a checkbox. The track takes the accent color when on.
///
/// Args:
///     value (Bool): the state of the switch
///
///     text (str): a label on the right of the switch
///
/// Example::
///
///     notifications = Bool(True)
///     # inside update_func
///     switch(notifications, "Notifications")
#[pyfunction]
#[pyo3(signature = (value, text=None))]
unsafe fn switch(value: &mut Bool, text: Option<&str>) -> PyResult<()> {
    let ui = current_ui(&UI)?;
    ui.horizontal(|ui| {
        let height = ui.spacing().interact_size.y * 0.8;
        let (rect, mut response) =
            ui.allocate_exact_size(egui::vec2(height * 1.75, height), egui::Sense::click());
        if response.clicked() {
            value.value = !value.value;
            response.mark_changed();
        }
        let label = text.unwrap_or("");
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), value.value, label)
        });

        if ui.is_rect_visible(rect) {
            let on = ui.ctx().animate_bool_responsive(response.id, value.value);
            let visuals = ui.style().interact(&response);
            let off_fill = ui.visuals().widgets.inactive.bg_fill;
            let on_fill = ui.visuals().selection.bg_fill;
            let track = egui::Color32::from_rgba_unmultiplied(
                egui::lerp(off_fill.r() as f32..=on_fill.r() as f32, on) as u8,
                egui::lerp(off_fill.g() as f32..=on_fill.g() as f32, on) as u8,
                egui::lerp(off_fill.b() as f32..=on_fill.b() as f32, on) as u8,
                egui::lerp(off_fill.a() as f32..=on_fill.a() as f32, on) as u8,
            );
            let radius = rect.height() / 2.0;
            ui.painter()
                .rect(rect, radius, track, visuals.bg_stroke, egui::StrokeKind::Inside);
            let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), on);
            let knob = egui::pos2(x, rect.center().y);
            ui.painter().circle(
                knob,
                radius - 2.5,
                egui::Color32::WHITE,
                egui::Stroke::new(0.5, egui::Color32::from_black_alpha(40)),
            );
        }

        if let Some(text) = text {
            if ui.label(text).clicked() {
                value.value = !value.value;
            }
        }
    });
    Ok(())
}

/// A small colored label, for a status or a tag.
///
/// Args:
///     text (str): the text
///
///     color (color): the color of the text, the background is a tint of it. Default is the accent
///
/// Example::
///
///     badge("Done", "#22c55e")
///     badge("Blocked", (239, 68, 68))
#[pyfunction]
#[pyo3(signature = (text, color=None))]
unsafe fn badge(text: &str, color: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
    let ui = current_ui(&UI)?;
    let color = match color {
        Some(color) => extract_color(color)?,
        None => crate::style::theme_state()
            .accent
            .unwrap_or(ui.visuals().selection.bg_fill),
    };
    let fill = egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 38);
    egui::Frame::new()
        .fill(fill)
        .corner_radius(egui::CornerRadius::same(255))
        .inner_margin(egui::Margin::symmetric(8, 1))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color).small().strong());
        });
    Ok(())
}

/// What the user did with a widget during the frame, returned by label_response,
/// selectable_label_response, interactive and text_edit_singleline
#[pyclass(frozen, get_all)]
pub(crate) struct Response {
    /// clicked with the primary button
    clicked: bool,
    /// double clicked with the primary button
    double_clicked: bool,
    /// clicked with the secondary button, usually the right one
    secondary_clicked: bool,
    /// the mouse is over the widget
    hovered: bool,
    /// the widget is being dragged with the primary button
    dragged: bool,
    /// the drag started during this frame
    drag_started: bool,
    /// the drag ended during this frame
    drag_stopped: bool,
    /// a text field lost the keyboard focus during this frame (Enter, Tab or a click elsewhere): what was typed is final
    lost_focus: bool,
    /// the widget has the keyboard focus
    has_focus: bool,
    /// the value of the widget was changed during this frame
    changed: bool,
    /// where the widget is on the window, as (left, top, right, bottom) in points
    rect: (f32, f32, f32, f32),
    /// the pointer is inside the widget or a widget within this container
    container_hovered: bool,
    /// a primary click landed on this widget or a widget within this container
    container_clicked: bool,
    /// a secondary click landed on this widget or a widget within this container
    container_secondary_clicked: bool,
    /// the pointer is inside the widget and no other widget covers it
    contains_pointer: bool,
    /// the widget is enabled
    enabled: bool,
    /// the widget is part of the accessibility tree
    visible: bool,
}

#[pymethods]
impl Response {
    fn __repr__(&self) -> String {
        format!(
            "Response(clicked={}, double_clicked={}, secondary_clicked={}, hovered={}, dragged={})",
            self.clicked, self.double_clicked, self.secondary_clicked, self.hovered, self.dragged
        )
    }
}

impl From<egui::Response> for Response {
    fn from(response: egui::Response) -> Self {
        Response {
            clicked: response.clicked(),
            double_clicked: response.double_clicked(),
            secondary_clicked: response.secondary_clicked(),
            hovered: response.hovered(),
            dragged: response.dragged(),
            drag_started: response.drag_started(),
            drag_stopped: response.drag_stopped(),
            lost_focus: response.lost_focus(),
            has_focus: response.has_focus(),
            changed: response.changed(),
            rect: (
                response.rect.min.x,
                response.rect.min.y,
                response.rect.max.x,
                response.rect.max.y,
            ),
            container_hovered: response.container_hovered(),
            container_clicked: response.container_clicked(),
            container_secondary_clicked: response.container_secondary_clicked(),
            contains_pointer: response.contains_pointer(),
            enabled: response.enabled(),
            visible: response.visible(),
        }
    }
}

/// Runs update_fun in a child ui that reacts to the mouse as a whole: the widgets inside keep
/// their own clicks, the rest of the area is clickable. Returns a Response with the position of
/// the area, so a click on an icon and its name is one click on a tile, and the tiles can be
/// tested against a rectangle drawn with the mouse.
///
/// Args:
///     update_fun (Callable[[], None]): draws the contents
///
///     drag (bool): also react to dragging, shown in dragged, drag_started and drag_stopped.
///         Default is False
///
///     menu (Callable[[], None]): draws a menu shown when the area is right-clicked. Default is none
///
/// Example::
///
///     def tile():
///         image(uri, max_width=56, max_height=56)
///         label(name)
///
///     response = interactive(tile)
///     if response.clicked:
///         select(name)
#[pyfunction]
#[pyo3(signature = (update_fun, drag=false, menu=None))]
unsafe fn interactive(update_fun: Bound<'_, PyAny>, drag: bool, menu: Option<Bound<'_, PyAny>>) -> PyResult<Response> {
    let ui = current_ui(&UI)?;
    let sense = if drag { egui::Sense::click_and_drag() } else { egui::Sense::click() };
    let output = ui.scope_builder(egui::UiBuilder::new().sense(sense), |ui| {
        run_nested_update_func(ui, update_fun)
    });
    output.inner?;
    if let Some(menu_fun) = menu {
        let mut result = Ok(());
        egui::Popup::context_menu(&output.response)
            .style(crate::style::menu_style())
            .show(|ui| {
                result = run_nested_update_func(ui, menu_fun);
            });
        result?;
    }
    Ok(output.response.into())
}

/// Where the mouse is on the window in points, as (x, y), or None when it is outside. Compare it
/// with Response.rect.
#[pyfunction]
unsafe fn pointer_pos() -> PyResult<Option<(f32, f32)>> {
    let ctx = panel_parent_ui(&UI)?.ctx().clone(); // no widget: the central panel is not opened
    // while files are dragged over the window from another application (and in the frame they are dropped)
    // the window gets no pointer event: the pointer is read from the system
    let files = !pyegui_core::native_dnd::hovered_files(&ctx).is_empty() || !pyegui_core::native_dnd::dropped_files(&ctx).is_empty();
    if files {
        if let Some(p) = pyegui_core::native_dnd::native_pointer() {
            return Ok(Some((p.x, p.y)));
        }
    }
    Ok(ctx.input(|i| i.pointer.latest_pos()).map(|p| (p.x, p.y)))
}

/// True during the frame in which the primary mouse button went down, wherever the mouse is.
/// With ui_contains_pointer it tells which part of the window was clicked, even when the click
/// lands on no widget, to move the keyboard focus there.
///
/// Example::
///
///     if pointer_pressed() and ui_contains_pointer():
///         focused_zone.value = "sidebar"
#[pyfunction]
unsafe fn pointer_pressed() -> PyResult<bool> {
    let ctx = panel_parent_ui(&UI)?.ctx().clone(); // no widget: the central panel is not opened
    Ok(ctx.input(|i| i.pointer.primary_pressed()))
}

/// True during the frame in which a mouse button went down, wherever the mouse is: "primary", "secondary",
/// "middle", "back" or "forward" (the two side buttons of a mouse, the ones of the browsers).
///
/// Args:
///     button (str): the button, "primary" by default
///
/// Example::
///
///     if mouse_button_pressed("back"):
///         go_back()
///     if mouse_button_pressed("forward"):
///         go_forward()
#[pyfunction]
#[pyo3(signature = (button="primary"))]
unsafe fn mouse_button_pressed(button: &str) -> PyResult<bool> {
    let ctx = panel_parent_ui(&UI)?.ctx().clone(); // no widget: the central panel is not opened
    let button = match button {
        "primary" => egui::PointerButton::Primary,
        "secondary" => egui::PointerButton::Secondary,
        "middle" => egui::PointerButton::Middle,
        "back" => egui::PointerButton::Extra1,
        "forward" => egui::PointerButton::Extra2,
        other => return Err(PyValueError::new_err(format!("unknown mouse button {other:?}: primary, secondary, middle, back or forward"))),
    };
    Ok(ctx.input(|i| i.pointer.button_pressed(button)))
}

/// The modifier keys held during the frame, as a dict with the keys shift, command and alt.
/// command is the command key on macOS and ctrl elsewhere.
///
/// Example::
///
///     if response.clicked:
///         if modifiers()["command"]:
///             toggle(item)
///         elif modifiers()["shift"]:
///             select_range(item)
///         else:
///             select_only(item)
#[pyfunction]
unsafe fn modifiers(py: Python<'_>) -> PyResult<Bound<'_, pyo3::types::PyDict>> {
    let ctx = panel_parent_ui(&UI)?.ctx().clone(); // no widget: the central panel is not opened
    let held = ctx.input(|i| i.modifiers);
    let dict = pyo3::types::PyDict::new(py);
    dict.set_item("shift", held.shift)?;
    dict.set_item("command", held.command)?;
    dict.set_item("alt", held.alt)?;
    Ok(dict)
}

/// Draws a rectangle over what was drawn before, e.g. the rectangle of a selection made with the
/// mouse.
///
/// Args:
///     rect (tuple[float, float, float, float]): (left, top, right, bottom) in points, like
///         Response.rect
///
///     fill (color): inside of the rectangle. Default is transparent
///
///     stroke (tuple[float, color]): outline as (width, color). Default is no outline
///
///     rounding (float): radius of the corners. Default is 0
#[pyfunction]
#[pyo3(signature = (rect, fill=None, stroke=None, rounding=0.0))]
unsafe fn draw_rect(
    rect: (f32, f32, f32, f32),
    fill: Option<&Bound<'_, PyAny>>,
    stroke: Option<(f32, Bound<'_, PyAny>)>,
    rounding: f32,
) -> PyResult<()> {
    let ui = current_ui(&UI)?;
    let fill = match fill {
        Some(color) => extract_color(color)?,
        None => egui::Color32::TRANSPARENT,
    };
    let stroke = match stroke {
        Some((width, color)) => egui::Stroke::new(width, extract_color(&color)?),
        None => egui::Stroke::NONE,
    };
    let rect = egui::Rect::from_min_max(egui::pos2(rect.0, rect.1), egui::pos2(rect.2, rect.3));
    ui.painter()
        .rect(rect, rounding, fill, stroke, egui::StrokeKind::Inside);
    Ok(())
}

/// A row of buttons in one rounded track, where exactly one is selected: the view switch of a
/// file manager (list, icons, tree). The selected one is filled with the accent color.
///
/// Args:
///     selected (Int): index of the selected option, written when the user picks another
///
///     options (list[tuple[str | None, str | None]]): one (icon, text) per option. The icon is the
///         uri of an image, like for image(), the text may be None for an icon only option
///
///     size (float): size of the icons. Default is 15
///
///     tint (color): color of the icons of the options that are not selected. The selected one
///         is white. Default is the color of the icons as they are
///
///     tooltips (list[str | None]): a text shown when an option is hovered, one per option (None
///         for none). Default is no tooltip
///
/// Returns True during the frame the selection changed.
///
/// Example::
///
///     view = Int(0)
///
///     def update_func(ctx):
///         segmented_control(view, [("file://icons/list.svg", "List"), ("file://icons/grid.svg", "Icons")])
///         if view.value == 0:
///             list_view()
#[pyfunction]
#[pyo3(signature = (selected, options, size=15.0, tint=None, tooltips=None))]
unsafe fn segmented_control(
    selected: &mut Int,
    options: Vec<(Option<String>, Option<String>)>,
    size: f32,
    tint: Option<&Bound<'_, PyAny>>,
    tooltips: Option<Vec<Option<String>>>,
) -> PyResult<bool> {
    let ui = current_ui(&UI)?;
    let tint = extract_tint(tint)?;
    let radius = ui.visuals().widgets.inactive.corner_radius.nw;
    let mut picked = None;
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(egui::CornerRadius::same(if radius == 0 { 0 } else { radius.saturating_add(2) }))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (index, (icon, text)) in options.iter().enumerate() {
                    let on = selected.value == index as i32;
                    let icon_tint = if on { Some(egui::Color32::WHITE) } else { tint };
                    let button = match (icon, text) {
                        (Some(icon), Some(text)) => {
                            egui::Button::image_and_text(menu_image(icon, size, icon_tint), text.as_str())
                        }
                        (Some(icon), None) => egui::Button::image(menu_image(icon, size, icon_tint)),
                        (None, text) => egui::Button::new(text.as_deref().unwrap_or("")),
                    };
                    let response = ui.add(button.selected(on).frame_when_inactive(on));
                    if response.clicked() && !on {
                        picked = Some(index as i32);
                    }
                    if let Some(Some(tip)) = tooltips.as_ref().and_then(|t| t.get(index)) {
                        pyegui_core::popup_style::with_tooltip_fill(&response.ctx.clone(), || response.on_hover_text(tip));
                    }
                }
            });
        });
    if let Some(index) = picked {
        selected.value = index;
    }
    Ok(picked.is_some())
}

/// A row of icon buttons in one rounded frame, like the controls of the top and bottom bands of the
/// Finder: the cells that are on are filled with the accent color, a cell can be disabled, have a
/// tooltip and a menu opened by a right click. Unlike segmented_control it holds no selection: it
/// returns the index of the cell clicked, and the app decides what is on.
///
/// Args:
///     options (list[dict]): one dict per cell: "icon" (the uri of an image, like for image()), and
///         optionally "tooltip" (str), "on" (bool, filled with the accent color), "enabled" (bool,
///         True by default) and "menu" (Callable[[], None], draws the menu of a right click)
///
///     id (str): tells apart two controls of one ui
///
///     size (float): size of the icons. Default is 16
///
/// Returns the index of the cell clicked during the frame, or None.
///
/// Example::
///
///     picked = segmented_buttons(
///         [
///             {"icon": "file://icons/chevron-left.svg", "enabled": can_back, "tooltip": "Back"},
///             {"icon": "file://icons/chevron-right.svg", "enabled": can_forward, "tooltip": "Forward"},
///         ],
///         id="nav",
///     )
///     if picked == 0:
///         back()
#[pyfunction]
#[pyo3(signature = (options, id, size=16.0))]
unsafe fn segmented_buttons(options: Vec<Bound<'_, pyo3::types::PyDict>>, id: &str, size: f32) -> PyResult<Option<usize>> {
    let ui = current_ui(&UI)?;
    let mut cells = Vec::with_capacity(options.len());
    let mut menus: Vec<Option<Bound<'_, PyAny>>> = Vec::with_capacity(options.len());
    for option in &options {
        let icon: String = option
            .get_item("icon")?
            .ok_or_else(|| PyValueError::new_err("a cell of segmented_buttons needs an \"icon\""))?
            .extract()?;
        let tip: Option<String> = option.get_item("tooltip")?.map(|v| v.extract()).transpose()?.flatten();
        let on: bool = option.get_item("on")?.map(|v| v.extract()).transpose()?.unwrap_or(false);
        let enabled: bool = option.get_item("enabled")?.map(|v| v.extract()).transpose()?.unwrap_or(true);
        cells.push(pyegui_core::segmented::Cell {
            image: egui::Image::new(icon),
            on,
            enabled,
            tip: tip.unwrap_or_default(),
        });
        menus.push(option.get_item("menu")?.filter(|m| !m.is_none()));
    }
    let out = pyegui_core::segmented::segmented(ui, id, size, &cells);
    for (response, menu) in out.responses.iter().zip(menus) {
        if let Some(menu_fun) = menu {
            let mut result = Ok(());
            egui::Popup::context_menu(response)
                .style(crate::style::menu_style())
                .show(|ui| {
                    result = run_nested_update_func(ui, menu_fun);
                });
            result?;
        }
    }
    Ok(out.clicked)
}

/// The text typed during the frame, or an empty string. Nothing while a text field has the focus,
/// so it is for shortcuts that are letters: typing the start of a name to jump to it.
///
/// Example::
///
///     typed = ""
///     def update_func(ctx):
///         global typed
///         typed += typed_text()
///         select_first_starting_with(typed)
#[pyfunction]
unsafe fn typed_text() -> PyResult<String> {
    let ctx = panel_parent_ui(&UI)?.ctx().clone(); // no widget: the central panel is not opened
    if ctx.text_edit_focused() {
        return Ok(String::new());
    }
    Ok(ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }))
}

/// Scrolls the scroll area the current ui is in, just enough to show a rectangle, e.g. the
/// rect of the Response of the item that was selected with the keyboard.
///
/// Args:
///     rect (tuple[float, float, float, float]): (left, top, right, bottom) in points, like
///         Response.rect
///
/// Example::
///
///     response = interactive(tile)
///     if tile_was_selected_by_key:
///         scroll_to_rect(response.rect)
#[pyfunction]
unsafe fn scroll_to_rect(rect: (f32, f32, f32, f32)) -> PyResult<()> {
    let rect = egui::Rect::from_min_max(egui::pos2(rect.0, rect.1), egui::pos2(rect.2, rect.3));
    current_ui(&UI)?.scroll_to_rect(rect, None);
    Ok(())
}

fn sized_text(text: &str, size: Option<f32>) -> egui::RichText {
    let text = egui::RichText::new(text);
    match size {
        Some(size) => text.size(size),
        None => text,
    }
}

/// Shows a text that can be clicked and returns a Response: clicked, double_clicked,
/// secondary_clicked and hovered.
///
/// Args:
///     text (str): the text
///
///     size (float): font size of the text. Default is the size of the body text
///
/// Example::
///
///     response = label_response("📁", size=48)
///     if response.double_clicked:
///         open_folder()
#[pyfunction]
#[pyo3(signature = (text, size=None))]
unsafe fn label_response(text: &str, size: Option<f32>) -> PyResult<Response> {
    let ui = current_ui(&UI)?;
    let response = ui.add(egui::Label::new(sized_text(text, size)).sense(egui::Sense::click()));
    Ok(response.into())
}

/// Shows a text that looks selected when selected is True, and returns a Response: clicked,
/// double_clicked, secondary_clicked and hovered. A double click is also a click.
///
/// Args:
///     selected (bool): show the text as selected
///
///     text (str): the text
///
///     size (float): font size of the text. Default is the size of the body text
///
/// Example::
///
///     response = selectable_label_response(name == selected.value, name)
///     if response.clicked:
///         selected.value = name
///     if response.double_clicked:
///         open_file(name)
#[pyfunction]
#[pyo3(signature = (selected, text, size=None))]
unsafe fn selectable_label_response(selected: bool, text: &str, size: Option<f32>) -> PyResult<Response> {
    let ui = current_ui(&UI)?;
    Ok(ui.selectable_label(selected, sized_text(text, size)).into())
}

/// Parses "Cmd+Shift+ArrowUp" into the modifiers and the key
fn parse_shortcut(shortcut: &str) -> PyResult<(egui::Modifiers, egui::Key)> {
    let mut modifiers = egui::Modifiers::NONE;
    let mut key = None;
    for part in shortcut.split('+').map(str::trim) {
        match part.to_lowercase().as_str() {
            // the command key on macOS, ctrl elsewhere
            "cmd" | "command" => modifiers |= egui::Modifiers::COMMAND,
            "ctrl" | "control" => modifiers |= egui::Modifiers::CTRL,
            "shift" => modifiers |= egui::Modifiers::SHIFT,
            "alt" | "option" => modifiers |= egui::Modifiers::ALT,
            _ => {
                key = Some(egui::Key::from_name(part).ok_or_else(|| {
                    PyValueError::new_err(format!(
                        "Unknown key '{}' in '{}'. Keys are named like A, 1, Enter, Escape, Space, Tab, Backspace, Delete, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, F1",
                        part, shortcut
                    ))
                })?)
            }
        }
    }
    let key = key.ok_or_else(|| PyValueError::new_err(format!("No key in '{}'", shortcut)))?;
    Ok((modifiers, key))
}

/// True if the key was pressed during the frame with these modifiers. Cmd and Ctrl must match,
/// Shift and Alt pressed in addition are ignored, so "Enter" is also Shift+Enter.
///
/// Args:
///     shortcut (str): a key with optional modifiers: "Enter", "ArrowDown", "Cmd+ArrowUp",
///         "Shift+Tab". Cmd is the command key on macOS and ctrl elsewhere
///
///     when_typing (bool): also when a text field has the focus. Default is False, so the arrows
///         move the cursor of the text field instead of triggering the shortcut
///
/// Example::
///
///     if key_pressed("Enter"):
///         open_selection()
///     if key_pressed("Cmd+ArrowUp"):
///         go_to_parent()
#[pyfunction]
#[pyo3(signature = (shortcut, when_typing=false))]
unsafe fn key_pressed(shortcut: &str, when_typing: bool) -> PyResult<bool> {
    let (modifiers, key) = parse_shortcut(shortcut)?;
    let ctx = panel_parent_ui(&UI)?.ctx().clone(); // no widget: the central panel is not opened
    if !when_typing && (ctx.text_edit_focused() || crate::terminal::terminal_focused(&ctx)) {
        return Ok(false);
    }
    // copy, cut and paste reach egui as events, not as keys
    if modifiers == egui::Modifiers::COMMAND && matches!(key, egui::Key::C | egui::Key::X | egui::Key::V) && ctx.input_mut(|i| pyegui_core::clipboard::take_shortcut(i, key)) {
        return Ok(true);
    }
    Ok(ctx.input(|i| {
        // Windows: egui-winit turns Shift+Delete into a Cut event and the key itself is not seen
        let shift_delete = cfg!(windows)
            && key == egui::Key::Delete
            && modifiers.shift
            && !modifiers.command
            && i.modifiers.shift
            && !i.modifiers.command
            && i.events.iter().any(|e| matches!(e, egui::Event::Cut));
        shift_delete || (i.key_pressed(key) && i.modifiers.matches_logically(modifiers))
    }))
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<RGBA>()?;
    m.add_function(wrap_pyfunction!(colored_label, m)?)?;
    m.add_function(wrap_pyfunction!(selectable_label_clicked, m)?)?;
    m.add_function(wrap_pyfunction!(columns, m)?)?;
    m.add_function(wrap_pyfunction!(color_edit_button_rgba, m)?)?;
    m.add_function(wrap_pyfunction!(drag_angle, m)?)?;
    m.add_function(wrap_pyfunction!(dnd_drag_source, m)?)?;
    m.add_function(wrap_pyfunction!(dnd_drop_zone, m)?)?;
    m.add_function(wrap_pyfunction!(radio_clicked, m)?)?;
    m.add_function(wrap_pyfunction!(available_width, m)?)?;
    m.add_function(wrap_pyfunction!(available_height, m)?)?;
    m.add_function(wrap_pyfunction!(set_width, m)?)?;
    m.add_function(wrap_pyfunction!(set_min_width, m)?)?;
    m.add_function(wrap_pyfunction!(set_max_width, m)?)?;
    m.add_function(wrap_pyfunction!(set_height, m)?)?;
    m.add_function(wrap_pyfunction!(set_min_height, m)?)?;
    m.add_function(wrap_pyfunction!(set_max_height, m)?)?;
    m.add_function(wrap_pyfunction!(set_text_scale, m)?)?;
    m.add_function(wrap_pyfunction!(scroll_to_cursor, m)?)?;
    m.add_function(wrap_pyfunction!(is_enabled, m)?)?;
    m.add_function(wrap_pyfunction!(is_visible, m)?)?;
    m.add_function(wrap_pyfunction!(ui_contains_pointer, m)?)?;
    m.add_function(wrap_pyfunction!(interactive, m)?)?;
    m.add_function(wrap_pyfunction!(segmented_control, m)?)?;
    m.add_function(wrap_pyfunction!(segmented_buttons, m)?)?;
    m.add_function(wrap_pyfunction!(text_width, m)?)?;
    m.add_function(wrap_pyfunction!(pointer_pos, m)?)?;
    m.add_function(wrap_pyfunction!(pointer_pressed, m)?)?;
    m.add_function(wrap_pyfunction!(mouse_button_pressed, m)?)?;
    m.add_function(wrap_pyfunction!(typed_text, m)?)?;
    m.add_function(wrap_pyfunction!(modifiers, m)?)?;
    m.add_function(wrap_pyfunction!(draw_rect, m)?)?;
    m.add_function(wrap_pyfunction!(scroll_to_rect, m)?)?;
    m.add_function(wrap_pyfunction!(pixels_per_point, m)?)?;
    m.add_function(wrap_pyfunction!(menu_image_button, m)?)?;
    m.add_function(wrap_pyfunction!(menu_image_text_button, m)?)?;
    m.add_function(wrap_pyfunction!(image_button_clicked, m)?)?;
    m.add_function(wrap_pyfunction!(switch, m)?)?;
    m.add_function(wrap_pyfunction!(badge, m)?)?;
    m.add_class::<Response>()?;
    m.add_function(wrap_pyfunction!(label_response, m)?)?;
    m.add_function(wrap_pyfunction!(selectable_label_response, m)?)?;
    m.add_function(wrap_pyfunction!(key_pressed, m)?)?;
    Ok(())
}
