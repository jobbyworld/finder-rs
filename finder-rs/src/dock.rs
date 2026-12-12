//! The dock: the folders, the files and the terminals in tabs that can be closed, moved by their tab and brought
//! back from the + menu. The layout is kept between runs. The other panes are the sections of the panel on the
//! right (`sidepanel.rs`); their content is drawn by [`side_content`].

use eframe::egui::{self, RichText};
use egui_tiles::{Container, Tile, TileId, Tiles, Tree, UiResponse};
use serde::{Deserialize, Serialize};

use crate::actions::ACTIONS;
use crate::app::FinderApp;
use finder_widgets::dock_draw::{corner_mesh, dedup, minus, pane_outline, snap};
use finder_widgets::tab_style::{TabArgs, TabState, TabStyle};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Pane {
    /// a folder (or the file open instead of it), by the number of its tab: with no title when it is alone
    Central(u64),
    Preview,
    Actions,
    /// removed (the appearance is in the popup of the gear): kept to read the layouts saved before, then dropped
    Appearance,
    Activity,
    /// the rows of the database, read only
    Sql,
    Tags,
    Recent,
    Search,
    /// the search in the SQLite index (names, PDF criteria)
    Index,
    /// the shell of the terminal
    Shell,
    /// its Python prompt (only with the feature `python`)
    Python,
    /// the meta properties of the selected item
    Properties,
    /// the help (`help.rs`): the list of its pages and the page read
    Help,
}

/// the panes of the panel on the right (about the selection), in the order of the menu; the SQL base is with the terminals
pub const MENU: [Pane; 4] = [Pane::Preview, Pane::Actions, Pane::Tags, Pane::Properties];
/// the sections the panel has at first
pub const SIDE: [Pane; 4] = [Pane::Preview, Pane::Actions, Pane::Tags, Pane::Properties];
/// the panes that are tabs of the dock beside the folder (closed with their cross, shown again by an action
/// *Afficher …*)
pub const TOOLS: [Pane; 4] = [Pane::Search, Pane::Index, Pane::Recent, Pane::Activity];
/// the shell and the Python prompt (the feature `python`, which needs the feature `terminal`)
#[cfg(feature = "python")]
const TERMINALS: [Pane; 2] = [Pane::Shell, Pane::Python];
/// the shell only (the feature `terminal` without the feature `python`)
#[cfg(all(feature = "terminal", not(feature = "python")))]
const TERMINALS: [Pane; 1] = [Pane::Shell];
/// without the feature `terminal` there is no shell pane
#[cfg(not(feature = "terminal"))]
const TERMINALS: [Pane; 0] = [];


impl Pane {
    /// A pane that is a section of the panel on the right
    pub fn is_side(self) -> bool {
        MENU.contains(&self)
    }

    /// The icon of the tab of a pane
    pub fn icon(self, app: &FinderApp) -> crate::glyphs::Glyph {
        let name = match self {
            Pane::Central(n) => if app.tab_has_file(n) { "document" } else { "folder" },
            Pane::Preview => "eye",
            Pane::Actions => "panes",
            Pane::Appearance => "sun",
            Pane::Activity => "refresh",
            Pane::Sql => "list",
            Pane::Tags => "tag",
            Pane::Properties => "list",
            Pane::Recent => "list",
            Pane::Search => "search",
            Pane::Index => "search",
            Pane::Shell | Pane::Python => "terminal",
            Pane::Help => "help",
        };
        crate::glyphs::by_name(name)
    }

    pub fn title(self) -> &'static str {
        match self {
            Pane::Central(_) => "",
            Pane::Preview => "Aperçu",
            Pane::Actions => "Actions",
            Pane::Appearance => "Apparence",
            Pane::Activity => "Activités",
            Pane::Sql => "Base SQL",
            Pane::Shell => "Shell",
            Pane::Python => "Python",
            Pane::Tags => "Étiquettes",
            Pane::Properties => "Propriétés",
            Pane::Recent => "Récents",
            Pane::Search => "Recherche",
            Pane::Index => "Index",
            Pane::Help => "Aide",
        }
    }
}

/// The least height of the folder over the drawer, when the sheet gives none
const CENTRAL_MIN_HEIGHT: f32 = 240.0;

/// The folder, and the terminals in tabs below
fn default_tree() -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let top = tiles.insert_pane(Pane::Central(0));
    if TERMINALS.is_empty() {
        return Tree::new(egui::Id::unique("finder-dock"), top, tiles);
    }
    let terminals: Vec<TileId> = TERMINALS.iter().map(|p| tiles.insert_pane(*p)).collect();
    let terminals = tiles.insert_tab_tile(terminals);
    let root = tiles.insert_vertical_tile(vec![top, terminals]);
    if let Some(Tile::Container(Container::Linear(linear))) = tiles.get_mut(root) {
        linear.shares.set_share(top, 3.0);
        linear.shares.set_share(terminals, 1.0);
    }
    Tree::new(egui::Id::unique("finder-dock"), root, tiles)
}

/// The layout saved, or the default one when there is none or it does not read
pub fn restore(saved: Option<&str>) -> Tree<Pane> {
    // the layout as it was left: the tabs closed stay closed (the terminals, the base, the tools, the help come back
    // by their eye in the menu of the theme); only a layout without the folder is replaced
    let mut tree = saved.and_then(|s| serde_json::from_str::<Tree<Pane>>(s).ok()).filter(|t| t.root().is_some() && t.tiles.find_pane(&Pane::Central(0)).is_some()).unwrap_or_else(default_tree);
    // the other tabs of folders are not kept between runs: their state is not
    // (a layout saved by a build with the terminals has panes of them: without the feature they are dropped);
    // the panes of the panel on the right were tabs of the dock in the layouts saved before it existed
    let others: Vec<TileId> = tree.tiles.iter().filter_map(|(id, t)| match t {
        Tile::Pane(Pane::Central(n)) => (*n != 0).then_some(*id),
        Tile::Pane(Pane::Appearance) => Some(*id),
        Tile::Pane(pane @ (Pane::Shell | Pane::Python)) => (!TERMINALS.contains(pane)).then_some(*id),
        Tile::Pane(pane) => pane.is_side().then_some(*id),
        _ => None,
    }).collect();
    for id in others {
        tree.remove_recursively(id);
    }
    tree
}

/// with the layout rules, the share of the opacity of the sheet kept by the tabs that are not active (finder.py)
pub(crate) const INACTIVE_SHEET: f32 = 0.45;

/// The sheet of the dock region with its opacity, resolved once per frame and theme (the panes, the tabs and the corners
/// of the dock ask for it many times in a frame)
fn region_sheet(dark: bool) -> Option<egui::Color32> {
    thread_local! {
        static CACHE: std::cell::Cell<Option<(u64, bool, Option<egui::Color32>)>> = const { std::cell::Cell::new(None) };
    }
    let frame = finder_shell::layout::frame();
    if let Some((f, d, sheet)) = CACHE.get() {
        if f == frame && d == dark {
            return sheet;
        }
    }
    let dock = finder_shell::layout::resolve_for("dock", Some(dark));
    let sheet = dock.sheet_set(dark).map(|sheet| sheet.gamma_multiply(dock.opacity));
    CACHE.set(Some((frame, dark, sheet)));
    sheet
}

/// The sheet of the dock: what the panes and their active tab are filled with
pub(crate) fn sheet(visuals: &egui::Visuals) -> egui::Color32 {
    // the active tab and its pane are one piece; the rest (bars, inactive tabs, gaps) is the tint of the bands
    // the glass of the active content
    // like finder.py (set_glass_style(dock=...)): the glass level of the docks, else the glass of the active layer
    // with the opacity of the region, like the bars (`Resolved::sheet_fill`): the transparency of the shell lightens
    // them all, else in Split the top bar and the bottom bar would not have the color of the docks
    let fill = region_sheet(visuals.dark_mode)
        .or_else(|| finder_style::style::surface_fill(visuals, finder_style::style::Surface::Dock))
        .unwrap_or_else(|| crate::app::region_fill(finder_style::style::Layer::Active, "dock", visuals));
    finder_style::style::text_floor(fill, visuals.dark_mode)
}

/// With layout rules, the central pane follows the Python dock's sheet; otherwise use the central sheet or glass.
fn central_sheet(visuals: &egui::Visuals) -> egui::Color32 {
    if let Some(rules) = finder_shell::layout::dock_rules() {
        return rules.sheet_fill(visuals);
    }
    let fill = crate::sheets::layout_sheet("central", visuals.dark_mode)
        .or_else(|| finder_style::style::surface_fill(visuals, finder_style::style::Surface::Central))
        .unwrap_or_else(|| sheet(visuals));
    finder_style::style::text_floor(fill, visuals.dark_mode)
}

/// The sheet of the pane of a tab: the one of the files for a folder, else the one of the dock
fn pane_sheet(visuals: &egui::Visuals, tiles: &Tiles<Pane>, tile: TileId) -> egui::Color32 {
    // the tile of a tab is the pane itself
    match tiles.get(tile) {
        Some(Tile::Pane(Pane::Central(_))) => central_sheet(visuals),
        _ => sheet(visuals),
    }
}

/// The tokens `tabs.*` of the style sheet (like finder.py: they win over the defaults of the app)
fn tab_tokens(visuals: &egui::Visuals) -> finder_widgets::tabs::TabSet {
    finder_widgets::tabs::tokens(visuals.dark_mode, false)
}

/// What is under the panes, the bars of tabs and the gaps: `tabs.bar_fill` of the style sheet, else nothing (the
/// background of the window shows, like finder.py)
fn rest_tint(visuals: &egui::Visuals) -> egui::Color32 {
    tab_tokens(visuals).bar_fill.unwrap_or(egui::Color32::TRANSPARENT)
}



/// The corners of the outline of the panes: the rules of the dock (`layout.dock.rounding`; without it `dock_rounding`
/// of the sheet, see `apply_dock_defaults`)
pub(crate) fn pane_radius(_dark: bool) -> f32 {
    finder_shell::layout::dock_rules().map_or(0.0, |rules| rules.rounding)
}
/// Space between the outline of a pane and its contents (`layout.dock.inner_margin`, else `pane_margin`)
pub(crate) fn pane_margin(dark: bool) -> i8 {
    finder_shell::layout::dock_inner_margin().unwrap_or_else(|| crate::sheets::number("pane_margin", dark)).round().clamp(0.0, 127.0) as i8
}
/// Gap between the panes of the dock (`layout.dock.gap`, else `unified_gap`)
fn unified_gap(dark: bool) -> f32 {
    finder_shell::layout::dock_gap().unwrap_or_else(|| crate::sheets::number("unified_gap", dark))
}

/// What the style sheet gives to the dock as values of the look of the app (`unified_gap`, `pane_margin`,
/// `dock_rounding`) becomes the tokens `layout.dock.gap`, `layout.dock.margin`, `layout.dock.inner_margin` and
/// `layout.dock.rounding`, unless the sheet gives the token itself: the same as `apply_layout_tokens` of finder.py.
/// Call it after the sheet is applied.
pub fn apply_dock_defaults() {
    use finder_shell::sheet;
    for dark in [false, true] {
        let gap = crate::sheets::number("unified_gap", dark);
        if sheet::layout_spacing("dock", dark, true).is_none() {
            sheet::set_layout_spacing(dark, Some("dock"), true, Some(gap));
        }
        if sheet::layout_spacing("dock", dark, false).is_none() {
            sheet::set_layout_spacing(dark, Some("dock"), false, Some(crate::sheets::number("pane_margin", dark)));
        }
        if sheet::layout_margin("dock", dark).is_none() {
            sheet::set_layout_margin(dark, Some("dock"), Some(egui::Margin::same(gap.round().clamp(0.0, 127.0) as i8)));
        }
        if sheet::layout_rounding("dock", dark).is_none() {
            sheet::set_layout_rounding(dark, Some("dock"), Some(crate::sheets::number("dock_rounding", dark)));
        }
    }
}

/// The bar of tabs of a dock is shown even when it holds one folder (or file) only, so a tab can always be told apart
/// and dragged to a split (a setting of the Appearance panel)
static ALWAYS_SHOW_TABS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn always_show_tabs() -> bool {
    ALWAYS_SHOW_TABS.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_always_show_tabs(on: bool) {
    ALWAYS_SHOW_TABS.store(on, std::sync::atomic::Ordering::Relaxed);
}

struct Behavior<'a> {
    app: &'a mut FinderApp,
    /// containers whose only displayed tab is a folder: no title to show
    hidden_bars: std::collections::HashSet<TileId>,
    /// the folders whose title is shown in a tab bar
    titled: std::collections::HashSet<TileId>,
    /// what is painted with the sheet (active glass) this frame: the glass of the bands is laid under the rest only
    sheets: Vec<egui::Rect>,
    /// the corners round the active tab that the glass of the bands fills (what the curves leave out)
    corners: Vec<egui::Mesh>,
    /// the fill of the active tab and of its feet, painted with the sheets (not clipped by the bar of tabs)
    fills: Vec<egui::Shape>,
    /// the active tab of a pane (its rectangle and its radius), to draw one outline around tab and pane
    active_tabs: std::collections::HashMap<TileId, (egui::Rect, u8)>,
    /// the panes drawn in one sheet (their rectangle): the outline of tab and pane is drawn once the tabs are known
    panes: Vec<(TileId, egui::Rect)>,
    /// the panes under a bar of tabs: their top left corner is square, the active tab stands there
    barred: std::collections::HashSet<TileId>,
}



impl egui_tiles::Behavior<Pane> for Behavior<'_> {
    // a pane alone keeps its tab (to drag it); only a folder alone hides its title, see is_tab_bar_visible
    fn simplification_options(&self) -> egui_tiles::SimplificationOptions {
        egui_tiles::SimplificationOptions { all_panes_must_have_tabs: true, ..Default::default() }
    }

    // the title of a pane like the title bar of a dock of pyfinder: small, semi bold, muted
    // (the active one in the color of the text), on the color of the panel, a thin line below
    fn tab_title_for_pane(&mut self, pane: &Pane) -> egui::WidgetText {
        let title = match pane {
            Pane::Central(n) => self.app.tab_title(*n),
            _ => pane.title().to_string(),
        };
        RichText::new(title).strong().into()
    }

    // a click on a tab gives it the focus (its content gets it back, see `FinderApp::with_tab_focus`)
    fn on_tab_button(&mut self, tiles: &mut Tiles<Pane>, tile_id: TileId, button_response: egui::Response) -> egui::Response {
        if button_response.clicked() || button_response.drag_started() {
            self.app.focus_tile = Some(tile_id);
            if let Some(Tile::Pane(Pane::Central(n))) = tiles.get(tile_id) {
                self.app.focus_tab(*n);
                button_response.ctx.request_repaint(); // the toolbar and the panes follow in the next frame
            }
        }
        button_response
    }

    fn is_tab_bar_visible(&self, tile_id: TileId, _tabs: &egui_tiles::Tabs) -> bool {
        !self.hidden_bars.contains(&tile_id)
    }

    fn tab_bar_height(&self, _style: &egui::Style) -> f32 {
        crate::app::TOP_H
    }

    fn tab_title_spacing(&self, _visuals: &egui::Visuals) -> f32 {
        10.0
    }

    fn gap_width(&self, style: &egui::Style) -> f32 {
        unified_gap(style.visuals.dark_mode)
    }

    // the bar behind the tabs is darkened: the active tab, in the fill of its pane, stands out of it
    // the tint of the bands, so the bars of the docks and the bands are one
    fn tab_bar_color(&self, _visuals: &egui::Visuals) -> egui::Color32 {
        egui::Color32::TRANSPARENT // the tint of the content behind is the one of the bands
    }

    // the scroll arrows of a bar of tabs are buttons of the size of the bar: made flat and small here,
    // this ui being the one they are drawn in
    fn top_bar_right_ui(&mut self, _tiles: &Tiles<Pane>, ui: &mut egui::Ui, _tile_id: TileId, _tabs: &egui_tiles::Tabs, _scroll_offset: &mut f32) {
        ui.spacing_mut().icon_width = 12.0;
        let w = &mut ui.visuals_mut().widgets;
        for state in [&mut w.inactive, &mut w.hovered, &mut w.active] {
            state.bg_stroke = egui::Stroke::NONE;
        }
        w.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
        w.inactive.bg_fill = egui::Color32::TRANSPARENT;
        let look = TabStyle::resolve(&Self::tab_args(ui).given(self.tab_set(ui.visuals(), false)));
        let w = &mut ui.visuals_mut().widgets;
        if let Some(fill) = look.arrow_hovered_fill {
            w.hovered.weak_bg_fill = fill;
        }
        if let Some(fill) = look.arrow_active_fill {
            w.active.weak_bg_fill = fill;
        }
    }

    fn tab_bg_color(&self, visuals: &egui::Visuals, tiles: &Tiles<Pane>, tile_id: TileId, state: &egui_tiles::TabState) -> egui::Color32 {
        // the sheet of the pane of the tab for the active tab, a fainter one for the others, like finder.py
        let sheet = pane_sheet(visuals, tiles, tile_id);
        let tokens = tab_tokens(visuals);
        if state.active {
            tokens.active_fill.unwrap_or(sheet)
        } else {
            tokens.inactive_fill.unwrap_or_else(|| sheet.gamma_multiply(INACTIVE_SHEET)) // a fainter sheet, like finder.py
        }
    }

    fn tab_outline_stroke(&self, visuals: &egui::Visuals, tiles: &Tiles<Pane>, tile_id: TileId, state: &egui_tiles::TabState) -> egui::Stroke {
        let (width, color) = self.app.outline(visuals, state.active && self.is_focused(tiles, tile_id));
        egui::Stroke::new(width, color)
    }

    fn tab_ui(&mut self, tiles: &mut Tiles<Pane>, ui: &mut egui::Ui, id: egui::Id, tile_id: TileId, state: &egui_tiles::TabState) -> egui::Response {
        use egui::Sense;
        use finder_widgets::tab_paint;
        let text = self.tab_title_for_tile(tiles, tile_id);
        // the size of the tab does not depend on the state; the mouse is known once the tab is allocated
        let at_rest = TabState { active: state.active, closable: state.closable, dragging: state.is_being_dragged, ..Default::default() };
        let look = self.tab_style(ui, tiles, tile_id, at_rest);
        let mut font_id = egui::TextStyle::Small.resolve(ui.style());
        if let Some(size) = look.font_size {
            font_id.size = size;
        }
        let galley = text.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, font_id);
        let x_margin = tab_paint::x_margin(&look, ui.available_height(), 0.0);
        let icon = match tiles.get(tile_id) {
            Some(Tile::Pane(p)) => Some(p.icon(self.app)),
            _ => None,
        };
        let width = tab_paint::tab_width(&look, galley.size().x, icon.is_some(), state.closable, x_margin);
        let (_, outer) = ui.allocate_space(egui::vec2(width + look.spacing, ui.available_height()));
        // the tab stands on the bottom edge of the bar, with a margin above (`top_gap`), on the pixels
        let rect = tab_paint::place(ui, &look, outer, width);
        let draggable = self.is_tile_draggable(tiles, tile_id);
        let response = ui.interact(rect, id, if draggable { Sense::click_and_drag() } else { Sense::click() });
        let response = if draggable { response.on_hover_cursor(self.tab_hover_cursor_icon()) } else { response };
        // for a screen reader: a tab, its title and whether it is the one shown
        let title = galley.text().to_owned();
        let active = state.active;
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, &title));
        if ui.is_rect_visible(rect) && !state.is_being_dragged {
            let close = state.closable.then(|| finder_widgets::a11y::name(ui.interact(tab_paint::close_rect(rect, x_margin), ui.auto_id_with("tab_close_btn"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Default), &format!("Fermer l'onglet {title}")));
            let size = look.icon_size;
            let paint_icon = move |ui: &egui::Ui, spot: egui::Rect, color: egui::Color32| {
                if let Some(icon) = icon {
                    crate::glyphs::image(icon, size, color).paint_at(ui, spot);
                }
            };
            let style = self.tab_style(ui, tiles, tile_id, TabState { hovered: response.hovered(), ..at_rest });
            let painted = tab_paint::paint_tab(
                ui,
                &tab_paint::TabPaint {
                    rect,
                    style: &style,
                    galley,
                    icon: icon.is_some().then_some(&paint_icon as &dyn Fn(&egui::Ui, egui::Rect, egui::Color32)),
                    x_margin,
                    close: close.as_ref(),
                    // the squares of the feet and of the round top corners are left to the glass of the bands too:
                    // it is laid back where the curves leave them clear
                    bar_tint: rest_tint(ui.visuals()),
                },
            );
            // the active tab, its feet and its corners are drawn with the sheet of its pane
            if let Some(active) = painted.active {
                self.active_tabs.insert(tile_id, active);
            }
            self.sheets.extend(painted.sheets);
            self.fills.extend(painted.fills);
            self.corners.extend(painted.corners);
            if let Some(close) = close {
                if (close.clicked() || response.clicked_by(egui::PointerButton::Middle)) && self.on_tab_close(tiles, tile_id) {
                    tiles.remove(tile_id);
                }
            }
        }
        self.on_tab_button(tiles, tile_id, response)
    }

    fn tab_text_color(&self, visuals: &egui::Visuals, _tiles: &Tiles<Pane>, _tile_id: TileId, state: &egui_tiles::TabState) -> egui::Color32 {
        if state.active {
            visuals.text_color()
        } else {
            // the titles of the other tabs are darkened
            visuals.weak_text_color().gamma_multiply(if visuals.dark_mode { 1.0 } else { 0.7 })
        }
    }

    fn pane_ui(&mut self, ui: &mut egui::Ui, tile: TileId, pane: &mut Pane) -> UiResponse {
        let fill = if matches!(*pane, Pane::Central(_)) { central_sheet(ui.visuals()) } else { sheet(ui.visuals()) };
        // the sheet and its outline keep a few pixels from the sides of the pane: two neighbours do not touch
        let full_area = snap(ui, ui.max_rect());
        // the gap between two panes (and around the dock) is the unified gap: the sheet fills its tile
        let area = full_area;
        // the sheet is laid down under what is drawn, once the header of the columns (if any) is known.
        // The column header stays on the pane sheet; only the tag header is left clear.
        let slot = ui.painter().add(egui::Shape::Noop);
        ui.ctx().data_mut(|d| {
            d.remove::<egui::Rect>(egui::Id::unique(crate::app::TAG_BAND));
        });
        let result = self.pane_content(ui, pane);
        let titled = self.titled.contains(&tile);
        // the header of a tag, above the header of the columns, is left clear with it
        let tag_band = ui.ctx().data(|d| d.get_temp::<egui::Rect>(egui::Id::unique(crate::app::TAG_BAND))).filter(|_| matches!(*pane, Pane::Central(_)) && !titled);
        let cleared = tag_band;
        let rects: Vec<egui::Rect> = match cleared {
            Some(b) => {
                let k = ui.ctx().pixels_per_point();
                let (mut top, bottom) = (((b.top().clamp(area.top(), area.bottom())) * k).round() / k, ((b.bottom().clamp(area.top(), area.bottom())) * k).round() / k);
                if top - area.top() < 16.0 {
                    top = area.top(); // the margin above the header is left clear too
                }
                vec![
                    egui::Rect::from_min_max(area.min, egui::pos2(area.max.x, top)),
                    egui::Rect::from_min_max(egui::pos2(area.min.x, bottom), area.max),
                ]
            }
            None => vec![area],
        };
        self.sheets.extend(rects.iter().copied());
        let tint = rest_tint(ui.visuals());
        let full = rects.len() == 1;
        let rr = pane_radius(ui.visuals().dark_mode);
        let mut shapes: Vec<egui::Shape> = Vec::new();
        for (i, r) in rects.iter().enumerate() {
            // a sheet in one piece has its four corners round, one with the header left clear only the bottom ones
            let (top, bottom) = (full, i == rects.len() - 1);
            let rad = |on: bool| if on { rr as u8 } else { 0 };
            let square_tl = self.barred.contains(&tile);
            shapes.push(egui::Shape::rect_filled(*r, egui::CornerRadius { nw: if square_tl { 0 } else { rad(top) }, ne: rad(top), sw: rad(bottom), se: rad(bottom) }, fill));
            if top {
                if !square_tl {
                    self.corners.push(corner_mesh(r.left_top(), 1.0, 1.0, rr, tint));
                }
                self.corners.push(corner_mesh(r.right_top(), -1.0, 1.0, rr, tint));
            }
            if bottom {
                self.corners.push(corner_mesh(r.left_bottom(), 1.0, -1.0, rr, tint));
                self.corners.push(corner_mesh(r.right_bottom(), -1.0, -1.0, rr, tint));
            }
        }
        if ui.input(|i| i.pointer.primary_pressed() && i.pointer.interact_pos().is_some_and(|p| area.contains(p))) {
            self.app.focus_tile = Some(tile);
        }
        if full {
            self.panes.push((tile, area));
        }
        ui.painter().set(slot, egui::Shape::Vec(shapes));
        result
    }

    // a tab of folder can be closed when it is not the last one
    fn is_tab_closable(&self, tiles: &Tiles<Pane>, tile: TileId) -> bool {
        match tiles.get(tile) {
            Some(Tile::Pane(Pane::Central(_))) => tiles.iter().filter(|(_, t)| matches!(t, Tile::Pane(Pane::Central(_)))).count() > 1,
            _ => true,
        }
    }

    fn on_tab_close(&mut self, tiles: &mut Tiles<Pane>, tile: TileId) -> bool {
        if let Some(Tile::Pane(Pane::Central(n))) = tiles.get(tile) {
            self.app.close_tab(*n);
        }
        true
    }
}

impl Behavior<'_> {
    fn is_focused(&self, tiles: &Tiles<Pane>, tile_id: TileId) -> bool {
        is_focused(self.app, tiles, tile_id)
    }

    /// What the app gives to the look of its tabs: the sheet of the dock for the active tab, the outlines and the
    /// spacings of the app. The `Joined` outline is the class `tab_style::JOINED`, given by [`Behavior::tab_args`]; the
    /// rest (the hover, the inactive tabs, the texts, the radius, the gap above the tabs, the icon) comes from the
    /// tokens of the sheet, else from the defaults of `Joined`.
    fn tab_set(&self, visuals: &egui::Visuals, focused: bool) -> finder_widgets::tabs::TabSet {
        let tokens = tab_tokens(visuals);
        let (width, color) = self.app.outline(visuals, false);
        let (active_width, active_color) = self.app.outline(visuals, focused);
        finder_widgets::tabs::TabSet {
            active_fill: Some(tokens.active_fill.unwrap_or_else(|| sheet(visuals))),
            active_stroke: Some(egui::Stroke::new(active_width, active_color)),
            inactive_stroke: Some(egui::Stroke::new(width, color)),
            title_spacing: Some(egui_tiles::Behavior::tab_title_spacing(self, visuals)),
            spacing: Some(2.0),
            ..Default::default()
        }
    }

    /// The classes of the tabs of the dock: the ones of `ui` and `JOINED` (the tabs are joined to their pane, unless
    /// `tabs.outline` says otherwise). They are given here and not put on the ui of the dock: `egui_tiles` makes a new
    /// root `Ui` for each tile, so the classes of the ui above it do not reach the tabs.
    fn tab_args(ui: &egui::Ui) -> TabArgs<'_> {
        TabArgs::in_ui(ui).class(finder_widgets::tab_style::JOINED)
    }

    /// The style of the tab of `tile_id` in `state`
    fn tab_style(&self, ui: &egui::Ui, tiles: &Tiles<Pane>, tile_id: TileId, state: TabState) -> TabStyle {
        let visuals = ui.visuals();
        let mut set = self.tab_set(visuals, self.is_focused(tiles, tile_id));
        // the active tab is the sheet of its pane (the files have their own), unless `tabs.active_fill` says otherwise
        set.active_fill = Some(tab_tokens(visuals).active_fill.unwrap_or_else(|| pane_sheet(visuals, tiles, tile_id)));
        TabStyle::resolve(&Self::tab_args(ui).given(set).state(state))
    }

    fn pane_content(&mut self, ui: &mut egui::Ui, pane: &mut Pane) -> UiResponse {
        if let Pane::Central(n) = *pane {
            // the state of this tab is the one of the app while it is drawn
            self.app.swap_tab(n);
            let (ctx, rect) = (ui.ctx().clone(), ui.max_rect());
            // the header of the columns is the first thing in the pane, at the top, like the tab bars
            let m = pane_margin(ui.visuals().dark_mode);
            let margin = egui::Margin { left: m, right: m, top: 0, bottom: m };
            let rounding =
                crate::sheets::try_number("pane_rounding", ui.visuals().dark_mode).unwrap_or(6.0);
            // Match finder.py's rounded central zone and keep its headers clear of the pane corners.
            egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
                egui::Frame::new()
                    .corner_radius(rounding)
                    .inner_margin(8.0)
                    .show(ui, |ui| self.app.with_tab_focus(&ctx, n, rect, |app| app.central_pane(ui)));
            });
            // what is drawn after this pane (the other panes, the bars) is about the active tab, not this one
            self.app.restore_active_tab();
            return UiResponse::None;
        }
        if *pane == Pane::Help {
            let m = pane_margin(ui.visuals().dark_mode);
            egui::Frame::NONE.inner_margin(egui::Margin::same(m)).show(ui, |ui| crate::help::pane(&mut self.app.help, ui));
            return UiResponse::None;
        }
        if matches!(pane, Pane::Shell | Pane::Python) {
            // a terminal fills its pane
            self.app.terminal_pane(ui, *pane == Pane::Shell);
            return UiResponse::None;
        }
        // the search, the index, the recent items, the activity: a tab of the dock
        egui::Frame::NONE.inner_margin(egui::Margin::same(pane_margin(ui.visuals().dark_mode))).show(ui, |ui| egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| side_content(self.app, ui, *pane)));
        UiResponse::None
    }

}

/// The content of a pane of the panel on the right, drawn in its section
pub(crate) fn side_content(app: &mut FinderApp, ui: &mut egui::Ui, pane: Pane) {
    match pane {
        Pane::Preview => app.preview(ui),
        Pane::Actions => actions_pane(app, ui),
        Pane::Appearance => {}
        Pane::Activity => activity_pane(app, ui),
        Pane::Sql => crate::sqlpane::pane(&mut app.sql, ui),
        Pane::Tags => crate::tagsui::pane(app, ui),
        Pane::Properties => crate::metaui::pane(app, ui),
        Pane::Recent => crate::tagsui::recent_pane(app, ui),
        Pane::Search => crate::search::pane(app, ui),
        Pane::Index => crate::indexsearch::pane(app, ui),
        Pane::Central(_) | Pane::Shell | Pane::Python | Pane::Help => {}
    }
}

/// Whether the tile has the focus: the last one clicked, else the central pane of the active tab. One at a time.
fn is_focused(app: &FinderApp, tiles: &Tiles<Pane>, tile_id: TileId) -> bool {
    match app.focus_tile {
        Some(t) => t == tile_id,
        None => matches!(tiles.get(tile_id), Some(Tile::Pane(Pane::Central(n))) if *n == app.active_tab_number()),
    }
}

pub fn show(app: &mut FinderApp, tree: &mut Tree<Pane>, ui: &mut egui::Ui) {
    // the tile that had the focus was closed: the focus goes back to the central pane of the active tab
    if app.focus_tile.is_some_and(|t| tree.tiles.get(t).is_none()) {
        app.focus_tile = None;
    }
    // the glass of the bands is laid down once the sheets are known: it is not under them, so the
    // active glass does not depend on the inactive one
    // the margin of the dock (`layout.dock.margin`) replaces the one of the central area around it: the dock is drawn in
    // a rectangle that grows or shrinks by the difference
    let area = ui.max_rect();
    let area = match finder_shell::layout::dock_growth() {
        Some([l, r, t, b]) => egui::Rect::from_min_max(area.min - egui::vec2(l, t), area.max + egui::vec2(r, b)),
        None => area,
    };
    let dock_rect = snap(ui, area);
    app.begin_tabs_frame();
    let slot = ui.painter().add(egui::Shape::Noop);
    if tree.root().is_none() {
        ui.painter().set(slot, egui::Shape::rect_filled(dock_rect, 0.0, rest_tint(ui.visuals())));
        return;
    }
    // every tab is shown: a tab is hidden by taking it away (the menu of the theme), not by a toggle (a layout
    // saved when the toggles hid them comes back whole)
    let hidden: Vec<TileId> = tree.tiles.iter().filter_map(|(id, _)| (!tree.tiles.is_visible(*id)).then_some(*id)).collect();
    for id in hidden {
        tree.tiles.set_visible(id, true);
    }
    // a folder alone in its tabs has no title; the other panes alone keep theirs
    let hidden_bars: std::collections::HashSet<TileId> = if always_show_tabs() { Default::default() } else { tree.tiles.iter().filter_map(|(id, t)| match t {
        Tile::Container(Container::Tabs(tabs)) => {
            let shown: Vec<&TileId> = tabs.children.iter().filter(|c| tree.tiles.is_visible(**c)).collect();
            (shown.len() == 1 && matches!(tree.tiles.get(*shown[0]), Some(Tile::Pane(Pane::Central(_))))).then_some(*id)
        }
        _ => None,
    }).collect() };
    let titled = tree.tiles.iter().filter_map(|(id, t)| match t {
        Tile::Container(Container::Tabs(tabs)) if !hidden_bars.contains(id) => Some(tabs.children.clone()),
        _ => None,
    }).flatten().filter(|c| matches!(tree.tiles.get(*c), Some(Tile::Pane(Pane::Central(_))))).collect();
    let barred: std::collections::HashSet<TileId> = tree.tiles.iter().filter_map(|(id, t)| match t {
        Tile::Container(Container::Tabs(tabs)) if !hidden_bars.contains(id) => Some(tabs.children.clone()),
        _ => None,
    }).flatten().collect();
    keep_central_height(tree, dock_rect.height(), ui.visuals().dark_mode);
    let mut behavior = Behavior { app, hidden_bars, titled, sheets: Vec::new(), corners: Vec::new(), fills: Vec::new(), active_tabs: Default::default(), panes: Vec::new(), barred };
    ui.scope_builder(egui::UiBuilder::new().max_rect(dock_rect), |ui| {
        ui.set_clip_rect(dock_rect);
        tree.ui(&mut behavior, ui)
    });
    let tint = rest_tint(ui.visuals());
    let mut rest = vec![dock_rect];
    for hole in &behavior.sheets {
        rest = rest.into_iter().flat_map(|r| minus(r, *hole)).collect();
    }
    let mut shapes: Vec<egui::Shape> = rest.into_iter().map(|r| egui::Shape::rect_filled(r, 0.0, tint)).collect();
    shapes.extend(behavior.corners.drain(..).map(egui::Shape::mesh));
    shapes.extend(behavior.fills.drain(..));
    {
        for (tile, area) in &behavior.panes {
            let focused = is_focused(behavior.app, &tree.tiles, *tile);
            let (width, color) = behavior.app.outline(ui.visuals(), focused);
            let pts = pane_outline(*area, behavior.active_tabs.get(tile).copied(), behavior.barred.contains(tile), pane_radius(ui.visuals().dark_mode));
            ui.painter().add(egui::Shape::closed_line(dedup(pts, true), egui::Stroke::new(width, color)));
        }
    }
    ui.painter().set(slot, egui::Shape::Vec(shapes));
}

/// The menu of the panes: a check box for each, to show it or close it, and the first layout
/// The tabs of the dock that are shown or hidden one by one (the menu of the theme, an eye for each), in the order
/// of their tabs: the terminals, the base, the tools, the help
pub fn tabs() -> Vec<Pane> {
    TERMINALS.into_iter().chain([Pane::Sql]).chain(TOOLS).chain([Pane::Help]).collect()
}

/// Whether the tab of a pane is in the dock
pub fn has(tree: &Tree<Pane>, pane: Pane) -> bool {
    tree.tiles.find_pane(&pane).is_some()
}

/// Shows the tab of a pane (at its place) or takes it away
pub fn toggle(tree: &mut Tree<Pane>, pane: Pane) {
    match tree.tiles.find_pane(&pane) {
        Some(id) => {
            tree.remove_recursively(id);
        }
        None => add(tree, pane),
    }
}

pub fn menu(tree: &mut Tree<Pane>, side: &mut crate::sidepanel::SidePanel, ui: &mut egui::Ui) {
    ui.label(RichText::new("Panneau de droite").small().weak());
    side.menu(ui);
    ui.separator();
    if ui.button("Réinitialiser la disposition").clicked() {
        *tree = default_tree();
        *side = crate::sidepanel::SidePanel::default();
        ui.close();
    }
}

/// Shows a pane: its tab is brought to the front, or the pane is added if it was closed
pub fn reveal(tree: &mut Tree<Pane>, pane: Pane) {
    let Some(id) = tree.tiles.find_pane(&pane) else { return add(tree, pane) };
    for (_, tile) in tree.tiles.iter_mut() {
        if let Tile::Container(Container::Tabs(tabs)) = tile {
            if tabs.children.contains(&id) {
                tabs.set_active(id);
            }
        }
    }
}

/// A pane brought back goes in the tabs of the panes, or in new tabs at the right of the root
fn add(tree: &mut Tree<Pane>, pane: Pane) {
    let id = tree.tiles.insert_pane(pane);
    // next to the panes of its kind: the terminals, the base and the help in the drawer below the folder, any other
    // with the panes
    let kind = |p: &Pane| in_drawer(*p);
    let tabs = tree.tiles.iter().find_map(|(tid, t)| match t {
        Tile::Container(Container::Tabs(tabs)) if tabs.children.iter().any(|c| matches!(tree.tiles.get(*c), Some(Tile::Pane(p)) if !matches!(p, Pane::Central(_)) && kind(p) == kind(&pane))) => Some(*tid),
        _ => None,
    });
    if let Some(Tile::Container(Container::Tabs(tabs))) = tabs.and_then(|t| tree.tiles.get_mut(t)) {
        tabs.add_child(id);
        tabs.set_active(id);
        return;
    }
    let new_tabs = tree.tiles.insert_tab_tile(vec![id]);
    // the first tool: its tabs at the right of the tabs of the folder (above the drawer), a third of the width
    if TOOLS.contains(&pane) {
        // the tabs of the folders (a pane of folder alone in a layout not yet simplified)
        let folder = tree.tiles.iter().find_map(|(tid, t)| matches!(t, Tile::Pane(Pane::Central(_))).then_some(*tid)).map(|pane| match tree.tiles.parent_of(pane) {
            Some(parent) if matches!(tree.tiles.get(parent), Some(Tile::Container(Container::Tabs(_)))) => parent,
            _ => pane,
        });
        if let Some(folder) = folder {
            let parent = tree.tiles.parent_of(folder);
            let row = tree.tiles.insert_horizontal_tile(vec![folder, new_tabs]);
            if let Some(Tile::Container(Container::Linear(linear))) = tree.tiles.get_mut(row) {
                linear.shares.set_share(folder, 2.0);
                linear.shares.set_share(new_tabs, 1.0);
            }
            match parent.and_then(|p| tree.tiles.get_mut(p)) {
                Some(Tile::Container(container)) => {
                    let _ = container.replace_child(folder, row);
                    if let Container::Linear(linear) = container {
                        linear.shares.replace_with(folder, row);
                    }
                }
                _ => tree.root = Some(row),
            }
            return;
        }
    }
    // no drawer yet (no terminal): a pane of the drawer opens one below the folder
    if in_drawer(pane) {
        if let Some(root) = tree.root() {
            let new_root = tree.tiles.insert_vertical_tile(vec![root, new_tabs]);
            if let Some(Tile::Container(Container::Linear(linear))) = tree.tiles.get_mut(new_root) {
                linear.shares.set_share(root, 3.0);
                linear.shares.set_share(new_tabs, 1.0);
            }
            tree.root = Some(new_root);
            return;
        }
    }
    match tree.root() {
        Some(root) => {
            if let Some(Tile::Container(Container::Linear(linear))) = tree.tiles.get_mut(root) {
                linear.add_child(new_tabs);
                linear.shares.set_share(new_tabs, 1.0);
            } else {
                let new_root = tree.tiles.insert_horizontal_tile(vec![root, new_tabs]);
                tree.root = Some(new_root);
            }
        }
        None => tree.root = Some(new_tabs),
    }
}

/// The Actions pane is the palette of the popup (`FinderApp::palette_view`): the search field, the actions with
/// their shortcuts, the page of the tags. It fills the height of its section.
fn actions_pane(app: &mut FinderApp, ui: &mut egui::Ui) {
    let size = egui::vec2(ui.available_width(), ui.clip_rect().height().max(160.0));
    let options = crate::app::PaletteOptions { id: egui::Id::unique("actions-pane-palette"), size, grab_keys: false, autofocus: false };
    let mut state = std::mem::take(&mut app.palette_pane);
    let out = app.palette_view(ui, &mut state, &options);
    if out.escape {
        state.query.clear();
        state.index = 0;
    }
    if let Some(index) = out.chosen {
        state.query.clear();
        state.index = 0;
        let ctx = ui.ctx().clone();
        (ACTIONS[index].run)(app, &ctx);
    }
    app.palette_pane = state;
}

fn activity_pane(app: &mut FinderApp, ui: &mut egui::Ui) {
    // an indexation in progress: the share of the folders read (an estimate: the walk learns of its
    // sub-folders as it goes), the entries recorded and the folder being read
    let mut cancel = false;
    if let Some((folder, progress)) = app.index_progress() {
        use std::sync::atomic::Ordering::Relaxed;
        let (done, known) = (progress.folders_done.load(Relaxed), progress.folders_known.load(Relaxed));
        let fraction = progress.fraction();
        ui.strong(format!("Indexation de {}", folder.display()));
        ui.add(egui::ProgressBar::new(fraction).text(format!("{:.0} %", fraction * 100.0)).animate(true));
        ui.horizontal(|ui| {
            ui.weak(format!("{done} / {known} dossiers · {} éléments", progress.entries.load(Relaxed)));
            if ui.small_button("Annuler").clicked() {
                cancel = true;
            }
        });
        let current = progress.current.lock().unwrap_or_else(|e| e.into_inner()).clone();
        ui.add(egui::Label::new(RichText::new(current).monospace().small().weak()).truncate());
        ui.separator();
    }
    if cancel {
        app.cancel_indexing();
    }
    let watched = app.watched_folders();
    let mut pin: Option<(std::path::PathBuf, bool)> = None;
    let mut remove: Option<std::path::PathBuf> = None;
    egui::CollapsingHeader::new(format!("Dossiers surveillés ({})", watched.len())).id_salt("watched-folders").default_open(true).show(ui, |ui| {
        for (path, pinned) in &watched {
            ui.horizontal(|ui| {
                let label = if *pinned { "Désépingler" } else { "Épingler" };
                if ui.small_button(label).on_hover_text("Un dossier épinglé reste surveillé même quand aucune vue ne l'affiche").clicked() {
                    pin = Some((path.clone(), !pinned));
                }
                if ui.small_button("Retirer").on_hover_text("Arrête de surveiller (une vue qui l'affiche le surveille de nouveau)").clicked() {
                    remove = Some(path.clone());
                }
                if *pinned {
                    ui.add(finder_widgets::icons::Glyph::Pin.image(ui.visuals().text_color(), 12.0));
                }
                let text = RichText::new(path.display().to_string()).monospace().small();
                ui.add(egui::Label::new(text).truncate());
            });
        }
        if watched.is_empty() {
            ui.weak("Aucun dossier surveillé");
        }
    });
    if let Some((path, pinned)) = pin {
        app.set_pinned_folder(&path, pinned);
    }
    if let Some(path) = remove {
        app.unwatch_folder(&path);
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.weak("Journal");
        if ui.small_button("Vider le journal").clicked() {
            app.activity.clear();
        }
    });
    for line in app.activity.iter().rev().take(200) {
        ui.add(egui::Label::new(RichText::new(line).monospace().small()).wrap());
    }
    if app.activity.is_empty() {
        ui.weak("Aucun changement vu pour l'instant");
    }
}

/// The tab of a new folder: in the tabs of the tab `after`, or in new tabs that replace it
pub fn add_central(tree: &mut Tree<Pane>, new: u64, after: u64) {
    let id = tree.tiles.insert_pane(Pane::Central(new));
    let Some(current) = tree.tiles.find_pane(&Pane::Central(after)) else {
        tree.tiles.remove(id);
        return;
    };
    match tree.tiles.parent_of(current) {
        Some(parent) if matches!(tree.tiles.get(parent), Some(Tile::Container(Container::Tabs(_)))) => {
            if let Some(Tile::Container(Container::Tabs(tabs))) = tree.tiles.get_mut(parent) {
                tabs.add_child(id);
                tabs.set_active(id);
            }
        }
        parent => {
            let tabs = tree.tiles.insert_tab_tile(vec![current, id]);
            if let Some(Tile::Container(Container::Tabs(t))) = tree.tiles.get_mut(tabs) {
                t.set_active(id);
            }
            match parent {
                Some(parent) => {
                    if let Some(Tile::Container(container)) = tree.tiles.get_mut(parent) {
                        match container {
                            Container::Linear(l) => {
                                for child in l.children.iter_mut() {
                                    if *child == current {
                                        *child = tabs;
                                    }
                                }
                                let share = l.shares[current];
                                l.shares.set_share(tabs, share);
                            }
                            other => {
                                other.remove_child(current);
                                other.add_child(tabs);
                            }
                        }
                    }
                }
                None => tree.root = Some(tabs),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn central_pane_uses_dock_sheet_when_layout_rules_are_active() {
        let previous_rules = finder_shell::layout::with_rules(|rules| {
            std::mem::replace(rules, finder_shell::layout::Rules::default())
        });
        let expected = egui::Color32::from_rgb(12, 34, 56);
        let regions = [
            (
                "central".to_owned(),
                finder_shell::layout::Tokens { sheet: Some(egui::Color32::TRANSPARENT), ..Default::default() },
            ),
            ("dock".to_owned(), finder_shell::layout::Tokens { sheet: Some(expected), ..Default::default() }),
        ]
        .into();
        finder_shell::layout::set_rules(
            finder_shell::layout::Tokens::default(),
            regions,
            None,
        );

        let actual = central_sheet(&egui::Visuals::dark());

        finder_shell::layout::with_rules(|rules| *rules = previous_rules);
        assert_eq!(actual, expected);
    }
}

/// The panes of the drawer below the folder, in tabs: the terminals, the SQL base and the help
fn in_drawer(pane: Pane) -> bool {
    TERMINALS.contains(&pane) || matches!(pane, Pane::Sql | Pane::Help)
}

/// The least height of the folder (`central_min_height` of the `"app"` section, 240 by default): the drawer below it is never
/// dragged over it; the shares of the vertical root are set back before the tree is drawn
fn keep_central_height(tree: &mut Tree<Pane>, height: f32, dark: bool) {
    let least = crate::sheets::try_number("central_min_height", dark).unwrap_or(CENTRAL_MIN_HEIGHT);
    let Some(root) = tree.root() else { return };
    let central = tree.tiles.find_pane(&Pane::Central(0));
    let children: Vec<TileId> = match tree.tiles.get(root) {
        Some(Tile::Container(Container::Linear(l))) if l.dir == egui_tiles::LinearDir::Vertical => l.children.iter().copied().filter(|c| tree.tiles.is_visible(*c)).collect(),
        _ => return,
    };
    let Some(top) = children.iter().copied().find(|c| central.is_some_and(|cen| is_within(&tree.tiles, cen, *c))) else { return };
    if children.len() < 2 || height <= least {
        return;
    }
    let Some(Tile::Container(Container::Linear(linear))) = tree.tiles.get_mut(root) else { return };
    let total: f32 = children.iter().map(|c| linear.shares[*c]).sum();
    let mine = linear.shares[top];
    let want = (least / height).min(0.8);
    if total > 0.0 && mine / total < want {
        let others = total - mine;
        linear.shares.set_share(top, want * others / (1.0 - want));
    }
}

/// Whether `id` is `ancestor` or below it
fn is_within(tiles: &Tiles<Pane>, id: TileId, ancestor: TileId) -> bool {
    let mut at = Some(id);
    while let Some(t) = at {
        if t == ancestor {
            return true;
        }
        at = tiles.parent_of(t);
    }
    false
}

#[cfg(test)]
mod tool_tests {
    use super::*;

    #[test]
    fn the_tabs_closed_stay_closed_at_the_next_start() {
        let mut tree = default_tree();
        // every terminal closed, the base and a tool opened
        for pane in TERMINALS {
            toggle(&mut tree, pane);
        }
        toggle(&mut tree, Pane::Sql);
        toggle(&mut tree, Pane::Recent);
        let saved = serde_json::to_string(&tree).unwrap();
        let back = restore(Some(&saved));
        for pane in TERMINALS {
            assert!(!has(&back, pane), "{pane:?} came back");
        }
        assert!(has(&back, Pane::Sql));
        assert!(has(&back, Pane::Recent));
        assert!(has(&back, Pane::Central(0)));
        // and a terminal left open stays open
        assert!(TERMINALS.iter().all(|p| has(&restore(Some(&serde_json::to_string(&default_tree()).unwrap())), *p)));
    }

    #[test]
    fn a_tool_opens_in_tabs_beside_the_folder_and_the_next_one_joins_them() {
        let mut tree = default_tree();
        reveal(&mut tree, Pane::Search);
        reveal(&mut tree, Pane::Index);
        let search = tree.tiles.find_pane(&Pane::Search).unwrap();
        let index = tree.tiles.find_pane(&Pane::Index).unwrap();
        assert_eq!(tree.tiles.parent_of(search), tree.tiles.parent_of(index));
        let folder = tree.tiles.find_pane(&Pane::Central(0)).unwrap();
        let row = tree.tiles.parent_of(tree.tiles.parent_of(search).unwrap()).unwrap();
        // the folder (its pane, or the tabs around it) is in the same row
        let up = tree.tiles.parent_of(folder);
        assert!(up == Some(row) || up.and_then(|t| tree.tiles.parent_of(t)) == Some(row));
        assert!(matches!(tree.tiles.get(row), Some(Tile::Container(Container::Linear(_)))));
    }
}
