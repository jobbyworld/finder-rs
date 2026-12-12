//! The look of the lines and of the open symbol of the grids (`DataGrid`, and the trees and lists drawn with it).
//! The values are tokens kept for each theme, like the ones of the tabs: `grid.row_line`, `grid.column_line`,
//! `grid.guide_line` (the lines of a tree), `grid.guide_radius` (the rounding of the elbows where a line meets a row),
//! `grid.chevron` (the symbol that opens a branch: triangle, arrow or plus), `grid.chevron_color`,
//! `grid.chevron_hover_color` and `grid.chevron_size`.
//!
//! The order of lookup is: the token of the theme, then the default drawn from the theme.

use std::sync::RwLock;

use egui::{Color32, Stroke, Visuals};

/// The symbol of a branch that opens and closes
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Chevron {
    /// a filled triangle, pointing right when closed and down when open
    #[default]
    Triangle,
    /// an open arrow (a chevron)
    Arrow,
    /// a small square with a plus when closed and a minus when open
    Plus,
}

impl Chevron {
    pub fn parse(name: &str) -> Option<Chevron> {
        Some(match name {
            "triangle" => Chevron::Triangle,
            "arrow" => Chevron::Arrow,
            "plus" => Chevron::Plus,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Chevron::Triangle => "triangle",
            Chevron::Arrow => "arrow",
            Chevron::Plus => "plus",
        }
    }
}

/// What the user gave for one theme; nothing set means the default
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct GridSet {
    pub row_line: Option<Stroke>,
    pub column_line: Option<Stroke>,
    pub guide_line: Option<Stroke>,
    pub guide_radius: Option<f32>,
    pub chevron: Option<Chevron>,
    pub chevron_color: Option<Color32>,
    pub chevron_hover_color: Option<Color32>,
    pub chevron_size: Option<f32>,
}

/// `[theme]`: 0 is light, 1 dark
static TOKENS: RwLock<[GridSet; 2]> = RwLock::new([GridSet {
    row_line: None,
    column_line: None,
    guide_line: None,
    guide_radius: None,
    chevron: None,
    chevron_color: None,
    chevron_hover_color: None,
    chevron_size: None,
}; 2]);

/// The tokens given for a theme
pub fn tokens(dark: bool) -> GridSet {
    TOKENS.read().unwrap_or_else(|e| e.into_inner())[usize::from(dark)]
}

/// Changes the tokens of a theme
pub fn update_tokens(dark: bool, change: impl FnOnce(&mut GridSet)) {
    change(&mut TOKENS.write().unwrap_or_else(|e| e.into_inner())[usize::from(dark)]);
}

/// Forgets every token
pub fn reset_tokens() {
    *TOKENS.write().unwrap_or_else(|e| e.into_inner()) = [GridSet::default(); 2];
}

/// Every value, with the defaults where no token is given
#[derive(Clone, Copy, Debug)]
pub struct GridLook {
    pub row_line: Stroke,
    pub column_line: Stroke,
    pub guide_line: Stroke,
    pub guide_radius: f32,
    pub chevron: Chevron,
    pub chevron_color: Color32,
    pub chevron_hover_color: Color32,
    /// half the width of the symbol
    pub chevron_size: f32,
}

/// The look for these visuals
pub fn look(visuals: &Visuals) -> GridLook {
    let t = tokens(visuals.dark_mode);
    let line = visuals.widgets.noninteractive.bg_stroke.color;
    GridLook {
        row_line: t.row_line.unwrap_or(Stroke::new(1.0, line.gamma_multiply(0.5))),
        column_line: t.column_line.unwrap_or(Stroke::new(1.0, line.gamma_multiply(0.6))),
        guide_line: t.guide_line.unwrap_or(Stroke::new(1.0, line.gamma_multiply(0.9))),
        guide_radius: t.guide_radius.unwrap_or(0.0),
        chevron: t.chevron.unwrap_or_default(),
        chevron_color: t.chevron_color.unwrap_or(visuals.weak_text_color()),
        chevron_hover_color: t.chevron_hover_color.unwrap_or(visuals.strong_text_color()),
        chevron_size: t.chevron_size.unwrap_or(4.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the tokens are global: the tests that change them (here and in other modules) run one after the other
    use finder_style::TOKENS_TEST_LOCK as LOCK;

    #[test]
    fn a_token_wins_over_the_default_and_reset_forgets_it() {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_tokens();
        let visuals = Visuals::light();
        let default = look(&visuals);
        update_tokens(false, |t| {
            t.guide_radius = Some(6.0);
            t.chevron = Some(Chevron::Plus);
        });
        let given = look(&visuals);
        assert_eq!(given.guide_radius, 6.0);
        assert_eq!(given.chevron, Chevron::Plus);
        assert_eq!(given.row_line, default.row_line);
        // the other theme is not changed
        assert_eq!(look(&Visuals::dark()).guide_radius, 0.0);
        reset_tokens();
        assert_eq!(look(&visuals).guide_radius, 0.0);
    }

    #[test]
    fn the_names_of_the_symbols_round_trip() {
        for c in [Chevron::Triangle, Chevron::Arrow, Chevron::Plus] {
            assert_eq!(Chevron::parse(c.name()), Some(c));
        }
        assert_eq!(Chevron::parse("x"), None);
    }
}

// sizes of the names and of the icons of the file views (tokens `files.*`), kept for each theme
static NAME_SIZE: RwLock<[Option<f32>; 2]> = RwLock::new([None, None]);

pub fn name_size(dark: bool) -> Option<f32> {
    NAME_SIZE.read().unwrap_or_else(|e| e.into_inner())[usize::from(dark)]
}

pub fn update_name_size(dark: bool, size: Option<f32>) {
    NAME_SIZE.write().unwrap_or_else(|e| e.into_inner())[usize::from(dark)] = size;
}

static LIST_ICON_SIZE: RwLock<[Option<f32>; 2]> = RwLock::new([None, None]);

/// The side of the icons of the list view (the `files.list_icon_size` token), 16 by default. The
/// rows of the list must be at least this tall plus a margin, see `list_row_height`
pub fn list_icon_size(dark: bool) -> f32 {
    LIST_ICON_SIZE.read().unwrap_or_else(|e| e.into_inner())[usize::from(dark)].unwrap_or(16.0).clamp(12.0, 64.0)
}

pub fn update_list_icon_size(dark: bool, size: Option<f32>) {
    LIST_ICON_SIZE.write().unwrap_or_else(|e| e.into_inner())[usize::from(dark)] = size;
}

/// The height of a row that holds a line of the body font: `wanted` unless the text needs more, with 4 points above
/// and below it, rounded up to a whole point (the bands of the rows then fall on whole points). For the rows of the
/// lists, trees, grids and property sets: their bands and their selection cover the text whatever the font size
pub fn fit_row(ui: &egui::Ui, wanted: f32) -> f32 {
    let body = egui::TextStyle::Body.resolve(ui.style());
    row_for_text(wanted, ui.fonts_mut(|f| f.row_height(&body)))
}

/// A row of `wanted` points, at least a line of `line` points and its margins tall
pub fn row_for_text(wanted: f32, line: f32) -> f32 {
    wanted.max(line + 8.0).ceil()
}

/// The height of a row of the list for icons of this side: `base` unless the icon needs more room
pub fn list_row_height(base: f32, icon: f32) -> f32 {
    base.max(icon + 8.0)
}

static TREE_ICON_SIZE: RwLock<[Option<f32>; 2]> = RwLock::new([None, None]);

/// The side of the icons of the tree view (the `files.tree_icon_size` token), 16 by default
pub fn tree_icon_size(dark: bool) -> f32 {
    TREE_ICON_SIZE.read().unwrap_or_else(|e| e.into_inner())[usize::from(dark)].unwrap_or(16.0).clamp(12.0, 64.0)
}

pub fn update_tree_icon_size(dark: bool, size: Option<f32>) {
    TREE_ICON_SIZE.write().unwrap_or_else(|e| e.into_inner())[usize::from(dark)] = size;
}

pub fn reset_style_tokens() {
    *TREE_ICON_SIZE.write().unwrap_or_else(|e| e.into_inner()) = [None, None];
    *NAME_SIZE.write().unwrap_or_else(|e| e.into_inner()) = [None, None];
    *LIST_ICON_SIZE.write().unwrap_or_else(|e| e.into_inner()) = [None, None];
}

/// The height of a row in the compact density, common to the list, the tree and the tables of a `.vues`
pub const COMPACT_ROW: f32 = 24.0;
/// The height of a row in the comfortable density
pub const COMFORT_ROW: f32 = 32.0;

static COMFORT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Chooses the density of the rows of every view: comfortable (32) or compact (24)
pub fn set_comfort(comfort: bool) {
    COMFORT.store(comfort, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the rows are in the comfortable density
pub fn comfort() -> bool {
    COMFORT.load(std::sync::atomic::Ordering::Relaxed)
}

/// The height of a row of the views in the density chosen (a list with big icons makes its rows higher still)
pub fn row_height() -> f32 {
    if comfort() { COMFORT_ROW } else { COMPACT_ROW }
}

#[cfg(test)]
mod row_tests {
    use super::*;

    #[test]
    fn a_row_holds_its_line_of_text_on_whole_points() {
        // the density wins while the text fits
        assert_eq!(row_for_text(28.0, 16.0), 28.0);
        // a large font makes the row taller: the line and 4 points above and below
        assert_eq!(row_for_text(28.0, 26.5), 35.0);
        // a large icon (the row asked for) keeps its height
        assert_eq!(row_for_text(56.0, 26.5), 56.0);
    }
}
