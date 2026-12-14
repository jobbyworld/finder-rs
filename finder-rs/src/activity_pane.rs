//! The Activités pane: the indexing running, the paths pinned (kept between two runs; a network drive that is not
//! there says so), the folders the views watch, and the journal. A line opens what it shows: a folder here, a file
//! the viewer reads in the viewer.

use std::path::{Path, PathBuf};

use eframe::egui::{self, text::LayoutJob, Align, Color32, FontId, Layout, RichText, Sense, TextFormat, TextStyle};
use finder_files::pins::Presence;
use finder_files::watcher::Origin;

use crate::activity::{Entry, Filter, Kind};
use crate::app::FinderApp;
use crate::glyphs;

/// The lines of the journal drawn at most (the filter and the text find the older ones)
const SHOWN: usize = 300;

/// A path as the person reads it: without the `\\?\` prefix of Windows, the home folder as `~`
pub fn shown_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else {
        text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
    };
    match std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        Ok(home) if !home.is_empty() && text.starts_with(&home) => text.replacen(&home, "~", 1),
        _ => text,
    }
}

/// The name of a path and the folder that holds it (a drive or a share: itself, no folder)
fn name_and_parent(path: &Path) -> (String, String) {
    match path.file_name() {
        Some(name) => (name.to_string_lossy().into_owned(), path.parent().map(shown_path).unwrap_or_default()),
        None => (shown_path(path), String::new()),
    }
}

/// The colors of the pane, from the theme and the sheet
struct Look {
    weak: Color32,
    strong: Color32,
    text: Color32,
    accent: Color32,
    warn: Color32,
    danger: Color32,
    hover: Color32,
    rounding: f32,
    icon: f32,
}

impl Look {
    fn of(ui: &egui::Ui) -> Look {
        let v = ui.visuals();
        let dark = v.dark_mode;
        Look {
            weak: v.weak_text_color(),
            strong: v.strong_text_color(),
            text: v.text_color(),
            accent: v.hyperlink_color,
            warn: v.warn_fg_color,
            danger: crate::sheets::color("danger", dark).unwrap_or(v.error_fg_color),
            hover: crate::sheets::color("hover_fill", dark).unwrap_or(v.widgets.hovered.weak_bg_fill),
            rounding: crate::sheets::number("item_rounding", dark),
            icon: ui.text_style_height(&TextStyle::Body),
        }
    }

    fn of_kind(&self, kind: Kind) -> Color32 {
        match kind {
            Kind::Created | Kind::Renamed => self.accent,
            Kind::Removed | Kind::Error => self.danger,
            Kind::Warning => self.warn,
            _ => self.weak,
        }
    }
}

/// A line that fills the width: lit under the pointer, clicked anywhere but on its buttons. `trailing` draws the
/// buttons from the right, `body` the rest from the left
fn row(ui: &mut egui::Ui, look: &Look, id: egui::Id, enabled: bool, trailing: impl FnOnce(&mut egui::Ui), body: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let height = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), if enabled { Sense::click() } else { Sense::hover() });
    let response = ui.interact(rect, id, response.sense);
    if enabled && ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(rect, look.rounding, look.hover);
    }
    let inner = rect.shrink2(egui::vec2(ui.spacing().item_spacing.x * 0.5, 0.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    trailing(&mut child);
    child.with_layout(Layout::left_to_right(Align::Center), body);
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// The name in the color of the text and its folder in grey, cut at the width left
fn name_label(ui: &mut egui::Ui, look: &Look, name: &str, parent: &str, strong: bool) {
    let font: FontId = TextStyle::Body.resolve(ui.style());
    let small = TextStyle::Small.resolve(ui.style());
    let mut job = LayoutJob::default();
    job.append(name, 0.0, TextFormat::simple(font, if strong { look.strong } else { look.text }));
    if !parent.is_empty() {
        job.append(parent, ui.spacing().item_spacing.x, TextFormat::simple(small, look.weak));
    }
    ui.add(egui::Label::new(job).truncate().selectable(false));
}

/// A button of an icon without frame: `tint`, the color of the text under the pointer
fn icon_button(ui: &mut egui::Ui, look: &Look, glyph: glyphs::Glyph, tint: Color32, tip: &str, on: Option<bool>) -> bool {
    let id = ui.next_auto_id();
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let image = glyphs::image(glyph, look.icon, if hovered { look.strong } else { tint });
    let response = ui.add(egui::Button::image(image).frame(false));
    let response = match on {
        Some(on) => finder_widgets::a11y::toggle(response, tip, on),
        None => finder_widgets::a11y::tip(response, tip),
    };
    response.clicked()
}

/// A title of a part of the pane, with its count
fn heading(ui: &mut egui::Ui, look: &Look, title: &str, count: Option<usize>) {
    ui.add_space(ui.spacing().item_spacing.y);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong().color(look.strong));
        if let Some(n) = count {
            ui.label(RichText::new(n.to_string()).small().color(look.weak));
        }
    });
}

pub fn pane(app: &mut FinderApp, ui: &mut egui::Ui) {
    let look = Look::of(ui);
    indexing(app, ui, &look);
    watched(app, ui, &look);
    journal(app, ui, &look);
}

/// An indexing running: the share of the folders read (an estimate: the walk learns of its sub-folders as it goes),
/// the entries recorded and the folder being read
fn indexing(app: &mut FinderApp, ui: &mut egui::Ui, look: &Look) {
    let mut cancel = false;
    if let Some((folder, progress)) = app.index_progress() {
        use std::sync::atomic::Ordering::Relaxed;
        let (done, known) = (progress.folders_done.load(Relaxed), progress.folders_known.load(Relaxed));
        let fraction = progress.fraction();
        let dark = ui.visuals().dark_mode;
        let frame = egui::Frame::NONE
            .fill(crate::sheets::color("card_fill", dark).unwrap_or(ui.visuals().faint_bg_color))
            .corner_radius(crate::sheets::number("card_rounding", dark))
            .inner_margin(egui::Margin::same(crate::sheets::number("pane_margin", dark) as i8));
        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(glyphs::image(glyphs::by_name("search"), look.icon, look.accent));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    cancel = icon_button(ui, look, glyphs::CLOSE, look.weak, "Annuler l'indexation", None);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let (name, parent) = name_and_parent(folder);
                        name_label(ui, look, &format!("Indexation de {name}"), &parent, true);
                    });
                });
            });
            ui.add(egui::ProgressBar::new(fraction).text(format!("{:.0} %", fraction * 100.0)).animate(true));
            ui.label(RichText::new(format!("{done} / {known} dossiers · {} éléments", progress.entries.load(Relaxed))).small().color(look.weak));
            let current = progress.current.lock().unwrap_or_else(|e| e.into_inner()).clone();
            ui.add(egui::Label::new(RichText::new(shown_path(Path::new(&current))).monospace().small().color(look.weak)).truncate());
        });
    }
    if cancel {
        app.cancel_indexing();
    }
}

/// What a click on a line of the watched paths asks
enum Ask {
    Open(PathBuf),
    Pin(PathBuf),
    Unpin(PathBuf),
    Remove(PathBuf),
    Recursive(PathBuf, bool),
    Retry(PathBuf),
}

/// The paths pinned (always shown), then the folders the views watch (folded)
fn watched(app: &mut FinderApp, ui: &mut egui::Ui, look: &Look) {
    let mut ask: Option<Ask> = None;
    let watched = app.watched_folders();
    heading(ui, look, "Épinglés", Some(app.pins.list.len()));
    for pin in &app.pins.list {
        let id = ui.make_persistent_id(("activity-pin", &pin.path));
        let there = pin.presence == Presence::Present;
        let response = row(
            ui,
            look,
            id,
            there,
            |ui| {
                if icon_button(ui, look, glyphs::CLOSE, look.weak, "Ne plus surveiller", None) {
                    ask = Some(Ask::Remove(pin.path.clone()));
                }
                if icon_button(ui, look, glyphs::PIN, look.accent, "Désépingler (reste surveillé tant qu'une vue l'affiche)", Some(true)) {
                    ask = Some(Ask::Unpin(pin.path.clone()));
                }
                let (tint, tip) = if pin.recursive {
                    (look.accent, "Sous-dossiers surveillés : ne plus les surveiller")
                } else {
                    (look.weak, "Surveiller aussi les sous-dossiers")
                };
                if icon_button(ui, look, glyphs::TREE, tint, tip, Some(pin.recursive)) {
                    ask = Some(Ask::Recursive(pin.path.clone(), !pin.recursive));
                }
                match pin.presence {
                    Presence::Checking => {
                        ui.add(egui::Spinner::new().size(look.icon * 0.8));
                    }
                    Presence::Missing => {
                        if ui.add(egui::Button::new(RichText::new("Réessayer").small()).small()).clicked() {
                            ask = Some(Ask::Retry(pin.path.clone()));
                        }
                    }
                    Presence::Present => {}
                }
            },
            |ui| {
                let (glyph, tint) = match pin.presence {
                    Presence::Missing => (glyphs::by_name("alert"), look.warn),
                    _ if pin.network => (glyphs::DRIVE, look.weak),
                    _ => (glyphs::by_name("folder"), look.weak),
                };
                ui.add(glyphs::image(glyph, look.icon, tint));
                let (name, parent) = name_and_parent(&pin.path);
                let parent = if pin.recursive { format!("{parent} · et ses sous-dossiers") } else { parent };
                name_label(ui, look, &name, &parent, there);
            },
        );
        let tip = match pin.presence {
            Presence::Missing if pin.network => "Lecteur réseau absent : le suivi ne peut pas être effectué",
            Presence::Missing => "Introuvable : le suivi ne peut pas être effectué",
            Presence::Checking => "Vérification en cours…",
            Presence::Present => "",
        };
        let path = shown_path(&pin.path);
        let response = response.on_hover_text(if tip.is_empty() { path } else { format!("{path}\n{tip}") });
        if response.clicked() {
            ask = Some(Ask::Open(pin.path.clone()));
        }
        if pin.presence == Presence::Missing {
            ui.label(RichText::new(tip).small().color(look.warn));
        }
    }
    if app.pins.list.is_empty() {
        ui.label(RichText::new("Aucun élément épinglé : l'épingle d'un dossier surveillé, ou l'action « Épingler la surveillance », le garde surveillé même quand aucune vue ne l'affiche.").small().color(look.weak));
    }
    // the folders the views show: watched while shown (the ones of the app, a file of the viewer, are left out)
    let shown: Vec<&PathBuf> = watched.iter().filter(|(p, o)| *o == Origin::View && !app.pins.contains(p)).map(|(p, _)| p).collect();
    ui.add_space(ui.spacing().item_spacing.y);
    egui::CollapsingHeader::new(RichText::new(format!("Surveillés par les vues ({})", shown.len())).color(look.strong))
        .id_salt("watched-by-views")
        .default_open(false)
        .show(ui, |ui| {
            for path in &shown {
                let id = ui.make_persistent_id(("activity-watched", path));
                let response = row(
                    ui,
                    look,
                    id,
                    true,
                    |ui| {
                        if icon_button(ui, look, glyphs::PIN, look.weak, "Épingler : surveillé même quand aucune vue ne l'affiche", Some(false)) {
                            ask = Some(Ask::Pin(path.to_path_buf()));
                        }
                    },
                    |ui| {
                        ui.add(glyphs::image(glyphs::by_name("folder"), look.icon, look.weak));
                        let (name, parent) = name_and_parent(path);
                        name_label(ui, look, &name, &parent, false);
                    },
                );
                if response.on_hover_text(shown_path(path)).clicked() {
                    ask = Some(Ask::Open(path.to_path_buf()));
                }
            }
            if shown.is_empty() {
                ui.label(RichText::new("Aucun dossier").small().color(look.weak));
            }
        });
    match ask {
        Some(Ask::Open(path)) => app.open_from_activity(&path),
        Some(Ask::Pin(path)) => app.pin_path(&path),
        Some(Ask::Unpin(path)) => app.unpin_path(&path, false),
        Some(Ask::Remove(path)) => app.unpin_path(&path, true),
        Some(Ask::Recursive(path, on)) => app.set_pin_recursive(&path, on),
        Some(Ask::Retry(path)) => app.pins.retry(&path),
        None => {}
    }
}

/// The text of a line of the journal: what changed, and where
fn entry_text(entry: &Entry) -> (String, String) {
    match entry.paths.as_slice() {
        [from, to] if entry.kind == Kind::Renamed => {
            let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| shown_path(p));
            (format!("{} → {}", name(from), name(to)), to.parent().map(shown_path).unwrap_or_default())
        }
        [path, ..] if entry.text.is_empty() => name_and_parent(path),
        [path, ..] => {
            let (name, parent) = name_and_parent(path);
            (entry.text.clone(), if parent.is_empty() { name } else { format!("{parent}{}{name}", std::path::MAIN_SEPARATOR) })
        }
        [] => (entry.text.clone(), String::new()),
    }
}

/// The journal: a head (the filters, a text, the trash) and the entries, newest first, under the title of their day
fn journal(app: &mut FinderApp, ui: &mut egui::Ui, look: &Look) {
    ui.add_space(ui.spacing().item_spacing.y);
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Journal").strong().color(look.strong));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, look, glyphs::TRASH, look.weak, "Vider le journal", None) {
                app.activity.clear();
            }
        });
    });
    ui.horizontal_wrapped(|ui| {
        for filter in Filter::ALL {
            ui.selectable_value(&mut app.activity.filter, filter, RichText::new(filter.label()).small());
        }
    });
    ui.add(egui::TextEdit::singleline(&mut app.activity.query).hint_text("Filtrer le journal").desired_width(f32::INFINITY));
    ui.add_space(ui.spacing().item_spacing.y);
    let today = chrono::Local::now().date_naive();
    let mut day = None;
    let mut open: Option<PathBuf> = None;
    let mut any = false;
    for (n, entry) in app.activity.shown().take(SHOWN).enumerate() {
        any = true;
        let date = entry.time.date_naive();
        if day != Some(date) {
            day = Some(date);
            ui.label(RichText::new(finder_widgets::human_date::human_day(date, today)).small().strong().color(look.weak));
        }
        // a line opens what it shows (a file removed: nothing; a path gone since: nothing either, seen on the click, the
        // disk is not asked at each frame)
        let target = match entry.kind {
            Kind::Removed | Kind::Error => None,
            _ => entry.paths.last(),
        };
        let (main, place) = entry_text(entry);
        let response = row(
            ui,
            look,
            ui.make_persistent_id(("activity-entry", n)),
            target.is_some(),
            |ui| {
                if entry.count > 1 {
                    ui.label(RichText::new(format!("×{}", entry.count)).small().color(look.weak));
                }
            },
            |ui| {
                ui.label(RichText::new(entry.time.format("%H:%M:%S").to_string()).monospace().small().color(look.weak));
                ui.add(glyphs::image(glyphs::by_name(entry.kind.icon()), look.icon * 0.85, look.of_kind(entry.kind)));
                name_label(ui, look, &main, &place, entry.kind.is_problem());
            },
        );
        let tip = format!("{} · {}{}", entry.kind.label(), entry.time.format("%d/%m %H:%M:%S"), entry.paths.iter().map(|p| format!("\n{}", shown_path(p))).collect::<String>());
        if response.on_hover_text(tip).clicked() {
            open = target.cloned();
        }
    }
    if !any {
        let text = if app.activity.is_empty() { "Aucun changement vu pour l'instant" } else { "Rien ne correspond au filtre" };
        ui.label(RichText::new(text).small().color(look.weak));
    }
    if let Some(path) = open {
        app.open_from_activity(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paths_are_shown_as_the_person_reads_them() {
        assert_eq!(shown_path(Path::new(r"\\?\UNC\nas\docs")), r"\\nas\docs");
        assert!(!shown_path(Path::new(r"\\?\Z:\Projets")).starts_with(r"\\?\"));
        let (name, parent) = name_and_parent(Path::new("/srv/docs/rapport.pdf"));
        assert_eq!(name, "rapport.pdf");
        assert!(parent.ends_with("docs"));
    }

    #[test]
    fn a_rename_says_both_names() {
        let entry = Entry { time: chrono::Local::now(), kind: Kind::Renamed, paths: vec![PathBuf::from("/d/a.md"), PathBuf::from("/d/b.md")], text: String::new(), count: 1 };
        assert_eq!(entry_text(&entry).0, "a.md → b.md");
    }
}
