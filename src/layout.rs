//! Layout rules: a few values (gap, margin, rounding, outline, opacity, inner margin) given once for the
//! whole window and overridden by region when needed. The regions are the sidebar, the top bar, the
//! bottom bar, the central area and the dock.
//!
//! A value is looked up from the most specific to the most general: the arguments of the call, then
//! the rules of the region, then the global rules, then the defaults of the framework.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};

use eframe::egui::{self, Color32, Frame, Margin, Stroke};
use pyo3::types::PyBool;
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyDict};

use pyegui_core::sheet::{default_outline, gap_margin, OutlineParts, SIDE_BOTTOM, SIDE_LEFT, SIDE_RIGHT, SIDE_TOP};

use crate::style::{extract_color, kwarg_color};
use crate::{kwarg, panel_parent_ui, run_nested_update_func, with_bool_copy, Bool, UI};

pub(crate) use pyegui_core::sheet::REGIONS;

/// The values a rule can set. A value that is None is not set at this level.
#[derive(Clone, Default)]
pub(crate) struct Tokens {
    gap: Option<f32>,
    /// the outer margin of the box, instead of the one the gap gives
    margin: Option<Margin>,
    rounding: Option<f32>,
    /// the outline by parts: `outline` gives the three, `outline_width`, `outline_color`, `outline_shown` one each
    outline: OutlineParts,
    opacity: Option<f32>,
    inner_margin: Option<f32>,
    sheet: Option<Color32>,
}

const TOKEN_NAMES: [&str; 10] =
    ["gap", "margin", "rounding", "outline", "outline_width", "outline_color", "outline_shown", "opacity", "inner_margin", "sheet"];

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

impl Tokens {
    pub(crate) fn from_kwargs(kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Tokens> {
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

    /// What is set here, completed by what is set in `other`
    fn or(&self, other: &Tokens) -> Tokens {
        Tokens {
            gap: self.gap.or(other.gap),
            margin: self.margin.or(other.margin),
            rounding: self.rounding.or(other.rounding),
            outline: self.outline.or(other.outline),
            opacity: self.opacity.or(other.opacity),
            inner_margin: self.inner_margin.or(other.inner_margin),
            sheet: self.sheet.or(other.sheet),
        }
    }

    /// Merges a dict into these values: a key given replaces the value (`outline` its three parts), a key that is
    /// None forgets it, the keys left out are kept
    fn merge(&mut self, dict: &Bound<'_, PyDict>) -> PyResult<()> {
        let given = Tokens::from_kwargs(Some(dict))?;
        for key in dict.keys() {
            let name: String = key.extract()?;
            match name.as_str() {
                "gap" => self.gap = None,
                "margin" => self.margin = None,
                "rounding" => self.rounding = None,
                "outline" => self.outline = OutlineParts::default(),
                "outline_width" => self.outline.width = None,
                "outline_color" => self.outline.color = None,
                "outline_shown" => self.outline.shown = None,
                "opacity" => self.opacity = None,
                "inner_margin" => self.inner_margin = None,
                "sheet" => self.sheet = None,
                _ => {}
            }
        }
        *self = given.or(self);
        Ok(())
    }
}

#[derive(Default)]
struct Rules {
    /// the rules were given, or a region was drawn: the framework lays the window out
    active: bool,
    global: Tokens,
    background: Option<Color32>,
    regions: HashMap<String, Tokens>,
}

static RULES: LazyLock<Mutex<Rules>> = LazyLock::new(|| Mutex::new(Rules::default()));

/// The values of a region, all set
#[derive(Clone, Copy)]
pub(crate) struct Resolved {
    pub gap: f32,
    /// the outer margin given by the call, the rules or the tokens; None: the one of the gap
    pub margin: Option<Margin>,
    pub rounding: f32,
    pub outline: Stroke,
    /// the outline by parts, before the defaults (for `Context.layout_values`)
    outline_parts: OutlineParts,
    pub opacity: f32,
    pub inner_margin: f32,
    /// the sheet given by the call or by the rules of the region
    sheet: Option<Color32>,
    /// the sheet of the global rules, used after the style tokens
    global_sheet: Option<Color32>,
    /// index of the region in REGIONS, to find its style token
    region: usize,
}

/// The sheet given by the style tokens for a region, if any: `layout.<region>.sheet`, then `layout.sheet`
/// (the tokens are kept by `pyegui_core::sheet`, set by `Context.set_style_tokens`)
pub(crate) fn token_sheet(region: &str, dark: bool) -> Option<Color32> {
    pyegui_core::sheet::layout_sheet(region, dark)
}

impl Resolved {
    /// The fill of the boxes of the region: the sheet color (the panel color by default) with the opacity.
    /// The order is: the call and the rules of the region, the style token of the region, the style
    /// token of the whole window, the global rules, the panel color.
    pub(crate) fn sheet_fill(&self, visuals: &egui::Visuals) -> Color32 {
        let token = pyegui_core::sheet::layout_sheet(REGIONS.get(self.region).copied().unwrap_or(""), visuals.dark_mode);
        self.sheet.or(token).or(self.global_sheet).unwrap_or(visuals.panel_fill).gamma_multiply(self.opacity)
    }
}

impl Resolved {
    /// The sheet of the region as set by the call, the rules or the tokens (None when nothing gives one)
    fn sheet_set(&self, dark: bool) -> Option<Color32> {
        let token = pyegui_core::sheet::layout_sheet(REGIONS.get(self.region).copied().unwrap_or(""), dark);
        self.sheet.or(token).or(self.global_sheet)
    }
}

/// What is seen between the boxes: the background of the rules (the panel color by default)
pub(crate) fn background(visuals: &egui::Visuals) -> Color32 {
    let rules = RULES.lock().unwrap_or_else(|e| e.into_inner());
    rules.background.unwrap_or(visuals.panel_fill)
}

const DEFAULT_GAP: f32 = 8.0;
const DEFAULT_ROUNDING: f32 = 12.0;

fn default_inner_margin(region: &str) -> f32 {
    match region {
        "sidebar" => 12.0,
        _ => 8.0,
    }
}

/// The values of a region: the call, then the region, then the global rules, then the defaults
pub(crate) fn resolve(region: &str, call: &Tokens) -> Resolved {
    let rules = RULES.lock().unwrap_or_else(|e| e.into_inner());
    let mut tokens = call.clone();
    if let Some(of_region) = rules.regions.get(region) {
        tokens = tokens.or(of_region);
    }
    let own_sheet = tokens.sheet;
    tokens = tokens.or(&rules.global);
    // then the tokens of the style sheet (`layout.<region>.outline` and its parts, `layout.<region>.rounding`,
    // `layout.<region>.margin`, then the same `layout.*` for all the regions)
    let dark = REGION_DARK.load(Ordering::Relaxed);
    tokens.outline = tokens.outline.or(pyegui_core::sheet::layout_outline_parts(region, dark));
    tokens.rounding = tokens.rounding.or_else(|| pyegui_core::sheet::layout_rounding(region, dark));
    tokens.margin = tokens.margin.or_else(|| pyegui_core::sheet::layout_margin(region, dark));
    tokens.gap = tokens.gap.or_else(|| pyegui_core::sheet::layout_spacing(region, dark, true));
    tokens.inner_margin = tokens.inner_margin.or_else(|| pyegui_core::sheet::layout_spacing(region, dark, false));
    Resolved {
        gap: tokens.gap.unwrap_or(DEFAULT_GAP),
        margin: tokens.margin,
        rounding: tokens.rounding.unwrap_or(DEFAULT_ROUNDING),
        outline: tokens.outline.resolve(default_outline()),
        outline_parts: tokens.outline,
        opacity: tokens.opacity.unwrap_or(1.0).clamp(0.0, 1.0) * pyegui_core::shell::sheet_factor(),
        inner_margin: tokens.inner_margin.unwrap_or_else(|| default_inner_margin(region)),
        sheet: own_sheet,
        global_sheet: rules.global.sheet,
        region: REGIONS.iter().position(|r| *r == region).unwrap_or(usize::MAX),
    }
}

/// The rules of the dock when the framework lays the window out, to be used as its defaults
pub(crate) fn dock_rules() -> Option<Resolved> {
    let active = RULES.lock().unwrap_or_else(|e| e.into_inner()).active;
    active.then(|| resolve("dock", &Tokens::default()))
}

/// The gap between the panes of the dock when nothing in the call gives it: the rules (when the window is laid
/// out by them), else the style token `layout.dock.gap` / `layout.gap` alone
pub(crate) fn dock_gap() -> Option<f32> {
    match dock_rules() {
        Some(rules) => Some(rules.gap),
        None => pyegui_core::sheet::layout_spacing("dock", REGION_DARK.load(Ordering::Relaxed), true),
    }
}

/// The margin inside a pane of the dock, as [`dock_gap`]: `layout.dock.inner_margin` / `layout.inner_margin`
pub(crate) fn dock_inner_margin() -> Option<f32> {
    match dock_rules() {
        Some(rules) => Some(rules.inner_margin),
        None => pyegui_core::sheet::layout_spacing("dock", REGION_DARK.load(Ordering::Relaxed), false),
    }
}

/// How much the dock grows (left, right, top, bottom, negative: shrinks) beyond the central area it is drawn in, so
/// that the space around it is the margin of the dock (`set_layout(dock=dict(margin=...))`, token
/// `layout.dock.margin`, or the global margin) instead of the margin of the central area. None when the dock has
/// no margin of its own or the window is not laid out by the rules.
pub(crate) fn dock_growth() -> Option<[f32; 4]> {
    if !RULES.lock().unwrap_or_else(|e| e.into_inner()).active {
        return None;
    }
    let want = resolve("dock", &Tokens::default()).margin?;
    let have = margins(PLACED.load(Ordering::Relaxed), None, &resolve("central", &Tokens::default()));
    Some([
        f32::from(have.left) - f32::from(want.left),
        f32::from(have.right) - f32::from(want.right),
        f32::from(have.top) - f32::from(want.top),
        f32::from(have.bottom) - f32::from(want.bottom),
    ])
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
        let global = Tokens::from_kwargs(Some(&global_dict))?;
        let mut regions = HashMap::new();
        for region in REGIONS {
            if let Some(values) = dict.get_item(region)?.filter(|v| !v.is_none()) {
                regions.insert(region.to_string(), Tokens::from_kwargs(Some(values.cast::<PyDict>()?))?);
            }
        }
        pyegui_core::shell::set_rules(shell.unwrap_or_default());
        let mut rules = RULES.lock().unwrap_or_else(|e| e.into_inner());
        *rules = Rules { active: true, global, background, regions };
        return Ok(());
    }

    // merge: parse everything first, so that an error changes nothing
    let mut rules_now = {
        let rules = RULES.lock().unwrap_or_else(|e| e.into_inner());
        (rules.global.clone(), rules.regions.clone(), rules.background)
    };
    rules_now.0.merge(&global_dict)?;
    for region in REGIONS {
        match dict.get_item(region)? {
            Some(values) if values.is_none() => {
                rules_now.1.remove(region);
            }
            Some(values) => rules_now.1.entry(region.to_string()).or_default().merge(values.cast::<PyDict>()?)?,
            None => {}
        }
    }
    if dict.contains(BACKGROUND)? {
        rules_now.2 = background;
    }
    if let Some(shell) = shell {
        pyegui_core::shell::update_rules(|rules| *rules = shell.or(rules));
    }
    let mut rules = RULES.lock().unwrap_or_else(|e| e.into_inner());
    rules.active = true;
    (rules.global, rules.regions, rules.background) = rules_now;
    Ok(())
}

/// The values a region is drawn with now (`Context.layout_values`): the call left out, the rules of the region,
/// the global rules, the style tokens, the defaults
pub(crate) fn region_values<'py>(py: Python<'py>, region: &str, dark: Option<bool>) -> PyResult<Bound<'py, PyDict>> {
    if !REGIONS.contains(&region) {
        return Err(pyo3::exceptions::PyValueError::new_err(format!("unknown region '{region}': the regions are {REGIONS:?}")));
    }
    let before = REGION_DARK.load(Ordering::Relaxed);
    if let Some(dark) = dark {
        REGION_DARK.store(dark, Ordering::Relaxed);
    }
    let r = resolve(region, &Tokens::default());
    REGION_DARK.store(before, Ordering::Relaxed);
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

// where the panels are, to know which sides of a box face another box

const LEFT: u8 = SIDE_LEFT;
const RIGHT: u8 = SIDE_RIGHT;
const TOP: u8 = SIDE_TOP;
const BOTTOM: u8 = SIDE_BOTTOM;

static PLACED: AtomicU8 = AtomicU8::new(0);
/// the theme of the frame being drawn, for the style tokens of the regions
static REGION_DARK: AtomicBool = AtomicBool::new(false);

/// The theme of the frame: the tokens of the regions are the ones of this theme
pub(crate) fn set_region_theme(dark: bool) {
    REGION_DARK.store(dark, Ordering::Relaxed);
}
static FULLSIZE: AtomicBool = AtomicBool::new(false);

/// The content goes under the title bar (macOS fullsize_content or custom_titlebar)
pub(crate) fn fullsize() -> bool {
    FULLSIZE.load(Ordering::Relaxed)
}

/// Called before the update function of every frame
pub(crate) fn begin_frame() {
    PLACED.store(0, Ordering::Relaxed);
}

/// macOS: the content goes under the title bar, with the window buttons over the top left corner
pub(crate) fn set_fullsize_content(fullsize: bool) {
    FULLSIZE.store(fullsize, Ordering::Relaxed);
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Side {
    Left,
    #[allow(dead_code)] // no right box yet: its margins are ready
    Right,
    Top,
    Bottom,
}

impl Side {
    fn flag(self) -> u8 {
        match self {
            Side::Left => LEFT,
            Side::Right => RIGHT,
            Side::Top => TOP,
            Side::Bottom => BOTTOM,
        }
    }
}

/// The radius of the corners of the window, read from the system (macOS), 0 when square
static WINDOW_RADIUS: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_window_radius(radius: f32) {
    WINDOW_RADIUS.store(radius.max(0.0).to_bits(), Ordering::Relaxed);
}

/// The corners of a box: a corner that lies in a corner of the window is rounded at least like
/// the window, which clips it; a square corner there would lose its outline
pub(crate) fn box_corners(ctx: &egui::Context, rect: egui::Rect, rounding: f32) -> egui::CornerRadius {
    let window = f32::from_bits(WINDOW_RADIUS.load(Ordering::Relaxed));
    let screen = ctx.content_rect();
    let near = |a: f32, b: f32| (a - b).abs() <= 1.0;
    let corner = |x_edge: bool, y_edge: bool| {
        let radius = if x_edge && y_edge { rounding.max(window) } else { rounding };
        radius.round().clamp(0.0, 255.0) as u8
    };
    let (left, right) = (near(rect.left(), screen.left()), near(rect.right(), screen.right()));
    let (top, bottom) = (near(rect.top(), screen.top()), near(rect.bottom(), screen.bottom()));
    egui::CornerRadius {
        nw: corner(left, top),
        ne: corner(right, top),
        sw: corner(left, bottom),
        se: corner(right, bottom),
    }
}

/// The space around a box: the margin of the call, the rules or the tokens when one is given, else the one of the
/// gap ([`gap_margin`]: a side that faces the window gets the gap, a side that faces another box half of it, the
/// side of a panel that faces the central area is always shared, since the central area comes last).
fn margins(placed: u8, side: Option<Side>, values: &Resolved) -> Margin {
    if let Some(margin) = values.margin {
        return margin;
    }
    let facing_center = match side {
        Some(Side::Left) => RIGHT,
        Some(Side::Right) => LEFT,
        Some(Side::Top) => BOTTOM,
        Some(Side::Bottom) => TOP,
        None => 0,
    };
    gap_margin(placed, facing_center, values.gap)
}

/// The frame of the central panel: the margins follow the panels placed around it
pub(crate) fn central_frame(style: &egui::Style) -> Option<Frame> {
    if !RULES.lock().unwrap_or_else(|e| e.into_inner()).active {
        return None;
    }
    let values = resolve("central", &Tokens::default());
    let fill = background(&style.visuals);
    Some(
        Frame::new()
            .inner_margin(margins(PLACED.load(Ordering::Relaxed), None, &values))
            .fill(fill),
    )
}

// the panels of the regions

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
    let options = RegionBox {
        expanded: kwarg::<Py<Bool>>(kwargs, "expanded")?,
        title_bar: region == "sidebar",
        ..RegionBox::default()
    };
    let py = update_fun.py();
    show_region(py, panel, side, region, &Tokens::from_kwargs(kwargs)?, options, |ui| run_nested_update_func(ui, update_fun))
}

/// How a box of a region is drawn, besides its tokens
#[derive(Default)]
pub(crate) struct RegionBox {
    /// the panel is shown when expanded.value is True
    pub expanded: Option<Py<Bool>>,
    /// on macOS with fullsize_content, leave the room of the window buttons at the top of the box
    pub title_bar: bool,
    /// the inner margin of the box, instead of the one of the tokens
    pub inner_margin: Option<Margin>,
    /// the height of the content of a top or bottom box: the panel is as high as it with its margins
    pub content_height: Option<f32>,
}

/// A box of a region in a panel: the margins of the gap, the sheet, the outline and the rounding of the rules, then
/// `content` in it
pub(crate) unsafe fn show_region(
    py: Python<'_>,
    mut panel: egui::Panel,
    side: Side,
    region: &str,
    call: &Tokens,
    options: RegionBox,
    content: impl FnOnce(&mut egui::Ui) -> PyResult<()>,
) -> PyResult<()> {
    panel = panel.show_separator_line(false);
    if let Ok(mut rules) = RULES.lock() {
        rules.active = true;
    }
    let values = resolve(region, call);
    let placed = PLACED.load(Ordering::Relaxed);
    PLACED.store(placed | side.flag(), Ordering::Relaxed);

    let ui = panel_parent_ui(&UI)?;
    let fill = values.sheet_fill(&ui.style().visuals);
    // the margin is the inner margin of the panel, so that it keeps the color of the window
    // the gap around the box shows the background of the rules
    let backdrop = background(&ui.style().visuals);
    let outer_margin = margins(placed, Some(side), &values);
    let inner_margin = options
        .inner_margin
        .unwrap_or_else(|| Margin::same(values.inner_margin.round().clamp(0.0, 127.0) as i8));
    if let Some(height) = options.content_height {
        let total = height + outer_margin.sum().y + inner_margin.sum().y + 2.0 * values.outline.width;
        panel = panel.exact_size(total).resizable(false);
    }
    let panel_frame = Frame::new().inner_margin(outer_margin).fill(backdrop);
    panel = panel.frame(panel_frame);

    // the resize handle: the tokens `layout.<region>.resize_stroke` (the line at rest: shown when it is a visible
    // stroke; the box has its outline, so there is no line by default), `resize_hover_stroke` and
    // `resize_active_stroke`. egui draws it with the strokes of the parent ui; the content gets them back
    let resize = pyegui_core::sheet::resize_strokes(region, ui.visuals().dark_mode);
    if let Some(r) = resize {
        panel = r.panel(panel);
    }
    let saved = resize.map(|r| r.apply(ui.visuals_mut()));

    let title_bar = options.title_bar && cfg!(target_os = "macos") && FULLSIZE.load(Ordering::Relaxed);
    let region = region.to_string();
    let content = move |ui: &mut egui::Ui| -> PyResult<()> {
        if let Some(saved) = saved {
            saved.restore(ui.visuals_mut());
        }
        let corners = box_corners(ui.ctx(), ui.max_rect(), values.rounding);
        let boxed = Frame::new()
            .inner_margin(inner_margin)
            .corner_radius(corners)
            .fill(fill)
            .stroke(values.outline);
        // the box fills the panel; its size is taken before the frame is opened, since the frame
        // adds its margins around what is asked inside
        let outer = ui.available_size();
        let margin = boxed.total_margin().sum();
        let inner = (outer - margin).max(egui::Vec2::ZERO);
        let r = boxed
            .show(ui, |ui| {
                match side {
                    Side::Left | Side::Right => ui.set_min_size(inner),
                    Side::Top | Side::Bottom => ui.set_min_width(inner.x),
                }
                if let Some(context) = pyegui_core::context_style::context_of(&region) {
                    pyegui_core::context_style::apply_ui(ui, context);
                }
                if title_bar {
                    ui.add_space(26.0); // the window buttons are over the sidebar
                }
                content(ui)
            });
        // the width of a panel is what its content takes: a box a fraction of a pixel narrower than the room it was
        // given (the stroke and the margins are rounded by the frame) would make the panel narrower at every frame
        if matches!(side, Side::Left | Side::Right) {
            let x = ui.max_rect().min.x + outer.x;
            ui.expand_to_include_x(x);
        }
        r.inner
    };

    let result = match options.expanded {
        Some(expanded) => with_bool_copy(py, &expanded, |is_expanded| {
            panel
                .show_collapsible(ui, is_expanded, |ui| content(ui))
                .map_or(Ok(()), |r| r.inner)
        }),
        None => panel.show(ui, |ui| content(ui)).inner,
    };
    if let Some(saved) = saved {
        saved.restore(ui.visuals_mut());
    }
    result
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
