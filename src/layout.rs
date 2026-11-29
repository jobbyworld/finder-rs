//! Layout rules, Python side: the keyword args and the dicts of `set_layout` turned into the [`Tokens`] of
//! `pyegui_core::layout` (which holds the rules, the resolution of the values and the box of a region), the
//! functions `sidebar_panel`, `topbar_panel`, `bottombar_panel` and `sidebar_section`.
//!
//! A value is looked up from the most specific to the most general: the arguments of the call, then
//! the rules of the region, then the global rules, then the defaults of the framework.

use eframe::egui::{self, Color32, Margin, Stroke};
use pyo3::prelude::*;
use pyo3::types::PyBool;
use pyo3::types::{PyAny, PyDict};

use pyegui_core::sheet::{default_outline, OutlineParts};

use crate::style::{extract_color, kwarg_color};
use crate::{kwarg, panel_parent_ui, run_nested_update_func, with_bool_copy, Bool, UI};

pub(crate) use pyegui_core::layout::{
    begin_frame, central_frame, dock_gap, dock_growth, dock_inner_margin, dock_rules, fullsize,
    set_fullsize_content, set_region_theme, set_window_radius, token_sheet, RegionBox, Resolved, Side, Tokens, REGIONS,
    TOKEN_NAMES,
};

/// The value of a key of a dict of keyword args, None when it is not there or is None
fn given<'py>(kwargs: Option<&Bound<'py, PyDict>>, key: &str) -> PyResult<Option<Bound<'py, PyAny>>> {
    Ok(match kwargs {
        Some(kwargs) => kwargs.get_item(key)?.filter(|v| !v.is_none()),
        None => None,
    })
}

/// `outline`: (width, color) gives the three parts; "none", False or 0 hides the line; True shows it
fn kwarg_outline(kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<OutlineParts> {
    let Some(value) = given(kwargs, "outline")? else { return Ok(OutlineParts::default()) };
    if let Ok(flag) = value.cast::<PyBool>() {
        return Ok(if flag.is_true() { OutlineParts { shown: Some(true), ..Default::default() } } else { OutlineParts::hidden() });
    }
    if value.extract::<String>().is_ok_and(|s| s == "none") || value.extract::<f64>().is_ok_and(|n| n == 0.0) {
        return Ok(OutlineParts::hidden());
    }
    match value.extract::<(f32, Bound<'_, PyAny>)>() {
        Ok((width, color)) => Ok(OutlineParts::stroke(Stroke::new(width, extract_color(&color)?))),
        Err(_) => Err(pyo3::exceptions::PyValueError::new_err("outline is (width, color), \"none\", False or True")),
    }
}

/// `margin`: a number, (x, y) or (left, right, top, bottom)
fn kwarg_margin(kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Option<Margin>> {
    let Some(value) = given(kwargs, "margin")? else { return Ok(None) };
    let json = crate::style::py_to_json(&value)?;
    pyegui_core::sheet::margin_value(&json).map_err(pyo3::exceptions::PyValueError::new_err)
}

/// The keys of a dict of layout values that are not known, as an error
fn check_keys(dict: &Bound<'_, PyDict>, allowed: &[&str], what: &str) -> PyResult<()> {
    for key in dict.keys() {
        let name: String = key.extract()?;
        if !allowed.contains(&name.as_str()) {
            return Err(pyo3::exceptions::PyValueError::new_err(format!("unknown layout key '{name}' {what}: the values are {allowed:?}")));
        }
    }
    Ok(())
}
/// the key of the global rules that is not a token: what is seen between the boxes
const BACKGROUND: &str = "background";

/// The rules given in the keyword args or in the dict of a region
pub(crate) fn tokens_from_kwargs(kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Tokens> {
    let mut outline = kwarg_outline(kwargs)?;
    // a part given alone wins over the same part of `outline` in the same dict
    outline = OutlineParts {
        width: kwarg::<f32>(kwargs, "outline_width")?,
        color: kwarg_color(kwargs, "outline_color")?,
        shown: kwarg::<bool>(kwargs, "outline_shown")?,
    }
    .or(outline);
    Ok(Tokens {
        gap: kwarg::<f32>(kwargs, "gap")?,
        margin: kwarg_margin(kwargs)?,
        rounding: kwarg::<f32>(kwargs, "rounding")?,
        outline,
        opacity: kwarg::<f32>(kwargs, "opacity")?,
        inner_margin: kwarg::<f32>(kwargs, "inner_margin")?,
        sheet: kwarg_color(kwargs, "sheet")?,
    })
}

/// Merges a dict into the values of a region: a key given replaces the value (`outline` its three parts), a key that
/// is None forgets it, the keys left out are kept
fn merge_tokens(tokens: &mut Tokens, dict: &Bound<'_, PyDict>) -> PyResult<()> {
    let given = tokens_from_kwargs(Some(dict))?;
    let keys: Vec<String> = dict.keys().iter().map(|k| k.extract::<String>()).collect::<PyResult<_>>()?;
    tokens.merge(&given, &keys);
    Ok(())
}

/// Sets the rules: the keys of the dict are the global values, and the name of a region holds the
/// values of this region. Replaces the previous rules, or merges the dict into them when it holds `merge=True`
/// (a value None forgets it, what is left out is kept; `shell` is merged into the shell rules too).
pub(crate) fn set_rules(dict: &Bound<'_, PyDict>) -> PyResult<()> {
    let mut top_keys: Vec<&str> = TOKEN_NAMES.to_vec();
    top_keys.extend(REGIONS);
    top_keys.extend([BACKGROUND, "shell", "merge"]);
    check_keys(dict, &top_keys, "of set_layout")?;
    for region in REGIONS {
        if let Some(values) = dict.get_item(region)?.filter(|v| !v.is_none()) {
            check_keys(values.cast::<PyDict>()?, &TOKEN_NAMES, &format!("in {region}=dict(...)"))?;
        }
    }
    let merge = kwarg::<bool>(Some(dict), "merge")?.unwrap_or(false);
    // the values of the whole window: the dict without the regions and the other keys
    let global_dict = PyDict::new(dict.py());
    for (key, value) in dict.iter() {
        let name: String = key.extract()?;
        if TOKEN_NAMES.contains(&name.as_str()) {
            global_dict.set_item(key, value)?;
        }
    }
    let shell = match dict.get_item("shell")?.filter(|v| !v.is_none()) {
        Some(values) => Some(crate::shell::shell_tokens(Some(values.cast::<PyDict>()?), true)?),
        None => None,
    };
    let background = kwarg_color(Some(dict), BACKGROUND)?;

    if !merge {
        let global = tokens_from_kwargs(Some(&global_dict))?;
        let mut regions = std::collections::HashMap::new();
        for region in REGIONS {
            if let Some(values) = dict.get_item(region)?.filter(|v| !v.is_none()) {
                regions.insert(region.to_string(), tokens_from_kwargs(Some(values.cast::<PyDict>()?))?);
            }
        }
        pyegui_core::shell::set_rules(shell.unwrap_or_default());
        pyegui_core::layout::set_rules(global, regions, background);
        return Ok(());
    }

    // merge: parse everything first, so that an error changes nothing
    let mut rules_now = pyegui_core::layout::with_rules(|rules| (rules.global.clone(), rules.regions.clone(), rules.background));
    merge_tokens(&mut rules_now.0, &global_dict)?;
    for region in REGIONS {
        match dict.get_item(region)? {
            Some(values) if values.is_none() => {
                rules_now.1.remove(region);
            }
            Some(values) => merge_tokens(rules_now.1.entry(region.to_string()).or_default(), values.cast::<PyDict>()?)?,
            None => {}
        }
    }
    if dict.contains(BACKGROUND)? {
        rules_now.2 = background;
    }
    if let Some(shell) = shell {
        pyegui_core::shell::update_rules(|rules| *rules = shell.or(rules));
    }
    pyegui_core::layout::with_rules(|rules| {
        rules.active = true;
        (rules.global, rules.regions, rules.background) = rules_now;
    });
    Ok(())
}

/// The values a region is drawn with now (`Context.layout_values`): the call left out, the rules of the region,
/// the global rules, the style tokens, the defaults
pub(crate) fn region_values<'py>(py: Python<'py>, region: &str, dark: Option<bool>) -> PyResult<Bound<'py, PyDict>> {
    if !REGIONS.contains(&region) {
        return Err(pyo3::exceptions::PyValueError::new_err(format!("unknown region '{region}': the regions are {REGIONS:?}")));
    }
    let before = pyegui_core::layout::region_theme();
    let r = pyegui_core::layout::resolve_for(region, dark);
    let hex = |c: Color32| {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    };
    let d = PyDict::new(py);
    d.set_item("gap", r.gap)?;
    d.set_item("margin", r.margin.map(|m| (m.left, m.right, m.top, m.bottom)))?;
    d.set_item("rounding", r.rounding)?;
    d.set_item("outline_width", r.outline_parts.width.unwrap_or(default_outline().width))?;
    d.set_item("outline_color", hex(r.outline_parts.color.unwrap_or(default_outline().color)))?;
    d.set_item("outline_shown", r.outline_parts.shown != Some(false))?;
    d.set_item("outline", (r.outline.width, hex(r.outline.color)))?;
    d.set_item("opacity", r.opacity)?;
    d.set_item("inner_margin", r.inner_margin)?;
    // the colors as set by the rules and the tokens, None when nothing gives one (the theme decides then)
    let dark_now = dark.unwrap_or(before);
    d.set_item("sheet", r.sheet_set(dark_now).map(hex))?;
    Ok(d)
}

// the panels of the regions

/// How a box of a region is drawn, besides its tokens (the options of `pyegui_core::layout::RegionBox`, with the
/// `Bool` holder of the Python side for `expanded`)
#[derive(Default)]
pub(crate) struct PyRegionBox {
    /// the panel is shown when expanded.value is True
    pub expanded: Option<Py<Bool>>,
    pub title_bar: bool,
    pub inner_margin: Option<Margin>,
    pub content_height: Option<f32>,
}

/// `show_region` of the core with a Python function as content and a `Bool` holder for `expanded`
pub(crate) unsafe fn show_region(
    py: Python<'_>,
    panel: egui::Panel,
    side: Side,
    region: &str,
    call: &Tokens,
    options: PyRegionBox,
    content: impl FnOnce(&mut egui::Ui) -> PyResult<()>,
) -> PyResult<()> {
    let ui = panel_parent_ui(&UI)?;
    let mut result = Ok(());
    let PyRegionBox { expanded, title_bar, inner_margin, content_height } = options;
    let run = |is_expanded: Option<&mut bool>| {
        let options = RegionBox { expanded: is_expanded, title_bar, inner_margin, content_height };
        pyegui_core::layout::show_region(ui, panel, side, region, call, options, |ui| result = content(ui));
    };
    match expanded {
        Some(holder) => with_bool_copy(py, &holder, |is_expanded| run(Some(is_expanded))),
        None => run(None),
    }
    result
}

unsafe fn show_region_panel(

    mut panel: egui::Panel,
    side: Side,
    region: &str,
    update_fun: Bound<'_, PyAny>,
    kwargs: Option<&Bound<'_, PyDict>>,
) -> PyResult<()> {
    if let Some(resizable) = kwarg::<bool>(kwargs, "resizable")? {
        panel = panel.resizable(resizable);
    }
    if let Some(size) = kwarg::<f32>(kwargs, "default_size")? {
        panel = panel.default_size(size);
    }
    if let Some(size) = kwarg::<f32>(kwargs, "min_size")? {
        panel = panel.min_size(size);
    }
    if let Some(size) = kwarg::<f32>(kwargs, "max_size")? {
        panel = panel.max_size(size);
    }
    if let Some(size) = kwarg::<f32>(kwargs, "exact_size")? {
        panel = panel.exact_size(size);
    }
    let options = PyRegionBox {
        expanded: kwarg::<Py<Bool>>(kwargs, "expanded")?,
        title_bar: region == "sidebar",
        ..PyRegionBox::default()
    };
    let py = update_fun.py();
    show_region(py, panel, side, region, &tokens_from_kwargs(kwargs)?, options, |ui| run_nested_update_func(ui, update_fun))
}

fn panel_id(kwargs: Option<&Bound<'_, PyDict>>, default: &str) -> PyResult<String> {
    Ok(kwarg::<String>(kwargs, "id")?.unwrap_or_else(|| default.to_string()))
}

/// The sidebar: a box at the left of the window, as tall as the window, that can be resized. On macOS
/// with fullsize_content the room of the window buttons is kept at its top.
///
/// Keyword args:
///
///     id (str): id of the panel. Default is "sidebar"
///
///     default_size (float), min_size (float), max_size (float), exact_size (float), resizable (bool):
///         the width, see left_panel
///
///     expanded (Bool): the panel is shown when expanded.value is True
///
///     gap, margin, rounding, outline, outline_width, outline_color, outline_shown, sheet, opacity, inner_margin:
///         the layout rules of this region, see Context.set_layout. They are looked up in the call, then in the
///         rules of the sidebar, then in the global rules, then in the style tokens (`layout.sidebar.outline`,
///         `layout.sidebar.outline_width`, `layout.sidebar.outline_color`, `layout.sidebar.outline_shown`,
///         `layout.sidebar.rounding`, `layout.sidebar.margin`, `layout.sidebar.sheet`; "none" is no outline)
///
///     The line of the edge that resizes the sidebar is given by the style sheet: `layout.sidebar.resize_stroke`
///     at rest (no line by default, "none" for none), `layout.sidebar.resize_hover_stroke` under the mouse and
///     `layout.sidebar.resize_active_stroke` while it is dragged (`layout.resize_stroke`... for all the regions).
///     Not given, it is the stroke of the hovered and active widgets of the theme. The same tokens with `topbar`
///     and `bottombar` are read by topbar_panel and bottombar_panel.
///
/// Example::
///
///     def update_func(ctx):
///         sidebar_panel(lambda: label("Files"), default_size=200)
///         topbar_panel(lambda: label("Title"))
///         heading("Content")
#[pyfunction]
#[pyo3(signature = (update_fun, **kwargs))]
unsafe fn sidebar_panel(update_fun: Bound<'_, PyAny>, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
    let id = panel_id(kwargs, "sidebar")?;
    show_region_panel(egui::Panel::left(id), Side::Left, "sidebar", update_fun, kwargs)
}

/// The top bar: a box at the top of the window, after the sidebar if there is one. Accepts the same
/// keyword args as sidebar_panel, the size being the height. Default id is "topbar".
///
/// Example::
///
///     def update_func(ctx):
///         topbar_panel(lambda: heading("Title"))
#[pyfunction]
#[pyo3(signature = (update_fun, **kwargs))]
unsafe fn topbar_panel(update_fun: Bound<'_, PyAny>, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
    let id = panel_id(kwargs, "topbar")?;
    show_region_panel(egui::Panel::top(id), Side::Top, "topbar", update_fun, kwargs)
}

/// The bottom bar: a box at the bottom of the window. Accepts the same keyword args as
/// sidebar_panel, the size being the height. Default id is "bottombar".
///
/// Example::
///
///     def update_func(ctx):
///         bottombar_panel(lambda: small("Ready"))
#[pyfunction]
#[pyo3(signature = (update_fun, **kwargs))]
unsafe fn bottombar_panel(update_fun: Bound<'_, PyAny>, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
    let id = panel_id(kwargs, "bottombar")?;
    show_region_panel(egui::Panel::bottom(id), Side::Bottom, "bottombar", update_fun, kwargs)
}

/// A section of a sidebar that folds: a small title (like Favoris, Emplacements, Étiquettes of the Finder) that a
/// click folds or opens, a chevron at its right while the title is under the pointer, the content under it when it
/// is open, then a gap. It is the section of finder-rs (`pyegui_core::section`), drawn the same in both Finders.
///
/// The look comes from the style tokens (see Context.set_style_tokens): `section.text` (color of the title),
/// `section.font_size` (the size of the Small text by default), `section.height` (22), `section.gap` (12, the space
/// after the section), `section.uppercase` (False), `section.chevron` ("hover", "always" or "none") and
/// `section.chevron_size` (16).
///
/// Args:
///     title (str): the title of the section
///
///     update_func (Callable[[], None]): draws the content of the section, called only when it is open
///
/// Keyword args:
///
///     open (Bool): the open state, kept by the app (to save it); a click on the title changes open.value.
///         A holder, created once outside update_func (rule 2), not a plain bool: a bool given at every frame could
///         not be changed by the click (it raises TypeError). For a first state without a holder, use
///         default_open. Without it, the state is kept by egui under `id` (and saved with the memory of egui)
///
///     id (str): the id of the section when `open` is not given. Default is the title
///
///     default_open (bool): the state of a section that was never clicked, when `open` is not given. Default is True
///
/// Returns:
///     bool: the section is open
///
/// Example::
///
///     favorites_open = Bool(True)
///
///     def sidebar():
///         if sidebar_section("Favoris", favorites_ui, open=favorites_open):
///             pass
///         sidebar_section("Emplacements", locations_ui)
///         sidebar_section("Étiquettes", tags_ui, default_open=False)
#[pyfunction]
#[pyo3(signature = (title, update_func, **kwargs))]
unsafe fn sidebar_section(title: &str, update_func: Bound<'_, PyAny>, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<bool> {
    let ui = crate::current_ui(&UI)?;
    let py = update_func.py();
    let mut result = Ok(());
    let holder = match kwargs.and_then(|k| k.get_item("open").ok().flatten()).filter(|v| !v.is_none()) {
        Some(value) => Some(value.extract::<Py<Bool>>().map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err(
                "sidebar_section(open=...) is a Bool holder created once outside update_func (rule 2), not a bool: use default_open for the first state",
            )
        })?),
        None => None,
    };
    let open = match holder {
        Some(holder) => with_bool_copy(py, &holder, |open| {
            pyegui_core::section::show(ui, open, title, |ui| result = run_nested_update_func(ui, update_func)).open
        }),
        None => {
            let id = kwarg::<String>(kwargs, "id")?.unwrap_or_else(|| title.to_owned());
            let default_open = kwarg::<bool>(kwargs, "default_open")?.unwrap_or(true);
            let id = egui::Id::unique(("pyegui-sidebar-section", id));
            pyegui_core::section::show_remembered(ui, id, title, default_open, |ui| result = run_nested_update_func(ui, update_func)).open
        }
    };
    result.map(|_| open)
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(sidebar_section, m)?)?;
    m.add_function(wrap_pyfunction!(sidebar_panel, m)?)?;
    m.add_function(wrap_pyfunction!(topbar_panel, m)?)?;
    m.add_function(wrap_pyfunction!(bottombar_panel, m)?)?;
    Ok(())
}
