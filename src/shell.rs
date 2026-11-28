//! The shell of a quick app: `macshell` (the sidebar of three slots, the body column of a top bar, a Dock and a
//! bottom bar, the chrome and the background of the window) and `macbar` (a bar of three slots). The layout math,
//! the tokens `shell.*` and the drawing of a bar are in `pyegui_core::shell`; here are the kwargs, the Python
//! functions turned into closures and the native effects of the window.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

use eframe::egui::{self, Align, Id, Layout, Margin, Rect, Sense, Ui, UiBuilder};
use pyegui_core::shell::{self as core_shell, Background, BarOptions, Buttons, Chrome, Shell, ShellTokens};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyDict, PyList, PyTuple};

use crate::backdrop_image::{self, Lum};
use crate::dock::Dock;
use crate::layout::{self, RegionBox, Side, Tokens};
use crate::{current_ui, kwarg, panel_parent_ui, run_nested_update_func, Bool, UI};

/// The shell values given in a dict of keyword args (`tint`, `controls_offset`...: see
/// `pyegui_core::shell::FIELDS`). `strict`: a key that is not a shell value is an error.
pub(crate) fn shell_tokens(kwargs: Option<&Bound<'_, PyDict>>, strict: bool) -> PyResult<ShellTokens> {
    let mut tokens = ShellTokens::default();
    let Some(kwargs) = kwargs else { return Ok(tokens) };
    for (key, value) in kwargs.iter() {
        let name: String = key.extract()?;
        match core_shell::field_of_kwarg(&name) {
            Some(path) => {
                if !value.is_none() {
                    let json = crate::style::py_to_json(&value)?;
                    tokens.set(path, &json).map_err(PyValueError::new_err)?;
                }
            }
            None if strict => {
                let names: Vec<&str> = core_shell::FIELDS.iter().map(|(_, kw)| *kw).collect();
                return Err(PyValueError::new_err(format!("unknown shell value '{name}': the values are {names:?}")));
            }
            None => {}
        }
    }
    Ok(tokens)
}

/// A value of the shell in its JSON form as a Python value (an array is a tuple, so that it can be given back)
fn json_to_py<'py>(py: Python<'py>, value: &serde_json::Value) -> PyResult<Bound<'py, PyAny>> {
    use serde_json::Value;
    Ok(match value {
        Value::Null => py.None().into_bound(py),
        Value::Bool(b) => pyo3::types::PyBool::new(py, *b).to_owned().into_any(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.into_pyobject(py)?.into_any(),
            None => n.as_f64().unwrap_or(0.0).into_pyobject(py)?.into_any(),
        },
        Value::String(text) => text.into_pyobject(py)?.into_any(),
        Value::Array(items) => PyTuple::new(py, items.iter().map(|v| json_to_py(py, v)).collect::<PyResult<Vec<_>>>()?)?.into_any(),
        Value::Object(map) => {
            let dict = PyDict::new(py);
            for (key, value) in map {
                dict.set_item(key, json_to_py(py, value)?)?;
            }
            dict.into_any()
        }
    })
}

/// `Context.set_shell`: the values of the user, over the call of macshell. A value None forgets it; `reset` forgets
/// them all first.
pub(crate) fn set_user_values(kwargs: Option<&Bound<'_, PyDict>>, reset: bool) -> PyResult<()> {
    let mut user = if reset { ShellTokens::default() } else { core_shell::user() };
    if let Some(kwargs) = kwargs {
        for (key, value) in kwargs.iter() {
            let name: String = key.extract()?;
            let Some(path) = core_shell::field_of_kwarg(&name) else {
                let names: Vec<&str> = core_shell::FIELDS.iter().map(|(_, kw)| *kw).collect();
                return Err(PyValueError::new_err(format!("unknown shell value '{name}': the values are {names:?}")));
            };
            let json = crate::style::py_to_json(&value)?;
            user.set(path, &json).map_err(PyValueError::new_err)?;
        }
    }
    core_shell::set_user(user);
    Ok(())
}

/// `Context.shell_values`: the values the shell shows for a theme, resolved (user, last call, rules, tokens,
/// defaults), with the last error of the background
pub(crate) fn shell_values<'py>(py: Python<'py>, dark: bool) -> PyResult<Bound<'py, PyDict>> {
    let s = core_shell::effective(dark);
    let d = PyDict::new(py);
    d.set_item("chrome", s.chrome.name())?;
    d.set_item("controls_offset", (core_shell::short(s.controls_offset.x), core_shell::short(s.controls_offset.y)))?;
    d.set_item("controls_size", core_shell::short(s.controls_size))?;
    d.set_item("controls_gap", core_shell::short(s.controls_gap))?;
    d.set_item("background", s.background.text().unwrap_or("none"))?;
    let kind = match s.background {
        Background::None => "none",
        Background::Backdrop(_) => "backdrop",
        Background::Image(_) => "image",
    };
    d.set_item("background_kind", kind)?;
    d.set_item("bar_height", core_shell::short(s.bar_height))?;
    d.set_item("tint", s.tint.map(|c| c.to_hex()))?;
    d.set_item("opacity", core_shell::short(s.opacity))?;
    d.set_item("blur", core_shell::short(s.blur))?;
    d.set_item("luminance", core_shell::short(s.luminance))?;
    d.set_item("contrast", core_shell::short(s.contrast))?;
    d.set_item("saturation", core_shell::short(s.saturation))?;
    d.set_item("transparency", core_shell::short(s.transparency))?;
    d.set_item("window_shadow", s.window_shadow)?;
    d.set_item("error", background_error())?;
    let user = PyDict::new(py);
    for (key, value) in core_shell::user().to_kwargs() {
        user.set_item(key, json_to_py(py, &value)?)?;
    }
    d.set_item("user", user)?;
    Ok(d)
}

/// Why the background of the shell cannot be shown, or None: the picture could not be read (the error of
/// set_backdrop_image) or its file does not exist; None for a backdrop or no background
fn background_error() -> Option<String> {
    let shown = EFFECTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|e| e.background.clone());
    match shown {
        Some(Background::Image(path)) => {
            let file = backdrop_image::to_path(&path);
            if !std::path::Path::new(&file).exists() {
                Some(format!("{file}: no such file"))
            } else {
                backdrop_image::error()
            }
        }
        _ => None,
    }
}

/// A slot is a function or a list (or a tuple) of functions
fn is_slot_function(value: &Bound<'_, PyAny>) -> bool {
    if value.is_instance_of::<PyList>() || value.is_instance_of::<PyTuple>() {
        return value.try_iter().is_ok_and(|items| items.flatten().all(|f| f.is_none() || f.is_callable()));
    }
    value.is_callable()
}

/// Draws a slot in `ui`: the function, or the functions of a list one after another (None items are skipped)
unsafe fn run_slot(ui: &mut Ui, slot: &Bound<'_, PyAny>) -> PyResult<()> {
    if slot.is_instance_of::<PyList>() || slot.is_instance_of::<PyTuple>() {
        for item in slot.try_iter()? {
            let item = item?;
            if !item.is_none() {
                run_nested_update_func(ui, item)?;
            }
        }
        return Ok(());
    }
    run_nested_update_func(ui, slot.clone())
}

// ---- what the shell asks of the window, once per frame

/// where the window buttons of the system are wanted this frame (macOS), None: where the system puts them
static BUTTONS_WANTED: Mutex<Option<Buttons>> = Mutex::new(None);
/// the buttons were moved by the shell: they go back when it no longer asks for it
static BUTTONS_MOVED: AtomicBool = AtomicBool::new(false);
static BUTTONS_READ: AtomicBool = AtomicBool::new(false);

/// Called before the update function of a frame of the main window
pub(crate) fn before_frame(_frame: &eframe::Frame) {
    #[cfg(target_os = "macos")]
    if !BUTTONS_READ.load(Ordering::Relaxed) {
        // before the window is laid out the buttons may not be in their place yet: only a plausible place is kept
        let plausible = |b: &Buttons| b.left > 0.0 && b.top > 0.0 && b.top < 80.0 && b.spacing > b.size * 0.5 && b.size > 4.0;
        if let Some(buttons) = pyegui_core::window::window_buttons(_frame).filter(plausible) {
            core_shell::set_system_buttons(buttons);
            BUTTONS_READ.store(true, Ordering::Relaxed);
        }
    }
    let _ = &BUTTONS_READ;
}

/// Called at the start of every frame, before the update function
pub(crate) fn begin_frame() {
    core_shell::set_sheet_factor(1.0);
    *BUTTONS_WANTED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Called after the update function of a frame of the main window: the window buttons of the system are put where
/// the shell wants them (macOS; AppKit puts them back when it lays the title bar out, so at every frame)
pub(crate) fn after_frame(_frame: &eframe::Frame) {
    let wanted = *BUTTONS_WANTED.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(target_os = "macos")]
    {
        let place = |b: Buttons| pyegui_core::window::place_window_buttons(_frame, b.left as f64, b.top as f64, b.spacing as f64);
        match wanted {
            Some(buttons) => {
                place(buttons);
                BUTTONS_MOVED.store(true, Ordering::Relaxed);
            }
            None if BUTTONS_MOVED.swap(false, Ordering::Relaxed) => place(core_shell::system_buttons()),
            None => {}
        }
    }
    let _ = (wanted, &BUTTONS_MOVED);
}

/// 0: the shell did not change the chrome, 1: system, 2: custom
static CHROME: AtomicU8 = AtomicU8::new(0);
static CHROME_WARNED: AtomicBool = AtomicBool::new(false);

fn apply_chrome(ctx: &egui::Context, chrome: Chrome) {
    let code = match chrome {
        Chrome::System => 1,
        Chrome::Custom => 2,
    };
    let before = CHROME.swap(code, Ordering::Relaxed);
    if before == code {
        return;
    }
    match chrome {
        Chrome::Custom => {
            crate::titlebar::set_custom(true);
            if cfg!(target_os = "macos") {
                if !layout::fullsize() && !CHROME_WARNED.swap(true, Ordering::Relaxed) {
                    log::warn!("shell.chrome is \"custom\": give chrome=\"custom\" to run_native, macOS cannot remove the title bar of a window that is open");
                }
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
            }
        }
        // back to the frame of the system only when the shell had removed it
        Chrome::System if before == 2 => {
            crate::titlebar::set_custom(false);
            if !cfg!(target_os = "macos") {
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
            }
        }
        Chrome::System => {}
    }
}

/// The effects given to the window last, to change them only when they change
#[derive(Clone, PartialEq)]
struct Effects {
    background: Background,
    dark: bool,
    /// per theme: opacity, blur, luminance, contrast, saturation
    light_values: [f32; 5],
    dark_values: [f32; 5],
}

static EFFECTS: Mutex<Option<Effects>> = Mutex::new(None);
/// the background shown by the shell, for macshell_state
static SHOWN_BACKGROUND: Mutex<Option<String>> = Mutex::new(None);

fn values(s: &Shell) -> [f32; 5] {
    [s.opacity, s.blur, s.luminance, s.contrast, s.saturation]
}

/// The background and its effects: a picture (set_backdrop_image), a native backdrop (set_backdrop) and the blur,
/// contrast and saturation of what is behind the window (macOS)
fn apply_effects(light: &Shell, dark_shell: &Shell, dark: bool) -> PyResult<()> {
    let current = if dark { dark_shell } else { light };
    let wanted = Effects { background: current.background.clone(), dark, light_values: values(light), dark_values: values(dark_shell) };
    *SHOWN_BACKGROUND.lock().unwrap_or_else(|e| e.into_inner()) = current.background.text().map(str::to_string);
    let mut slot = EFFECTS.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref() == Some(&wanted) {
        return Ok(());
    }
    let before = slot.replace(wanted.clone());
    let had_image = matches!(before.as_ref().map(|e| &e.background), Some(Background::Image(_)));
    let had_filter = before.as_ref().is_some_and(|e| !matches!(e.background, Background::Image(_)));
    let filter = |radius: f32, contrast: f32, saturation: f32| {
        *crate::PENDING_FILTER.lock().unwrap_or_else(|e| e.into_inner()) = Some((radius.round() as u32, contrast, saturation));
    };
    let no_image = || backdrop_image::set(None, (Lum::Value(1.0), Lum::Value(1.0)), (1.0, 1.0), 0.0, (1.0, 1.0), (0.0, 0.0), egui::Color32::TRANSPARENT, 1.0, "cover");
    match &wanted.background {
        Background::Image(path) => {
            if had_filter {
                filter(0.0, 1.0, 1.0);
                *crate::PENDING_BACKDROP.lock().unwrap_or_else(|e| e.into_inner()) = Some("none".to_string());
            }
            backdrop_image::set(
                Some(path),
                (Lum::Value(light.luminance), Lum::Value(dark_shell.luminance)),
                (light.saturation, dark_shell.saturation),
                current.blur,
                (light.contrast, dark_shell.contrast),
                (0.0, 0.0),
                egui::Color32::TRANSPARENT, // the tint of the shell is painted by macshell
                current.opacity,
                "cover",
            )?;
        }
        Background::Backdrop(name) => {
            if had_image {
                no_image()?;
            }
            if before.as_ref().map(|e| &e.background) != Some(&wanted.background) {
                *crate::PENDING_BACKDROP.lock().unwrap_or_else(|e| e.into_inner()) = Some(name.clone());
            }
            filter(current.blur, current.contrast, current.saturation);
        }
        Background::None => {
            if had_image {
                no_image()?;
            }
            if matches!(before.as_ref().map(|e| &e.background), Some(Background::Backdrop(_))) {
                *crate::PENDING_BACKDROP.lock().unwrap_or_else(|e| e.into_inner()) = Some("none".to_string());
            }
            let neutral = current.blur == 0.0 && current.contrast == 1.0 && current.saturation == 1.0;
            if had_filter || !neutral {
                filter(current.blur, current.contrast, current.saturation);
            }
        }
    }
    Ok(())
}

/// A width of the sidebar given by macshell_restore, applied by the next macshell
static PENDING_WIDTH: Mutex<Option<f32>> = Mutex::new(None);
/// The id of the panel of the sidebar drawn last, for macshell_state
static SIDEBAR_ID: Mutex<Option<Id>> = Mutex::new(None);

// ---- the bars

#[derive(Clone, Copy, PartialEq)]
enum Controls {
    /// no window buttons in the bar
    None,
    /// the buttons of the system are over the bar (macOS, content under the title bar): their room is kept
    System,
    /// the app draws the buttons (custom chrome off macOS)
    Drawn,
}

/// The three slots of a bar, from a function or from a dict {"left": f, "center": g, "right": h}
fn bar_slot<'py>(slot: &Bound<'py, PyAny>) -> PyResult<BarContent<'py>> {
    if let Ok(dict) = slot.cast::<PyDict>() {
        let get = |name: &str| -> PyResult<Option<Bound<'py, PyAny>>> { Ok(dict.get_item(name)?.filter(|v| !v.is_none())) };
        for key in dict.keys() {
            let key: String = key.extract()?;
            if !matches!(key.as_str(), "left" | "center" | "right") {
                return Err(PyValueError::new_err(format!("a bar is a function or a dict of 'left', 'center' and 'right', got '{key}'")));
            }
        }
        return Ok(BarContent::Slots(get("left")?, get("center")?, get("right")?));
    }
    if is_slot_function(slot) {
        return Ok(BarContent::Function(slot.clone()));
    }
    Err(PyTypeError::new_err("a slot of macshell is a function or a list of functions (or, for a bar, a dict of 'left', 'center' and 'right')"))
}

enum BarContent<'py> {
    Function(Bound<'py, PyAny>),
    Slots(Option<Bound<'py, PyAny>>, Option<Bound<'py, PyAny>>, Option<Bound<'py, PyAny>>),
}

/// A bar of the shell in `rect`: the background moves the window for a top bar, the room of the window buttons is
/// kept (or the buttons drawn), then the slot in a row centered in the height of the bar
#[allow(clippy::too_many_arguments)]
unsafe fn draw_bar(
    ui: &mut Ui,
    rect: Rect,
    margin: f32,
    slot: Option<&Bound<'_, PyAny>>,
    drag: bool,
    controls: Controls,
    shell: &Shell,
    id: Id,
) -> PyResult<()> {
    if drag {
        core_shell::drag_background(ui, rect, id.with("drag"));
    }
    let mut start = rect.left() + margin;
    match controls {
        Controls::System => {
            let buttons = BUTTONS_WANTED.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_else(core_shell::system_buttons);
            start = start.max(ui.ctx().content_rect().left() + buttons.right() + 10.0);
        }
        Controls::Drawn => {
            start = core_shell::draw_window_controls(ui, rect, start, shell.controls_offset, shell.controls_size, shell.controls_gap) + 10.0;
        }
        Controls::None => {}
    }
    let area = Rect::from_x_y_ranges(start..=(rect.right() - margin).max(start), rect.y_range());
    let mut child = ui.new_child(UiBuilder::new().id_salt(id.with("slot")).max_rect(area).layout(Layout::left_to_right(Align::Center)));
    child.shrink_clip_rect(rect);
    match slot.map(bar_slot).transpose()? {
        Some(BarContent::Function(f)) => run_slot(&mut child, &f),
        Some(BarContent::Slots(left, center, right)) => {
            let options = BarOptions { height: Some(area.height()), drag: false, ..Default::default() };
            draw_macbar(&mut child, id.with("bar"), &options, left, center, right)
        }
        None => Ok(()),
    }
}

/// A macbar whose slots are Python functions
unsafe fn draw_macbar(
    ui: &mut Ui,
    id: Id,
    options: &BarOptions,
    left: Option<Bound<'_, PyAny>>,
    center: Option<Bound<'_, PyAny>>,
    right: Option<Bound<'_, PyAny>>,
) -> PyResult<()> {
    let error: RefCell<Option<PyErr>> = RefCell::new(None);
    let call = |f: &Bound<'_, PyAny>, ui: &mut Ui| {
        if let Err(err) = run_slot(ui, f) {
            error.borrow_mut().get_or_insert(err);
        }
    };
    let mut l = |ui: &mut Ui| call(left.as_ref().unwrap(), ui);
    let mut c = |ui: &mut Ui| call(center.as_ref().unwrap(), ui);
    let mut r = |ui: &mut Ui| call(right.as_ref().unwrap(), ui);
    core_shell::macbar(
        ui,
        id,
        options,
        left.is_some().then_some(&mut l as &mut dyn FnMut(&mut Ui)),
        center.is_some().then_some(&mut c as &mut dyn FnMut(&mut Ui)),
        right.is_some().then_some(&mut r as &mut dyn FnMut(&mut Ui)),
    );
    match error.into_inner() {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// A bar of three slots that takes the width of the ui: `left` at the left, `center` in the middle of the bar
/// whatever the widths of the two others (pushed aside only when it would cover one of them, cut when there is not
/// room enough), `right` against the right edge. The widgets of a slot are put in a row, centered in the height of
/// the bar. In a top bar (in the top bars of macshell, or alone in a topbar_panel near the top of the window) every
/// place of the bar that no widget covers moves the window, and a double click zooms it like the title bar of the
/// system (on macOS what the settings of the system say: zoom, minimize or nothing).
///
/// A slot is a function, or a list (or tuple) of functions drawn one after another in its row.
///
/// Args:
///     left (Callable[[], None] | list[Callable[[], None]]): draws the left slot. Default is none
///
///     center (Callable[[], None] | list[Callable[[], None]]): draws the centered slot, a title for example.
///         Default is none
///
///     right (Callable[[], None] | list[Callable[[], None]]): draws the right slot. Default is none
///
/// Keyword args:
///
///     height (float): the height of the bar. Default is the height left in the ui when it is the one of a bar
///         (80 at most, as in a topbar_panel(exact_size=...) or a bar of macshell), else the height of a row
///
///     spacing (float): the space between the slots. Default is the item spacing
///
///     margin (float): the space at the left and at the right of the bar. Default is 0
///
///     drag (bool): the background moves the window. Default is True when the top of the bar is near the top of
///         the window (48 points at most), else False
///
///     id (str): an id for the bar, when two bars are drawn in the same ui. Default is from the place of the bar
///
/// Example::
///
///     def toolbar():
///         macbar(
///             left=[lambda: button_clicked("Back"), lambda: button_clicked("Forward")],
///             center=lambda: strong("Documents"),
///             right=lambda: text_edit_singleline(search),
///         )
///
///     def update_func(ctx):
///         topbar_panel(toolbar, exact_size=40)
#[pyfunction]
#[pyo3(signature = (left=None, center=None, right=None, **kwargs))]
unsafe fn macbar(
    left: Option<Bound<'_, PyAny>>,
    center: Option<Bound<'_, PyAny>>,
    right: Option<Bound<'_, PyAny>>,
    kwargs: Option<&Bound<'_, PyDict>>,
) -> PyResult<()> {
    for (name, slot) in [("left", &left), ("center", &center), ("right", &right)] {
        if slot.as_ref().is_some_and(|f| !f.is_none() && !is_slot_function(f)) {
            return Err(PyTypeError::new_err(format!("{name} must be a function or a list of functions")));
        }
    }
    let (left, center, right) = (left.filter(|f| !f.is_none()), center.filter(|f| !f.is_none()), right.filter(|f| !f.is_none()));
    let ui = current_ui(&UI)?;
    let id = match kwarg::<String>(kwargs, "id")? {
        Some(name) => ui.scope_id().with(("pyegui-macbar", name)),
        None => ui.next_auto_id().with("pyegui-macbar"),
    };
    let top = ui.available_rect_before_wrap().top();
    let drag = kwarg::<bool>(kwargs, "drag")?.unwrap_or_else(|| core_shell::is_top_bar(top, ui.ctx().content_rect().top()));
    let options = BarOptions {
        height: kwarg::<f32>(kwargs, "height")?,
        spacing: kwarg::<f32>(kwargs, "spacing")?,
        drag,
        margin: kwarg::<f32>(kwargs, "margin")?.unwrap_or(0.0),
    };
    draw_macbar(ui, id, &options, left, center, right)
}

/// A slot given to macshell: None when it is None
fn slot<'py>(value: Option<Bound<'py, PyAny>>) -> Option<Bound<'py, PyAny>> {
    value.filter(|v| !v.is_none())
}

/// The whole window of a quick app in one call, laid out in the right order (it draws panels: call it first in
/// the update function, see rule 4): a sidebar as tall as the window at the left, made of three slots
/// (`sidetopbar`, `sidebody`, `sidebottombar`), then the body column: `bodytopbar`, `body` and `bodybottombar`. A
/// slot that is None is not drawn (the sidebar is not drawn when its three slots are None). The boxes are the ones
/// of the layout rules (sidebar_panel, topbar_panel, bottombar_panel: gap, margin, rounding, outline and its parts
/// outline_width, outline_color, outline_shown, sheet, see Context.set_layout): the sidebar is the region
/// `sidebar`, `bodytopbar` the region `topbar` and `bodybottombar` the region `bottombar`; the bars of the sidebar
/// (`sidetopbar`, `sidebottombar`) are inside its box and have no box of their own. All of them can be changed at
/// any frame (Context.set_layout(merge=True, sidebar=dict(...)) or the tokens `layout.<region>.*`).
///
/// A slot is a function, or a list (or tuple) of functions drawn one after another in the same ui (in a row for a
/// bar). A bar slot (`sidetopbar`, `sidebottombar`, `bodytopbar`, `bodybottombar`) may also be a dict
/// `{"left": f, "center": g, "right": h}`, drawn as a macbar, whose values are functions or lists of functions too. The four bars are `shell.bar_height` high (40). The
/// background of the two top bars moves the window and a double click zooms it (on macOS as the settings of the
/// system say); the widgets keep their clicks.
///
/// The body is a Dock: give `dock=` (a Dock created once outside update_func; the central view is a
/// DockPane(..., central=True) of it, which the user can redock around the other panes or merge in tabs), or `body`
/// a Dock or a function drawn in the central area. `hide_single_tab_bar=True` hides the tab bar of a zone that holds
/// a single tab (DockPane(..., hide_tab=True) does it for one pane).
///
/// The window: with `shell.chrome = "custom"` (the token, or chrome="custom") the app draws the whole window: give
/// chrome="custom" to run_native too, which makes the window transparent and removes the title bar of the system. On
/// macOS the window buttons of the system stay (fullsize_content) and their room is kept at the left of the first top
/// bar (the one of the sidebar, or the one of the body when the sidebar is hidden); elsewhere macshell draws them
/// there (window_controls) and the edges of the window resize it (Windows). With run_native(fullsize_content=True)
/// on macOS the room of the buttons is kept too.
///
/// Args:
///     sidetopbar, sidebody, sidebottombar (Callable[[], None] | dict): the slots of the sidebar
///
///     bodytopbar, body, bodybottombar (Callable[[], None] | dict | Dock): the slots of the body column
///
/// Keyword args:
///
///     dock (Dock): the body. Default is `body`
///
///     hide_single_tab_bar (bool): sets the option of the dock, see Dock. Default leaves the dock as it is
///
///     sidebar_shown (Bool): the sidebar is shown when sidebar_shown.value is True (a toggle button sets it).
///         Default is always shown
///
///     sidebar_width (float): the width of the sidebar the first time. Default is 240
///
///     sidebar_min, sidebar_max (float): the narrowest and the widest the user can make it. Default is 180 and 480
///
///     sidebar_resizable (bool): the right edge of the sidebar resizes it. Default is True
///
///     id (str): the prefix of the ids of the panels, for two shells in one app (windows). Default is "macshell"
///
///     chrome, controls_offset, controls_size, controls_gap, background, bar_height, tint, opacity, blur,
///         luminance, contrast, saturation, transparency, window_shadow: the values of the shell the app gives (its defaults). A value
///         is looked up in this order: the values of the user (Context.set_shell, given back by macshell_restore), then
///         this call, then the rules (Context.set_layout(shell=dict(...))), then the style tokens `shell.*` (see
///         Context.set_style_tokens, Context.load_style_sheet), then the defaults. Context.shell_values() gives the
///         values resolved:
///
///     - chrome (str): "system" (the frame of the system) or "custom" (the app draws the window)
///     - controls_offset (tuple[float, float]): moves the window buttons (close, minimize, zoom) by (x, y): on
///       macOS the buttons of the system, elsewhere the ones macshell draws. Default is (0, 0)
///     - controls_size (float), controls_gap (float): the diameter of the drawn buttons (12) and the space between
///       two buttons (8; on macOS the system buttons keep their spacing unless it is given)
///     - background (str): "backdrop" (the native effect of the platform: liquid glass on macOS 26, vibrancy on an older macOS, mica on Windows),
///       the name of a backdrop (see Backdrop: "vibrancy", "acrylic"...), the path of a picture, or "none".
///       A backdrop needs a transparent window (chrome="custom", transparent=True or a backdrop in run_native)
///     - bar_height (float): the height of the four bars. Default is 40
///     - tint (color | tuple[color, color]): a color laid over the whole window under the content, the glass
///       tint; a pair is (light, dark)
///     - opacity (float): the opacity of the picture of the background, 0 to 1. Default is 1
///     - blur (float): the blur of the picture, or of what is behind the window for a backdrop (macOS)
///     - luminance, contrast, saturation (float | tuple[float, float]): the filters of the picture (the ones of
///       Context.set_backdrop_image); contrast and saturation also act on what is behind a backdrop (macOS).
///       A pair is (light, dark)
///     - window_shadow (bool): the shadow the system draws around the window (macOS). False for none. Default is True
///     - transparency (float): how much of the sheet of the boxes lets the background through, 0 (the opacity of
///       the rules) to 1 (clear). Default is 0
///
/// What changes the window (the backdrop, the picture, the filters) is applied when it changes, not at every frame.
///
/// An almost transparent window (the desktop seen through it, the boxes drawn over it) needs these three values
/// together, in a style sheet or in the call::
///
///     "shell.background": "none",
///     "shell.effect.tint": "#00000001",
///     "shell.window_shadow": false,
///
/// `"none"` removes the native effect and the picture. A tint of `#00000001` (alpha 1 of 255) and not `#00000000`:
/// with an alpha of 0 there is no tint at all, with an alpha of 1 the tint is laid over the whole surface, which stays
/// clear to the eye. `window_shadow` false is needed with that tint: the system draws the shadow and the dark edge of
/// the window from the pixels that are not clear, so a tint of any alpha over the whole window gives the shadow and
/// the edge of an opaque window when the shadow is not turned off (macOS).
///
/// What the user changes (a background, a tint, a slider of blur) goes to Context.set_shell(...), not to this call:
/// those values are the user's, they win over the call and are kept between runs. The keyword args of this call
/// are what the app wants when the user chose nothing. A picture that cannot be shown is told by
/// Context.shell_values()["error"].
///
/// Keeping it between runs (run_native(..., persist_id=...)): the width of the sidebar is kept by egui on its own;
/// macshell_state(dock) gives the width, the layout of the dock and the values of the user, to put in
/// ctx.save_state(), and macshell_restore(saved, dock, panes=all_panes) gives them back on the first frame.
///
/// Example::
///
///     files = DockPane("Files", files_ui, central=True, hide_tab=True)
///     all_panes = [files, DockPane("Info", info_ui, closable=True)]
///     dock = Dock(DockContainer("horizontal", all_panes))
///     shown = Bool(True)
///
///     def update_func(ctx):
///         if not started:
///             macshell_restore((ctx.load_state() or {}).get("shell"), dock, panes=all_panes)
///         macshell(
///             sidetopbar=lambda: label(""),
///             sidebody=lambda: sidebar_section("Favoris", favorites_ui),
///             sidebottombar={"left": lambda: small("12 Go libres")},
///             bodytopbar={"left": [back_button, forward_button], "center": lambda: strong("Documents"), "right": search_field},
///             dock=dock,
///             hide_single_tab_bar=True,
///             sidebar_shown=shown,
///             background="backdrop",
///             transparency=0.3,
///         )
///         ctx.save_state({"shell": macshell_state(dock)})
///
///     run_native("App", update_func, chrome="custom", persist_id="me.app")
#[pyfunction]
#[pyo3(signature = (sidetopbar=None, sidebody=None, sidebottombar=None, bodytopbar=None, body=None, bodybottombar=None, **kwargs))]
#[allow(clippy::too_many_arguments)]
unsafe fn macshell(
    py: Python<'_>,
    sidetopbar: Option<Bound<'_, PyAny>>,
    sidebody: Option<Bound<'_, PyAny>>,
    sidebottombar: Option<Bound<'_, PyAny>>,
    bodytopbar: Option<Bound<'_, PyAny>>,
    body: Option<Bound<'_, PyAny>>,
    bodybottombar: Option<Bound<'_, PyAny>>,
    kwargs: Option<&Bound<'_, PyDict>>,
) -> PyResult<()> {
    let (sidetopbar, sidebody, sidebottombar) = (slot(sidetopbar), slot(sidebody), slot(sidebottombar));
    let (bodytopbar, bodybottombar) = (slot(bodytopbar), slot(bodybottombar));
    let body = slot(kwargs.and_then(|k| k.get_item("dock").ok().flatten())).or(slot(body));
    let prefix = kwarg::<String>(kwargs, "id")?.unwrap_or_else(|| "macshell".to_string());

    let root = panel_parent_ui(&UI)?;
    let ctx = root.ctx().clone();
    let dark = root.visuals().dark_mode;

    // the values of the shell, then what they change in the window
    let call = shell_tokens(kwargs, false)?;
    let light = core_shell::resolve(&call, false);
    let dark_shell = core_shell::resolve(&call, true);
    let shell = if dark { dark_shell.clone() } else { light.clone() };
    apply_chrome(&ctx, shell.chrome);
    apply_effects(&light, &dark_shell, dark)?;
    {
        // the shadow of the window follows shell.window_shadow when it changes
        static SHADOW: Mutex<Option<bool>> = Mutex::new(None);
        let wanted = if dark { dark_shell.window_shadow } else { light.window_shadow };
        let mut last = SHADOW.lock().unwrap_or_else(|e| e.into_inner());
        if *last != Some(wanted) && (last.is_some() || !wanted) {
            *crate::PENDING_SHADOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(wanted);
        }
        *last = Some(wanted);
    }
    core_shell::set_sheet_factor(1.0 - shell.transparency);
    if let Some(tint) = shell.tint {
        // under the panels, which come after
        root.painter().rect_filled(root.max_rect(), 0.0, tint);
    }

    let macos = cfg!(target_os = "macos");
    let custom = shell.chrome == Chrome::Custom || crate::titlebar::is_custom();
    let controls = if macos && layout::fullsize() {
        if shell.controls_moved {
            let buttons = core_shell::system_buttons().moved(shell.controls_offset, shell.controls_gap_given);
            *BUTTONS_WANTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(buttons);
        }
        Controls::System
    } else if !macos && custom {
        Controls::Drawn
    } else {
        Controls::None
    };
    let bar_height = shell.bar_height;

    // the sidebar, as tall as the window: first, so that the bars of the body are at its right
    let has_sidebar = sidetopbar.is_some() || sidebody.is_some() || sidebottombar.is_some();
    let shown_holder = kwarg::<Py<Bool>>(kwargs, "sidebar_shown")?;
    let shown = shown_holder.as_ref().is_none_or(|b| b.borrow(py).value);
    let controls_in_sidebar = has_sidebar && shown;
    if has_sidebar {
        let salt = format!("{prefix}.sidebar");
        let panel_id = root.scope_id().with_salt(egui::IdSalt::new(salt.as_str()));
        *SIDEBAR_ID.lock().unwrap_or_else(|e| e.into_inner()) = Some(panel_id);
        if let Some(width) = PENDING_WIDTH.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let rect = Rect::from_min_size(root.max_rect().min, egui::vec2(width, root.max_rect().height()));
            ctx.data_mut(|d| d.insert_persisted(panel_id, egui::containers::panel::PanelState { outer_rect: rect }));
        }
        let mut panel = egui::Panel::left(salt.as_str())
            .resizable(kwarg::<bool>(kwargs, "sidebar_resizable")?.unwrap_or(true))
            .default_size(kwarg::<f32>(kwargs, "sidebar_width")?.unwrap_or(240.0))
            .min_size(kwarg::<f32>(kwargs, "sidebar_min")?.unwrap_or(180.0));
        panel = panel.max_size(kwarg::<f32>(kwargs, "sidebar_max")?.unwrap_or(480.0));
        let margin = layout::resolve("sidebar", &Tokens::default()).inner_margin;
        let options = RegionBox { expanded: shown_holder.as_ref().map(|b| b.clone_ref(py)), inner_margin: Some(Margin::ZERO), ..Default::default() };
        let top_controls = if controls_in_sidebar { controls } else { Controls::None };
        let id = Id::unique((prefix.as_str(), "sidebar"));
        layout::show_region(py, panel, Side::Left, "sidebar", &Tokens::default(), options, |ui| {
            let full = ui.max_rect();
            let top = (sidetopbar.is_some() || top_controls != Controls::None).then_some(bar_height);
            let bottom = sidebottombar.is_some().then_some(bar_height);
            let (top_rect, body_rect, bottom_rect) = core_shell::column_split(full, top, bottom);
            if let Some(rect) = top_rect {
                draw_bar(ui, rect, margin, sidetopbar.as_ref(), true, top_controls, &shell, id.with("top"))?;
            }
            if let Some(f) = &sidebody {
                let inner = Margin {
                    left: margin as i8,
                    right: margin as i8,
                    top: if top_rect.is_some() { 0 } else { margin as i8 },
                    bottom: if bottom_rect.is_some() { 0 } else { margin as i8 },
                };
                let area = body_rect - inner;
                let mut child = ui.new_child(UiBuilder::new().id_salt(id.with("body")).max_rect(area).layout(Layout::top_down(Align::Min)));
                child.shrink_clip_rect(body_rect);
                run_slot(&mut child, f)?;
            }
            if let Some(rect) = bottom_rect {
                draw_bar(ui, rect, margin, sidebottombar.as_ref(), false, Controls::None, &shell, id.with("bottom"))?;
            }
            Ok(())
        })?;
    }

    // the bars of the body column
    let body_controls = if controls_in_sidebar { Controls::None } else { controls };
    let bars = [
        (bodytopbar.as_ref(), Side::Top, "topbar", body_controls),
        (bodybottombar.as_ref(), Side::Bottom, "bottombar", Controls::None),
    ];
    for (slot, side, region, controls) in bars {
        if slot.is_none() && controls == Controls::None {
            continue;
        }
        let salt = format!("{prefix}.{region}");
        let panel = match side {
            Side::Top => egui::Panel::top(salt.as_str()),
            _ => egui::Panel::bottom(salt.as_str()),
        };
        let margin = layout::resolve(region, &Tokens::default()).inner_margin;
        let options = RegionBox { inner_margin: Some(Margin::ZERO), content_height: Some(bar_height), ..Default::default() };
        let top = side == Side::Top;
        let id = Id::unique((prefix.as_str(), region));
        layout::show_region(py, panel, side, region, &Tokens::default(), options, |ui| {
            let size = egui::vec2(ui.available_width(), bar_height);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            draw_bar(ui, rect, margin, slot, top, controls, &shell, id)
        })?;
    }

    // the body: the dock, or a function, in the central area
    match body {
        Some(body) => {
            if let Ok(dock) = body.cast::<Dock>() {
                if let Some(hide) = kwarg::<bool>(kwargs, "hide_single_tab_bar")? {
                    dock.borrow_mut().set_hide_single_tab_bar(hide);
                }
                crate::dock::dock_area(py, dock.clone().unbind())
            } else if is_slot_function(&body) {
                let ui = current_ui(&UI)?;
                run_slot(ui, &body)
            } else {
                Err(PyTypeError::new_err("the body of macshell is a Dock, a function or a list of functions"))
            }
        }
        None => Ok(()),
    }
}

/// What macshell keeps between two runs, to give to ctx.save_state(): the width of the sidebar, the layout of the
/// dock (dock.save()), the values of the user (Context.set_shell: the background, the tint, the filters... the user
/// chose) and the background the shell shows. Give it back with macshell_restore on the first frame.
///
/// The keyword args of macshell and the tokens of a style sheet are not saved: they are the app's and it gives them
/// again at the next run. Only what went through Context.set_shell is the user's.
///
/// The layout of the dock names its panes by their titles; a pane the user closed is not in it (see the `panes`
/// of macshell_restore).
///
/// Args:
///     dock (Dock): the dock of the body. Default is none: no layout in the state
///
/// Returns:
///     dict: {"sidebar_width": float | None, "dock": dict | None, "values": dict (the keyword args of
///         Context.set_shell), "background": str | None (the background shown, for information)}
///
/// Example::
///
///     ctx.save_state({"shell": macshell_state(dock), "theme": theme.value})
#[pyfunction]
#[pyo3(signature = (dock=None))]
unsafe fn macshell_state<'py>(py: Python<'py>, dock: Option<Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyDict>> {
    let state = PyDict::new(py);
    let id = *SIDEBAR_ID.lock().unwrap_or_else(|e| e.into_inner());
    let width = match (id, panel_parent_ui(&UI)) {
        (Some(id), Ok(ui)) => egui::containers::panel::PanelState::load(ui.ctx(), id).map(|s| s.size().x),
        _ => None,
    };
    state.set_item("sidebar_width", width)?;
    let layout = match dock.filter(|d| !d.is_none()) {
        Some(dock) => Some(dock.call_method0("save")?),
        None => None,
    };
    state.set_item("dock", layout)?;
    let values = PyDict::new(py);
    for (key, value) in core_shell::user().to_kwargs() {
        values.set_item(key, json_to_py(py, &value)?)?;
    }
    state.set_item("values", values)?;
    state.set_item("background", SHOWN_BACKGROUND.lock().unwrap_or_else(|e| e.into_inner()).clone())?;
    Ok(state)
}

/// Gives back what macshell_state kept: the width of the sidebar (at the next macshell), the layout of the dock
/// (dock.load(layout, panes=panes)) and the values of the user (they replace the ones of Context.set_shell). The
/// values of the user come before the keyword args of macshell, so a restored background wins over the one the app
/// passes at every frame; Context.shell_values() gives them back (its "user" dict) to set the widgets of the app. A
/// state that is None, damaged or from an older version is ignored; its "background" (the one shown) is not given
/// back, only its "values".
///
/// `panes` is for the dock: the saved layout names its panes by their titles and is rebuilt from the panes of the
/// dock as it is now plus the ones of `panes`; a pane of the layout found in neither is left out. Give the panes the
/// app can add to the dock later (dock.add_pane), the ones that are not in the Dock it creates at startup: without
/// them, a pane the user had opened is lost at the next run. A pane the user had closed is not in the layout, so it
/// is closed after the restore too (the app brings it back with dock.add_pane). Giving every pane of the app (a
/// DockPane list made once, like the dock) is the simple way.
///
/// Args:
///     state (dict | None): what macshell_state returned
///
///     dock (Dock): the dock of the body. Default is none
///
///     panes (list[DockPane]): the panes the layout may use besides the ones of the dock, see Dock.load. Default is
///         none: only the panes of the dock
///
/// Returns:
///     bool: the layout of the dock was applied
///
/// Example::
///
///     if not started.value:
///         macshell_restore((ctx.load_state() or {}).get("shell"), dock, panes=all_panes)
///         started.value = True
#[pyfunction]
#[pyo3(signature = (state, dock=None, panes=None))]
fn macshell_restore(state: Option<Bound<'_, PyAny>>, dock: Option<Bound<'_, PyAny>>, panes: Option<Bound<'_, PyAny>>) -> PyResult<bool> {
    let Some(state) = state.as_ref().and_then(|s| s.cast::<PyDict>().ok()) else { return Ok(false) };
    if let Some(width) = state.get_item("sidebar_width")?.and_then(|w| w.extract::<f32>().ok()) {
        if width.is_finite() && width > 0.0 {
            *PENDING_WIDTH.lock().unwrap_or_else(|e| e.into_inner()) = Some(width);
        }
    }
    // "background" is the one shown, for information: only "values" (the values of the user) is given back
    if let Some(values) = state.get_item("values")?.and_then(|v| v.cast_into::<PyDict>().ok()) {
        // a value that is not known or not valid (another version) is skipped, the others are kept
        let mut user = ShellTokens::default();
        for (key, value) in values.iter() {
            let (Ok(name), Ok(json)) = (key.extract::<String>(), crate::style::py_to_json(&value)) else { continue };
            if let Some(path) = core_shell::field_of_kwarg(&name) {
                let _ = user.set(path, &json);
            }
        }
        core_shell::set_user(user);
    }
    let mut loaded = false;
    if let (Some(dock), Some(layout)) = (dock.filter(|d| !d.is_none()), state.get_item("dock")?.filter(|l| !l.is_none())) {
        let kwargs = PyDict::new(state.py());
        if let Some(panes) = panes.filter(|p| !p.is_none()) {
            kwargs.set_item("panes", panes)?;
        }
        loaded = dock.call_method("load", (layout,), Some(&kwargs))?.extract()?;
    }
    Ok(loaded)
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(macshell, m)?)?;
    m.add_function(wrap_pyfunction!(macbar, m)?)?;
    m.add_function(wrap_pyfunction!(macshell_state, m)?)?;
    m.add_function(wrap_pyfunction!(macshell_restore, m)?)?;
    Ok(())
}
