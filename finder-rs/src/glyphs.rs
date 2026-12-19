//! The icons of the bars: the SVG files of `assets/icons`, drawn in
//! the color of the text, or in white on the accent color when selected.
// the icons of the PDF bar are not drawn in a build without the `pdf` feature
#![cfg_attr(not(feature = "pdf"), allow(dead_code))]

use eframe::egui::{self, Color32, Response};

pub type Glyph = (&'static str, &'static [u8]);

macro_rules! glyph {
    ($name:literal) => {
        ($name, include_bytes!(concat!("../../assets/icons/", $name, ".svg")) as &[u8])
    };
}

pub const CHEVRON_LEFT: Glyph = glyph!("chevron-left");
pub const CHEVRON_RIGHT: Glyph = glyph!("chevron-right");
pub const CHEVRON_UP: Glyph = glyph!("chevron-up");
pub const TREE: Glyph = glyph!("tree");
pub const LIST: Glyph = glyph!("list");
pub const GRID: Glyph = glyph!("grid");
pub const SUN: Glyph = glyph!("sun");
pub const MOON: Glyph = glyph!("moon");
pub const THEME_SYSTEM: Glyph = glyph!("theme-system");
pub const FOLDER_ENTER: Glyph = glyph!("folder-enter");
pub const CLOSE: Glyph = glyph!("close");
pub const DRIVE: Glyph = glyph!("drive");
pub const OPEN: Glyph = glyph!("open");
pub const SEARCH: Glyph = glyph!("search");
pub const ROTATE: Glyph = glyph!("rotate");
pub const ZOOM_IN: Glyph = glyph!("zoom-in");
pub const ZOOM_OUT: Glyph = glyph!("zoom-out");
pub const COPY: Glyph = glyph!("copy");
pub const CHEVRON_DOWN: Glyph = glyph!("chevron-down");
pub const PIN: Glyph = glyph!("pin");
pub const TAG: Glyph = glyph!("tag");
pub const PROPERTY: Glyph = glyph!("property");
pub const TRASH: Glyph = glyph!("trash");

/// The icon at the left of the title of a column
pub fn column_icon(glyph: Glyph) -> finder_widgets::columns::ColumnIcon {
    finder_widgets::columns::ColumnIcon { name: glyph.0.to_owned(), bytes: glyph.1.into() }
}

/// An icon by the name of its file in `assets/icons`
pub fn by_name(name: &str) -> Glyph {
    match name {
        "alert" => glyph!("alert"),
        "info" => glyph!("info"),
        "pin" => glyph!("pin"),
        "plus" => glyph!("plus"),
        "calendar" => glyph!("calendar"),
        "checkbox-mixed" => glyph!("checkbox-mixed"),
        "checkbox-off" => glyph!("checkbox-off"),
        "checkbox-on" => glyph!("checkbox-on"),
        "chevron-down" => glyph!("chevron-down"),
        "chevron-left" => glyph!("chevron-left"),
        "chevron-right" => glyph!("chevron-right"),
        "chevron-up" => glyph!("chevron-up"),
        "claude" => glyph!("claude"),
        "close" => glyph!("close"),
        "continuous" => glyph!("continuous"),
        "copy" => glyph!("copy"),
        "cut" => glyph!("cut"),
        "desktop" => glyph!("desktop"),
        "dock" => glyph!("dock"),
        "document" => glyph!("document"),
        "dot" => glyph!("dot"),
        "download" => glyph!("download"),
        "drive" => glyph!("drive"),
        "duplicate" => glyph!("duplicate"),
        "code" => glyph!("code"),
        "eye" => glyph!("eye"),
        "eye-off" => glyph!("eye-off"),
        "fit-width" => glyph!("fit-width"),
        "folder" => glyph!("folder"),
        "folder-plus" => glyph!("folder-plus"),
        "folder-up" => glyph!("folder-up"),
        "check" => glyph!("check"),
        "gear" => glyph!("gear"),
        "grid" => glyph!("grid"),
        "group" => glyph!("group"),
        "hand" => glyph!("hand"),
        "help" => glyph!("help"),
        "home" => glyph!("home"),
        "image" => glyph!("image"),
        "list" => glyph!("list"),
        "markdown" => glyph!("markdown"),
        "rows" => glyph!("rows"),
        "sliders" => glyph!("sliders"),
        "maximize" => glyph!("maximize"),
        "minimize" => glyph!("minimize"),
        "moon" => glyph!("moon"),
        "note" => glyph!("note"),
        "open" => glyph!("open"),
        "page" => glyph!("page"),
        "panes" => glyph!("panes"),
        "paste" => glyph!("paste"),
        "pencil" => glyph!("pencil"),
        "refresh" => glyph!("refresh"),
        "rename" => glyph!("rename"),
        "restore" => glyph!("restore"),
        "reveal" => glyph!("reveal"),
        "rotate" => glyph!("rotate"),
        "search" => glyph!("search"),
        "sort" => glyph!("sort"),
        "sidebar" => glyph!("sidebar"),
        "sun" => glyph!("sun"),
        "tag" => glyph!("tag"),
        "terminal" => glyph!("terminal"),
        "text-select" => glyph!("text-select"),
        "text-size" => glyph!("text-size"),
        "theme-system" => glyph!("theme-system"),
        "trash" => glyph!("trash"),
        "tree" => glyph!("tree"),
        "zed" => glyph!("zed"),
        "zone" => glyph!("zone"),
        "zoom-fit" => glyph!("zoom-fit"),
        "zoom-in" => glyph!("zoom-in"),
        "zoom-out" => glyph!("zoom-out"),
        "bookmark" => glyph!("bookmark"),
        "link" => glyph!("link"),
        "folder-enter" => glyph!("folder-enter"),
        "sidebar-open" => glyph!("sidebar-open"),
        "sidebar-closed" => glyph!("sidebar-closed"),
        "dock-open" => glyph!("dock-open"),
        "dock-closed" => glyph!("dock-closed"),
        "property" => glyph!("property"),
        _ => glyph!("dot"),
    }
}

pub fn image(glyph: Glyph, size: f32, tint: Color32) -> egui::Image<'static> {
    egui::Image::from_bytes(format!("bytes://glyph/{}.svg", glyph.0), glyph.1).tint(tint).fit_to_exact_size(egui::vec2(size, size))
}

/// The button of an icon: a frame only when selected (white icon on the accent color)
pub fn button_of(ui: &egui::Ui, glyph: Glyph, size: f32, selected: bool) -> egui::Button<'static> {
    let tint = if selected { ui.visuals().selection.stroke.color } else { ui.visuals().text_color() };
    egui::Button::image(image(glyph, size, tint)).selected(selected).frame_when_inactive(selected).min_size(egui::vec2(size + 14.0, size + 10.0))
}

pub fn button(ui: &mut egui::Ui, glyph: Glyph, size: f32, selected: bool, tooltip: &str) -> Response {
    let response = ui.add(button_of(ui, glyph, size, selected));
    // the tooltip is also the name a screen reader gives (a selected button is a toggle that is on)
    if selected { finder_widgets::a11y::toggle(response, tooltip, true) } else { finder_widgets::a11y::tip(response, tooltip) }
}

/// One cell of a segmented control
pub struct Cell {
    pub glyph: Glyph,
    /// drawn on the accent color
    pub on: bool,
    pub enabled: bool,
    pub tip: &'static str,
}

pub fn cell(glyph: Glyph, on: bool, tip: &'static str) -> Cell {
    Cell { glyph, on, enabled: true, tip }
}

/// What a segmented control returns: the cell clicked, and the response of each cell (for a context menu)
pub use finder_widgets::segmented::Segments;

/// The height of every control of the bands (buttons, fields, segmented controls)
pub use finder_widgets::segmented::CONTROL_H;

/// A row of icons in one rounded frame, the cells that are on drawn on the accent color (the control of
/// the finder crates, fed with the glyphs of the app)
pub fn segmented(ui: &mut egui::Ui, id: &str, size: f32, cells: &[Cell]) -> Segments {
    let cells: Vec<finder_widgets::segmented::Cell> = cells
        .iter()
        .map(|c| finder_widgets::segmented::Cell {
            image: egui::Image::from_bytes(format!("bytes://glyph/{}.svg", c.glyph.0), c.glyph.1),
            on: c.on,
            enabled: c.enabled,
            tip: c.tip.to_owned(),
        })
        .collect();
    finder_widgets::segmented::segmented(ui, id, size, &cells)
}

/// A dialog: the `dialog_fill` and the `dialog_rounding` of the style sheet (the
/// popup of the framework without one), a margin of 14
pub fn popup_frame(ctx: &egui::Context) -> egui::Frame {
    let mut style = (*ctx.global_style()).clone();
    finder_style::popup_style::apply(&mut style, finder_style::popup_style::Kind::Window);
    let dark = style.visuals.dark_mode;
    let mut frame = egui::Frame::popup(&style).inner_margin(14.0);
    if let Some(fill) = crate::sheets::dialog_fill(dark) {
        frame = frame.fill(fill);
    }
    if let Some(r) = crate::sheets::try_number("dialog_rounding", dark) {
        frame = frame.corner_radius(r);
    }
    frame
}

pub fn modal(ctx: &egui::Context, id: &'static str) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(id)).frame(popup_frame(ctx))
}

/// The widgets of a popup (`window.*` tokens of the style sheet) on the `Ui` of a popup
pub fn modal_visuals(ui: &mut egui::Ui) {
    finder_style::context_style::apply_ui(ui, finder_style::context_style::Context::Window);
}

/// Runs `f` with the style of the popups on the whole context (for the parts a library draws itself, such as
/// the buttons of `settings_window`), then puts the style back
pub fn with_modal_style<R>(ctx: &egui::Context, f: impl FnOnce() -> R) -> R {
    let saved = ctx.global_style();
    ctx.global_style_mut(|s| {
        finder_style::context_style::apply(s, finder_style::context_style::Context::Window);
    });
    let r = f();
    ctx.set_global_style(saved);
    r
}

/// The title of a popup, with a cross (the SVG `close`) at the top left to close it: true when the cross is clicked
pub fn modal_title(ui: &mut egui::Ui, title: &str) -> bool {
    modal_visuals(ui);
    ui.horizontal(|ui| {
        let tint = ui.visuals().strong_text_color();
        let cross = ui.add(egui::Button::image(image(CLOSE, 14.0, tint)).frame(false).min_size(egui::vec2(24.0, 24.0)));
        ui.heading(title);
        finder_widgets::a11y::tip(cross.on_hover_cursor(egui::CursorIcon::PointingHand), "Fermer (Échap)").clicked()
    })
    .inner
}

/// A small icon button without frame (tooltip on hover)
pub fn small(ui: &mut egui::Ui, glyph: Glyph, tooltip: &str) -> Response {
    let tint = ui.visuals().text_color();
    finder_widgets::a11y::tip(ui.add(egui::Button::image(image(glyph, 14.0, tint)).frame(false)), tooltip)
}
