//! Layout rules: a few values (gap, margin, rounding, outline, opacity, inner margin) given once for the
//! whole window and overridden by region when needed. The regions are the sidebar, the top bar, the
//! bottom bar, the central area and the dock.
//!
//! A value is looked up from the most specific to the most general: the arguments of the call, then
//! the rules of the region, then the global rules, then the style tokens (`layout.*`, see [`crate::sheet`]), then
//! the defaults of the framework.
//!
//! An application builds the [`Tokens`] directly, or reads them from a style sheet. [`show_region`] draws the box of a region in a panel.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};

use egui::{Color32, Frame, Margin, Stroke};

use crate::sheet::{default_outline, gap_margin, OutlineParts, SIDE_BOTTOM, SIDE_LEFT, SIDE_RIGHT, SIDE_TOP};

pub use crate::sheet::REGIONS;

/// The values a rule can set. A value that is None is not set at this level.
#[derive(Clone, Default)]
pub struct Tokens {
    pub gap: Option<f32>,
    /// the outer margin of the box, instead of the one the gap gives
    pub margin: Option<Margin>,
    pub rounding: Option<f32>,
    /// the outline by parts: `outline` gives the three, `outline_width`, `outline_color`, `outline_shown` one each
    pub outline: OutlineParts,
    pub opacity: Option<f32>,
    pub inner_margin: Option<f32>,
    pub sheet: Option<Color32>,
}

/// The names of the values of [`Tokens`], as keys of a dict of rules
pub const TOKEN_NAMES: [&str; 10] =
    ["gap", "margin", "rounding", "outline", "outline_width", "outline_color", "outline_shown", "opacity", "inner_margin", "sheet"];

impl Tokens {
    /// What is set here, completed by what is set in `other`
    pub fn or(&self, other: &Tokens) -> Tokens {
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

    /// Merges `given` into these values: a value given replaces the old one, the names in `keys` that `given` leaves
    /// empty are forgotten (a key set to None in a dict), the others are kept
    pub fn merge(&mut self, given: &Tokens, keys: &[String]) {
        for name in keys {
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
    }
}

/// The rules of the window
#[derive(Default)]
pub struct Rules {
    /// the rules were given, or a region was drawn: the framework lays the window out
    pub active: bool,
    pub global: Tokens,
    /// what is seen between the boxes (the panel color of the theme by default)
    pub background: Option<Color32>,
    pub regions: HashMap<String, Tokens>,
}

static RULES: LazyLock<Mutex<Rules>> = LazyLock::new(|| Mutex::new(Rules::default()));

/// How the boxes of the window are put together
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Disposition {
    /// the sidebar and the two bars are one surface (same sheet, no gap, no line, no rounding between them); the
    /// content is a box of its own inside it
    Unified,
    /// the sidebar is a box; the top bar, the content and the bottom bar are one box (the sheet of the dock), joined
    Split,
    /// the sidebar, the two bars and the content are boxes apart, each with its own sheet
    #[default]
    Disjoint,
}

impl Disposition {
    pub fn name(self) -> &'static str {
        match self {
            Disposition::Unified => "unified",
            Disposition::Split => "split",
            Disposition::Disjoint => "disjoint",
        }
    }

    pub fn parse(name: &str) -> Disposition {
        match name {
            "unified" => Disposition::Unified,
            "split" => Disposition::Split,
            _ => Disposition::Disjoint,
        }
    }
}

static DISPOSITION: AtomicU8 = AtomicU8::new(2);

pub fn set_disposition(disposition: Disposition) {
    DISPOSITION.store(disposition as u8, Ordering::Relaxed);
}

pub fn disposition() -> Disposition {
    match DISPOSITION.load(Ordering::Relaxed) {
        0 => Disposition::Unified,
        1 => Disposition::Split,
        _ => Disposition::Disjoint,
    }
}

/// The sheet of a region as the rules, the style tokens and the global rules give it
fn region_sheet(rules: &Rules, region: &str, dark: bool) -> Option<Color32> {
    rules.regions.get(region).and_then(|t| t.sheet).or_else(|| crate::sheet::layout_sheet(region, dark)).or(rules.global.sheet)
}

/// Reads or changes the rules of the window
pub fn with_rules<R>(f: impl FnOnce(&mut Rules) -> R) -> R {
    f(&mut RULES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Replaces the rules (they become active)
pub fn set_rules(global: Tokens, regions: HashMap<String, Tokens>, background: Option<Color32>) {
    with_rules(|rules| *rules = Rules { active: true, global, background, regions });
}

/// The values of a region, all set
#[derive(Clone, Copy)]
pub struct Resolved {
    pub gap: f32,
    /// the outer margin given by the call, the rules or the tokens; None: the one of the gap
    pub margin: Option<Margin>,
    pub rounding: f32,
    pub outline: Stroke,
    /// the outline by parts, before the defaults (for `Context.layout_values`)
    pub outline_parts: OutlineParts,
    pub opacity: f32,
    pub inner_margin: f32,
    /// the sheet given by the call or by the rules of the region
    sheet: Option<Color32>,
    /// the sheet of the global rules, used after the style tokens
    global_sheet: Option<Color32>,
    /// index of the region in REGIONS, to find its style token
    region: usize,
    /// the sides that are joined to another box (bits of the sides): no margin there, square corners
    pub flat: u8,
}

/// The sheet given by the style tokens for a region, if any: `layout.<region>.sheet`, then `layout.sheet`
pub fn token_sheet(region: &str, dark: bool) -> Option<Color32> {
    crate::sheet::layout_sheet(region, dark)
}

impl Resolved {
    /// The fill of the boxes of the region: the sheet color (the panel color by default) with the opacity.
    /// The order is: the call and the rules of the region, the style token of the region, the style
    /// token of the whole window, the global rules, the panel color.
    pub fn sheet_fill(&self, visuals: &egui::Visuals) -> Color32 {
        let token = crate::sheet::layout_sheet(REGIONS.get(self.region).copied().unwrap_or(""), visuals.dark_mode);
        self.sheet.or(token).or(self.global_sheet).unwrap_or(visuals.panel_fill).gamma_multiply(self.opacity)
    }

    /// The sheet of the region as set by the call, the rules or the tokens (None when nothing gives one)
    pub fn sheet_set(&self, dark: bool) -> Option<Color32> {
        let token = crate::sheet::layout_sheet(REGIONS.get(self.region).copied().unwrap_or(""), dark);
        self.sheet.or(token).or(self.global_sheet)
    }
}

/// What is seen between the boxes: the background of the rules (the panel color by default)
pub fn background(visuals: &egui::Visuals) -> Color32 {
    with_rules(|rules| rules.background.unwrap_or(visuals.panel_fill))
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
pub fn resolve(region: &str, call: &Tokens) -> Resolved {
    let rules = RULES.lock().unwrap_or_else(|e| e.into_inner());
    let mut tokens = call.clone();
    if let Some(of_region) = rules.regions.get(region) {
        tokens = tokens.or(of_region);
    }
    let mut own_sheet = tokens.sheet;
    tokens = tokens.or(&rules.global);
    // then the tokens of the style sheet (`layout.<region>.outline` and its parts, `layout.<region>.rounding`,
    // `layout.<region>.margin`, then the same `layout.*` for all the regions)
    let dark = REGION_DARK.load(Ordering::Relaxed);
    tokens.outline = tokens.outline.or(crate::sheet::layout_outline_parts(region, dark));
    tokens.rounding = tokens.rounding.or_else(|| crate::sheet::layout_rounding(region, dark));
    tokens.margin = tokens.margin.or_else(|| crate::sheet::layout_margin(region, dark));
    tokens.gap = tokens.gap.or_else(|| crate::sheet::layout_spacing(region, dark, true));
    tokens.inner_margin = tokens.inner_margin.or_else(|| crate::sheet::layout_spacing(region, dark, false));
    // the disposition: what puts the boxes together (see [`Disposition`])
    let mut flat = 0u8;
    match disposition() {
        Disposition::Disjoint => {}
        Disposition::Unified => match region {
            "sidebar" | "topbar" | "bottombar" => {
                tokens.rounding = Some(0.0);
                tokens.margin = Some(Margin::ZERO);
                tokens.outline.shown = Some(false);
                if region != "sidebar" {
                    own_sheet = region_sheet(&rules, "sidebar", dark).or(own_sheet);
                }
            }
            "central" => {
                let gap = tokens.gap.unwrap_or(DEFAULT_GAP).round().clamp(0.0, 127.0) as i8;
                tokens.margin = Some(Margin::same(gap));
            }
            _ => {}
        },
        Disposition::Split => match region {
            "topbar" | "bottombar" => {
                own_sheet = region_sheet(&rules, "dock", dark).or(own_sheet);
                // the corners of the body are the rounding of the dock
                let dock = rules.regions.get("dock").and_then(|t| t.rounding).or_else(|| crate::sheet::layout_rounding("dock", dark)).or(rules.global.rounding);
                tokens.rounding = dock.or(tokens.rounding);
                tokens.outline.shown = Some(false);
                tokens.margin = None;
                flat = if region == "topbar" { BOTTOM } else { TOP };
            }
            "central" => flat = TOP | BOTTOM,
            "dock" => {
                tokens.rounding = Some(0.0);
                tokens.margin = None;
            }
            _ => {}
        },
    }
    Resolved {
        flat,
        gap: tokens.gap.unwrap_or(DEFAULT_GAP),
        margin: tokens.margin,
        rounding: tokens.rounding.unwrap_or(DEFAULT_ROUNDING),
        outline: tokens.outline.resolve(default_outline()),
        outline_parts: tokens.outline,
        opacity: tokens.opacity.unwrap_or(1.0).clamp(0.0, 1.0) * crate::shell::sheet_factor(),
        inner_margin: tokens.inner_margin.unwrap_or_else(|| default_inner_margin(region)),
        sheet: own_sheet,
        global_sheet: rules.global.sheet,
        region: REGIONS.iter().position(|r| *r == region).unwrap_or(usize::MAX),
    }
}

/// The values of a region as they are drawn in the theme `dark` (the theme of the frame when None), for
/// `Context.layout_values`
pub fn resolve_for(region: &str, dark: Option<bool>) -> Resolved {
    let before = REGION_DARK.load(Ordering::Relaxed);
    if let Some(dark) = dark {
        REGION_DARK.store(dark, Ordering::Relaxed);
    }
    let resolved = resolve(region, &Tokens::default());
    REGION_DARK.store(before, Ordering::Relaxed);
    resolved
}

/// The rules of the dock when the framework lays the window out, to be used as its defaults
pub fn dock_rules() -> Option<Resolved> {
    let active = with_rules(|rules| rules.active);
    active.then(|| resolve("dock", &Tokens::default()))
}

/// The gap between the panes of the dock when nothing in the call gives it: the rules (when the window is laid
/// out by them), else the style token `layout.dock.gap` / `layout.gap` alone
pub fn dock_gap() -> Option<f32> {
    match dock_rules() {
        Some(rules) => Some(rules.gap),
        None => crate::sheet::layout_spacing("dock", REGION_DARK.load(Ordering::Relaxed), true),
    }
}

/// The margin inside a pane of the dock, as [`dock_gap`]: `layout.dock.inner_margin` / `layout.inner_margin`
pub fn dock_inner_margin() -> Option<f32> {
    match dock_rules() {
        Some(rules) => Some(rules.inner_margin),
        None => crate::sheet::layout_spacing("dock", REGION_DARK.load(Ordering::Relaxed), false),
    }
}

/// How much the dock grows (left, right, top, bottom, negative: shrinks) beyond the central area it is drawn in, so
/// that the space around it is the margin of the dock (`set_layout(dock=dict(margin=...))`, token
/// `layout.dock.margin`, or the global margin) instead of the margin of the central area. None when the dock has
/// no margin of its own or the window is not laid out by the rules.
pub fn dock_growth() -> Option<[f32; 4]> {
    if !with_rules(|rules| rules.active) {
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

// where the panels are, to know which sides of a box face another box

const LEFT: u8 = SIDE_LEFT;
const RIGHT: u8 = SIDE_RIGHT;
const TOP: u8 = SIDE_TOP;
const BOTTOM: u8 = SIDE_BOTTOM;

static PLACED: AtomicU8 = AtomicU8::new(0);
/// the theme of the frame being drawn, for the style tokens of the regions
static REGION_DARK: AtomicBool = AtomicBool::new(false);

/// The theme of the frame: the tokens of the regions are the ones of this theme
pub fn set_region_theme(dark: bool) {
    REGION_DARK.store(dark, Ordering::Relaxed);
}

/// The theme of the frame, see [`set_region_theme`]
pub fn region_theme() -> bool {
    REGION_DARK.load(Ordering::Relaxed)
}

static FULLSIZE: AtomicBool = AtomicBool::new(false);

/// The content goes under the title bar (macOS fullsize_content or custom_titlebar)
pub fn fullsize() -> bool {
    FULLSIZE.load(Ordering::Relaxed)
}

/// Called before the update function of every frame
pub fn begin_frame() {
    PLACED.store(0, Ordering::Relaxed);
}

/// macOS: the content goes under the title bar, with the window buttons over the top left corner
pub fn set_fullsize_content(fullsize: bool) {
    FULLSIZE.store(fullsize, Ordering::Relaxed);
}

/// The side of the window a panel is at
#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Left,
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

pub fn set_window_radius(radius: f32) {
    WINDOW_RADIUS.store(radius.max(0.0).to_bits(), Ordering::Relaxed);
}

/// The rounding of the window chosen in the settings: the boxes in a corner of the window are rounded at least like it
static USER_WINDOW_RADIUS: AtomicU32 = AtomicU32::new(0);

pub fn set_window_rounding(radius: f32) {
    USER_WINDOW_RADIUS.store(radius.max(0.0).to_bits(), Ordering::Relaxed);
}

pub fn window_rounding() -> f32 {
    f32::from_bits(USER_WINDOW_RADIUS.load(Ordering::Relaxed))
}

/// The corners of a box: a corner that lies in a corner of the window is rounded at least like
/// the window, which clips it; a square corner there would lose its outline
pub fn box_corners(ctx: &egui::Context, rect: egui::Rect, rounding: f32, flat: u8) -> egui::CornerRadius {
    let window = f32::from_bits(WINDOW_RADIUS.load(Ordering::Relaxed)).max(window_rounding());
    let screen = ctx.content_rect();
    let near = |a: f32, b: f32| (a - b).abs() <= 1.0;
    let corner = |x_edge: bool, y_edge: bool| {
        let radius = if x_edge && y_edge { rounding.max(window) } else { rounding };
        radius.round().clamp(0.0, 255.0) as u8
    };
    let (left, right) = (near(rect.left(), screen.left()), near(rect.right(), screen.right()));
    let (top, bottom) = (near(rect.top(), screen.top()), near(rect.bottom(), screen.bottom()));
    let mut corners = egui::CornerRadius { nw: corner(left, top), ne: corner(right, top), sw: corner(left, bottom), se: corner(right, bottom) };
    // the sides joined to another box are square
    if flat & TOP != 0 {
        (corners.nw, corners.ne) = (0, 0);
    }
    if flat & BOTTOM != 0 {
        (corners.sw, corners.se) = (0, 0);
    }
    if flat & LEFT != 0 {
        (corners.nw, corners.sw) = (0, 0);
    }
    if flat & RIGHT != 0 {
        (corners.ne, corners.se) = (0, 0);
    }
    corners
}

/// The space around a box: the margin of the call, the rules or the tokens when one is given, else the one of the
/// gap ([`gap_margin`]: a side that faces the window gets the gap, a side that faces another box half of it, the
/// side of a panel that faces the central area is always shared, since the central area comes last).
pub fn margins(placed: u8, side: Option<Side>, values: &Resolved) -> Margin {
    let mut margin = margin_before_flat(placed, side, values);
    if values.flat & TOP != 0 {
        margin.top = 0;
    }
    if values.flat & BOTTOM != 0 {
        margin.bottom = 0;
    }
    if values.flat & LEFT != 0 {
        margin.left = 0;
    }
    if values.flat & RIGHT != 0 {
        margin.right = 0;
    }
    margin
}

fn margin_before_flat(placed: u8, side: Option<Side>, values: &Resolved) -> Margin {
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

/// The frame of the central panel: the margins follow the panels placed around it. None when the window is not laid
/// out by the rules.
pub fn central_frame(style: &egui::Style) -> Option<Frame> {
    if !with_rules(|rules| rules.active) {
        return None;
    }
    let values = resolve("central", &Tokens::default());
    let fill = background(&style.visuals);
    Some(Frame::new().inner_margin(margins(PLACED.load(Ordering::Relaxed), None, &values)).fill(fill))
}

/// How a box of a region is drawn, besides its tokens
#[derive(Default)]
pub struct RegionBox<'a> {
    /// the panel is shown when `*expanded` is true
    pub expanded: Option<&'a mut bool>,
    /// on macOS with fullsize_content, leave the room of the window buttons at the top of the box
    pub title_bar: bool,
    /// the inner margin of the box, instead of the one of the tokens
    pub inner_margin: Option<Margin>,
    /// the height of the content of a top or bottom box: the panel is as high as it with its margins
    pub content_height: Option<f32>,
}

/// A box of a region in a panel: the margins of the gap, the sheet, the outline and the rounding of the rules, then
/// `content` in it. `ui` is the ui the panel is shown in (the root ui of the window). Returns what `content` returns,
/// None when the panel is collapsed.
pub fn show_region<R>(
    ui: &mut egui::Ui,
    mut panel: egui::Panel,
    side: Side,
    region: &str,
    call: &Tokens,
    options: RegionBox<'_>,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    panel = panel.show_separator_line(false);
    with_rules(|rules| rules.active = true);
    let values = resolve(region, call);
    let placed = PLACED.load(Ordering::Relaxed);
    PLACED.store(placed | side.flag(), Ordering::Relaxed);

    let fill = values.sheet_fill(&ui.style().visuals);
    // the margin is the inner margin of the panel, so that it keeps the color of the window
    // the gap around the box shows the background of the rules
    let backdrop = background(&ui.style().visuals);
    let outer_margin = margins(placed, Some(side), &values);
    let inner_margin = options.inner_margin.unwrap_or_else(|| Margin::same(values.inner_margin.round().clamp(0.0, 127.0) as i8));
    if let Some(height) = options.content_height {
        let total = height + outer_margin.sum().y + inner_margin.sum().y + 2.0 * values.outline.width;
        panel = panel.exact_size(total).resizable(false);
    }
    let panel_frame = Frame::new().inner_margin(outer_margin).fill(backdrop);
    panel = panel.frame(panel_frame);

    // the resize handle: the tokens `layout.<region>.resize_stroke` (the line at rest: shown when it is a visible
    // stroke; the box has its outline, so there is no line by default), `resize_hover_stroke` and
    // `resize_active_stroke`. egui draws it with the strokes of the parent ui; the content gets them back
    let resize = crate::sheet::resize_strokes(region, ui.visuals().dark_mode);
    if let Some(r) = resize {
        panel = r.panel(panel);
    }
    let saved = resize.map(|r| r.apply(ui.visuals_mut()));

    let title_bar = options.title_bar && cfg!(target_os = "macos") && FULLSIZE.load(Ordering::Relaxed);
    let region = region.to_string();
    let content = move |ui: &mut egui::Ui| -> R {
        if let Some(saved) = saved {
            saved.restore(ui.visuals_mut());
        }
        let corners = box_corners(ui.ctx(), ui.max_rect(), values.rounding, values.flat);
        let boxed = Frame::new().inner_margin(inner_margin).corner_radius(corners).fill(fill).stroke(values.outline);
        // the box fills the panel; its size is taken before the frame is opened, since the frame
        // adds its margins around what is asked inside
        let outer = ui.available_size();
        let margin = boxed.total_margin().sum();
        let inner = (outer - margin).max(egui::Vec2::ZERO);
        let r = boxed.show(ui, |ui| {
            match side {
                Side::Left | Side::Right => ui.set_min_size(inner),
                Side::Top | Side::Bottom => ui.set_min_width(inner.x),
            }
            if let Some(context) = finder_style::context_style::context_of(&region) {
                finder_style::context_style::apply_ui(ui, context);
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
        Some(expanded) => panel.show_collapsible(ui, expanded, content).map(|r| r.inner),
        None => Some(panel.show(ui, content).inner),
    };
    if let Some(saved) = saved {
        saved.restore(ui.visuals_mut());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disposition_keeps_its_name() {
        for d in [Disposition::Unified, Disposition::Split, Disposition::Disjoint] {
            assert_eq!(Disposition::parse(d.name()), d);
        }
        assert_eq!(Disposition::parse("unknown"), Disposition::Disjoint);
    }

    #[test]
    fn flat_sides_are_square_and_have_no_margin() {
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(50.0, 20.0));
        let corners = box_corners(&ctx, rect, 12.0, BOTTOM);
        assert_eq!((corners.nw, corners.ne, corners.sw, corners.se), (12, 12, 0, 0));
        let values = resolve_for("topbar", Some(false));
        let flat = Resolved { flat: BOTTOM, margin: Some(Margin::same(8)), ..values };
        let margin = margins(0, Some(Side::Top), &flat);
        assert_eq!((margin.top, margin.bottom), (8, 0));
    }
}
