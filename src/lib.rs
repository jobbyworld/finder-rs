#![allow(static_mut_refs)]

use chrono::{Datelike, NaiveDate};
use eframe::egui::{FontData, FontDefinitions, FontFamily};
use eframe::{self, egui};
use egui_extras;
use log::debug;
use pyo3::call::PyCallArgs;
use pyo3::prelude::*;
use pyo3::{
    exceptions::{PyOSError, PyRuntimeError, PyValueError},
    types::{PyAny, PyBool, PyDict, PyInt, PyString},
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::{fs, ptr};

mod columns;
mod debuglog;
mod cursor;
mod containers;
mod icons;
mod layout;
mod dock;
mod tab_view;
mod grid;
mod files;
mod markdown;
#[cfg(feature = "pdf")]
mod markdown_pdf;
mod native_dnd;
mod path;
#[cfg(feature = "pdf")]
mod pdf;
#[cfg(feature = "pdf")]
mod pdf_view;
mod backdrop_image;
mod image_view;
mod plot;
mod style;
mod table;
mod table_view;
mod tags;
mod property_set;
mod frontmatter;
mod embed;
mod base;
mod vues;
mod settings;
mod shell;
#[cfg(feature = "terminal")]
mod terminal;
mod titlebar;
mod viewport;
mod transfer;
mod tree;
mod watcher;
mod widgets;

// state

pub(crate) static mut UI: *mut Vec<*mut egui::Ui> = ptr::null_mut();
static mut APP_MUTEX: Mutex<()> = Mutex::new(());
// central panel is opened lazily, so panels added before any widget take the window's borders
static mut CENTRAL: Option<Box<CentralPanelState>> = None;
// backdrop requested by Context.set_backdrop, applied on the next frame
pub(crate) use pyegui_core::shell::PENDING_BACKDROP;
/// the shadow of the window requested by Context.set_window_shadow or run_native(window_shadow=...), applied on the next frame
pub(crate) use pyegui_core::shell::PENDING_SHADOW;
/// the inner margin of the central panel given to set_central_margin, else the 8 points of egui
static CENTRAL_MARGIN: Mutex<Option<egui::Margin>> = Mutex::new(None);
/// the radius given to set_backdrop_blur, applied to the window at the next frame
pub(crate) static PENDING_BLUR: Mutex<Option<u32>> = Mutex::new(None);
/// the blur, the contrast and the saturation of what is behind the window (macOS), asked by the shell
pub(crate) use pyegui_core::shell::PENDING_FILTER;
// the state of the app as JSON: what was saved by the last run, and what the next save writes
static LOADED_STATE: Mutex<Option<String>> = Mutex::new(None);
static PENDING_STATE: Mutex<Option<String>> = Mutex::new(None);
const STATE_KEY: &str = "pyegui_state";

struct CentralPanelState {
    panel_ui: egui::Ui,
    prepared: egui::frame::Prepared,
}

/// The content rectangle of the central panel of this frame, once opened
pub(crate) unsafe fn central_content_rect() -> Option<egui::Rect> {
    (*(&raw const CENTRAL)).as_ref().map(|c| c.prepared.content_ui.max_rect())
}

// messages

static APP_MUTEX_ERR: &'static str = "run_simple_native has been called on a separate thread";
pub(crate) static UI_PTR_NULL_ERR: &'static str = "UI ptr is null. This is likely to be a problem with pyegui";
pub(crate) static UI_STACK_ERR: &'static str = "UI stack is empty. This is likely to be a problem with pyegui";
pub(crate) static UI_CALL_OUTSIDE_UPDATE_FUNC: &'static str = "UI functions should be called only within update_fun and on the same thread. update_fun should only be called by run_simple_native";

// classes

/// Context object that controls global aspects of your app
///
/// Usage::
///
///     def update_func(ctx):
///         ctx.set_light_theme
///         heading("Using light theme even if system's is dark")
///
///     run_native("My app", update_func)
#[pyclass]
struct Context(egui::Context);

#[pymethods]
impl Context {
    /// True when theme is light
    #[getter]
    fn is_light_theme(&self) -> bool {
        self.0.theme() == egui::Theme::Light
    }

    /// True when theme is dark
    #[getter]
    fn is_dark_theme(&self) -> bool {
        self.0.theme() == egui::Theme::Dark
    }

    /// The style a theme is drawn with now, as plain data: what the widgets take their colors, strokes,
    /// corners and fonts from. Read it to document or to compare styles; to change it use `set_style`.
    ///
    /// Args:
    ///     theme (str): "light" or "dark". Default is the theme shown now
    ///
    /// Colors are "#rrggbbaa" strings, a stroke is (width, color), a shadow is (offset_x, offset_y, blur, spread, color).
    /// The dict has the keys `theme`, `colors` (panel, window, text edit and code backgrounds, links, selection, ...),
    /// `widgets` (for `noninteractive`, `inactive`, `hovered`, `active` and `open`: `fill`, `weak_fill`, `stroke`,
    /// `fg_stroke` (the color of the text and icons), `rounding`, `expansion`), `window` (stroke, rounding, shadows),
    /// `fonts` (the name of a text style to (size, family)), `spacing`, `tabs` and `pill_tabs` (the look of the tabs
    /// of a `Dock` or a `tab_view`: fills, texts, strokes, sizes, `outline` ("separate" or "joined"), `radius`, `foot`,
    /// `top_gap`, `icon_size`, `font_size`, `close_stroke`, `arrow_hovered_fill`, `arrow_active_fill`; None where the theme decides),
    /// `files.name_size` and `path.breadcrumb_size` (None when not set),
    /// `layout` (the regions whose resize handle has style tokens: `resize_stroke`, `resize_hover_stroke`,
    /// `resize_active_stroke`, None where not given).
    ///
    /// Example::
    ///
    ///     s = ctx.style_snapshot("dark")
    ///     print(s["widgets"]["hovered"]["weak_fill"], s["colors"]["text_edit_bg"])
    #[pyo3(signature = (theme=None))]
    fn style_snapshot<'py>(&self, py: Python<'py>, theme: Option<&str>) -> PyResult<Bound<'py, PyDict>> {
        let theme = match theme {
            None => self.0.theme(),
            Some("light") => egui::Theme::Light,
            Some("dark") => egui::Theme::Dark,
            Some(other) => return Err(PyValueError::new_err(format!("Unknown theme '{other}', expected light or dark"))),
        };
        let style = self.0.style_of(theme);
        let v = &style.visuals;
        let dark = theme == egui::Theme::Dark;
        let hex = |c: egui::Color32| format!("#{:02x}{:02x}{:02x}{:02x}", c.r(), c.g(), c.b(), c.a());
        let stroke = |s: egui::Stroke| (s.width, hex(s.color));
        let shadow = |s: egui::Shadow| (s.offset[0], s.offset[1], s.blur, s.spread, hex(s.color));
        let out = PyDict::new(py);
        out.set_item("theme", if theme == egui::Theme::Dark { "dark" } else { "light" })?;

        let colors = PyDict::new(py);
        colors.set_item("panel", hex(v.panel_fill))?;
        colors.set_item("window", hex(v.window_fill))?;
        colors.set_item("text_edit_bg", hex(v.extreme_bg_color))?;
        colors.set_item("striped_bg", hex(v.faint_bg_color))?;
        colors.set_item("code_bg", hex(v.code.bg_color))?;
        colors.set_item("text", hex(v.widgets.noninteractive.fg_stroke.color))?;
        colors.set_item("strong_text", hex(v.strong_text_color()))?;
        colors.set_item("weak_text", hex(v.weak_text_color()))?;
        colors.set_item("hyperlink", hex(v.hyperlink_color))?;
        colors.set_item("selection_bg", hex(v.selection.bg_fill))?;
        colors.set_item("selection_stroke", hex(v.selection.stroke.color))?;
        colors.set_item("warn", hex(v.warn_fg_color))?;
        colors.set_item("error", hex(v.error_fg_color))?;
        colors.set_item("cursor", hex(v.text_cursor.stroke.color))?;
        colors.set_item("separator", hex(v.widgets.noninteractive.bg_stroke.color))?;
        out.set_item("colors", colors)?;

        let widgets = PyDict::new(py);
        for (name, w) in [
            ("noninteractive", &v.widgets.noninteractive),
            ("inactive", &v.widgets.inactive),
            ("hovered", &v.widgets.hovered),
            ("active", &v.widgets.active),
            ("open", &v.widgets.open),
        ] {
            let d = PyDict::new(py);
            d.set_item("fill", hex(w.bg_fill))?;
            d.set_item("weak_fill", hex(w.weak_bg_fill))?;
            d.set_item("stroke", stroke(w.bg_stroke))?;
            d.set_item("fg_stroke", stroke(w.fg_stroke))?;
            d.set_item("rounding", w.corner_radius.nw)?;
            d.set_item("expansion", w.expansion)?;
            widgets.set_item(name, d)?;
        }
        out.set_item("widgets", widgets)?;

        let window = PyDict::new(py);
        window.set_item("stroke", stroke(v.window_stroke))?;
        window.set_item("rounding", v.window_corner_radius.nw)?;
        window.set_item("menu_rounding", v.menu_corner_radius.nw)?;
        window.set_item("shadow", shadow(v.window_shadow))?;
        window.set_item("popup_shadow", shadow(v.popup_shadow))?;
        out.set_item("window", window)?;

        let fonts = PyDict::new(py);
        for (name, font) in &style.text_styles {
            fonts.set_item(name.to_string(), (font.size, font.family.to_string()))?;
        }
        out.set_item("fonts", fonts)?;

        let spacing = PyDict::new(py);
        let sp = &style.spacing;
        spacing.set_item("item_spacing", (sp.item_spacing.x, sp.item_spacing.y))?;
        spacing.set_item("button_padding", (sp.button_padding.x, sp.button_padding.y))?;
        spacing.set_item("interact_size", (sp.interact_size.x, sp.interact_size.y))?;
        spacing.set_item("slider_width", sp.slider_width)?;
        spacing.set_item("icon_width", sp.icon_width)?;
        spacing.set_item(
            "button_padding_radius",
            pyegui_core::context_style::padding(theme == egui::Theme::Dark, None).radius_factor.unwrap_or(0.0),
        )?;
        out.set_item("spacing", spacing)?;

        // the tabs of a Dock or a TabView: what they are drawn with now (tokens, else defaults)
        for (key, pill) in [("tabs", false), ("pill_tabs", true)] {
            let l = pyegui_core::tabs::look(v, pill, Default::default());
            let d = PyDict::new(py);
            d.set_item("bar_fill", hex(l.bar_fill))?;
            d.set_item("active_fill", hex(l.active_fill))?;
            d.set_item("inactive_fill", hex(l.inactive_fill))?;
            d.set_item("hovered_fill", hex(l.hovered_fill))?;
            d.set_item("active_text", hex(l.active_text))?;
            d.set_item("inactive_text", hex(l.inactive_text))?;
            d.set_item("active_stroke", stroke(l.active_stroke))?;
            d.set_item("inactive_stroke", stroke(l.inactive_stroke))?;
            d.set_item("spacing", l.spacing)?;
            d.set_item("title_spacing", l.title_spacing)?;
            d.set_item("bar_height", l.bar_height)?;
            d.set_item("outline", l.outline.name())?;
            d.set_item("radius", l.radius)?;
            // None: the radius of the corners of the tab, between 4 and 8
            d.set_item("foot", l.foot)?;
            d.set_item("top_gap", l.top_gap)?;
            d.set_item("icon_size", l.icon_size)?;
            d.set_item("font_size", l.font_size)?;
            // None: the stroke of the widgets of the theme
            d.set_item("close_stroke", l.close_stroke.map(stroke))?;
            // None: the fills of the buttons of the theme
            d.set_item("arrow_hovered_fill", l.arrow_hovered_fill.map(hex))?;
            d.set_item("arrow_active_fill", l.arrow_active_fill.map(hex))?;
            out.set_item(key, d)?;
        }

        // the lines and the open symbol of the grids and trees
        let g = pyegui_core::grid_style::look(v);
        let d = PyDict::new(py);
        d.set_item("row_line", stroke(g.row_line))?;
        d.set_item("column_line", stroke(g.column_line))?;
        d.set_item("guide_line", stroke(g.guide_line))?;
        d.set_item("guide_radius", g.guide_radius)?;
        d.set_item("chevron", g.chevron.name())?;
        d.set_item("chevron_color", hex(g.chevron_color))?;
        d.set_item("chevron_hover_color", hex(g.chevron_hover_color))?;
        d.set_item("chevron_size", g.chevron_size)?;
        out.set_item("grid", d)?;

        let files = PyDict::new(py);
        files.set_item("name_size", pyegui_core::files::name_size(dark))?;
        files.set_item("list_icon_size", pyegui_core::files::list_icon_size(dark))?;
        files.set_item("tree_icon_size", pyegui_core::files::tree_icon_size(dark))?;
        out.set_item("files", files)?;

        let path = PyDict::new(py);
        path.set_item("breadcrumb_size", pyegui_core::path::breadcrumb_size(dark))?;
        out.set_item("path", path)?;

        // the titles of the sections of a sidebar (`sidebar_section`)
        let l = pyegui_core::section::look(&style);
        let d = PyDict::new(py);
        d.set_item("text", hex(l.text))?;
        d.set_item("font_size", l.font_size)?;
        d.set_item("height", l.height)?;
        d.set_item("gap", l.gap)?;
        d.set_item("uppercase", l.uppercase)?;
        d.set_item("chevron", l.chevron.name())?;
        d.set_item("chevron_size", l.chevron_size)?;
        out.set_item("section", d)?;

        // the fill of the popups: the token, or the window fill when there is none
        let d = PyDict::new(py);
        for (name, kind) in [
            ("dropdown_fill", pyegui_core::popup_style::Kind::Dropdown),
            ("menu_fill", pyegui_core::popup_style::Kind::Menu),
            ("tooltip_fill", pyegui_core::popup_style::Kind::Tooltip),
            ("window_fill", pyegui_core::popup_style::Kind::Window),
        ] {
            d.set_item(name, hex(pyegui_core::popup_style::fill(&style, kind).unwrap_or(v.window_fill)))?;
        }
        out.set_item("popups", d)?;

        // the tokens given to a context (only the ones that are set): contexts.<context>.<state>.<field>
        let contexts = PyDict::new(py);
        for (name, context) in pyegui_core::context_style::CONTEXTS {
            let states = PyDict::new(py);
            for (index, state) in pyegui_core::context_style::STATES.iter().enumerate() {
                let t = pyegui_core::context_style::tokens(dark, context, index);
                let f = PyDict::new(py);
                if let Some(c) = t.fill { f.set_item("fill", hex(c))?; }
                if let Some(c) = t.weak_fill { f.set_item("weak_fill", hex(c))?; }
                if let Some(s) = t.stroke { f.set_item("stroke", stroke(s))?; }
                if let Some(s) = t.fg_stroke { f.set_item("fg_stroke", stroke(s))?; }
                if let Some(r) = t.rounding { f.set_item("rounding", r.nw)?; }
                if let Some(e) = t.expansion { f.set_item("expansion", e)?; }
                if !f.is_empty() {
                    states.set_item(*state, f)?;
                }
            }
            if !states.is_empty() {
                contexts.set_item(name, states)?;
            }
        }
        out.set_item("contexts", contexts)?;

        // the resize handles of the panels given by the tokens (only the regions that have one):
        // layout.<region>.resize_stroke / resize_hover_stroke / resize_active_stroke, None where not given
        let layout = PyDict::new(py);
        for region in pyegui_core::sheet::REGIONS {
            if let Some(r) = pyegui_core::sheet::resize_strokes(region, dark) {
                let d = PyDict::new(py);
                d.set_item("resize_stroke", r.idle.map(stroke))?;
                d.set_item("resize_hover_stroke", r.hover.map(stroke))?;
                d.set_item("resize_active_stroke", r.active.map(stroke))?;
                layout.set_item(region, d)?;
            }
        }
        out.set_item("layout", layout)?;
        Ok(out)
    }

    /// Changes any value of the style of a theme by its path, the same paths as the dict of `style_snapshot`
    /// (`colors.panel`, `widgets.hovered.weak_fill`, `widgets.active.stroke`, `window.rounding`, `fonts.Body`,
    /// `spacing.item_spacing`, `tabs.active_fill`, `tabs.font_size`, `pill_tabs.spacing`, `grid.guide_line`,
    /// `grid.chevron`, `files.name_size`, `path.breadcrumb_size`, `popups.dropdown_fill`...). The widgets of a context (`menu`, `dropdown`, `sidebar`, `topbar`, `bottombar`, `window`) have their own tokens `<context>.<state>.<field>`, e.g. `menu.hovered.weak_fill`, looked up before `widgets.<state>.<field>`; `<context>.button_padding` (x, y) and `<context>.button_padding_radius` give the padding of their buttons, `spacing.button_padding_radius` does it for the whole app: a factor of the rounding of the buttons that the padding at the left and at the right is at least (a round button needs room for its corners). The fill of the popups is an RGBA color whose alpha is the transparency: `popups.dropdown_fill` (the list of a combo box), `popups.menu_fill` (menus and context menus) `popups.tooltip_fill` (tooltips) and `popups.window_fill` (windows and modals, while `colors.window` is the fill under the whole window of the app), e.g. `{"popups.dropdown_fill": "#1e1e2e80"}` for a half transparent dropdown. The sheet of a region of the layout is a token too: `layout.sidebar.sheet` (also `topbar`, `bottombar`, `central`, `dock`) and `layout.sheet` for all of them, RGBA colors like `"#1e1e2ecc"`; the sheet of a call or of the rules of the region (`set_layout`) comes first. The outline, the rounding and the margin of a region are tokens too:
    /// `layout.<region>.outline` (a stroke, or "none"), its parts alone `layout.<region>.outline_width` (a number),
    /// `layout.<region>.outline_color` (a color) and `layout.<region>.outline_shown` (true or false: a switch that keeps
    /// the width and the color), `layout.<region>.rounding` and `layout.<region>.margin` (the space between the box and
    /// the window or the next box instead of the one of the gap: a number, [x, y] or [left, right, top, bottom]),
    /// `layout.<region>.gap` (the gap of the boxes, which also gives their margin when no margin is set; for the dock the gap between the panes) and `layout.<region>.inner_margin` (the margin inside the box; for the dock inside a pane), numbers looked up after the call and the rules of `set_layout` (region rules, then global rules, then these tokens: region first, then `layout.gap` and `layout.inner_margin`)
    /// (`layout.outline`, `layout.outline_width`... for all of them); a top or bottom bar is a box only when its sheet is given (`layout.topbar.sheet`), else it is the glass with
    /// no box (the look of finder.py), and the line between a `top_panel`/`bottom_panel`/`left_panel` and the rest is
    /// `layout.<region>.outline` when the call gives no `separator_stroke`. The edge that resizes a panel of a region
    /// is drawn with `layout.<region>.resize_stroke` at rest (a stroke, or "none" for no line), `layout.<region>.resize_hover_stroke`
    /// under the mouse and `layout.<region>.resize_active_stroke` while dragged (`layout.resize_stroke`... for all the regions;
    /// not given, the strokes of the hovered and active widgets of the theme). The titles of `sidebar_section` read `section.text`,
    /// `section.font_size`, `section.height`, `section.gap`, `section.uppercase`, `section.chevron` ("hover", "always", "none")
    /// and `section.chevron_size`. The tabs of a `Dock` and of a `tab_view` read the
    /// `tabs.*` (classic tabs) and `pill_tabs.*` tokens: the fills, texts and strokes of the tabs (`active_fill`, `inactive_fill`,
    /// `hovered_fill`, `active_text`, `inactive_text`, `active_stroke`, `inactive_stroke`, `bar_fill`), their sizes (`spacing`,
    /// `title_spacing`, `bar_height`, `radius` of the top corners, `top_gap` above the tabs, `icon_size`, `font_size`), `close_stroke` (the
    /// close cross when the mouse is not on it), `arrow_hovered_fill` and `arrow_active_fill` (the scroll arrows of a full bar),
    /// and `outline`: `"separate"` (the tab and its pane are two lines that meet at the bottom of the bar, the look of a
    /// `Dock`) or `"joined"` (one line around the active tab and its pane with concave feet of radius `foot`, the look of the
    /// dock of finder-rs); the defaults of the other tab tokens follow the outline. A `Dock` draws the `"separate"` outline.
    /// The shell (`macshell`, `macbar`) reads the `shell.*` tokens: `shell.chrome` ("system" or "custom": the app draws the
    /// whole window), `shell.controls.offset` ((x, y) moved from where the window buttons are: on macOS the buttons of the
    /// system, elsewhere the ones macshell draws), `shell.controls.size` and `shell.controls.gap` (the drawn buttons, and the
    /// space between two buttons), `shell.background` ("backdrop" for the native effect of the platform, the name of a
    /// `Backdrop`, the path of a picture, or "none"), `shell.bar_height` (the four bars, 40), and the effects of the
    /// background: `shell.effect.tint` (a color over the whole window under the content), `shell.effect.opacity` (of the
    /// picture), `shell.effect.blur` (of the picture, or of what is behind the window on macOS), `shell.effect.luminance`,
    /// `shell.window_shadow` (false: no shadow of the system around the window, macOS; for an almost transparent window
    /// use `shell.background` `"none"`, `shell.effect.tint` `"#00000001"` and not `"#00000000"`, and `shell.window_shadow` false),
    /// `shell.effect.contrast`, `shell.effect.saturation` (the filters of `set_backdrop_image`; a pair (light, dark) is
    /// allowed for them and for the tint) and `shell.effect.transparency` (how much of the sheets of the boxes lets the
    /// background through, 0 to 1). The values of the user (`set_shell`), the call of macshell and
    /// `set_layout(shell=dict(...))` come before these tokens.
    /// Only the given paths are changed. Colors are "#rrggbb[aa]", (r, g, b[, a]);
    /// a stroke is (width, color); a rounding or a size is a float; a font is (size, family) or a size.
    ///
    /// Args:
    ///     theme (str): "light" or "dark"
    ///     tokens (dict): path to value
    ///
    /// Returns the list of the paths that are not known (nothing is raised for them).
    ///
    /// Example::
    ///
    ///     ctx.set_style_tokens("dark", {"widgets.hovered.weak_fill": "#3a3a4aff", "widgets.inactive.rounding": 8})
    fn set_style_tokens(&self, theme: &str, tokens: &Bound<'_, PyDict>) -> PyResult<Vec<String>> {
        let theme = match theme {
            "light" => egui::Theme::Light,
            "dark" => egui::Theme::Dark,
            other => return Err(PyValueError::new_err(format!("Unknown theme '{other}', expected light or dark"))),
        };
        // one implementation for Python and Rust: the dict becomes JSON values, read by pyegui_core::sheet
        let mut map = serde_json::Map::new();
        for (key, value) in tokens.iter() {
            map.insert(key.extract::<String>()?, style::py_to_json(&value)?);
        }
        pyegui_core::sheet::try_apply_tokens(&self.0, theme, &map).map_err(PyValueError::new_err)
    }

    /// Sets light theme. Default is system's
    fn set_light_theme(&self) {
        self.0.set_theme(egui::ThemePreference::Light);
    }

    /// Sets dark theme. Default is system's
    fn set_dark_theme(&self) {
        self.0.set_theme(egui::ThemePreference::Dark);
    }

    /// Sets system's theme if it has been changed.
    fn set_system_theme(&self) {
        self.0.set_theme(egui::ThemePreference::System);
    }

    /// Tell egui which fonts to use.
    ///
    /// The default egui fonts only support latin and cyrillic alphabets, but you can call this to install additional fonts that support e.g. Japanese characters.
    ///
    /// The new fonts will become active at the start of the next pass. This will overwrite the existing fonts.
    ///  
    /// Example::
    ///
    ///   def update_func(ctx):
    ///     ctx.set_font("NotoSansJP-VariableFont_wght.ttf")
    ///     heading("天気の子")
    fn set_font(&self, source: String) -> PyResult<()> {
        let buf = fs::read(&source).map_err(|e| {
            eprintln!("Cannot open '{}': {}", source, e.to_string());
            e
        })?;

        let mut fonts = app_fonts(style::theme_state().glass.is_some());
        fonts.font_data.insert(
            source.clone(),
            Arc::new(
                // .ttf and .otf supported
                FontData::from_owned(buf),
            ),
        );
        fonts
            .families
            .get_mut(&FontFamily::Monospace)
            .unwrap()
            .push(source.clone());

        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, source);

        self.0.set_fonts(fonts);
        MODERN_FONTS.store(style::theme_state().glass.is_some(), Ordering::Relaxed);

        Ok(())
    }

    /// Returns the state saved by the previous run with save_state(), or None the first time (or
    /// without persist_id in run_native). Call it on the first frame, before drawing.
    ///
    /// Example::
    ///
    ///     def update_func(ctx):
    ///         if not started:
    ///             saved = ctx.load_state() or {}
    ///             theme.value = saved.get("theme", 0)
    ///             started = True
    fn load_state(&self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        let text = LOADED_STATE.lock().ok().and_then(|s| s.clone());
        let Some(text) = text else { return Ok(None) };
        match py.import("json")?.call_method1("loads", (text,)) {
            Ok(state) => Ok(Some(state.unbind())),
            Err(err) => {
                log::warn!("Cannot read the saved state: {}", err);
                Ok(None)
            }
        }
    }

    /// Remembers the state of the app, any value json can write (dict, list, str, numbers, bool,
    /// None), to give it back to load_state() at the next run. It is written to disk every 30
    /// seconds and when the window closes, only if run_native has a persist_id. The last call
    /// wins: call it every frame with the whole state, it is cheap, or only when it changes.
    ///
    /// Example::
    ///
    ///     ctx.save_state({"theme": theme.value, "folder": str(current_folder)})
    fn save_state(&self, py: Python<'_>, state: Bound<'_, PyAny>) -> PyResult<()> {
        let text: String = py.import("json")?.call_method1("dumps", (state,))?.extract()?;
        if let Ok(mut pending) = PENDING_STATE.lock() {
            *pending = Some(text);
        }
        Ok(())
    }

    /// Opens an URL with whatever the OS has registered for it: the browser for a http(s)
    /// address, or an installed application for its own scheme, e.g. "claude://..." for Claude
    /// Desktop.
    ///
    /// Args:
    ///     url (str): the address to open
    ///
    /// Example::
    ///
    ///     ctx.open_url("https://example.com")
    fn open_url(&self, url: &str) {
        open_url_native(url);
    }

    /// Copy the given text to the system clipboard.
    fn copy_text(&self, text: String) {
        self.0.copy_text(text);
    }

    /// Changes the style of the app. Only the given options are changed.
    ///
    /// The style is kept between frames, so this can be called once, for example on the first frame.
    ///
    /// Colors are (r, g, b), (r, g, b, a) or "#rrggbb[aa]". Strokes are (width, color).
    /// Shadows are False, (blur, color) or (offset_x, offset_y, blur, spread, color).
    ///
    /// Keyword args:
    ///
    ///     theme (str): "light" or "dark" to change only the style of this theme. Default changes both
    ///
    ///     rounding (float): corner radius of widgets, windows and menus
    ///
    ///     widget_rounding (float), window_rounding (float): corner radius of widgets or windows and menus only
    ///
    ///     panel_fill (color): background of the panels and the central panel
    ///
    ///     window_fill (color), window_stroke (stroke), window_shadow (shadow): look of windows, menus and popups
    ///
    ///     popup_shadow (shadow): shadow of menus, tooltips and combo boxes
    ///
    ///     button_fill (color), button_hover_fill (color), button_active_fill (color): background of buttons and other interactive widgets
    ///
    ///     button_stroke (stroke), button_hover_stroke (stroke): border of interactive widgets
    ///
    ///     text_color (color), hyperlink_color (color), selection_color (color)
    ///
    ///     extreme_bg_color (color): background of text edits, plots and scroll bars
    ///
    ///     faint_bg_color (color): background of striped rows
    ///
    ///     code_bg_color (color): background of code
    ///
    ///     item_spacing (tuple[float, float]), button_padding (tuple[float, float]), window_margin (float)
    ///
    ///     menu_margin (tuple[float, float]): horizontal and vertical space inside the menus
    ///
    ///     body_size (float), heading_size (float), monospace_size (float): font sizes
    ///
    ///     animation_time (float): duration of animations in seconds
    ///
    /// Example::
    ///
    ///     def update_func(ctx):
    ///         ctx.set_style(rounding=12, button_fill="#3b82f6", text_color=(240, 240, 240), body_size=15)
    #[pyo3(signature = (**kwargs))]
    fn set_style(&self, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let options = style::style_options_from_kwargs(kwargs)?;

        match options.theme {
            Some(theme) => self.0.style_mut_of(theme, |s| options.apply(s)),
            None => self.0.all_styles_mut(|s| options.apply(s)),
        }
        Ok(())
    }

    /// Sets the layout rules of the window: a few values given once, that the regions of the window
    /// (the sidebar, the top bar, the bottom bar, the central area and the dock) take and can override.
    /// Replaces the rules given before, or changes only the given values with merge=True (to tune them live,
    /// from a slider, at any frame). The same dict can be given to run_native as layout.
    ///
    /// Keyword args:
    ///
    ///     gap (float): space around the window and between two boxes: a side of a box that faces the window
    ///         gets the whole gap, a side that faces another box half of it (the other box gives the other half).
    ///         Default is 8
    ///
    ///     margin (float | tuple[float, float] | tuple[float, float, float, float]): the space between the
    ///         outline of a box and the edge of the window or of the box next to it, instead of the one the gap
    ///         gives: a number for the four sides, (x, y), or (left, right, top, bottom). Mostly given by region
    ///         (sidebar=dict(margin=0) puts the sidebar against the window). Default is none: the gap
    ///
    ///     rounding (float): corner radius of the boxes. Default is 12
    ///
    ///     outline (tuple[float, color] | str | bool): outline of the boxes and of the panes of the dock: (width,
    ///         color) gives its three parts below, "none" (or False, or 0) hides the line, True shows it. Default is a
    ///         thin translucent grey
    ///
    ///     outline_width (float): the width of the outline alone, the color coming from elsewhere. 0 draws no line
    ///
    ///     outline_color (color): the color of the outline alone
    ///
    ///     outline_shown (bool): False hides the outline and keeps its width and color, True shows it again: a
    ///         switch. A part given alone wins over the same part of `outline` in the same dict
    ///
    ///     sheet (color): the background inside the boxes (the rounded rectangles). Default is the
    ///         panel color of the theme
    ///
    ///     opacity (float): from 0 to 1, multiplies the opacity of the sheet. With a backdrop or a
    ///         transparent window what is behind shows through. Default is 1
    ///
    ///     background (color): global only. What is seen between the boxes, in the gaps and around them.
    ///         Default is the panel color of the theme; (0, 0, 0, 0) shows the backdrop of the window
    ///
    ///     inner_margin (float): space between the outline of a box and its content. Default is 12 for
    ///         the sidebar and 8 for the others
    ///
    ///     sidebar, topbar, bottombar, central, dock (dict): the same values (but background) for one
    ///         region only. With merge=True a region that is None forgets all its values. In the dict of the
    ///         dock: `margin` is the space around the dock (between the window or the boxes next to it and the
    ///         dock, a number, (x, y) or (left, right, top, bottom)); it replaces the margin of the central area
    ///         around a dock that fills it (macshell body included), so set it on `dock`, not on `central`.
    ///         `gap` is the gap between the panes of the dock (the gap_width of a Dock) and `inner_margin` the
    ///         space between the outline of a pane and its content (pane_margin); `sheet` is the background of
    ///         the panes and of their tabs. The same values are the tokens `layout.dock.margin`,
    ///         `layout.dock.sheet`... (gap and inner_margin are rules only). All of them are live:
    ///         `ctx.set_layout(merge=True, dock=dict(margin=(0, 8, 8, 8), gap=4, inner_margin=10))`
    ///
    ///     shell (dict): the values of macshell and macbar (chrome, controls_offset, background, tint,
    ///         transparency...: the keyword args of macshell), between the call of macshell and the style tokens
    ///         `shell.*` (the values of the user, Context.set_shell, come before the call)
    ///
    ///     merge (bool): the given values change the rules set before instead of replacing them: a value None
    ///         forgets it (`outline` forgets its three parts), what is left out is kept. Default is False
    ///
    /// A value is looked up in the call of the region (sidebar_panel(..., rounding=6)), then in the
    /// dict of the region, then in the global values, then in the style tokens (`layout.<region>.outline`,
    /// `layout.<region>.outline_width`, `layout.<region>.outline_color`, `layout.<region>.outline_shown`,
    /// `layout.<region>.rounding`, `layout.<region>.margin`, `layout.<region>.gap`, `layout.<region>.inner_margin`, `layout.<region>.sheet`, then the same `layout.*` for
    /// every region, see set_style_tokens), then in the defaults. Each part of the outline is looked up on its own.
    /// The regions of macshell: its sidebar is the region sidebar (its two bars are inside its box), its
    /// `bodytopbar` the region topbar and its `bodybottombar` the region bottombar. A key that is not known raises
    /// ValueError.
    ///
    /// Example::
    ///
    ///     ctx.set_layout(gap=8, rounding=12, opacity=0.9, sidebar=dict(opacity=0.6), dock=dict(rounding=8))
    ///     # live, from the sliders of a settings pane
    ///     ctx.set_layout(merge=True, sidebar=dict(margin=0, outline_width=2.0, outline_shown=shown.value))
    ///     ctx.set_layout(merge=True, topbar=dict(outline_color="#ff000080", rounding=None))
    #[pyo3(signature = (**kwargs))]
    fn set_layout(&self, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        match kwargs {
            Some(kwargs) => layout::set_rules(kwargs),
            None => Ok(()),
        }
    }

    /// The layout values a region is drawn with now: the rules of the region, the global rules, the style tokens
    /// and the defaults (the keyword args of a call of sidebar_panel... are not in it). Use it to set the
    /// widgets of a settings pane.
    ///
    /// Args:
    ///     region (str): "sidebar", "topbar", "bottombar", "central" or "dock"
    ///
    /// Keyword args:
    ///
    ///     dark (bool): the style tokens of the dark theme (True) or of the light one (False). Default is the
    ///         theme of the last frame
    ///
    /// Returns:
    ///     dict: gap (float), margin (tuple[int, int, int, int] (left, right, top, bottom), or None when the gap
    ///     gives it), rounding (float), outline_width (float), outline_color (str "#rrggbbaa"), outline_shown
    ///     (bool), outline (tuple[float, str]: the stroke drawn, width 0 when hidden), opacity (float),
    ///     inner_margin (float), sheet (str "#rrggbbaa" or None: the sheet given by the rules or the style
    ///     tokens, None when the theme decides)
    ///
    /// Example::
    ///
    ///     values = ctx.layout_values("sidebar")
    ///     width.value = values["outline_width"]
    #[pyo3(signature = (region, **kwargs))]
    fn layout_values<'py>(&self, py: Python<'py>, region: &str, kwargs: Option<&Bound<'py, PyDict>>) -> PyResult<Bound<'py, PyDict>> {
        layout::region_values(py, region, kwarg::<bool>(kwargs, "dark")?)
    }

    /// Restores the default style of both themes, and forgets the tokens of the tabs (`tabs.*`, `pill_tabs.*`), files (`files.*`), paths (`path.*`), grids (`grid.*`), popups (`popups.*`) and layout (`layout.*`).
    fn reset_style(&self) {
        pyegui_core::sheet::reset_tokens();
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            self.0.set_style_of(theme, style::default_style(theme));
        }
        if let Ok(mut theme) = style::THEME.lock() {
            *theme = style::ThemeState::default();
        }
        // the fonts of egui come back at the end of the frame, see sync_fonts
    }

    /// Applies a modern style looking like frosted glass, for both themes: translucent surfaces,
    /// the Inter font with semibold titles, and an accent color for the selection, links, active
    /// tabs and plots. With the system setting "Reduce transparency" (macOS), the surfaces are opaque.
    ///
    /// Works best with a backdrop effect: run_native(..., backdrop=Backdrop.MICA).
    /// It can be customized afterwards with set_style. reset_style removes it.
    ///
    /// Args:
    ///     tint (color): color of the glass. Default is white on light theme and smoked on dark theme
    ///
    ///     accent (color): color of the selection, links, active tabs and plots. Default is blue
    ///
    ///     mode (str): "partial": the panels and menus are glass, the content is an almost opaque
    ///         sheet, which is easier to read. "full": every surface is glass. Default is "partial"
    ///
    ///     opacity (float): multiplies the opacity of every surface: below 1 more transparent, above
    ///         1 more opaque. Default is 1, the levels of the style
    ///
    ///     panels (float): the opacity of the panels, the sidebars and the bars, from 0 (clear) to 1
    ///         (opaque), instead of the level of the style
    ///
    ///     windows (float): the opacity of the windows, menus and popups, from 0 to 1
    ///
    ///     content (float): the opacity of the sheet under the content in the partial mode, from 0 to 1
    ///
    ///     sidebar (float): the opacity of the left and right panels, instead of panels
    ///
    ///     bars (float): the opacity of the top and bottom panels, instead of panels
    ///
    ///     central (float): the opacity of the central area (what is drawn after the panels), in both
    ///         modes, instead of content. A DockPane(..., central=True) takes it too
    ///
    ///     dock (float): the opacity of the panes of the docks. Given, each pane is filled on its own and
    ///         the central area under the dock is left clear, so the dock and the central pane can
    ///         differ. Default: the panes are not filled, the central area is seen through them
    ///
    ///     background (float): the opacity of the glass under the whole window, seen in the gaps
    ///         between the panels and the panes. Default: nothing, the backdrop is seen there
    ///
    /// The surfaces stay opaque with the system setting "Reduce transparency". Call it again with
    /// other levels to change them, e.g. from a slider.
    ///
    /// Example::
    ///
    ///     def update_func(ctx):
    ///         ctx.set_glass_style(accent="#8b5cf6")
    ///         heading("Glass")
    ///
    ///     # more transparent everywhere, and clear panels
    ///     ctx.set_glass_style(mode="full", opacity=0.6, panels=0.15)
    ///
    ///     # one level per part of the window
    ///     ctx.set_glass_style(mode="full", sidebar=0.2, bars=0.5, central=0.85, dock=0.6, background=0.1)
    ///
    ///     run_native("Glass", update_func, backdrop=Backdrop.ACRYLIC)
    #[pyo3(signature = (tint=None, accent=None, mode="partial", opacity=1.0, panels=None, windows=None, content=None, sidebar=None, bars=None, central=None, dock=None, background=None))]
    #[allow(clippy::too_many_arguments)]
    fn set_glass_style(
        &self,
        tint: Option<&Bound<'_, PyAny>>,
        accent: Option<&Bound<'_, PyAny>>,
        mode: &str,
        opacity: f32,
        panels: Option<f32>,
        windows: Option<f32>,
        content: Option<f32>,
        sidebar: Option<f32>,
        bars: Option<f32>,
        central: Option<f32>,
        dock: Option<f32>,
        background: Option<f32>,
    ) -> PyResult<()> {
        let levels = style::GlassLevels {
            scale: opacity.max(0.0),
            panels,
            windows,
            content,
            sidebar,
            bars,
            central,
            dock,
            background,
        };
        let tint = tint.map(style::extract_color).transpose()?;
        let accent = accent
            .map(style::extract_color)
            .transpose()?
            .unwrap_or(style::DEFAULT_ACCENT);
        let mode = match mode {
            "partial" => style::GlassMode::Partial,
            "full" => style::GlassMode::Full,
            other => {
                return Err(PyValueError::new_err(format!(
                    "Unknown glass mode '{}', expected partial or full",
                    other
                )))
            }
        };

        if let Ok(mut theme) = style::THEME.lock() {
            theme.accent = Some(accent);
            theme.glass = Some(mode);
            theme.levels = levels;
            theme.tint = tint;
        }
        // Inter is installed at the end of the frame, see sync_fonts
        self.0
            .all_styles_mut(|s| style::modern_glass_style(s, tint, accent, mode, levels));
        Ok(())
    }

    /// Changes the accent color: selection, links, text cursor, active pill tabs and the plot
    /// items without a color.
    ///
    /// Example::
    ///
    ///     ctx.set_accent("#22c55e")
    fn set_accent(&self, color: &Bound<'_, PyAny>) -> PyResult<()> {
        let accent = style::extract_color(color)?;
        if let Ok(mut theme) = style::THEME.lock() {
            theme.accent = Some(accent);
        }
        self.0.all_styles_mut(|s| style::accent_style(s, accent));
        Ok(())
    }

    /// Asks for another call of update_func, for an animation: the app is otherwise drawn again
    /// only when something happens (mouse, keys, a timer of its own).
    ///
    /// Args:
    ///     after (float): wait this many seconds first. Default is 0, as soon as possible
    ///
    /// Example::
    ///
    ///     if time.monotonic() - started < 1.0:  # a fade of one second
    ///         ctx.request_repaint()
    #[pyo3(signature = (after=0.0))]
    fn request_repaint(&self, after: f64) {
        if after > 0.0 {
            self.0.request_repaint_after(std::time::Duration::from_secs_f64(after));
        } else {
            self.0.request_repaint();
        }
    }

    /// Changes the backdrop effect behind the window, for example to follow the theme.
    ///
    /// The window must have been created with a backdrop: run_native(..., backdrop=Backdrop.MICA).
    ///
    /// Args:
    ///     backdrop (str): same values as the backdrop argument of run_native
    ///
    /// Example::
    ///
    ///     ctx.set_dark_theme()
    ///     ctx.set_backdrop(Backdrop.MICA_DARK)
    fn set_backdrop(&self, backdrop: String) -> PyResult<()> {
        check_backdrop(&backdrop)?;

        *PENDING_BACKDROP
            .lock()
            .map_err(|_| PyRuntimeError::new_err("backdrop lock is poisoned"))? = Some(backdrop);
        self.0.request_repaint();
        Ok(())
    }

    /// Shows or hides the shadow the system draws around the window (macOS; applied at the next frame). The
    /// shadow follows the pixels of the window that are not clear: with a transparent window and a tint or a
    /// background of a tiny alpha over the whole surface, it is the one of an opaque window, with its dark edge.
    ///
    /// Args:
    ///     shown (bool): True for the shadow of the system, False for none
    ///
    /// Example::
    ///
    ///     ctx.set_window_shadow(False)
    fn set_window_shadow(&self, shown: bool) {
        *PENDING_SHADOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(shown);
        self.0.request_repaint();
    }

    /// Sets the inner margin of the central panel: the space between the panels and what is drawn
    /// after them. Default is the 8 points of egui; 0 lets the content (a Dock for example) reach
    /// the panels, and its own margins decide the gaps. Not used with layout rules, which lay out
    /// the central area themselves.
    ///
    /// Args:
    ///     margin (float | tuple[float, float, float, float]): the four sides, or (left, top, right, bottom)
    ///
    /// Example::
    ///
    ///     ctx.set_central_margin(0)
    ///     frame(lambda: dock_area(dock), outer_margin=6)  # the same gap on every side
    fn set_central_margin(&self, margin: &Bound<'_, PyAny>) -> PyResult<()> {
        let margin = style::extract_margin(margin, "margin")?;
        *CENTRAL_MARGIN
            .lock()
            .map_err(|_| PyRuntimeError::new_err("margin lock is poisoned"))? = Some(margin);
        self.0.request_repaint();
        Ok(())
    }

    /// Draws a picture under the whole window, as its backdrop, with a luminance, a saturation, a
    /// blur and an opacity. It is seen where nothing is drawn over it: with a transparent window and
    /// layout rules or a glass style that leave the background and the sheets clear or translucent,
    /// for example `set_layout(sheet=(0, 0, 0, 120))` or `set_glass_style(mode="full")`.
    ///
    /// The file is read by a thread and scaled down to 1920 pixels on its longest side, the window
    /// does not wait for it. Call it again with other settings to change the filters: the picture
    /// is read once, the filters are applied again to the copy (call it at every frame from a
    /// slider if you like). `None` removes the picture.
    ///
    /// Args:
    ///     source (str | None): a path or a `file://` uri (PNG, JPEG, GIF, WebP, BMP...), None to remove it
    ///
    /// Keyword args:
    ///     luminance (float | str | tuple): the brightness, 1.0 as it is, 0 black, up to 4. A pair
    ///     `(light, dark)` gives one value for the light theme and one for the dark theme, which is
    ///     followed when the theme changes. `"auto"` (alone or in the pair) measures the picture and
    ///     brings it to a brightness that suits the theme: lifted under the light theme, toned down
    ///     under the dark one. Default is 1.0
    ///
    ///     saturation (float | tuple): the strength of the colors, 1.0 as they are, 0 gray, up to 4.
    ///     A number or a pair `(light, dark)` like the luminance. Default is 1.0
    ///
    ///     blur (float): the radius of a gaussian blur in pixels, 0 is sharp. Default is 0
    ///
    ///     contrast (float | tuple): 1.0 as it is; less flattens the picture toward its mean
    ///     brightness, which keeps the text readable over a picture with bright and dark parts. A
    ///     number or a pair `(light, dark)`, from 0 to 2. Default is 1.0
    ///
    ///     scrim (float | tuple): a veil over the picture, from 0 (none) to 0.95: black under the dark
    ///     theme, white under the light one, which keeps the text readable without spoiling the
    ///     picture. A number, or a pair `(light, dark)`. Default is 0
    ///
    ///     opacity (float): from 0 (not seen, the backdrop effect shows) to 1. Default is 1.0
    ///
    ///     tint (color): a color laid over the picture, after the veil; its alpha is its strength, an alpha of 0
    ///     (the default) is none. The same color for both themes
    ///
    ///     fit (str): "cover" fills the window and crops, "contain" shows all of it, "stretch" deforms it,
    ///     "center" keeps its size. Default is "cover"
    ///
    /// Example::
    ///
    ///     ctx.set_backdrop_image("wallpaper.jpg", luminance=(1.0, 0.5), saturation=0.8, blur=12)
    ///     ctx.set_backdrop_image("wallpaper.jpg", luminance="auto", scrim=(0.1, 0.3))
    ///     ctx.set_backdrop_image("wallpaper.jpg", tint="#3366e640")  # a blue veil over the picture
    ///     ctx.set_backdrop_image(None)  # removed
    #[pyo3(signature = (source=None, luminance=None, saturation=None, blur=0.0, contrast=None, scrim=None, opacity=1.0, fit="cover", tint=None))]
    fn set_backdrop_image(
        &self,
        source: Option<&str>,
        luminance: Option<&Bound<'_, PyAny>>,
        saturation: Option<&Bound<'_, PyAny>>,
        blur: f32,
        contrast: Option<&Bound<'_, PyAny>>,
        scrim: Option<&Bound<'_, PyAny>>,
        opacity: f32,
        fit: &str,
        tint: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        let tint = tint.map(style::extract_color).transpose()?.unwrap_or(egui::Color32::TRANSPARENT);
        let luminance = luminance.map_or(Ok((backdrop_image::Lum::Value(1.0), backdrop_image::Lum::Value(1.0))), backdrop_image::lum_pair)?;
        let saturation = saturation.map_or(Ok((1.0, 1.0)), |v| backdrop_image::pair(v, "saturation"))?;
        let contrast = contrast.map_or(Ok((1.0, 1.0)), |v| backdrop_image::pair(v, "contrast"))?;
        let scrim = scrim.map_or(Ok((0.0, 0.0)), |v| backdrop_image::pair(v, "scrim"))?;
        backdrop_image::set(source, luminance, saturation, blur, contrast, scrim, tint, opacity, fit)?;
        self.0.request_repaint();
        Ok(())
    }

    /// Why the picture of `set_backdrop_image` could not be read, or None.
    fn backdrop_image_error(&self) -> Option<String> {
        backdrop_image::error()
    }

    /// Loads a style sheet (a JSON file, see `assets/style_sheets`) and applies the tokens of its "light" and
    /// "dark" sections to the two themes, the same as `set_style_tokens` for each (the lists of the JSON are the
    /// tuples of Python: nothing to convert). The stores of the tokens (`tabs.*`, `popups.*`, layout sheets,
    /// sections, `shell.*`, `files.*` and `path.*`) are forgotten first. The tokens are applied over the egui style
    /// of each theme as it is now: call it after `reset_style`, the accent and the glass, on the first frame and when the user changes the
    /// theme or the sheet. A value that is not valid is skipped (`set_style_tokens` raises for it). The "app"
    /// section is not read: it is the look of the app, read it from the JSON yourself.
    ///
    /// Args:
    ///     path (str): the path of the JSON file
    ///
    /// Returns:
    ///     list[str]: the tokens that are not known or whose value is not valid, prefixed by their theme
    ///     ("dark:colors.foo"); empty when all were applied
    ///
    /// Raises OSError when the file cannot be read and ValueError when it is not a style sheet.
    ///
    /// Example::
    ///
    ///     ctx.reset_style()
    ///     unknown = ctx.load_style_sheet("assets/style_sheets/macshell.json")
    fn load_style_sheet(&self, path: std::path::PathBuf) -> PyResult<Vec<String>> {
        let text = std::fs::read_to_string(&path).map_err(|e| pyo3::exceptions::PyOSError::new_err(format!("{}: {e}", path.display())))?;
        let sheet = pyegui_core::sheet::StyleSheet::parse(&text).map_err(|e| PyValueError::new_err(format!("{}: {e}", path.display())))?;
        let unknown = pyegui_core::sheet::apply_sheet(&self.0, &sheet);
        self.0.request_repaint();
        Ok(unknown)
    }

    /// Sets the values of the shell chosen by the user (a background, a tint, a blur picked in the settings of the
    /// app): they come before the keyword args of `macshell` (the app's defaults, given at every frame), the rules
    /// (`set_layout(shell=...)`) and the tokens `shell.*`. They are kept by `macshell_state` and given back by
    /// `macshell_restore`. The given values are merged with the ones set before; a value None forgets it (the
    /// call of macshell, the rules or the tokens give it again). Call it when the user changes a value, not at every
    /// frame (it is cheap, though: the window is changed only when the values change).
    ///
    /// Keyword args:
    ///
    ///     reset (bool): forgets all the values of the user first, e.g. to let a style sheet give them. Default is
    ///         False
    ///
    ///     chrome, controls_offset, controls_size, controls_gap, background, bar_height, tint, opacity, blur,
    ///         luminance, contrast, saturation, transparency: the values, the keyword args of macshell
    ///
    /// Example::
    ///
    ///     if slider_float(blur, 0.0, 40.0, "Flou"):
    ///         ctx.set_shell(blur=blur.value)
    ///     if button_clicked("Valeurs par défaut"):
    ///         ctx.set_shell(reset=True)
    #[pyo3(signature = (**kwargs))]
    fn set_shell(&self, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let mut reset = false;
        let values = match kwargs {
            Some(kwargs) => {
                let values = kwargs.copy()?;
                if let Some(r) = values.get_item("reset")? {
                    reset = r.extract()?;
                    values.del_item("reset")?;
                }
                Some(values)
            }
            None => None,
        };
        shell::set_user_values(values.as_ref(), reset)?;
        self.0.request_repaint();
        Ok(())
    }

    /// The values the shell shows, resolved: the values of the user (`set_shell`), then the keyword args of the last
    /// call of `macshell`, then the rules, the tokens `shell.*` and the defaults. Use it to set the widgets of a
    /// settings pane after `macshell_restore`, and to show why a picture cannot be the background.
    ///
    /// Keyword args:
    ///
    ///     dark (bool): the values of the dark theme (True) or of the light one (False). Default is the theme in use
    ///
    /// Returns:
    ///     dict: chrome (str), controls_offset (tuple), controls_size, controls_gap, bar_height, opacity, blur,
    ///         luminance, contrast, saturation, transparency (float), background (str: a backdrop name, the path of a
    ///         picture, or "none"), background_kind ("backdrop", "image" or "none"), tint (str "#rrggbbaa" or None),
    ///         error (str or None: the picture of the background cannot be read or its file does not exist; the error of
    ///         `backdrop_image_error` for the picture of the shell) and user (dict: the values of `set_shell`, the keyword
    ///         args to give back)
    ///
    /// Example::
    ///
    ///     values = ctx.shell_values()
    ///     if values["error"]:
    ///         label("Image: " + values["error"])
    #[pyo3(signature = (**kwargs))]
    fn shell_values<'py>(&self, py: Python<'py>, kwargs: Option<&Bound<'py, PyDict>>) -> PyResult<Bound<'py, PyDict>> {
        let dark = kwarg::<bool>(kwargs, "dark")?.unwrap_or_else(|| self.0.global_style().visuals.dark_mode);
        shell::shell_values(py, dark)
    }

    /// Blurs what is behind the window, by a radius in points: 0 is no blur. macOS only (it does
    /// nothing elsewhere), with a transparent window: a backdrop or transparent=True in run_native.
    ///
    /// It adds to the blur of the backdrop: Backdrop.LIQUID_GLASS_CLEAR is barely blurred, so the
    /// radius sets the blur alone. The blur is rounded like the corners of the window. It uses a
    /// private layer of macOS (the one of its glass views), looked up when called: on a system
    /// without it, nothing happens.
    ///
    /// Args:
    ///     radius (float): from 0 (sharp) to about 64 (very blurred)
    ///
    /// Example::
    ///
    ///     ctx.set_backdrop_blur(20)
    ///     run_native("Glass", update_func, backdrop=Backdrop.LIQUID_GLASS_CLEAR)
    fn set_backdrop_blur(&self, radius: f32) -> PyResult<()> {
        *PENDING_BLUR
            .lock()
            .map_err(|_| PyRuntimeError::new_err("blur lock is poisoned"))? = Some(radius.max(0.0).round() as u32);
        self.0.request_repaint();
        Ok(())
    }
}

/// Str stores string value that can be referenced
///
/// Usage::
///
///     data = Str("")
///     
///     def update_func():
///         heading(f"Value of the data is {data.value}")
///         if button_clicked("Add :)"):
///             data.value += ":) "
#[pyclass]
struct Str {
    #[pyo3(get, set)]
    value: String,
}

#[pymethods]
impl Str {
    #[new]
    fn new(value: String) -> Self {
        Str { value }
    }
}

/// Bool stores a boolean value that can be referenced
///
/// Usage::
///
///     data = Bool(False)
///     
///     def update_func():
///         heading(f"Value of the data is {data.value}")
///         # button will be shown only if the checkbox is checked
///         if data.value and button_clicked("set to False"):
///             # hiding the button
///             data.value = False
///         checkbox(data, "Check me")
#[pyclass]
pub(crate) struct Bool {
    #[pyo3(get, set)]
    pub(crate) value: bool,
}

#[pymethods]
impl Bool {
    #[new]
    fn new(value: bool) -> Self {
        Bool { value }
    }
}

/// Int stores integer value that can be referenced
///
/// Usage::
///
///     data = Int(69)
///     
///     def update_func():
///         heading(f"Value of the data is {data.value}")
///         if button_clicked("Increment"):
///             data.value += 1
#[pyclass]
struct Int {
    #[pyo3(get, set)]
    value: i32,
}

#[pymethods]
impl Int {
    #[new]
    fn new(value: i32) -> Self {
        Int { value }
    }
}

/// Float stores float value that can be referenced
///
/// Usage::
///
///     data = Float(69.0)
///     
///     def update_func():
///         heading(f"Value of the data is {data.value}")
///         if button_clicked("Increment"):
///             # what can go wrong?
///             data.value += 0.1
#[pyclass]
pub(crate) struct Float {
    #[pyo3(get, set)]
    pub(crate) value: f32,
}

#[pymethods]
impl Float {
    #[new]
    fn new(value: f32) -> Self {
        Float { value }
    }
}

/// Rgb color picker
///
/// Usage::
///
///     color_rgb = RGB(0.27, 0.27, 0.27)
///     color_edit_button_rgb(color_rgb)
#[pyclass]
struct RGB {
    #[pyo3(get, set)]
    r: f32,
    #[pyo3(get, set)]
    g: f32,
    #[pyo3(get, set)]
    b: f32,
}

#[pymethods]
impl RGB {
    #[new]
    fn new(r: f32, g: f32, b: f32) -> Self {
        RGB { r, g, b }
    }
}

/// Date picker
///
/// Usage::
///
///     date = Date(datetime.datetime.now())
///     date_picker_button(date)
#[pyclass]
struct Date {
    #[pyo3(get, set)]
    value: NaiveDate,
}

#[pymethods]
impl Date {
    #[new]
    fn new(value: NaiveDate) -> Self {
        Date { value }
    }
}

/// A range of dates for `date_range_picker`, both ends included. An end that is None is open: a range
/// with a start and no end is "from this date on" (>=), a range with an end and no start is "up to this
/// date" (<=), a range with neither is every date.
///
/// Usage::
///
///     period = DateRange(datetime.date(2026, 1, 1), None)   # >= 2026-01-01
///     date_range_picker(period)
///     if period.start is not None:
///         ...
#[pyclass]
struct DateRange {
    #[pyo3(get, set)]
    start: Option<NaiveDate>,
    #[pyo3(get, set)]
    end: Option<NaiveDate>,
}

#[pymethods]
impl DateRange {
    #[new]
    #[pyo3(signature = (start=None, end=None))]
    fn new(start: Option<NaiveDate>, end: Option<NaiveDate>) -> Self {
        DateRange { start, end }
    }

    /// True when `day` is in the range (an open end has no limit)
    fn contains(&self, day: NaiveDate) -> bool {
        pyegui_core::date_range::DateRange { start: self.start, end: self.end }.contains(day)
    }
}

/// Values of this enum are used in Layout
#[pyclass(from_py_object)]
#[derive(Clone)]
enum LayoutType {
    Horizontal,
    HorizontalCentered,
    HorizontalTop,
    HorizontalWrapped,
    Vertical,
    VerticalCentered,
    VerticalCenteredJustified,
    CenteredAndJustified,
}

/// Layout class can be used to specify layout of widgets that go after with statement.
///
/// Usage::
///
///     with Layout(LayoutType.VerticalCentered):
///        heading("This widget will be horizontally centered")
///
/// Layout types:
///
/// **Horizontal**
///
/// Start a ui with horizontal layout.
///
/// Elements will be centered on the Y axis, i.e. adjusted up and down to lie in the center of the horizontal layout. Centering is almost always what you want if you are planning to mix widgets or use different types of text.
///
/// If you don’t want the contents to be centered, use HorizontalTop instead.
///
/// **HorizontalCentered**
///
/// Like Horizontal, but allocates the full vertical height and then centers elements vertically.
///
/// **HorizontalTop**
///
/// Like Horizontal, but aligns content with top.
///
/// **HorizontalWrapped**
///
/// Start a ui with horizontal layout that wraps to a new row when it reaches the right edge.
///
/// Elements will be centered on the Y axis, i.e. adjusted up and down to lie in the center of the horizontal layout. Centering is almost always what you want if you are planning to mix widgets or use different types of text.
///
/// **Vertical**
///
/// Start a ui with vertical layout. Widgets will be left-justified.
///
/// **VerticalCentered**
///
/// Start a ui with vertical layout. Widgets will be horizontally centered.
///
/// **VerticalCenteredJustified**
///
/// Start a ui with vertical layout. Widgets will be horizontally centered and justified (fill full width).
///
/// **CenteredAndJustified**
///
/// This will make the next added widget centered and justified in the available space.
///
/// Only one child widget is allowed!
#[pyclass]
struct Layout {
    ui: egui::Ui,
}

#[pymethods]
impl Layout {
    #[new]
    fn __new__(layout_type: LayoutType) -> PyResult<Self> {
        unsafe {
            let parent_ui = current_ui(&UI)?;

            // build layout based on scope type
            let layout = match layout_type {
                LayoutType::HorizontalCentered => egui::Layout::left_to_right(egui::Align::Center)
                    .with_cross_align(egui::Align::Center),
                LayoutType::Horizontal => egui::Layout::left_to_right(egui::Align::Center)
                    .with_main_wrap(false)
                    .with_cross_align(egui::Align::Min),
                LayoutType::HorizontalTop => egui::Layout::left_to_right(egui::Align::Center)
                    .with_cross_align(egui::Align::Min),
                LayoutType::HorizontalWrapped => egui::Layout::left_to_right(egui::Align::Center)
                    .with_main_wrap(false)
                    .with_cross_align(egui::Align::Min),
                LayoutType::Vertical => egui::Layout::top_down(egui::Align::Min),
                LayoutType::VerticalCentered => egui::Layout::top_down(egui::Align::Center),
                LayoutType::VerticalCenteredJustified => {
                    egui::Layout::top_down(egui::Align::Center).with_cross_justify(true)
                }
                LayoutType::CenteredAndJustified => {
                    egui::Layout::centered_and_justified(egui::Direction::TopDown)
                }
            };

            let ui = parent_ui.new_child(egui::UiBuilder::new().layout(layout));

            Ok(Self { ui })
        }
    }

    fn __enter__(&mut self) -> PyResult<()> {
        unsafe {
            let ui_stack = ui_stack(&UI)?;

            ui_stack.push(&raw mut self.ui);
            Ok(())
        }
    }

    fn __exit__(
        &self,
        _exception_type: Bound<'_, PyAny>,
        _exception_value: Bound<'_, PyAny>,
        _exception_traceback: Bound<'_, PyAny>,
    ) -> PyResult<()> {
        unsafe {
            let ui_stack = ui_stack(&UI)?;

            let child_ui = ui_stack
                .pop()
                .ok_or(PyRuntimeError::new_err(UI_CALL_OUTSIDE_UPDATE_FUNC))?
                .as_mut()
                .ok_or(PyRuntimeError::new_err(UI_PTR_NULL_ERR))?;

            let parent_ui = ui_stack
                .last()
                .ok_or(PyRuntimeError::new_err(UI_CALL_OUTSIDE_UPDATE_FUNC))?
                .as_mut()
                .ok_or(PyRuntimeError::new_err(UI_PTR_NULL_ERR))?;

            parent_ui.advance_cursor_after_rect(child_ui.min_rect());

            Ok(())
        }
    }
}

/// Create a scope for the contents.
/// You can use this to temporarily change the Style of a sub-region
///
/// Usage::
///
///     with Scope():
///        set_opacity(0.5)
///        heading("hi")
///        heading("there")
///
///     heading("normal opacity")
#[pyclass]
struct Scope {
    ui: egui::Ui,
}

#[pymethods]
impl Scope {
    #[new]
    fn __new__() -> PyResult<Self> {
        unsafe {
            let parent_ui = current_ui(&UI)?;
            let ui = parent_ui.new_child(egui::UiBuilder::new());
            Ok(Self { ui })
        }
    }

    fn __enter__(&mut self) -> PyResult<()> {
        unsafe {
            let ui_stack = ui_stack(&UI)?;

            ui_stack.push(&raw mut self.ui);
            Ok(())
        }
    }

    fn __exit__(
        &self,
        _exception_type: Bound<'_, PyAny>,
        _exception_value: Bound<'_, PyAny>,
        _exception_traceback: Bound<'_, PyAny>,
    ) -> PyResult<()> {
        unsafe {
            let ui_stack = ui_stack(&UI)?;

            let child_ui = ui_stack
                .pop()
                .ok_or(PyRuntimeError::new_err(UI_CALL_OUTSIDE_UPDATE_FUNC))?
                .as_mut()
                .ok_or(PyRuntimeError::new_err(UI_PTR_NULL_ERR))?;

            let parent_ui = ui_stack
                .last()
                .ok_or(PyRuntimeError::new_err(UI_CALL_OUTSIDE_UPDATE_FUNC))?
                .as_mut()
                .ok_or(PyRuntimeError::new_err(UI_PTR_NULL_ERR))?;

            parent_ui.advance_cursor_after_rect(child_ui.min_rect());

            Ok(())
        }
    }
}

/// Visually groups the contents together.
///
/// Accepts the same keyword args as the frame function: fill, stroke, rounding, inner_margin, outer_margin and shadow.
///
/// Usage::
///
///     with Group():
///        heading("hi")
///        heading("there")
///
///     with Group(fill=(255, 255, 255, 40), rounding=12):
///        label("styled group")
#[pyclass]
struct Group {
    prepared: egui::frame::Prepared,
}

#[pymethods]
impl Group {
    #[new]
    #[pyo3(signature = (**kwargs))]
    fn __new__(kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        unsafe {
            let parent_ui = current_ui(&UI)?;

            let frame = style::apply_frame_kwargs(egui::Frame::group(&parent_ui.style()), kwargs)?;
            let prepared = frame.begin(parent_ui);

            Ok(Self { prepared })
        }
    }

    fn __enter__(&mut self) -> PyResult<()> {
        unsafe {
            let ui_stack = ui_stack(&UI)?;

            ui_stack.push(&raw mut self.prepared.content_ui);
            Ok(())
        }
    }

    fn __exit__(
        &self,
        _exception_type: Bound<'_, PyAny>,
        _exception_value: Bound<'_, PyAny>,
        _exception_traceback: Bound<'_, PyAny>,
    ) -> PyResult<()> {
        unsafe {
            let ui_stack = ui_stack(&UI)?;

            let _ = ui_stack
                .pop()
                .ok_or(PyRuntimeError::new_err(UI_CALL_OUTSIDE_UPDATE_FUNC))?;

            let mut parent_ui = ui_stack
                .last()
                .ok_or(PyRuntimeError::new_err(UI_CALL_OUTSIDE_UPDATE_FUNC))?
                .as_mut()
                .ok_or(PyRuntimeError::new_err(UI_PTR_NULL_ERR))?;

            self.prepared.paint(&mut parent_ui);
            self.prepared.allocate_space(&mut parent_ui);
            // parent_ui.advance_cursor_after_rect(child_ui.min_rect());

            Ok(())
        }
    }
}

/// True when the fonts installed are those of the glass style (Inter)
static MODERN_FONTS: AtomicBool = AtomicBool::new(false);

/// Installs the fonts of the style once the update function has run, and only when they change:
/// reset_style followed by set_glass_style (e.g. at each move of a slider of transparency) would
/// otherwise swap the fonts twice per frame, and the text is drawn with a font atlas being rebuilt.
fn sync_fonts(ctx: &egui::Context) {
    let modern = style::theme_state().glass.is_some();
    if MODERN_FONTS.swap(modern, Ordering::Relaxed) != modern {
        ctx.set_fonts(app_fonts(modern));
    }
}

/// The fonts of the app: the fonts of egui, or Inter with the modern theme of set_glass_style.
/// The "bold" family is always defined, so a style can use it in both cases.
pub(crate) fn app_fonts(modern: bool) -> FontDefinitions {
    let mut fonts = default_fonts();
    let proportional = fonts.families[&FontFamily::Proportional].clone();

    if modern {
        for (name, data) in [
            ("Inter-Regular", &include_bytes!("../assets/fonts/Inter-Regular.ttf")[..]),
            ("Inter-SemiBold", &include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..]),
        ] {
            fonts
                .font_data
                .insert(name.to_owned(), Arc::new(FontData::from_static(data)));
        }
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "Inter-Regular".to_owned());
        // the other fonts stay as fallbacks for the characters Inter does not have
        let bold = std::iter::once("Inter-SemiBold".to_owned())
            .chain(proportional)
            .collect();
        fonts.families.insert(style::bold_family(), bold);
    } else {
        fonts.families.insert(style::bold_family(), proportional);
    }
    // the font files given by name (Terminal(font=...)): each one is a family of its own, the
    // monospace fonts behind it for the characters it does not have
    let monospace = fonts.families[&FontFamily::Monospace].clone();
    for font in FILE_FONTS.lock().map(|f| f.clone()).unwrap_or_default() {
        fonts.font_data.insert(font.path.clone(), font.data.clone());
        let family = std::iter::once(font.path.clone()).chain(monospace.iter().cloned()).collect();
        fonts.families.insert(FontFamily::Name(font.path.into()), family);
    }
    fonts
}

#[derive(Clone)]
struct FileFont {
    path: String,
    data: Arc<FontData>,
    /// the pass during which it was added: egui installs new fonts at the start of the next one
    pass: u64,
}

/// The font files used by name, kept through the changes of style
static FILE_FONTS: Mutex<Vec<FileFont>> = Mutex::new(Vec::new());

/// The family of a font file (.ttf, .otf), loaded the first time it is asked for.
///
/// None while the font is not installed yet: egui installs it at the start of the next pass, and
/// asks for that pass. The caller draws with another font meanwhile.
pub(crate) fn file_font_family(ctx: &egui::Context, path: &str) -> PyResult<Option<FontFamily>> {
    let pass = ctx.cumulative_pass_nr();
    let mut fonts = FILE_FONTS.lock().map_err(|_| PyRuntimeError::new_err("the fonts are locked"))?;
    if let Some(font) = fonts.iter().find(|f| f.path == path) {
        if font.pass < pass {
            return Ok(Some(FontFamily::Name(path.into())));
        }
        ctx.request_repaint();
        return Ok(None);
    }
    let buf = fs::read(path).map_err(|e| PyRuntimeError::new_err(format!("cannot read the font '{}': {}", path, e)))?;
    fonts.push(FileFont { path: path.to_owned(), data: Arc::new(FontData::from_owned(buf)), pass });
    drop(fonts);
    ctx.set_fonts(app_fonts(style::theme_state().glass.is_some()));
    ctx.request_repaint();
    Ok(None)
}

/// The fonts of egui, plus the icon of the copy button of the markdown code blocks.
///
/// egui_commonmark draws it with 🗐, which was in the emoji font of egui before 0.37 and is in
/// no font of the systems. The glyph is cut from emoji-icon-font, see assets/fonts.
fn default_fonts() -> FontDefinitions {
    const COPY_ICON: &str = "copy-icon";

    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        COPY_ICON.to_owned(),
        Arc::new(
            FontData::from_static(include_bytes!("../assets/fonts/copy-icon.ttf")).tweak(
                egui::FontTweak {
                    scale: 0.9,
                    ..Default::default()
                },
            ),
        ),
    );
    // last, it holds a single glyph
    for family in fonts.families.values_mut() {
        family.push(COPY_ICON.to_owned());
    }
    fonts
}

// Start function

struct PyeguiApp<'py> {
    update_func: Bound<'py, PyAny>,
    transparent: bool,
    persist: bool,
    /// the main window was closed while other windows (Viewport) were open: it is hidden, and the app
    /// ends with the last of them
    main_hidden: bool,
}

impl eframe::App for PyeguiApp<'_> {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Some(state) = PENDING_STATE.lock().ok().and_then(|mut s| s.take()) {
            storage.set_string(STATE_KEY, state);
        }
    }

    fn persist_egui_memory(&self) -> bool {
        self.persist
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.transparent {
            // let the backdrop effect or the desktop show through
            [0.0; 4]
        } else {
            egui::Color32::from_rgba_unmultiplied(12, 12, 12, 180).to_normalized_gamma_f32()
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        pyegui_core::native_dnd::pump_drop_input(ctx, raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx_r = Context(ui.ctx().clone());
        pyegui_core::native_dnd::set_window(&*frame);
        cursor::begin_frame(&*frame);

        #[cfg(target_os = "macos")]
        if ui.ctx().cumulative_pass_nr() < 3 {
            // the boxes in the corners of the window follow its rounded corners
            layout::set_window_radius(corner_radius(&*frame) as f32);
        }
        if let Some(radius) = PENDING_BLUR.lock().ok().and_then(|mut b| b.take()) {
            #[cfg(target_os = "macos")]
            if let Err(err) = set_window_blur(&*frame, radius) {
                log::warn!("Cannot blur the backdrop: {}", err);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = radius;
        }
        if let Some(filter) = PENDING_FILTER.lock().ok().and_then(|mut b| b.take()) {
            #[cfg(target_os = "macos")]
            if let Err(err) = pyegui_core::window::set_window_filter(&*frame, filter.0, filter.1, filter.2) {
                log::warn!("Cannot blur the backdrop: {}", err);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = filter;
        }
        if let Some(shown) = PENDING_SHADOW.lock().ok().and_then(|mut b| b.take()) {
            if let Err(err) = pyegui_core::window::set_window_shadow(&*frame, shown) {
                log::warn!("Cannot change the shadow of the window: {}", err);
            }
        }
        if let Some(backdrop) = PENDING_BACKDROP.lock().ok().and_then(|mut b| b.take()) {
            if let Err(err) = apply_backdrop(&*frame, &backdrop) {
                log::warn!("Cannot apply backdrop '{}': {}", backdrop, err);
            }
        }
        // the shell reads where the system puts the window buttons, before it moves them
        shell::before_frame(&*frame);

        // the close button of the main window: the other windows stay while there are some
        if !self.main_hidden && ui.ctx().input(|i| i.viewport().close_requested()) && viewport::any_open() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.main_hidden = true;
        }
        unsafe {
            Python::attach(|py| draw_frame(py, ui, &self.update_func, ctx_r));
            cursor::end_frame();
            shell::after_frame(&*frame);
            viewport::show_all(ui.ctx());
        }
        if self.main_hidden {
            if viewport::any_open() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50)); // the hidden window gets no event
            } else {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

/// One frame of a window: the ui stack, the layout rules, the update function and the central panel.
/// Used for the main window and for the windows of `Viewport`, one after the other.
pub(crate) unsafe fn draw_frame(py: Python<'_>, ui: &mut egui::Ui, update_func: &Bound<'_, PyAny>, ctx_r: Context) {
    debug!("Getting ui stack pointer");
    let ui_stack = UI.as_mut().expect(UI_PTR_NULL_ERR);

    debug!("Push root UI");
    ui_stack.push(&raw mut *ui);

    layout::begin_frame();
    shell::begin_frame();
    layout::set_region_theme(ui.visuals().dark_mode);
    // set_backdrop_image: the picture under everything
    backdrop_image::paint(ui.ctx(), ui.max_rect());
    // set_glass_style(background=...): glass under everything, seen between the boxes
    if let Some(fill) = style::background_fill(ui.visuals()) {
        ui.painter().rect_filled(ui.max_rect(), 0.0, fill);
    }
    debug!("Execute update_func");

    if let Err(err) = update_func.call1((ctx_r,)) {
        err.display(py);
    }

    debug!("Executed update_func");
    titlebar::edge_resize(ui.ctx());
    sync_fonts(ui.ctx());

    // the central panel background must be painted even if no widget was added
    if CENTRAL.is_none() {
        open_central_panel(ui_stack).expect(UI_STACK_ERR);
    }

    ui_stack.clear();

    debug!("Clear UI stack");

    if let Some(central) = CENTRAL.take() {
        let CentralPanelState {
            mut panel_ui,
            mut prepared,
        } = *central;
        if dock::take_drawn() && style::dock_filled() {
            // the panes of the dock are filled on their own: the area under them stays clear
            prepared.frame.fill = egui::Color32::TRANSPARENT;
        }
        let content_ui = &mut prepared.content_ui;
        content_ui.expand_to_include_rect(content_ui.max_rect());
        let response = prepared.end(&mut panel_ui);
        ui.advance_cursor_after_rect(response.rect);
    }
}

/// Creates a window and runs update_func.
/// This is an entrypoint for your GUI application.
///
/// Args:
///     app_name (str): name displayed at the header bar
///
///     update_func (Callable[[Context], None]): your function that draws UI
///
///     inner_height (float): the desired height of the window
///
///     inner_width (float): the desired width of the window
///
///     min_inner_height (float): min height of the window
///
///     min_inner_width (float): min width of the window
///
///     max_inner_height (float): max height of the window
///
///     max_inner_width (float): max width of the window
///
///     fullscreen (bool): whether to open app in fullscreen
///
///     maximized (bool): whether to open app maximized
///
///     resizable (bool): whether our app is resizable
///
///     transparent (bool): whether our app is transparent
///
///     icon_path (str): path to icon in rgba format
///
///     backdrop (str): blurs what is behind the window, which makes it transparent. Use with ctx.set_glass_style().
///     "mica", "tabbed" (Windows 11), "acrylic", "blur" (Windows 10 and 11). Add "_light" or "_dark" to mica, tabbed
///     and acrylic to force their tint, otherwise it follows the theme of the system,
///     "vibrancy" (macOS), "liquid_glass" and the more see-through "liquid_glass_clear" (macOS 26).
///     The Backdrop class has a constant for each of them, like Backdrop.MICA.
///     Ignored with a warning on other platforms
///
///     window_shadow (bool): macOS: the shadow the system draws around the window; False for none (see
///         Context.set_window_shadow). Default is the one of the system
///     position (tuple[float, float]): where the window opens, in points from the top left of the desktop (of the
///         screen when screen is given). It replaces the position kept by persist_id
///     screen (int): the screen the window opens on, 0 is the main one (macOS: the order of the system). Without
///         position the window is centered on it
///     persist_id (str): a name that is unique to the app, e.g. "mycompany.finder". The position and
///     size of the window, what egui remembers (scroll positions, collapsed sections) and the state
///     given to ctx.save_state() are saved on disk under this name and come back at the next run.
///     Nothing is saved without it
///
///     fullsize_content (bool): macOS: the content fills the window under a transparent title bar,
///     keeping the window buttons at the top left. Leave about 28 points free at the top of the
///     first panel. Ignored on other platforms
///
///     custom_titlebar (bool): the app draws its own title bar: the one of the system is removed and
///     the app puts window_controls() (the three buttons at the left, like macOS) and
///     window_drag_area() (moves the window) in its top bar. The edges of the window resize it. A
///     transparent window (transparent=True or a backdrop) gets no frame from the system. On macOS
///     it is fullsize_content: the buttons of the system stay. Default is False
///
///     chrome (str): "custom": the app draws the whole window, for macshell: custom_titlebar=True and
///     transparent=True (the window buttons of the system stay on macOS, they are drawn by macshell elsewhere).
///     "system": the frame of the system. The token `shell.chrome` of a style sheet is read by macshell, after the
///     window is made: give chrome="custom" here for a transparent window. Default is "system"
///
///     layout (dict): the layout rules of the window: spacing (gap), corners (rounding), outline,
///     background between the boxes, sheet inside the boxes, opacity and inner_margin, given once and
///     overridden by region ("sidebar", "topbar", "bottombar", "central", "dock"). They are used by
///     sidebar_panel, topbar_panel, bottombar_panel, the Dock and the central area. It is the same as
///     calling set_layout on the context, see its documentation. Example:
///     layout=dict(gap=8, rounding=12, dock=dict(opacity=0.8))
///
/// Examples::
///
///     name = Str("")
///     
///     def update_func(ctx):
///         heading(f"Hello, {name.value}!")
///         text_edit_singleline(name)
///         
///         if button_clicked("click me"):
///             print("clicked")
///     
///     run_native("My app", update_func)
///
#[pyfunction]
#[pyo3(signature = (app_name, update_func, **kwargs))]
unsafe fn run_native(
    app_name: &str,
    update_func: Bound<'_, PyAny>,
    kwargs: Option<&Bound<'_, PyDict>>,
) -> PyResult<()> {
    debug!("Trying to get the app lock");
    // ensure thread safety
    let _lock = APP_MUTEX
        .try_lock()
        .map_err(|_| PyRuntimeError::new_err(APP_MUTEX_ERR))?;
    // init UI stack
    debug!("Initialzing UI stack");
    let mut ui_stack = Vec::with_capacity(32);
    UI = &raw mut *&mut ui_stack;
    // parse kwargs
    let mut viewport = egui::viewport::ViewportBuilder::default();
    let mut transparent = false;
    let backdrop = kwarg::<String>(kwargs, "backdrop")?;

    if let Some(backdrop) = &backdrop {
        check_backdrop(backdrop)?;
        transparent = true;
        viewport = viewport.with_transparent(true);
    }

    titlebar::set_custom(false);
    let mut positioned = false;
    let window_shadow = match kwargs.and_then(|k| k.get_item("window_shadow").ok().flatten()) {
        Some(v) => Some(v.extract::<bool>()?),
        None => None,
    };
    if let Some(kwargs) = kwargs {
        if let (Some(height), Some(width)) = (
            kwargs.get_item("inner_height")?,
            kwargs.get_item("inner_width")?,
        ) {
            viewport = viewport.with_inner_size([
                width.cast::<PyInt>()?.extract()?,
                height.cast::<PyInt>()?.extract()?,
            ]);
        }

        if let (Some(height), Some(width)) = (
            kwargs.get_item("min_inner_height")?,
            kwargs.get_item("min_inner_width")?,
        ) {
            viewport = viewport.with_min_inner_size([
                width.cast::<PyInt>()?.extract()?,
                height.cast::<PyInt>()?.extract()?,
            ]);
        }

        if let (Some(height), Some(width)) = (
            kwargs.get_item("max_inner_height")?,
            kwargs.get_item("max_inner_width")?,
        ) {
            viewport = viewport.with_max_inner_size([
                width.cast::<PyInt>()?.extract()?,
                height.cast::<PyInt>()?.extract()?,
            ]);
        }

        // position: where the window opens, in points from the top left of the desktop; with screen the position
        // is from the top left of that screen (0 is the main one), and without position the window is centered on it
        let position = match kwargs.get_item("position")? {
            Some(p) => Some(p.extract::<(f32, f32)>()?),
            None => None,
        };
        let screen = match kwargs.get_item("screen")? {
            Some(s) => Some(s.extract::<usize>()?),
            None => None,
        };
        if position.is_some() || screen.is_some() {
            let screens = pyegui_core::window::screens();
            let area = match screen {
                Some(n) => Some(*screens.get(n).ok_or_else(|| {
                    PyValueError::new_err(format!("screen {n}: there are {} screens", screens.len()))
                })?),
                None => None,
            };
            let (w, h) = match (kwargs.get_item("inner_width")?, kwargs.get_item("inner_height")?) {
                (Some(w), Some(h)) => (w.extract::<f32>()?, h.extract::<f32>()?),
                _ => (0.0, 0.0),
            };
            let origin = area.map_or([0.0, 0.0], |a| [a[0], a[1]]);
            let (x, y) = match (position, area) {
                (Some((x, y)), _) => (origin[0] + x, origin[1] + y),
                (None, Some(a)) => (a[0] + ((a[2] - w) / 2.0).max(0.0), a[1] + ((a[3] - h) / 2.0).max(0.0)),
                (None, None) => (0.0, 0.0),
            };
            viewport = viewport.with_position([x, y]);
            positioned = true;
        }

        if let Some(fullscreen) = kwargs.get_item("fullscreen")? {
            viewport = viewport.with_fullscreen(fullscreen.cast::<PyBool>()?.extract()?);
        }

        if let Some(maximized) = kwargs.get_item("maximized")? {
            viewport = viewport.with_maximized(maximized.cast::<PyBool>()?.extract()?);
        }

        if let Some(resizable) = kwargs.get_item("resizable")? {
            viewport = viewport.with_resizable(resizable.cast::<PyBool>()?.extract()?);
        }

        if let Some(rules) = kwargs.get_item("layout")? {
            layout::set_rules(rules.cast::<PyDict>()?)?;
        }
        // chrome="custom": the shell draws the whole window, see macshell
        let chrome = match kwarg::<String>(Some(kwargs), "chrome")? {
            Some(name) => Some(pyegui_core::shell::Chrome::parse(&name).ok_or_else(|| {
                PyValueError::new_err(format!("chrome is \"system\" or \"custom\", got '{name}'"))
            })?),
            None => None,
        };
        let custom_chrome = chrome == Some(pyegui_core::shell::Chrome::Custom);
        if custom_chrome {
            transparent = true;
            viewport = viewport.with_transparent(true);
        }
        let custom_titlebar = kwarg::<bool>(Some(kwargs), "custom_titlebar")?.unwrap_or(false) || custom_chrome;
        titlebar::set_custom(custom_titlebar);
        if custom_titlebar && !cfg!(target_os = "macos") {
            viewport = viewport.with_decorations(false);
        }
        if custom_titlebar || kwarg::<bool>(Some(kwargs), "fullsize_content")?.unwrap_or(false) {
            layout::set_fullsize_content(true);
            // macOS: the content goes under a transparent title bar, with the window buttons on it
            viewport = viewport
                .with_fullsize_content_view(true)
                .with_titlebar_shown(false)
                .with_title_shown(false);
        }

        if let Some(is_transparent) = kwargs.get_item("transparent")? {
            transparent |= is_transparent.cast::<PyBool>()?.extract::<bool>()?;
            viewport = viewport.with_transparent(transparent);
        }

        if let Some(icon_path) = kwargs.get_item("icon_path")? {
            let path = icon_path.cast::<PyString>()?.extract::<String>()?;
            let buf = fs::read(path)?;

            let icon_data = eframe::icon_data::from_png_bytes(&buf)
                .map_err(|e| PyOSError::new_err(format!("Failed to decode png file: {}", e)))?;
            viewport = viewport.with_icon(icon_data);
        }
    }

    let persist_id = kwarg::<String>(kwargs, "persist_id")?;
    let persist = persist_id.is_some();
    if let Some(id) = &persist_id {
        // the folder of the saved state is named after the app id
        viewport = viewport.with_app_id(id.clone());
    }
    if let Ok(mut loaded) = LOADED_STATE.lock() {
        *loaded = None;
    }
    if let Ok(mut pending) = PENDING_STATE.lock() {
        *pending = None;
    }

    let options = eframe::NativeOptions {
        viewport,
        // a position given by the app comes before the one kept from the last run
        persist_window: persist && !positioned,
        // the wgpu surface often has no transparent alpha mode, OpenGL does
        renderer: if transparent {
            eframe::Renderer::Glow
        } else {
            eframe::Renderer::default()
        },
        ..eframe::NativeOptions::default()
    };
    debug!("Creating a window");
    // create a window
    let result = eframe::run_native(
        app_name,
        options,
        Box::new(|cc| {
            // This gives us image support:
            egui_extras::install_image_loaders(&cc.egui_ctx);
            cc.egui_ctx.set_fonts(app_fonts(false));

            if persist {
                let saved = cc.storage.and_then(|storage| storage.get_string(STATE_KEY));
                if let Ok(mut loaded) = LOADED_STATE.lock() {
                    *loaded = saved.clone();
                }
                // what was saved stays saved until the app saves something new
                if let Ok(mut pending) = PENDING_STATE.lock() {
                    *pending = saved;
                }
            }

            if let Some(shown) = window_shadow {
                *PENDING_SHADOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(shown);
            }
            if let Some(backdrop) = &backdrop {
                if let Err(err) = apply_backdrop(cc, backdrop) {
                    log::warn!("Cannot apply backdrop '{}': {}", backdrop, err);
                }
            }

            Ok(Box::new(PyeguiApp {
                update_func: update_func,
                transparent,
                persist,
                main_hidden: false,
            }))
        }),
    );

    match result {
        Ok(_) => Ok(()),
        Err(err) => Err(PyRuntimeError::new_err(format!(
            "Cannot create a window: {}",
            err.to_string()
        ))),
    }
}

/// Names of the backdrop effects, for run_native(backdrop=...) and ctx.set_backdrop().
/// They are plain strings, so "mica" works as well as Backdrop.MICA.
///
/// - MICA, TABBED: Windows 11
/// - ACRYLIC, BLUR: Windows 10 and 11
/// - the _LIGHT and _DARK variants of MICA, TABBED and ACRYLIC force the tint instead of following
///   the theme of Windows
/// - VIBRANCY: macOS
/// - LIQUID_GLASS, LIQUID_GLASS_CLEAR (barely blurred): macOS 26
///
/// Usage::
///
///     run_native("Glass", update_func, backdrop=Backdrop.LIQUID_GLASS)
///     ctx.set_backdrop(Backdrop.ACRYLIC_DARK)
#[pyclass(frozen)]
struct Backdrop;

#[pymethods]
impl Backdrop {
    #[classattr]
    const MICA: &'static str = "mica";
    #[classattr]
    const MICA_LIGHT: &'static str = "mica_light";
    #[classattr]
    const MICA_DARK: &'static str = "mica_dark";
    #[classattr]
    const TABBED: &'static str = "tabbed";
    #[classattr]
    const TABBED_LIGHT: &'static str = "tabbed_light";
    #[classattr]
    const TABBED_DARK: &'static str = "tabbed_dark";
    #[classattr]
    const ACRYLIC: &'static str = "acrylic";
    #[classattr]
    const ACRYLIC_LIGHT: &'static str = "acrylic_light";
    #[classattr]
    const ACRYLIC_DARK: &'static str = "acrylic_dark";
    #[classattr]
    const BLUR: &'static str = "blur";
    #[classattr]
    const VIBRANCY: &'static str = "vibrancy";
    #[classattr]
    const LIQUID_GLASS: &'static str = "liquid_glass";
    #[classattr]
    const LIQUID_GLASS_CLEAR: &'static str = "liquid_glass_clear";
}

static BACKDROPS: [&str; 13] = [
    "mica",
    "mica_light",
    "mica_dark",
    "tabbed",
    "tabbed_light",
    "tabbed_dark",
    "acrylic",
    "acrylic_light",
    "acrylic_dark",
    "blur",
    "vibrancy",
    "liquid_glass",
    "liquid_glass_clear",
];

fn check_backdrop(backdrop: &str) -> PyResult<()> {
    if BACKDROPS.contains(&backdrop) {
        Ok(())
    } else {
        Err(PyValueError::new_err(format!(
            "Unknown backdrop '{}', expected one of {}",
            backdrop,
            BACKDROPS.join(", ")
        )))
    }
}

use pyegui_core::window::apply_backdrop;
#[cfg(target_os = "macos")]
use pyegui_core::window::{corner_radius, set_window_blur};

/// Opens an URL with whatever the OS has registered for it: the default browser for a http(s)
/// address, or an installed application for its own scheme, e.g. "claude://...". eframe's native
/// backends don't act on egui's Context::open_url (only the web one does), so this shells out
/// directly instead.
#[cfg(target_os = "windows")]
fn open_url_native(url: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let to_wide = |s: &str| -> Vec<u16> { OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect() };
    let operation = to_wide("open");
    let file = to_wide(url);
    // passed directly to the OS, not through a shell, so no quoting/injection concern
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(target_os = "macos")]
fn open_url_native(url: &str) {
    if let Err(e) = std::process::Command::new("open").arg(url).spawn() {
        eprintln!("Cannot open '{}': {}", url, e);
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn open_url_native(url: &str) {
    if let Err(e) = std::process::Command::new("xdg-open").arg(url).spawn() {
        eprintln!("Cannot open '{}': {}", url, e);
    }
}

// helpers

pub(crate) unsafe fn ui_stack(ui: &*mut Vec<*mut egui::Ui>) -> PyResult<&mut Vec<*mut egui::Ui>> {
    ui.as_mut()
        .ok_or(PyRuntimeError::new_err(UI_CALL_OUTSIDE_UPDATE_FUNC))
}

unsafe fn last_ui(ui_stack: &mut Vec<*mut egui::Ui>) -> PyResult<&mut egui::Ui> {
    let last_ui = ui_stack
        .last_mut()
        .ok_or(PyRuntimeError::new_err(UI_STACK_ERR))?;

    last_ui
        .as_mut()
        .ok_or(PyRuntimeError::new_err(UI_PTR_NULL_ERR))
}

/// Returns the ui widgets should be added to. Opens the central panel if needed.
pub(crate) unsafe fn current_ui(ui: &*mut Vec<*mut egui::Ui>) -> PyResult<&mut egui::Ui> {
    let ui_stack = ui_stack(ui)?;

    if ui_stack.len() == 1 && CENTRAL.is_none() {
        open_central_panel(ui_stack)?;
    }

    last_ui(ui_stack)
}

/// Returns the ui panels should be added to.
///
/// At the top level, before any widget has been added, it is the root ui of the window,
/// so panels are placed on the window's borders around the central panel.
pub(crate) unsafe fn panel_parent_ui(ui: &*mut Vec<*mut egui::Ui>) -> PyResult<&mut egui::Ui> {
    last_ui(ui_stack(ui)?)
}

/// Same as egui::CentralPanel, but contents are added to the ui stack instead of a closure
unsafe fn open_central_panel(ui_stack: &mut Vec<*mut egui::Ui>) -> PyResult<()> {
    let root = ui_stack
        .first()
        .ok_or(PyRuntimeError::new_err(UI_STACK_ERR))?
        .as_mut()
        .ok_or(PyRuntimeError::new_err(UI_PTR_NULL_ERR))?;

    let outer_rect = root.available_rect_before_wrap();
    let mut panel_ui = root.new_child(
        egui::UiBuilder::new()
            .ui_stack_info(egui::UiStackInfo::new(egui::UiKind::CentralPanel))
            .max_rect(outer_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    panel_ui.shrink_clip_rect(outer_rect);

    // the framework lays the window out when it has layout rules: the margins follow the panels
    let ruled = layout::central_frame(root.style());
    let has_rules = ruled.is_some();
    let mut frame = ruled.unwrap_or_else(|| egui::Frame::central_panel(root.style()));
    if !has_rules {
        if let Some(margin) = CENTRAL_MARGIN.lock().ok().and_then(|m| *m) {
            frame = frame.inner_margin(margin);
        }
    }
    // partial glass: the content is an almost opaque sheet over the glass (with layout rules, the
    // background of the rules decides instead)
    if !has_rules {
        let visuals = &root.style().visuals;
        let fill = style::surface_fill(visuals, style::Surface::Central).or_else(|| style::sheet_fill(visuals));
        if let Some(fill) = fill {
            frame = frame.fill(fill);
        }
    }
    let prepared = frame.begin(&mut panel_ui);
    let central = CENTRAL.insert(Box::new(CentralPanelState { panel_ui, prepared }));

    ui_stack.push(&raw mut central.prepared.content_ui);
    Ok(())
}

pub(crate) unsafe fn run_nested_update_func(
    ui: &mut egui::Ui,
    update_fun: Bound<'_, PyAny>,
) -> PyResult<()> {
    run_nested_call(ui, &update_fun, ())
}

/// Calls update_fun with args while ui is on top of the ui stack
pub(crate) unsafe fn run_nested_call<'py>(
    ui: &mut egui::Ui,
    update_fun: &Bound<'py, PyAny>,
    args: impl PyCallArgs<'py>,
) -> PyResult<()> {
    let ui_stack = ui_stack(&UI).unwrap_unchecked();

    ui_stack.push(&raw mut *ui);

    if let Err(err) = update_fun.call1(args) {
        Python::attach(|py| {
            err.display(py);
        });
    }

    match ui_stack.pop() {
        Some(_) => Ok(()),
        None => Err(PyRuntimeError::new_err(UI_STACK_ERR)),
    }
}

/// Extracts an optional keyword argument. None values are treated as missing.
pub(crate) fn kwarg<'py, T>(kwargs: Option<&Bound<'py, PyDict>>, key: &str) -> PyResult<Option<T>>
where
    T: pyo3::conversion::FromPyObjectOwned<'py>,
{
    let Some(kwargs) = kwargs else {
        return Ok(None);
    };

    match kwargs.get_item(key)? {
        Some(value) if !value.is_none() => Ok(Some(value.extract::<T>().map_err(Into::into)?)),
        _ => Ok(None),
    }
}

/// Runs f with a copy of the value, so the Python code called by f can still modify it.
/// The value is written back only if f has changed it.
pub(crate) fn with_bool_copy<R>(py: Python<'_>, value: &Py<Bool>, f: impl FnOnce(&mut bool) -> R) -> R {
    let before = value.borrow(py).value;
    let mut copy = before;

    let result = f(&mut copy);

    if copy != before {
        value.borrow_mut(py).value = copy;
    }
    result
}

// UI functions

/// Show large text
///
/// Example::
///
///     heading("hello")
#[pyfunction]
unsafe fn heading(text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    if style::theme_state().glass.is_some() {
        // the modern theme gives titles the strongest text color
        ui.label(egui::RichText::new(text).heading().strong());
    } else {
        ui.heading(text);
    }
    Ok(())
}

/// Show monospace (fixed width) text.
///
/// Example::
///
///     monospace("hello")
#[pyfunction]
unsafe fn monospace(text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.monospace(text);
    Ok(())
}

/// Show small text.
///
/// Example::
///
///     small("hello")
#[pyfunction]
unsafe fn small(text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.small(text);
    Ok(())
}

/// Show text that stand out a bit (e.g. slightly brighter).
///
/// Example::
///
///     strong("hello")
///
/// Keyword args:
///     selectable (bool): whether the user can select the text to copy it. Default is True. A text that is
///         a clickable area (see interactive) has to be not selectable, or the text takes the click
#[pyfunction]
#[pyo3(signature = (text, selectable=None))]
unsafe fn strong(text: &str, selectable: Option<bool>) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    // semibold with the modern theme, the "bold" family is the regular font otherwise
    let mut label = egui::Label::new(egui::RichText::new(text).strong().family(style::bold_family()));
    if let Some(selectable) = selectable {
        label = label.selectable(selectable);
    }
    ui.add(label);
    Ok(())
}

/// Show text that is weaker (fainter color).
///
/// Example::
///
///     weak("hello")
#[pyfunction]
unsafe fn weak(text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.weak(text);
    Ok(())
}

/// Show some text.
///
/// Args:
///     text (str): the text
///
///     size (float): font size of this text only. Default is the size of the body text
///
///     truncate (bool): keep the text on one line and end it with … when it is too long for the
///         width, instead of wrapping it. Default is False
///
///     selectable (bool): whether the user can select the text to copy it. Default is True.
///         Set it to False when the label is inside an interactive() area, otherwise clicking
///         the text starts a text selection instead of reaching the click of the area around it
///
/// Example::
///
///     label("some text")
///     label("📁", size=48)
///     label(file_name, truncate=True)
#[pyfunction]
#[pyo3(signature = (text, size=None, truncate=false, selectable=None))]
unsafe fn label(text: &str, size: Option<f32>, truncate: bool, selectable: Option<bool>) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    let text = match size {
        Some(size) => egui::RichText::new(text).size(size),
        None => egui::RichText::new(text),
    };
    let mut label = egui::Label::new(text);
    if truncate {
        label = label.truncate();
    }
    if let Some(selectable) = selectable {
        label = label.selectable(selectable);
    }
    ui.add(label);
    Ok(())
}

/// Show text as monospace with a gray background.
///
/// Example::
///
///     code("print(42 + 27)")
#[pyfunction]
unsafe fn code(text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.code(text);
    Ok(())
}

/// Show a multiline monospace text field for code and update the text
///
/// Args:
///     text (Str): the edited text
///
///     desired_width (float): width of the field. float("inf") fills the available width. Default is the width of egui
///
///     desired_rows (int): minimum number of visible rows. Default is 4
///
/// Example::
///
///     text = Str("print(42 + 27)")
///     # inside update func
///     code_editor(text)
///     code_editor(text, desired_width=float("inf"), desired_rows=20)
#[pyfunction]
#[pyo3(signature = (text, desired_width=None, desired_rows=None))]
unsafe fn code_editor(
    text: &mut Str,
    desired_width: Option<f32>,
    desired_rows: Option<usize>,
) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    let mut editor = egui::TextEdit::multiline(&mut text.value).code_editor();
    if let Some(width) = desired_width {
        editor = editor.desired_width(width);
    }
    if let Some(rows) = desired_rows {
        editor = editor.desired_rows(rows);
    }
    ui.add(editor);
    Ok(())
}

/// Show singleline text field and update the text
///
/// Returns a Response: `lost_focus` is true during the frame where Enter, Tab or a click elsewhere ends the
/// typing (what to do with the text, a cell of a table for instance), `has_focus` while it is typed and `changed`
/// when a key changed the text.
///
/// Keyword args:
///
///     hint_text (str): grey text shown when the field is empty
///
///     request_focus (bool): give the field the keyboard focus this frame, for example to let the
///         user type into it right as it appears, like a search field in a popup. Default is False
///
///     select_all (bool): select the whole text this frame, so that typing or pasting replaces it,
///         e.g. together with request_focus when a field opens on a value. Default is False
///
///     frame (bool): draw the frame of the field. False gives a bare field, for a cell of a table. Default is True
///
///     desired_width (float): width of the field. float("inf") fills the available width
///
/// Example::
///
///     text = Str("editable")
///     # inside update func
///     text_edit_singleline(text, hint_text="hint me bro")
///     if text_edit_singleline(text, frame=False).lost_focus:
///         save(text.value)
#[pyfunction]
#[pyo3(signature = (text, **kwargs))]
unsafe fn text_edit_singleline(text: &mut Str, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<widgets::Response> {
    let ui = current_ui(&UI)?;

    let mut w = egui::TextEdit::singleline(&mut text.value);
    let mut request_focus = false;
    let mut select_all = false;

    if let Some(kwargs) = kwargs {
        if let Some(hint_text) = kwargs.get_item("hint_text")? {
            w = w.hint_text(hint_text.cast::<PyString>()?.extract::<String>()?);
        }
        if let Some(focus) = kwarg::<bool>(Some(kwargs), "request_focus")? {
            request_focus = focus;
        }
        if let Some(all) = kwarg::<bool>(Some(kwargs), "select_all")? {
            select_all = all;
        }
        if kwarg::<bool>(Some(kwargs), "frame")? == Some(false) {
            w = w.frame(egui::Frame::NONE);
        }
        if let Some(width) = kwarg::<f32>(Some(kwargs), "desired_width")? {
            w = w.desired_width(width);
        }
    }

    let mut output = w.show(ui);
    let length = text.value.chars().count();
    if request_focus {
        output.response.request_focus();
    }
    if select_all {
        use egui::text::{CCursor, CCursorRange};
        output.state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(length))));
        output.state.store(ui.ctx(), output.response.id);
    }
    Ok(output.response.response.into())
}

/// Show multiline text field and update the text
///
/// Example::
///
///     text = Str("editable")
///     # inside update func
///     text_edit_multiline(text, hint_text="hint")
#[pyfunction]
#[pyo3(signature = (text, **kwargs))]
unsafe fn text_edit_multiline(text: &mut Str, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    let mut w = egui::TextEdit::multiline(&mut text.value);

    if let Some(kwargs) = kwargs {
        if let Some(hint_text) = kwargs.get_item("hint_text")? {
            w = w.hint_text(hint_text.cast::<PyString>()?.extract::<String>()?);
        }
    }

    ui.add(w);
    Ok(())
}

/// Returns true if the button was clicked this frame
///
/// Keyword args:
///
///     fill (color): background color. Colors are (r, g, b), (r, g, b, a) or "#rrggbb[aa]"
///
///     stroke (tuple[float, color]): border width and color
///
///     rounding (float): corner radius
///
///     text_color (color): color of the text
///
///     min_size (tuple[float, float]): minimum width and height
///
///     frame (bool): False shows only the text, until hovered
///
///     request_focus (bool): True gives the keyboard focus to the button (Enter or Space then click it). Pass it
///         on the frame a dialog opens, not on every frame
///
/// Example::
///
///     if button_clicked("click me"):
///       print("click me, my friend")
///
///     button_clicked("Save", fill="#3b82f6", text_color="#ffffff", rounding=20, min_size=(120, 32))
#[pyfunction]
#[pyo3(signature = (text, **kwargs))]
unsafe fn button_clicked(text: &str, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<bool> {
    let ui = current_ui(&UI)?;

    let mut rich_text = egui::RichText::new(text);
    if let Some(color) = style::kwarg_color(kwargs, "text_color")? {
        rich_text = rich_text.color(color);
    }

    let mut button = egui::Button::new(rich_text);
    if let Some(fill) = style::kwarg_color(kwargs, "fill")? {
        button = button.fill(fill);
    }
    if let Some(stroke) = style::kwarg_stroke(kwargs, "stroke")? {
        button = button.stroke(stroke);
    }
    if let Some(rounding) = kwarg::<f32>(kwargs, "rounding")? {
        button = button.corner_radius(rounding);
    }
    if let Some((width, height)) = kwarg::<(f32, f32)>(kwargs, "min_size")? {
        button = button.min_size(egui::vec2(width, height));
    }
    if let Some(frame) = kwarg::<bool>(kwargs, "frame")? {
        button = button.frame(frame);
    }

    let response = ui.add(button);
    if kwarg::<bool>(kwargs, "request_focus")?.unwrap_or(false) {
        response.request_focus();
    }
    Ok(response.clicked())
}

/// Returns true if the small button was clicked this frame
///
/// Example::
///
///     if small_button_clicked("click me"):
///       print("click me, my friend")
#[pyfunction]
unsafe fn small_button_clicked(text: &str) -> PyResult<bool> {
    let ui = current_ui(&UI)?;

    Ok(ui.small_button(text).clicked())
}

/// Start a ui with horizontal layout. After you have called this, the function registers the contents as any other widget.
///
/// Elements will be centered on the Y axis, i.e. adjusted up and down to lie in the center of the horizontal layout. The initial height is style.spacing.interact_size.y. Centering is almost always what you want if you are planning to mix widgets or use different types of text.
///
/// If you don’t want the contents to be centered, use horizontal_top instead.
///
/// Example::
///
///     def horizontal_update_func():
///       heading("I'm horizontal")
///     
///     horizontal(horizontal_update_func)
#[pyfunction]
unsafe fn horizontal(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .horizontal(|ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// Like horizontal, but allocates the full vertical height and then centers elements vertically.
#[pyfunction]
unsafe fn horizontal_centered(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .horizontal_centered(|ui| run_nested_update_func(ui, update_fun))
        .inner
}
/// Like horizontal, but aligns content with top.
#[pyfunction]
unsafe fn horizontal_top(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .horizontal_top(|ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// Start a ui with horizontal layout that wraps to a new row when it reaches the right edge of the max_size. After you have called this, the function registers the contents as any other widget.
///
/// Elements will be centered on the Y axis, i.e. adjusted up and down to lie in the center of the horizontal layout. The initial height is style.spacing.interact_size.y. Centering is almost always what you want if you are planning to mix widgets or use different types of text.
#[pyfunction]
unsafe fn horizontal_wrapped(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .horizontal_wrapped(|ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// Start a ui with vertical layout. Widgets will be left-justified.
#[pyfunction]
unsafe fn vertical(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .vertical(|ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// Start a ui with vertical layout. Widgets will be horizontally centered.
#[pyfunction]
unsafe fn vertical_centered(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .vertical_centered(|ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// Start a ui with vertical layout. Widgets will be horizontally centered and justified (fill full width).
#[pyfunction]
unsafe fn vertical_centered_justified(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .vertical_centered_justified(|ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// Align content within all the space available in the current layout.
///
/// Aligned remembers its content size between passes, then places it at one of egui's
/// nine alignments. This is useful for bottom-right or other corner content in panels.
///
/// Args:
///     update_func: the function that draws the aligned content.
///     align: `"left_top"`, `"center_top"`, `"right_top"`, `"left_center"`,
///         `"center"`, `"right_center"`, `"left_bottom"`, `"center_bottom"` or
///         `"right_bottom"`. The default is `"center"`.
///     id: optional unique salt when more than one aligned container is in the same layout.
///
/// Example::
///
///     aligned(lambda: button_clicked("Bottom"), align="right_bottom")
#[pyfunction]
#[pyo3(signature = (update_fun, align="center", id=None))]
unsafe fn aligned(
    update_fun: Bound<'_, PyAny>,
    align: &str,
    id: Option<&str>,
) -> PyResult<()> {
    let align2 = match align {
        "left_top" => egui::Align2::LEFT_TOP,
        "center_top" => egui::Align2::CENTER_TOP,
        "right_top" => egui::Align2::RIGHT_TOP,
        "left_center" => egui::Align2::LEFT_CENTER,
        "center" | "center_center" => egui::Align2::CENTER_CENTER,
        "right_center" => egui::Align2::RIGHT_CENTER,
        "left_bottom" => egui::Align2::LEFT_BOTTOM,
        "center_bottom" => egui::Align2::CENTER_BOTTOM,
        "right_bottom" => egui::Align2::RIGHT_BOTTOM,
        _ => {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "align must be one of left_top, center_top, right_top, left_center, center, right_center, left_bottom, center_bottom, right_bottom",
            ));
        }
    };

    let ui = current_ui(&UI)?;
    let mut container = egui::Aligned::new(align2);
    if let Some(id) = id {
        container = container.id_salt(id);
    }
    container.show(ui, |ui| run_nested_update_func(ui, update_fun));
    Ok(())
}

/// This will make the next added widget centered and justified in the available space.
///
/// Only one widget may be added inside update_func!
#[pyfunction]
unsafe fn centered_and_justified(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .centered_and_justified(|ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// A CollapsingHeader that starts out collapsed.
///
/// Example::
///
///     def update_func():
///       heading("hi")
///     collapsing("collapsed", update_func)
#[pyfunction]
unsafe fn collapsing(heading: &str, update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?.collapsing(heading, |ui| run_nested_update_func(ui, update_fun));
    Ok(())
}

/// Create a child ui which is indented to the right.
/// Example::
///
///     def update_func():
///       heading("I'm indented")
///     indent(update_func)
#[pyfunction]
unsafe fn indent(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .indent("your mom", |ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// Visually groups the contents together.
///
/// Example::
///
///     def update_func():
///       heading("hi")
///       heading("there")
///     
///     group(update_func)
/// Accepts the same keyword args as the frame function: fill, stroke, rounding, inner_margin, outer_margin and shadow.
#[pyfunction]
#[pyo3(signature = (update_fun, **kwargs))]
unsafe fn group(update_fun: Bound<'_, PyAny>, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    style::apply_frame_kwargs(egui::Frame::group(ui.style()), kwargs)?
        .show(ui, |ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// Create a vertical scroll area.
///
/// Example::
///
///     def update_func():
///       heading("hi")
///       heading("there")
///       # a lot of elements
///     
///     scroll_area_vertical(update_func)
///
/// Args:
///     update_func (Callable[[], None]): draws the contents
///
///     persist_id (str): a name under which the scroll offset is kept, whatever the ui the area is
///         drawn in (the same view in a pane of a dock or alone keeps one position). Default is none:
///         the offset belongs to the place of the area in the ui
#[pyfunction]
#[pyo3(signature = (update_fun, persist_id=None))]
unsafe fn scroll_area_vertical(update_fun: Bound<'_, PyAny>, persist_id: Option<&str>) -> PyResult<()> {
    let ui = current_ui(&UI)?;
    // content wider than the area (long names, wide rows) must not paint over its neighbours
    let clip = ui.available_rect_before_wrap();
    ui.scope(|ui| {
        ui.shrink_clip_rect(clip);
        // fills the width, so the scroll bar is at the edge of the area and not of its contents
        let area = egui::ScrollArea::vertical().auto_shrink([false, true]);
        show_scroll_area(ui, area, persist_id, update_fun)
    })
    .inner
}

/// Shows a scroll area. With a persist_id its offset is kept under that name, whatever the ui the
/// area is in: the ids of egui depend on the parents of an area, so the same area drawn in another
/// parent (a pane of a dock, a frame) would not find its offset.
unsafe fn show_scroll_area(
    ui: &mut egui::Ui,
    mut area: egui::ScrollArea,
    persist_id: Option<&str>,
    update_fun: Bound<'_, PyAny>,
) -> PyResult<()> {
    let key = persist_id.map(|name| egui::Id::unique(("pyegui-scroll-offset", name)));
    // the offset is imposed only when the area is drawn in another parent than at the last frame,
    // otherwise egui keeps it (and the wheel and the bar move it)
    let parent = ui.scope_id();
    if let Some((was_in, offset)) = key.and_then(|key| ui.ctx().data(|d| d.get_temp::<(egui::Id, egui::Vec2)>(key))) {
        if was_in != parent {
            area = area.scroll_offset(offset);
        }
    }
    let mut offset = egui::Vec2::ZERO;
    let output = area.show_viewport(ui, |ui, viewport| {
        offset = viewport.min.to_vec2(); // the part of the contents that is seen starts at the offset
        run_nested_update_func(ui, update_fun)
    });
    if let Some(key) = key {
        ui.ctx().data_mut(|d| d.insert_temp(key, (parent, offset)));
    }
    output.inner
}


/// Create a scroll area that scrolls in both directions, with a bar for each.
///
/// Example::
///
///     scroll_area_both(wide_and_tall_ui)
///
/// Args:
///     update_func (Callable[[], None]): draws the contents
///
///     persist_id (str): a name under which the scroll offset is kept, see scroll_area_vertical.
///         Default is none
#[pyfunction]
#[pyo3(signature = (update_fun, persist_id=None))]
unsafe fn scroll_area_both(update_fun: Bound<'_, PyAny>, persist_id: Option<&str>) -> PyResult<()> {
    let ui = current_ui(&UI)?;
    let clip = ui.available_rect_before_wrap();
    ui.scope(|ui| {
        ui.shrink_clip_rect(clip);
        let area = egui::ScrollArea::both().auto_shrink([false, false]);
        show_scroll_area(ui, area, persist_id, update_fun)
    })
    .inner
}

/// Create a horizontal scroll area.
///
/// Example::
///
///     def update_func():
///       heading("hi")
///       heading("there")
///       # a lot of elements
///     
///     scroll_area_horizontal(update_func)
#[pyfunction]
unsafe fn scroll_area_horizontal(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    egui::ScrollArea::horizontal().show(current_ui(&UI)?, |ui| run_nested_update_func(ui, update_fun)).inner
}

/// Create a scoped child ui.
///
/// You can use this to temporarily change the Style of a sub-region.
///
/// Example::
///
///     def update_func():
///       heading("0.5 opacity")
///       set_opacity(0.5)
///     
///     heading("normal opacity")
///     scope(update_func)
#[pyfunction]
unsafe fn scope(update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .scope(|ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// Control float with a slider.
///
/// Example::
///
///     data = Float(5)
///     # inside update_func
///     slider_float(data, 0, 50, "slide me")
#[pyfunction]
unsafe fn slider_float(value: &mut Float, min: f32, max: f32, text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.add(egui::Slider::new(&mut value.value, min..=max).text(text));
    Ok(())
}

/// Control int with a slider.
///
/// Example::
///
///     data = Int(5)
///     # inside update_func
///     slider_int(data, 0, 50, "slide me")
#[pyfunction]
unsafe fn slider_int(value: &mut Int, min: i32, max: i32, text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.add(
        egui::Slider::new(&mut value.value, min..=max)
            .text(text)
            .integer(),
    );
    Ok(())
}

/// Control a float range with two handles.
///
/// Args:
///     low: a Float holder for the lower bound.
///     high: a Float holder for the upper bound.
///     min: the minimum selectable value.
///     max: the maximum selectable value.
///     text: optional text shown beside the slider.
///     min_separation: the smallest allowed difference between the handles.
///     show_value: show editable values beside the handles.
///     vertical: draw the range slider vertically.
///
/// Returns:
///     True if the range changed this frame.
///
/// Example::
///
///     low = Float(20)
///     high = Float(80)
///     range_float(low, high, 0, 100, "Range")
#[pyfunction]
#[pyo3(signature = (low, high, min, max, text="", min_separation=0.0, show_value=true, vertical=false))]
unsafe fn range_float(
    low: &mut Float,
    high: &mut Float,
    min: f32,
    max: f32,
    text: &str,
    min_separation: f32,
    show_value: bool,
    vertical: bool,
) -> PyResult<bool> {
    let ui = current_ui(&UI)?;
    let mut slider = egui::RangeSlider::new(&mut low.value, &mut high.value, min..=max)
        .text(text)
        .min_separation(min_separation)
        .show_value(show_value);
    if vertical {
        slider = slider.vertical();
    }
    Ok(ui.add(slider).changed())
}

/// Control an integer range with two handles.
///
/// Args:
///     low: an Int holder for the lower bound.
///     high: an Int holder for the upper bound.
///     min: the minimum selectable value.
///     max: the maximum selectable value.
///     text: optional text shown beside the slider.
///     min_separation: the smallest allowed difference between the handles.
///     show_value: show editable values beside the handles.
///     vertical: draw the range slider vertically.
///
/// Returns:
///     True if the range changed this frame.
///
/// Example::
///
///     low = Int(20)
///     high = Int(80)
///     range_int(low, high, 0, 100, "Range")
#[pyfunction]
#[pyo3(signature = (low, high, min, max, text="", min_separation=0, show_value=true, vertical=false))]
unsafe fn range_int(
    low: &mut Int,
    high: &mut Int,
    min: i32,
    max: i32,
    text: &str,
    min_separation: i32,
    show_value: bool,
    vertical: bool,
) -> PyResult<bool> {
    let ui = current_ui(&UI)?;
    let mut slider = egui::RangeSlider::new(&mut low.value, &mut high.value, min..=max)
        .integer()
        .text(text)
        .min_separation(min_separation)
        .show_value(show_value);
    if vertical {
        slider = slider.vertical();
    }
    Ok(ui.add(slider).changed())
}

/// Control float by dragging the number.
///
/// Example::
///
///     data = Float(5)
///     # inside update_func
///     drag_float(data, 0, 50, 1.5)
#[pyfunction]
unsafe fn drag_float(value: &mut Float, min: f32, max: f32, speed: f32) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.add(
        egui::DragValue::new(&mut value.value)
            .speed(speed)
            .range(min..=max),
    );
    Ok(())
}

/// Control int by dragging the number.
///
/// Example::
///
///     data = Int(5)
///     # inside update_func
///     drag_int(data, 0, 50, 1)
#[pyfunction]
unsafe fn drag_int(value: &mut Int, min: i32, max: i32, speed: i32) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.add(
        egui::DragValue::new(&mut value.value)
            .speed(speed)
            .range(min..=max),
    );
    Ok(())
}

/// A clickable hyperlink
///
/// Example::
///
///     hyperlink("https://github.com/emilk/egui")
#[pyfunction]
unsafe fn hyperlink(url: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.hyperlink(url);
    Ok(())
}

/// A clickable hyperlink with label
///
/// Example::
///
///     hyperlink_to("egui on GitHub", "https://www.github.com/emilk/egui/")
#[pyfunction]
unsafe fn hyperlink_to(label: &str, url: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.hyperlink_to(label, url);
    Ok(())
}

/// Clickable text, that looks like a hyperlink.
/// To link to a web page, use hyperlink or hyperlink_to.
///
/// Example::
///
///     if link_clicked("egui on GitHub"):
///       print("clicked on a fake link")
#[pyfunction]
unsafe fn link_clicked(label: &str) -> PyResult<bool> {
    let ui = current_ui(&UI)?;

    Ok(ui.link(label).clicked())
}

/// Show a checkbox.
///
/// Example::
///
///     data = Bool(false)
///     # inside update_func
///     checkbox(data, "check me")
#[pyfunction]
unsafe fn checkbox(checked: &mut Bool, text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.checkbox(&mut checked.value, text);
    Ok(())
}

/// Acts like a checkbox, but looks like a selectable label.
///
/// Example::
///
///     data = Bool(false)
///     # inside update_func
///     toggle_value(data, "check me")
#[pyfunction]
unsafe fn toggle_value(selected: &mut Bool, text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.toggle_value(&mut selected.value, text);
    Ok(())
}

/// Show a radio button. It is selected if current_value == selected_value. If clicked, selected_value is assigned to current_value.
///
/// Example::
///
///     RED = 0
///     GREEN = 1
///     BLUE = 2
///     
///     c = Int(RED)
///     
///     radio_value(c, RED, "red")
///     radio_value(c, GREEN, "green")
///     radio_value(c, BLUE, "blue")
#[pyfunction]
unsafe fn radio_value(current_value: &mut Int, alternative: i32, text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.radio_value(&mut current_value.value, alternative, text);
    Ok(())
}

/// Show selectable text. It is selected if current_value == selected_value. If clicked, selected_value is assigned to current_value.
///
/// Example::
///
///     RED = 0
///     GREEN = 1
///     BLUE = 2
///     
///     c = Int(RED)
///     
///     selectable_value(c, RED, "red")
///     selectable_value(c, GREEN, "green")
///     selectable_value(c, BLUE, "blue")
#[pyfunction]
unsafe fn selectable_value(current_value: &mut Int, alternative: i32, text: &str) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.selectable_value(&mut current_value.value, alternative, text);
    Ok(())
}

/// Shows a combo box with values defined in "alternatives" and their corresponding names
/// defined in "names"
///
/// Example::
///
///     RED = 0
///     GREEN = 1
///     BLUE = 2
///
///     data = Int(RED)
///
///     def update_func(a):
///         combo_box(data, [RED, GREEN, BLUE], ["red", "green", "blue"], "choose your fate")
#[pyfunction]
unsafe fn combo_box(
    current_value: &mut Int,
    alternatives: Vec<i32>,
    names: Vec<String>,
    label: &str,
) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    egui::ComboBox::from_label(label)
        .popup_style(pyegui_core::popup_style::modifier(pyegui_core::popup_style::Kind::Dropdown))
        .selected_text(
            names
                .get(current_value.value.try_into().unwrap_or(0))
                .unwrap_or(&"Unknown".to_string()),
        )
        .show_ui(ui, |ui| {
            for i in 0..alternatives.len() {
                ui.selectable_value(
                    &mut current_value.value,
                    alternatives[i],
                    names.get(i).unwrap_or(&"Unknown".to_string()),
                );
            }
        });
    Ok(())
}

/// A simple progress bar.
/// value in the [0, 1] range, where 1 means “completed”.
///
/// Example::
///
///     progress(0.5)
#[pyfunction]
unsafe fn progress(value: f32) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.add(egui::widgets::ProgressBar::new(value).show_percentage());
    Ok(())
}

/// A spinner widget used to indicate loading.
///
/// Example::
///
///     spinner()
#[pyfunction]
unsafe fn spinner() -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.spinner();
    Ok(())
}

/// Shows a button with the given color. If the user clicks the button, a full color picker is shown.
///
/// Example::
///
///     color = RGB(0.27, 0.27, 0.27)
///     # inside udpate_func
///     color_edit_button_rgb(color)
///     heading(f"r:{color.r} g:{color.g} b:{color.b}")
#[pyfunction]
unsafe fn color_edit_button_rgb(rgb: &mut RGB) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    let mut tmp: [f32; 3] = [rgb.r, rgb.g, rgb.b];

    ui.color_edit_button_rgb(&mut tmp);

    rgb.r = tmp[0];
    rgb.g = tmp[1];
    rgb.b = tmp[2];

    Ok(())
}

/// Show an image available at the given uri.
///
/// Keyword args:
///
///     max_width (int), max_height (int): the image is scaled down to fit
///
///     size (float): shows the image in a square of this side, scaled up or down. The space is
///         kept while the image loads, so the layout does not jump when it appears
///
///     tint (color): multiplies the colors of the image. With a white icon, the icon takes the color
///
///     stroke (color): for an SVG file, replaces the color of its strokes (and its `currentColor`). The color
///         can be RGBA, `"#1e1e2e80"` or `(30, 30, 46, 128)`: its alpha is the opacity of the strokes
///
/// Example::
///
///     image("file://icons/gear.svg", size=16, stroke="#ff8800a0")
///     image("https://picsum.photos/480")
///     image("file://icons/folder.svg", size=48)
///     image("file://assets/ferris.png", max_height = 50, max_width = 50)
///     image("file://icons/gear.svg", max_width=16, max_height=16, tint=(120, 120, 128))
#[pyfunction]
#[pyo3(signature = (source, **kwargs))]
unsafe fn image(source: &str, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    let recolored = match style::kwarg_color(kwargs, "stroke")? {
        Some(color) => pyegui_core::icons::svg_with_stroke(source, color),
        None => None,
    };
    let mut img = match recolored {
        Some(src) => egui::Image::new(src),
        None => egui::Image::new(source),
    };

    if let Some(kwargs) = kwargs {
        if let Some(height) = kwargs.get_item("max_height")? {
            img = img.max_height(height.cast::<PyInt>()?.extract()?);
        }
        if let Some(width) = kwargs.get_item("max_width")? {
            img = img.max_width(width.cast::<PyInt>()?.extract()?);
        }
    }
    if let Some(size) = kwarg::<f32>(kwargs, "size")? {
        img = img.fit_to_exact_size(egui::vec2(size, size));
    }
    if let Some(tint) = style::kwarg_color(kwargs, "tint")? {
        img = img.tint(tint);
    }
    // an image is decoded in the background: draw again until it is there, or it stays blank
    // until the next mouse move
    if let Ok(egui::load::TexturePoll::Pending { .. }) = img.load_for_size(ui.ctx(), ui.available_size()) {
        ui.ctx().request_repaint();
    }
    ui.add(img);
    Ok(())
}

/// Creates a button with an image to the left of the text
///
/// Example::
///
///     if image_and_text_clicked("https://picsum.photos/480", "click me"):
///       print("clicked")
#[pyfunction]
unsafe fn image_and_text_clicked(source: &str, text: &str) -> PyResult<bool> {
    let ui = current_ui(&UI)?;

    Ok(ui.add(egui::Button::image_and_text(source, text)).clicked())
}

/// A visual separator. A horizontal or vertical line on layout.
///
/// Example::
///
///     separator()
#[pyfunction]
unsafe fn separator() -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.separator();
    Ok(())
}

/// Calling set_invisible() will cause all further widgets to be invisible, yet still allocate space.
///
/// The widgets will not be interactive (set_invisible() implies disable()).
///
/// Once invisible, there is no way to make the Ui visible again.
///
/// Example::
///
///     set_invisible()
///     heading("this will not be visible")
#[pyfunction]
unsafe fn set_invisible() -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.set_invisible();
    Ok(())
}

/// Calling disable() will cause the Ui to deny all future interaction and all the widgets will draw with a gray look.
///
/// Usually it is more convenient to use add_enabled.
///
/// Note that once disabled, there is no way to re-enable the Ui.
///
/// Example::
///
///     disable()
///     if button_clicked("you can't click me"):
///       pass
#[pyfunction]
unsafe fn disable() -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.disable();
    Ok(())
}

/// Add a section that is possibly disabled, i.e. greyed out and non-interactive.
///
/// If you call add_enabled from within an already disabled Ui, the result will always be disabled, even if the enabled argument is true.
///
/// Example::
///
///     add_enabled(False, lambda: button_clicked("you can't click me"))
///     button_clicked("but you can click me")
#[pyfunction]
unsafe fn add_enabled(enabled: bool, update_fun: Bound<'_, PyAny>) -> PyResult<()> {
    current_ui(&UI)?
        .add_enabled_ui(enabled, |ui| run_nested_update_func(ui, update_fun))
        .inner
}

/// Make the widget in this Ui semi-transparent.
///
/// opacity must be between 0.0 and 1.0, where 0.0 means fully transparent (i.e., invisible) and 1.0 means fully opaque.
/// Example::
///
///     set_opacity(0.5)
#[pyfunction]
unsafe fn set_opacity(opacity: f32) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.set_opacity(opacity);
    Ok(())
}

/// Shows a date, and will open a date picker popup when clicked.
///
/// Example::
///
///     date = Date(datetime.datetime.now())
///     # inside update_func
///     date_picker_button(date)
#[pyfunction]
unsafe fn date_picker_button(selection: &mut Date) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    let value = selection.value;
    let year = i16::try_from(value.year())
        .map_err(|_| PyValueError::new_err("Date year is out of the supported range"))?;
    let mut date = jiff::civil::Date::new(year, value.month() as i8, value.day() as i8)
        .map_err(|e| PyValueError::new_err(format!("Unsupported date: {}", e)))?;

    ui.add(egui_extras::DatePickerButton::new(&mut date));

    selection.value = NaiveDate::from_ymd_opt(date.year().into(), date.month() as u32, date.day() as u32)
        .ok_or(PyRuntimeError::new_err("Invalid date returned by date picker"))?;
    Ok(())
}

/// Shows a range of dates, and opens a calendar when clicked. The calendar has three modes: "Entre" (a
/// click on the start, then on the end), "À partir de" (>= a date, no end) and "Jusqu'à" (<= a date, no
/// start). "Effacer" gives every date.
///
/// Keyword args:
///     id (str): tells apart several pickers of the same ui. Default is "range"
///
/// Returns:
///     bool: True during the frame the range was changed
///
/// Example::
///
///     period = DateRange(None, None)
///     # inside update_func
///     if date_range_picker(period):
///         print(period.start, period.end)   # either can be None: an open end
#[pyfunction]
#[pyo3(signature = (selection, **kwargs))]
unsafe fn date_range_picker(selection: &mut DateRange, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<bool> {
    let ui = current_ui(&UI)?;
    let id = kwarg::<String>(kwargs, "id")?.unwrap_or_else(|| "range".into());
    let mut range = pyegui_core::date_range::DateRange { start: selection.start, end: selection.end };
    let response = pyegui_core::date_range::date_range_picker(ui, &id, &mut range);
    selection.start = range.start;
    selection.end = range.end;
    Ok(response.changed())
}

/// The calendar of a date under a field (or a cell) that was clicked, with its time of day and its range of dates
/// when asked. The caller draws the field, calls this while the calendar is open and stops when it says closed.
/// The date is kept as the text a field shows ("12/03/2026", "12/03/2026 14:30", "12/03/2026 → 20/03/2026"):
/// give back the text it returned.
///
/// Args:
///     id (str): tells apart several calendars
///
///     rect (tuple): where the field is, (left, top, right, bottom) as in `Response.rect`; the calendar opens under it
///
///     text (str): the date now (anything `parse_date` understands, or the empty text for none)
///
/// Keyword args:
///     time (bool): a time of day for each date. Default is False
///
///     range (bool): a start and an end. Default is False
///
/// Returns:
///     tuple: (text, closed). `text` is the new text when the date was changed in this frame (empty when it was
///     cleared), else None. `closed` is True when a click elsewhere, Escape or the end of the choice closes the calendar.
///
/// Example::
///
///     if field.clicked:
///         calendar_open = True
///     if calendar_open:
///         new, closed = date_picker_at("due", field.rect, holder.value, time=True)
///         if new is not None:
///             holder.value = new
///         calendar_open = not closed
#[pyfunction]
#[pyo3(signature = (id, rect, text, **kwargs))]
unsafe fn date_picker_at(id: &str, rect: (f32, f32, f32, f32), text: &str, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<(Option<String>, bool)> {
    use pyegui_core::date_pick::{date_picker_at as pick, parse_label, DatePickOptions};
    let ui = current_ui(&UI)?;
    let o = DatePickOptions { range: kwarg::<bool>(kwargs, "range")?.unwrap_or(false), time: kwarg::<bool>(kwargs, "time")?.unwrap_or(false) };
    let mut value = parse_label(text, &o, chrono::Local::now().date_naive());
    let anchor = egui::Rect::from_min_max(egui::pos2(rect.0, rect.1), egui::pos2(rect.2, rect.3));
    let got = pick(ui.ctx(), id, anchor, &mut value, &o);
    let new = got.changed.then(|| {
        let v = value.ordered();
        if v.is_empty() { String::new() } else { v.label(&o) }
    });
    Ok((new, got.closed))
}

/// The date a text says, in French: "12/03/2026" (day first), "demain", "lundi prochain", "dans 3 jours",
/// "il y a 2 semaines", "12 mars", "fin mars". None when the text is not understood.
///
/// Example::
///
///     parse_date("lundi prochain")   # datetime.date(...)
#[pyfunction]
fn parse_date(text: &str) -> Option<NaiveDate> {
    pyegui_core::date_input::parse_date(text, chrono::Local::now().date_naive())
}

/// A range of dates typed by a person, as (start, end) with None for an open end, or None when it is not
/// understood: "cette semaine", "ce mois-ci", "depuis lundi", "jusqu'au 20/03", "12/03 au 20/03", "demain",
/// "tout".
///
/// Example::
///
///     start, end = parse_date_range("depuis lundi")   # end is None
#[pyfunction]
fn parse_date_range(text: &str) -> Option<(Option<NaiveDate>, Option<NaiveDate>)> {
    pyegui_core::date_input::parse_any_range(text, chrono::Local::now().date_naive())
}

/// A day said the way people say it: "Aujourd'hui", "Hier", "lundi dernier", "12 mars", "12 mars 2025".
///
/// Example::
///
///     human_day(datetime.date.today())   # "Aujourd'hui"
#[pyfunction]
fn human_day(day: NaiveDate) -> String {
    pyegui_core::human_date::human_day(day, chrono::Local::now().date_naive())
}

/// Add extra space before the next widget.
///
/// The direction is dependent on the layout.
/// Example::
///
///     add_space(5)
///     heading("I'm so spaced now")
#[pyfunction]
unsafe fn add_space(amount: f32) -> PyResult<()> {
    let ui = current_ui(&UI)?;

    ui.add_space(amount);
    Ok(())
}

/// Forwards the Rust logs to Python logging, only from the thread running Python.
///
/// Logging to Python takes the GIL. A background thread logging while the Python thread holds
/// the GIL and waits for it deadlocks: the system font loader of egui does that when a label
/// shows a character missing from the default fonts, like an emoji or a symbol.
struct PythonThreadLogger {
    inner: pyo3_log::Logger,
    python_thread: std::thread::ThreadId,
}

impl log::Log for PythonThreadLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        self.inner.enabled(metadata)
    }

    fn log(&self, record: &log::Record) {
        if std::thread::current().id() == self.python_thread {
            self.inner.log(record);
        } else if record.level() <= log::Level::Warn {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

#[pymodule]
fn pyegui(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let logger = PythonThreadLogger {
        inner: pyo3_log::Logger::new(m.py(), pyo3_log::Caching::LoggersAndLevels)?,
        python_thread: std::thread::current().id(),
    };
    // fails only if the module is imported a second time, the first logger stays
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
    // classes
    m.add_class::<Str>()?;
    m.add_class::<Backdrop>()?;
    m.add_class::<Bool>()?;
    m.add_class::<Int>()?;
    m.add_class::<Float>()?;
    m.add_class::<RGB>()?;
    m.add_class::<Date>()?;
    m.add_class::<DateRange>()?;
    m.add_class::<Context>()?;
    m.add_class::<Layout>()?;
    m.add_class::<LayoutType>()?;
    m.add_class::<Scope>()?;
    m.add_class::<Group>()?;
    // functions
    m.add_function(wrap_pyfunction!(run_native, m)?)?;
    m.add_function(wrap_pyfunction!(heading, m)?)?;
    m.add_function(wrap_pyfunction!(monospace, m)?)?;
    m.add_function(wrap_pyfunction!(small, m)?)?;
    m.add_function(wrap_pyfunction!(strong, m)?)?;
    m.add_function(wrap_pyfunction!(weak, m)?)?;
    m.add_function(wrap_pyfunction!(label, m)?)?;
    m.add_function(wrap_pyfunction!(code, m)?)?;
    m.add_function(wrap_pyfunction!(code_editor, m)?)?;
    m.add_function(wrap_pyfunction!(text_edit_singleline, m)?)?;
    m.add_function(wrap_pyfunction!(text_edit_multiline, m)?)?;
    m.add_function(wrap_pyfunction!(button_clicked, m)?)?;
    m.add_function(wrap_pyfunction!(small_button_clicked, m)?)?;
    m.add_function(wrap_pyfunction!(horizontal, m)?)?;
    m.add_function(wrap_pyfunction!(horizontal_centered, m)?)?;
    m.add_function(wrap_pyfunction!(horizontal_top, m)?)?;
    m.add_function(wrap_pyfunction!(horizontal_wrapped, m)?)?;
    m.add_function(wrap_pyfunction!(aligned, m)?)?;
    m.add_function(wrap_pyfunction!(vertical, m)?)?;
    m.add_function(wrap_pyfunction!(vertical_centered, m)?)?;
    m.add_function(wrap_pyfunction!(vertical_centered_justified, m)?)?;
    m.add_function(wrap_pyfunction!(centered_and_justified, m)?)?;
    m.add_function(wrap_pyfunction!(collapsing, m)?)?;
    m.add_function(wrap_pyfunction!(indent, m)?)?;
    m.add_function(wrap_pyfunction!(group, m)?)?;
    m.add_function(wrap_pyfunction!(scroll_area_vertical, m)?)?;
    m.add_function(wrap_pyfunction!(scroll_area_horizontal, m)?)?;
    m.add_function(wrap_pyfunction!(scroll_area_both, m)?)?;
    m.add_function(wrap_pyfunction!(scope, m)?)?;
    m.add_function(wrap_pyfunction!(slider_float, m)?)?;
    m.add_function(wrap_pyfunction!(slider_int, m)?)?;
    m.add_function(wrap_pyfunction!(range_float, m)?)?;
    m.add_function(wrap_pyfunction!(range_int, m)?)?;
    m.add_function(wrap_pyfunction!(drag_int, m)?)?;
    m.add_function(wrap_pyfunction!(drag_float, m)?)?;
    m.add_function(wrap_pyfunction!(hyperlink, m)?)?;
    m.add_function(wrap_pyfunction!(hyperlink_to, m)?)?;
    m.add_function(wrap_pyfunction!(link_clicked, m)?)?;
    m.add_function(wrap_pyfunction!(checkbox, m)?)?;
    m.add_function(wrap_pyfunction!(radio_value, m)?)?;
    m.add_function(wrap_pyfunction!(toggle_value, m)?)?;
    m.add_function(wrap_pyfunction!(selectable_value, m)?)?;
    m.add_function(wrap_pyfunction!(combo_box, m)?)?;
    m.add_function(wrap_pyfunction!(progress, m)?)?;
    m.add_function(wrap_pyfunction!(spinner, m)?)?;
    m.add_function(wrap_pyfunction!(color_edit_button_rgb, m)?)?;
    m.add_function(wrap_pyfunction!(crate::image, m)?)?;
    m.add_function(wrap_pyfunction!(image_and_text_clicked, m)?)?;
    m.add_function(wrap_pyfunction!(separator, m)?)?;
    m.add_function(wrap_pyfunction!(set_invisible, m)?)?;
    m.add_function(wrap_pyfunction!(disable, m)?)?;
    m.add_function(wrap_pyfunction!(add_enabled, m)?)?;
    m.add_function(wrap_pyfunction!(set_opacity, m)?)?;
    m.add_function(wrap_pyfunction!(date_picker_button, m)?)?;
    m.add_function(wrap_pyfunction!(date_range_picker, m)?)?;
    m.add_function(wrap_pyfunction!(date_picker_at, m)?)?;
    m.add_function(wrap_pyfunction!(parse_date, m)?)?;
    m.add_function(wrap_pyfunction!(parse_date_range, m)?)?;
    m.add_function(wrap_pyfunction!(human_day, m)?)?;
    m.add_function(wrap_pyfunction!(add_space, m)?)?;
    containers::register(m)?;
    layout::register(m)?;
    table::register(m)?;
    table_view::register(m)?;
    tree::register(m)?;
    widgets::register(m)?;
    icons::register(m)?;
    native_dnd::register(m)?;
    cursor::register(m)?;
    titlebar::register(m)?;
    shell::register(m)?;
    viewport::register(m)?;
    transfer::register(m)?;
    dock::register(m)?;
    tab_view::register(m)?;
    grid::register(m)?;
    plot::register(m)?;
    markdown::register(m)?;
    #[cfg(feature = "pdf")]
    markdown_pdf::register(m)?;
    style::register(m)?;
    #[cfg(feature = "terminal")]
    terminal::register(m)?;
    watcher::register(m)?;
    files::register(m)?;
    path::register(m)?;
    #[cfg(feature = "pdf")]
    pdf::register(m)?;
    image_view::register(m)?;
    #[cfg(feature = "pdf")]
    pdf_view::register(m)?;
    tags::register(m)?;
    property_set::register(m)?;
    frontmatter::register(m)?;
    embed::register(m)?;
    vues::register(m)?;
    settings::register(m)?;
    debuglog::register(m)?;
    Ok(())
}
