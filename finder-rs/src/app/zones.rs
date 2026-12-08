//! The page Appearance of the settings window: the disposition of the window (three pictograms to click), under it
//! a diagram of its zones, and the settings of the zone that was clicked. The zones of a disposition share their
//! settings: in Unified the sidebar and the two bars are one zone, in Split the top bar, the content and the bottom
//! bar are one.

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind};
use finder_shell::layout::{disposition, set_disposition, Disposition};

use super::FinderApp;

/// A zone of the window that has settings of its own
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Zone {
    /// what is behind the boxes: the material of the system or a picture, the veil, the rounding, the shadow, the outline
    #[default]
    Window,
    /// Unified: the sidebar and the two bars
    Frame,
    Content,
    Side,
    /// Split: the top bar, the content and the bottom bar
    Body,
    Toolbar,
    Status,
}

impl Zone {
    fn label(self) -> &'static str {
        match self {
            Zone::Window => "Fond de fenêtre",
            Zone::Frame => "Cadre",
            Zone::Content => "Contenu",
            Zone::Side => "Barre latérale",
            Zone::Body => "Corps",
            Zone::Toolbar => "Barre d'outils",
            Zone::Status => "Barre d'état",
        }
    }

    /// What the zone is made of, for its title
    fn made_of(self) -> &'static str {
        match self {
            Zone::Window => "derrière toutes les zones",
            Zone::Frame => "barre latérale, barre d'outils et barre d'état",
            Zone::Body => "barre d'outils, contenu et barre d'état",
            _ => "",
        }
    }

    /// The rows (ids of `appearance_rows`) of the zone in a disposition
    fn rows(self, d: Disposition) -> &'static [&'static str] {
        match (self, d) {
            // drawn by `window_zone`
            (Zone::Window, _) => &[],
            (Zone::Frame, _) | (Zone::Side, Disposition::Split) => &["sheet.sidebar"],
            (Zone::Content, _) | (Zone::Body, _) => &["sheet.dock", "dock.round"],
            (Zone::Side, _) => &["sheet.sidebar", "box.round"],
            (Zone::Toolbar, _) => &["sheet.toolbar", "box.round"],
            (Zone::Status, _) => &["sheet.status", "box.round"],
        }
    }

    /// The region whose sheet is the color of the zone in the diagram
    fn region(self) -> &'static str {
        match self {
            Zone::Window => "",
            Zone::Frame | Zone::Side => "sidebar",
            Zone::Content | Zone::Body => "dock",
            Zone::Toolbar => "topbar",
            Zone::Status => "bottombar",
        }
    }
}

/// The zones of a disposition, the window first, then from the back to the front
fn zones_of(d: Disposition) -> &'static [Zone] {
    match d {
        Disposition::Unified => &[Zone::Window, Zone::Frame, Zone::Content],
        Disposition::Split => &[Zone::Window, Zone::Side, Zone::Body],
        Disposition::Disjoint => &[Zone::Window, Zone::Side, Zone::Toolbar, Zone::Content, Zone::Status],
    }
}

/// Where the zones are in a drawing of the window in `rect` (`bottom` is room kept under for the name of the
/// background), back to front
fn zone_rects(d: Disposition, rect: Rect, bottom: f32) -> Vec<(Zone, Rect)> {
    let m = (rect.width() * 0.035).max(3.0);
    let inner = Rect::from_min_max(rect.min + egui::vec2(m, m), rect.max - egui::vec2(m, m + bottom));
    let side_w = inner.width() * 0.28;
    let gap = m * 0.6;
    let (bar_top, bar_bottom) = (inner.height() * 0.15, inner.height() * 0.12);
    let at = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
    let (l, t, r, b) = (inner.left(), inner.top(), inner.right(), inner.bottom());
    let mut out = vec![(Zone::Window, rect)];
    match d {
        Disposition::Unified => {
            out.push((Zone::Frame, inner));
            out.push((Zone::Content, at(l + side_w, t + bar_top, r - gap, b - bar_bottom)));
        }
        Disposition::Split => {
            out.push((Zone::Side, at(l, t, l + side_w, b)));
            out.push((Zone::Body, at(l + side_w + gap, t, r, b)));
        }
        Disposition::Disjoint => {
            let x0 = l + side_w + gap;
            out.push((Zone::Side, at(l, t, l + side_w, b)));
            out.push((Zone::Toolbar, at(x0, t, r, t + bar_top)));
            out.push((Zone::Status, at(x0, b - bar_bottom, r, b)));
            out.push((Zone::Content, at(x0, t + bar_top + gap, r, b - bar_bottom - gap)));
        }
    }
    out
}

/// The name of a disposition and what it does
fn disposition_label(d: Disposition) -> (&'static str, &'static str) {
    match d {
        Disposition::Unified => ("Unifié", "Barre latérale et barres ensemble, contenu à part"),
        Disposition::Split => ("Découpé", "Barre latérale, puis le reste de l'application"),
        Disposition::Disjoint => ("Disjoint", "Barre latérale, barres et contenu séparés"),
    }
}

impl FinderApp {
    /// The page Appearance: the disposition, the diagram of its zones, the settings of the zone chosen, then the
    /// accent and the detailed settings
    pub(crate) fn appearance_page(&mut self, ui: &mut egui::Ui, zone: &mut Zone) {
        let dark = ui.visuals().dark_mode;
        let accent = ui.visuals().selection.bg_fill;
        let current = disposition();

        // the three pictograms
        ui.label(RichText::new("DISPOSITION").small().weak());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            for d in [Disposition::Unified, Disposition::Split, Disposition::Disjoint] {
                let (name, help) = disposition_label(d);
                ui.vertical(|ui| {
                    let (rect, response) = ui.allocate_exact_size(egui::vec2(84.0, 58.0), Sense::click());
                    let response = response.on_hover_text(help).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let on = d == current;
                    let painter = ui.painter();
                    painter.rect_filled(rect, 8.0, if on { accent.gamma_multiply(0.25) } else if response.hovered() { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().faint_bg_color });
                    painter.rect_stroke(rect, 8.0, if on { Stroke::new(2.0, accent) } else { ui.visuals().widgets.noninteractive.bg_stroke }, StrokeKind::Inside);
                    let weak = ui.visuals().text_color();
                    for (z, r) in zone_rects(d, rect.shrink(8.0), 0.0).into_iter().skip(1) {
                        let alpha = match z {
                            Zone::Content | Zone::Body => 0.55,
                            _ => 0.28,
                        };
                        painter.rect_filled(r, 2.0, weak.gamma_multiply(alpha));
                    }
                    ui.label(RichText::new(name).small().strong());
                    if response.clicked() && !on {
                        set_disposition(d);
                    }
                });
                ui.add_space(8.0);
            }
        });
        let current = disposition();
        if !zones_of(current).contains(zone) {
            *zone = Zone::Window;
        }

        // the diagram of the zones
        ui.add_space(10.0);
        ui.label(RichText::new("ZONES").small().weak());
        ui.add_space(4.0);
        let width = ui.available_width().min(460.0);
        let (area, _) = ui.allocate_exact_size(egui::vec2(width, width * 0.5), Sense::hover());
        let base = Color32::from_rgb(58, 90, 140);
        let shell = finder_shell::shell::effective(dark);
        let rects = zone_rects(current, area, 14.0);
        let mut clicked = None;
        for (i, (z, rect)) in rects.iter().enumerate() {
            let response = ui.interact(*rect, ui.scope_id().with(("zone", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                clicked = Some(*z);
            }
            let hovered = response.hovered();
            let fill = match z {
                Zone::Window => base,
                _ => finder_shell::layout::resolve_for(z.region(), Some(dark)).sheet_set(dark).unwrap_or(ui.visuals().panel_fill),
            };
            let radius = if *z == Zone::Window { 10.0 } else { 6.0 };
            let painter = ui.painter();
            painter.rect_filled(*rect, CornerRadius::same(radius as u8), fill);
            if *z == Zone::Window {
                if let Some(tint) = shell.tint {
                    painter.rect_filled(*rect, CornerRadius::same(10), tint);
                }
            }
            let stroke = if *z == *zone { Stroke::new(2.0, accent) } else if hovered { Stroke::new(1.5, accent.gamma_multiply(0.6)) } else { Stroke::new(1.0, Color32::from_white_alpha(40)) };
            painter.rect_stroke(*rect, CornerRadius::same(radius as u8), stroke, StrokeKind::Inside);
        }
        let painter = ui.painter();
        let text = Color32::WHITE;
        for (z, rect) in &rects {
            let (pos, align) = match z {
                // the name of the background is in the margin under the zones, those of the frame at its top left
                Zone::Window => (egui::pos2(rect.center().x, rect.bottom() - 8.0), Align2::CENTER_CENTER),
                Zone::Frame => (rect.left_top() + egui::vec2(8.0, 8.0), Align2::LEFT_CENTER),
                _ => (rect.center(), Align2::CENTER_CENTER),
            };
            painter.text(pos, align, z.label(), FontId::proportional(10.5), text);
        }
        if let Some(z) = clicked {
            *zone = z;
        }

        // the settings of the zone
        ui.add_space(12.0);
        let made_of = zone.made_of();
        ui.label(RichText::new(zone.label().to_uppercase()).small().weak());
        if !made_of.is_empty() {
            ui.label(RichText::new(made_of).small().weak());
        }
        ui.add_space(2.0);
        if *zone == Zone::Window {
            self.window_zone(ui);
        } else {
            self.settings_rows_by(ui, zone.rows(current));
        }

        ui.add_space(14.0);
        ui.label(RichText::new("GÉNÉRAL").small().weak());
        ui.add_space(2.0);
        self.settings_rows_by(ui, &["accent"]);

        ui.add_space(10.0);
        egui::CollapsingHeader::new("Tous les réglages d'apparence").id_salt("appearance-all").show(ui, |ui| {
            self.settings_rows(ui, "appearance", "");
        });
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
            &["shell.effect.tint", "shell.effect.opacity", "shell.effect.blur", "shell.effect.contrast", "shell.effect.saturation"]
        } else {
            &[
                "shell.image", "shell.pick", "shell.effect.tint", "shell.effect.opacity", "shell.effect.blur", "shell.effect.luminance",
                "shell.effect.contrast", "shell.effect.saturation",
            ]
        };
        self.settings_rows_by(ui, effects);
        ui.add_space(10.0);
        self.settings_rows_by(ui, &["window.round", "shell.window_shadow", "box.outline_shown", "box.outline_width", "box.outline_color"]);
    }
}
