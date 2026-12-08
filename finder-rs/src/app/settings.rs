//! The settings window: a window of the system of its own (a viewport of egui) that can be moved to another screen.
//! A page is a function of `FinderApp`; the sidebar lists the pages by theme and a search box filters them.
//! Step 2: the rows of the former panel of the appearance and the settings of the icon view are spread over the pages.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, RichText};

use super::FinderApp;

/// A window of the app asked for the settings; the first window (the one that owns the state) opens it
static OPEN_REQUEST: AtomicBool = AtomicBool::new(false);

/// Asks for the settings window (from an action or a shortcut of any window)
pub fn request_open(ctx: &egui::Context) {
    OPEN_REQUEST.store(true, Ordering::Relaxed);
    ctx.request_repaint();
}

struct Page {
    id: &'static str,
    label: &'static str,
    /// the words the search finds besides the label
    keywords: &'static str,
}

/// The pages by group, in the order of the sidebar
const GROUPS: &[(&str, &[Page])] = &[
    ("Général", &[
        Page { id: "general", label: "Général", keywords: "onglets dossiers bleus fenêtre" },
        Page { id: "appearance", label: "Apparence", keywords: "thème clair sombre accent disposition arrondi fond teinte flou luminance transparence acrylic mica verre" },
        Page { id: "fonts", label: "Polices", keywords: "police taille texte couleur" },
    ]),
    ("Contenu", &[
        Page { id: "files", label: "Fichiers et vue en icônes", keywords: "icônes miniatures taille grouper filtrer type arbre liste" },
        Page { id: "notes", label: "Notes", keywords: "markdown titres numéroter sections colonne sommaire" },
        Page { id: "terminal", label: "Terminal", keywords: "terminal opacité police python" },
    ]),
    ("Avancé", &[
        Page { id: "sheet", label: "Feuille de style", keywords: "feuille style jetons enregistrer recharger" },
        Page { id: "debug", label: "Débogage", keywords: "debug journal log" },
    ]),
];

fn matches(page: &Page, query: &str) -> bool {
    let query = query.to_lowercase();
    page.label.to_lowercase().contains(&query) || page.keywords.to_lowercase().contains(&query)
}

/// The state of the window: open or not, the page shown, the search
pub struct Settings {
    pub open: bool,
    page: &'static str,
    query: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { open: false, page: "appearance", query: String::new() }
    }
}

const WIDTH_SIDEBAR: f32 = 220.0;

impl FinderApp {
    /// Opens the window when it was asked for, and draws it while it is open. Called by the first window only
    pub(crate) fn settings_window(&mut self, ctx: &egui::Context) {
        if self.secondary {
            return;
        }
        let id = egui::ViewportId::from_hash_of("finder-settings");
        // for the checks of the look (FINDER_APPEARANCE): the window opens by itself
        let by_env = std::env::var_os("FINDER_APPEARANCE").is_some() && ctx.cumulative_frame_nr() == 20;
        if OPEN_REQUEST.swap(false, Ordering::Relaxed) || by_env {
            if self.settings.open {
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            }
            self.settings.open = true;
        }
        if !self.settings.open {
            return;
        }
        let builder = egui::ViewportBuilder::default()
            .with_title("Réglages")
            .with_inner_size([900.0, 620.0])
            .with_min_inner_size([620.0, 400.0]);
        let mut state = std::mem::take(&mut self.settings);
        ctx.show_viewport_immediate(id, builder, |ui, _class| {
            self.settings_ui(ui, &mut state);
            if ui.ctx().input(|i| i.viewport().close_requested()) {
                state.open = false;
            }
        });
        self.settings = state;
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui, state: &mut Settings) {
        let searching = !state.query.trim().is_empty();
        egui::Panel::left("settings-sidebar").exact_size(WIDTH_SIDEBAR).resizable(false).show(ui, |ui| {
            ui.add_space(6.0);
            let search = egui::TextEdit::singleline(&mut state.query).hint_text("Rechercher un réglage").desired_width(f32::INFINITY);
            ui.add(search);
            ui.add_space(6.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (group, pages) in GROUPS {
                    let shown: Vec<&Page> = pages.iter().filter(|p| !searching || matches(p, state.query.trim())).collect();
                    if shown.is_empty() {
                        continue;
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new(group.to_uppercase()).small().weak());
                    for page in shown {
                        let on = !searching && state.page == page.id;
                        if ui.add_sized([ui.available_width(), 24.0], egui::Button::selectable(on, page.label)).clicked() {
                            state.page = page.id;
                            state.query.clear();
                        }
                    }
                }
            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            if searching {
                self.settings_results(ui, state);
            } else {
                self.settings_page(ui, state.page);
            }
        });
    }

    /// The pages that match the search (until the settings have their own entries, a page is the result)
    fn settings_results(&mut self, ui: &mut egui::Ui, state: &mut Settings) {
        let query = state.query.trim().to_owned();
        let found: Vec<&Page> = GROUPS.iter().flat_map(|(_, pages)| pages.iter()).filter(|p| matches(p, &query)).collect();
        ui.heading(format!("{} résultat(s) pour « {query} »", found.len()));
        ui.add_space(8.0);
        for page in found {
            if ui.link(page.label).clicked() {
                state.page = page.id;
                state.query.clear();
            }
        }
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, id: &str) {
        let label = GROUPS.iter().flat_map(|(_, pages)| pages.iter()).find(|p| p.id == id).map_or("", |p| p.label);
        ui.heading(label);
        ui.add_space(8.0);
        egui::ScrollArea::vertical().id_salt(("settings-page", id)).auto_shrink([false, false]).show(ui, |ui| {
            match id {
                "debug" => {
                    ui.label(RichText::new("Le journal se règle au lancement : --debug, --log FICHIER ou FINDER_DEBUG=1.").weak());
                }
                _ => self.settings_rows(ui, id),
            }
            if id == "files" {
                self.icon_view_settings(ui);
            }
        });
    }

    /// The settings of the icon view (they were in a popup of the bottom band): what is drawn in place of the icons
    /// (the icon of the system, or the thumbnail of a picture, an SVG or a PDF), the kinds shown (several can be
    /// checked) and the grouping. The size of the icons is a row of the page. The `.vues` that show icons follow the
    /// choice of the thumbnails
    fn icon_view_settings(&mut self, ui: &mut egui::Ui) {
        ui.add_space(12.0);
        ui.label(RichText::new("Vue en icônes").strong());
        ui.add_space(4.0);
        ui.label(RichText::new("Afficher").small().weak());
        if ui.radio(!self.icon_thumbnails, "Les icônes").clicked() {
            self.icon_thumbnails = false;
        }
        if ui.radio(self.icon_thumbnails, "Les miniatures (images, SVG, PDF)").clicked() {
            self.icon_thumbnails = true;
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Filtrer par type").small().weak());
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(self.icon_filter.is_empty(), "Tout").clicked() {
                self.icon_filter.clear();
            }
            for (kind, _, label) in finder_files::kinds::KINDS {
                let on = self.icon_filter.contains(&kind);
                if ui.selectable_label(on, label).clicked() {
                    if on {
                        self.icon_filter.retain(|k| *k != kind);
                    } else {
                        self.icon_filter.push(kind);
                    }
                }
            }
        });
        ui.add_space(6.0);
        ui.label(RichText::new("Grouper par").small().weak());
        for (group, label) in [(finder_files::kinds::GroupBy::None, "Aucun"), (finder_files::kinds::GroupBy::Kind, "Type"), (finder_files::kinds::GroupBy::Modified, "Date de modification")] {
            if ui.radio(self.icon_group == group, label).clicked() {
                self.icon_group = group;
            }
        }
    }
}
