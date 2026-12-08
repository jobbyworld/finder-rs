//! The page Appearance of the settings window. A section of simplified settings gathers the three dispositions
//! (icons to click), a schema of the window drawn with the current settings (a block is colored under the mouse),
//! then the colors of the disposition and one spacing, one rounding and one outline for all the blocks. Under it
//! the background of the window, and the detailed settings.

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind};
use finder_shell::layout::{disposition, set_disposition, Disposition};

use super::FinderApp;

/// The name of a disposition and what it does
fn disposition_label(d: Disposition) -> (&'static str, &'static str) {
    match d {
        Disposition::Unified => ("Unifié", "Barre latérale et barres ensemble, docks à part"),
        Disposition::Split => ("Découpé", "Barre latérale d'un côté, tout le reste de l'autre"),
        Disposition::Disjoint => ("Séparé", "Barre latérale, barres et docks séparés"),
    }
}

/// The cells of the icon of a disposition on a grid of 3 columns by 3 rows: (first column, first row, last column,
/// last row, strong): a sidebar on the left, the bars above and under, the docks between, as in the mockup
fn icon_cells(d: Disposition) -> &'static [(usize, usize, usize, usize, bool)] {
    match d {
        Disposition::Split => &[(0, 0, 0, 2, false), (1, 0, 1, 0, true), (1, 1, 1, 1, true), (1, 2, 1, 2, true), (2, 0, 2, 2, true)],
        _ => &[(0, 0, 0, 2, false), (1, 0, 2, 0, false), (1, 1, 1, 1, true), (2, 1, 2, 1, true), (1, 2, 2, 2, false)],
    }
}

/// The icon of a disposition: a card to click
fn disposition_icon(ui: &mut egui::Ui, d: Disposition) -> egui::Response {
    let accent = ui.visuals().selection.bg_fill;
    let (name, help) = disposition_label(d);
    let on = d == disposition();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(104.0, 76.0), Sense::click());
    let response = response.on_hover_text(help).on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();
    let fill = if on { accent.gamma_multiply(0.18) } else if response.hovered() { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().faint_bg_color };
    painter.rect_filled(rect, 10.0, fill);
    painter.rect_stroke(rect, 10.0, if on { Stroke::new(1.5, accent) } else { ui.visuals().widgets.noninteractive.bg_stroke }, StrokeKind::Inside);
    // the picture: columns 12 / 1fr / 12, rows 8 / 1fr / 6, 2 apart
    let area = Rect::from_min_size(rect.min + egui::vec2(8.0, 8.0), egui::vec2(rect.width() - 16.0, 46.0));
    let (cols, rows) = ([12.0, area.width() - 28.0, 12.0], [8.0, area.height() - 16.0, 6.0]);
    let edge = |sizes: &[f32; 3], i: usize| sizes[..i].iter().sum::<f32>() + 2.0 * i as f32;
    let text = ui.visuals().text_color();
    for (c0, r0, c1, r1, strong) in icon_cells(d) {
        let min = egui::pos2(area.min.x + edge(&cols, *c0), area.min.y + edge(&rows, *r0));
        let max = egui::pos2(area.min.x + edge(&cols, *c1) + cols[*c1], area.min.y + edge(&rows, *r1) + rows[*r1]);
        painter.rect_filled(Rect::from_min_max(min, max), 2.0, text.gamma_multiply(if *strong { 0.55 } else { 0.28 }));
    }
    painter.text(egui::pos2(rect.center().x, rect.bottom() - 11.0), Align2::CENTER_CENTER, name, FontId::proportional(12.0), text);
    response
}

/// A block of the schema
#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Side,
    Top,
    Dock,
    Right,
    Bottom,
}

impl Block {
    const ALL: [Block; 5] = [Block::Side, Block::Top, Block::Dock, Block::Right, Block::Bottom];

    fn label(self) -> &'static str {
        match self {
            Block::Side => "Barre latérale",
            Block::Top => "Barre d'outils",
            Block::Dock => "Dock",
            Block::Right => "Dock de droite",
            Block::Bottom => "Barre d'état",
        }
    }

    fn is_dock(self) -> bool {
        matches!(self, Block::Dock | Block::Right)
    }

    /// The region whose color the block has
    fn region(self) -> &'static str {
        match self {
            Block::Side => "sidebar",
            Block::Top => "topbar",
            Block::Bottom => "bottombar",
            Block::Dock | Block::Right => "dock",
        }
    }
}

/// The schema of the window drawn with the current settings, as in the mockup (1 unit of the mockup is `scale`
/// points): the blocks with their colors, the spacing, the rounding and the outline of the disposition; the corners
/// of the window have the same center as the blocks that are in them. The block under the mouse is colored.
fn window_schema(ui: &mut egui::Ui, dark: bool, self_outline: &dyn Fn(bool) -> (f32, Color32)) {
    let d = disposition();
    let width = ui.available_width().min(340.0);
    let scale = width / 760.0;
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, 420.0 * scale), Sense::hover());
    let unit = |v: f32| v * scale;
    // the settings
    let dock_now = finder_shell::layout::resolve_for("dock", Some(dark));
    let gap = finder_shell::layout::block_gap().unwrap_or(dock_now.gap);
    let round = finder_shell::layout::block_round().or_else(|| finder_shell::sheet::layout_rounding("sidebar", dark)).unwrap_or(12.0);
    let dock_round = finder_shell::layout::dock_round().or_else(|| finder_shell::sheet::layout_rounding("dock", dark)).unwrap_or(12.0);
    let edge = if d == Disposition::Disjoint { gap } else { 0.0 };
    let window_radius = round + edge;
    let (g, h) = (edge, gap / 2.0);
    // the space around each block: top, right, bottom, left
    let margin = |b: Block| -> [f32; 4] {
        match d {
            Disposition::Disjoint => match b {
                Block::Side => [g, h, g, g],
                Block::Top => [g, g, h, h],
                Block::Dock => [h, h, h, h],
                Block::Right => [h, g, h, h],
                Block::Bottom => [h, g, g, h],
            },
            Disposition::Unified => match b {
                Block::Side | Block::Top | Block::Bottom => [0.0; 4],
                _ => [gap; 4],
            },
            Disposition::Split => match b {
                Block::Side => [0.0; 4],
                Block::Top => [0.0, 0.0, h, 0.0],
                Block::Dock => [h, h, h, gap],
                Block::Right => [h, gap, h, h],
                Block::Bottom => [h, 0.0, 0.0, 0.0],
            },
        }
    };
    let frame = |b: Block| d == Disposition::Unified && !b.is_dock();
    // the rows: the bars are 40 high, as the room around them
    let vert = |b: Block| margin(b)[0] + margin(b)[2];
    let (top_h, bottom_h) = (40.0 + vert(Block::Top), 40.0 + vert(Block::Bottom));
    let rows = [0.0, top_h, 420.0 - bottom_h, 420.0];
    let slot = |b: Block| -> Rect {
        let (c0, c1, r0, r1) = match b {
            Block::Side => (0, 1, 0, 3),
            Block::Top => (1, 3, 0, 1),
            Block::Dock => (1, 2, 1, 2),
            Block::Right => (2, 3, 1, 2),
            Block::Bottom => (1, 3, 2, 3),
        };
        // the columns: the sidebar and the right dock are 170 wide
        let xs = [0.0, 170.0, 760.0 - 170.0, 760.0];
        Rect::from_min_max(area.min + egui::vec2(unit(xs[c0]), unit(rows[r0])), area.min + egui::vec2(unit(xs[c1]), unit(rows[r1])))
    };
    let boxed = |b: Block| -> Rect {
        let m = margin(b);
        let s = slot(b);
        Rect::from_min_max(s.min + egui::vec2(unit(m[3]), unit(m[0])), s.max - egui::vec2(unit(m[1]), unit(m[2])))
    };
    let corners_of = |b: Block| -> [f32; 4] {
        // nw, ne, se, sw
        let base = match d {
            Disposition::Disjoint => if b.is_dock() { dock_round } else { round },
            Disposition::Unified => if frame(b) { 0.0 } else { dock_round },
            Disposition::Split => if b.is_dock() { dock_round } else { 0.0 },
        };
        let mut c = [base; 4];
        let at: &[usize] = match b {
            Block::Side => &[0, 3],
            Block::Top => &[1],
            Block::Bottom => &[2],
            _ => &[],
        };
        let m = margin(b);
        for &i in at {
            let dist = match i {
                0 => m[0].max(m[3]),
                1 => m[0].max(m[1]),
                2 => m[2].max(m[1]),
                _ => m[2].max(m[3]),
            };
            if dist < window_radius {
                c[i] = window_radius - dist;
            }
        }
        // the sidebar joins the bars in Split: square along that side
        if d == Disposition::Split && b == Block::Side {
            (c[1], c[2]) = (0.0, 0.0);
        }
        c
    };
    let radius = |c: [f32; 4]| CornerRadius { nw: unit(c[0]).round() as u8, ne: unit(c[1]).round() as u8, se: unit(c[2]).round() as u8, sw: unit(c[3]).round() as u8 };
    let color = |b: Block| finder_shell::layout::resolve_for(b.region(), Some(dark)).sheet_set(dark).unwrap_or(ui.visuals().panel_fill).to_opaque();
    let (inactive_width, inactive_color) = self_outline(false);
    let (active_width, active_color) = self_outline(true);
    let bar_line = finder_shell::layout::resolve_for("sidebar", Some(dark)).outline;
    let stroke_of = |b: Block| -> (f32, Color32) {
        // the central dock has the focus in the schema; the bars have their own outline
        let (w, c) = if b == Block::Dock {
            (active_width, active_color)
        } else if b.is_dock() {
            (inactive_width, inactive_color)
        } else {
            (bar_line.width, bar_line.color)
        };
        (unit(w).max(if w > 0.0 { 0.75 } else { 0.0 }), c)
    };

    // the window: the color behind the blocks (the frame in Unified)
    let shell = finder_shell::shell::effective(dark);
    let mut back = Color32::from_rgb(58, 90, 140);
    if let Some(tint) = shell.tint {
        back = Color32::from_rgb(
            (back.r() as f32 * (1.0 - tint.a() as f32 / 255.0) + tint.r() as f32 * tint.a() as f32 / 255.0) as u8,
            (back.g() as f32 * (1.0 - tint.a() as f32 / 255.0) + tint.g() as f32 * tint.a() as f32 / 255.0) as u8,
            (back.b() as f32 * (1.0 - tint.a() as f32 / 255.0) + tint.b() as f32 * tint.a() as f32 / 255.0) as u8,
        );
    }
    if d == Disposition::Unified {
        back = color(Block::Side);
    }
    ui.painter().rect_filled(area, CornerRadius::same(unit(window_radius).round().min(255.0) as u8), back);
    let hovered = ui.input(|i| i.pointer.hover_pos()).and_then(|pos| Block::ALL.into_iter().find(|b| slot(*b).contains(pos)));
    let highlight = Color32::from_rgba_unmultiplied(255, 196, 0, 110);
    for b in Block::ALL {
        let rect = boxed(b);
        let painter = ui.painter();
        let r = radius(corners_of(b));
        painter.rect_filled(rect, r, color(b));
        let (line_width, line_color) = stroke_of(b);
        if line_width > 0.0 && (d == Disposition::Disjoint || b.is_dock()) {
            painter.rect_stroke(rect, r, Stroke::new(line_width, line_color), StrokeKind::Inside);
        }
        if b.is_dock() {
            let tab = Rect::from_min_size(rect.min + egui::vec2(unit(12.0), 0.0), egui::vec2(unit(62.0), unit(22.0)));
            let tab_round = unit(dock_round).round().min(unit(11.0)) as u8;
            painter.rect_filled(tab, CornerRadius { nw: tab_round, ne: tab_round, se: 0, sw: 0 }, Color32::from_white_alpha(38));
        }
        painter.text(rect.center(), Align2::CENTER_CENTER, b.label(), FontId::proportional(10.5), Color32::WHITE);
        if hovered == Some(b) {
            painter.rect_filled(slot(b), 0.0, highlight.gamma_multiply(0.5));
            painter.rect_filled(rect, r, highlight);
        }
    }
}

impl FinderApp {
    /// The page Appearance: the simplified settings, the background of the window, the accent and the detailed settings
    pub(crate) fn appearance_page(&mut self, ui: &mut egui::Ui) {
        let dark = ui.visuals().dark_mode;
        let current = disposition();

        ui.label(RichText::new("RÉGLAGES SIMPLIFIÉS").small().strong());
        ui.add_space(8.0);

        // the theme: light, dark or the one of the system
        ui.label(RichText::new("THÈME").small().weak());
        ui.add_space(4.0);
        let before = self.theme;
        let choice = crate::glyphs::segmented(ui, "appearance-theme", 14.0, &[
            crate::glyphs::cell(crate::glyphs::SUN, self.theme == super::ThemeChoice::Light, "Clair"),
            crate::glyphs::cell(crate::glyphs::MOON, self.theme == super::ThemeChoice::Dark, "Sombre"),
            crate::glyphs::cell(crate::glyphs::THEME_SYSTEM, self.theme == super::ThemeChoice::System, "Thème du système"),
        ]);
        match choice.clicked {
            Some(0) => self.theme = super::ThemeChoice::Light,
            Some(1) => self.theme = super::ThemeChoice::Dark,
            Some(2) => self.theme = super::ThemeChoice::System,
            _ => {}
        }
        if before != self.theme {
            self.apply_theme(ui.ctx());
        }
        ui.add_space(8.0);
        self.settings_rows_by(ui, &["accent", "shell.window_shadow"]);
        ui.add_space(12.0);

        // the three icons
        ui.label(RichText::new("DISPOSITION").small().weak());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            for d in [Disposition::Unified, Disposition::Split, Disposition::Disjoint] {
                if disposition_icon(ui, d).clicked() && d != disposition() {
                    set_disposition(d);
                    self.apply_theme(ui.ctx());
                }
                ui.add_space(6.0);
            }
        });
        let current = if current == disposition() { current } else { disposition() };
        ui.add_space(4.0);
        ui.label(RichText::new(match current {
            Disposition::Unified => "Unifié : barre latérale = barre d'outils = barre d'état, une seule couleur pour ce cadre collé à la fenêtre ; les docks sont des blocs à l'intérieur.",
            Disposition::Split => "Découpé : la barre latérale d'un côté, une seule couleur pour tout le reste ; les blocs touchent la fenêtre, la barre latérale touche les barres.",
            Disposition::Disjoint => "Séparé : barre latérale, barres et docks sont des blocs séparés par le même espace.",
        }).small().weak());

        // the schema
        ui.add_space(10.0);
        let visuals = ui.visuals().clone();
        let outline = |active: bool| self.outline(&visuals, active);
        window_schema(ui, dark, &outline);

        // the colors depend on the disposition
        ui.add_space(12.0);
        ui.label(RichText::new("COULEURS").small().weak());
        ui.add_space(2.0);
        match current {
            Disposition::Split => self.settings_rows_by(ui, &["color.window", "color.split_side", "color.split_body"]),
            _ => self.settings_rows_by(ui, &["color.window", "color.bars", "color.docks"]),
        }

        ui.add_space(12.0);
        ui.label(RichText::new("ESPACEMENT, ARRONDI ET CONTOUR").small().weak());
        ui.label(RichText::new("un espacement pour tous les blocs, un contour pour les barres, un pour les docks, un pour le panneau qui a le focus ; un arrondi pour les barres (la fenêtre le suit), un pour les docks et leurs onglets").small().weak());
        ui.add_space(2.0);
        self.settings_rows_by(ui, &["block.gap", "block.round", "dock.round", "bars.line.width", "bars.line.color", "line.width", "line.color", "focus.width", "focus.color", "dock.tab_inactive_fill"]);

        ui.add_space(18.0);
        ui.label(RichText::new("FOND DE LA FENÊTRE").small().strong());
        ui.add_space(2.0);
        self.window_zone(ui);
    }

    /// The settings of the background of the window: its source (a material of the system, or a manual one: a picture
    /// and a veil), the effects, then the rounding, the shadow and the outline. The materials of another system are
    /// shown and cannot be chosen
    fn window_zone(&mut self, ui: &mut egui::Ui) {
        use finder_notes::property_set::Change;
        use finder_shell::shell::Background;
        let dark = ui.visuals().dark_mode;
        let background = finder_shell::shell::effective(dark).background;
        let wants_image = self.looks[dark as usize].image_wanted;
        let system = matches!(background, Background::Backdrop(_)) && !wants_image;
        let choose = |app: &mut Self, ui: &egui::Ui, value: &str| app.apply_appearance(ui, dark, Change::Choose { id: "shell.background".into(), ids: vec![value.to_owned()] });
        let os = if cfg!(target_os = "windows") { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "" };
        let materials: Vec<(&str, &str, &str)> = super::WINDOWS_BACKDROP_MODES
            .iter()
            .map(|(name, label)| (*name, *label, "windows"))
            .chain(super::MACOS_BACKDROP_MODES.iter().map(|(name, label)| (*name, *label, "macos")))
            .collect();

        ui.label(RichText::new("Source").small().weak());
        ui.horizontal(|ui| {
            if ui.add(egui::Button::selectable(system, "Système")).clicked() && !system {
                if let Some((name, _, _)) = materials.iter().find(|(_, _, of)| *of == os) {
                    choose(self, ui, name);
                }
            }
            if ui.add(egui::Button::selectable(!system, "Manuel")).clicked() && system {
                choose(self, ui, "image");
                // without a picture or a veil the window would show the desktop: a base color to start from
                if finder_shell::shell::effective(dark).tint.is_none_or(|c| c.a() == 0) {
                    let base = if dark { "#202124ff" } else { "#f2f2f4ff" };
                    self.apply_appearance(ui, dark, Change::Set { id: "shell.effect.tint".into(), value: base.into() });
                }
            }
        });
        ui.add_space(6.0);
        let effects: &[&str] = if system {
            ui.label(RichText::new("Matériau").small().weak());
            ui.horizontal_wrapped(|ui| {
                for (name, label, of) in &materials {
                    let usable = *of == os;
                    let on = matches!(&background, Background::Backdrop(current) if current == name);
                    let button = ui.add_enabled(usable, egui::Button::selectable(on, *label));
                    let button = if usable { button } else { button.on_disabled_hover_text(format!("Indisponible : nécessite {}", if *of == "windows" { "Windows" } else { "macOS" })) };
                    if button.clicked() && !on {
                        choose(self, ui, name);
                    }
                }
            });
            ui.add_space(6.0);
            &["shell.effect.opacity", "shell.effect.blur", "shell.effect.contrast", "shell.effect.saturation"]
        } else {
            &[
                "shell.image", "shell.pick", "shell.effect.opacity", "shell.effect.blur", "shell.effect.luminance",
                "shell.effect.contrast", "shell.effect.saturation",
            ]
        };
        self.settings_rows_by(ui, effects);
        ui.add_space(10.0);
        self.settings_rows_by(ui, &["window.round"]);
    }
}
