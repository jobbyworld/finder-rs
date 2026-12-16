//! The settings window: a window of the system of its own (a viewport of egui) that can be moved to another screen.
//! A page is a function of `FinderApp`; the sidebar lists the pages by theme and a search box filters them.
//! The rows come from `appearance_rows` (one registry): a page shows the rows that belong to it, the search the rows
//! of every page that match, each group in a card.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, RichText};

use super::FinderApp;

/// A window of the app asked for the settings; the first window (the one that owns the state) opens it
static OPEN_REQUEST: AtomicBool = AtomicBool::new(false);

/// The page the settings window is asked to show when it opens
static PAGE_REQUEST: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// Asks for the settings window (from an action or a shortcut of any window)
pub fn request_open(ctx: &egui::Context) {
    OPEN_REQUEST.store(true, Ordering::Relaxed);
    ctx.request_repaint();
}

/// Asks for the settings window at a page (an id of `GROUPS`)
pub fn request_page(ctx: &egui::Context, page: &str) {
    if let Some(page) = GROUPS.iter().flat_map(|(_, pages)| pages.iter()).find(|p| p.id == page) {
        if let Ok(mut wanted) = PAGE_REQUEST.lock() {
            *wanted = Some(page.id);
        }
    }
    request_open(ctx);
}

struct Page {
    id: &'static str,
    label: &'static str,
}

/// The pages by group, in the order of the sidebar
const GROUPS: &[(&str, &[Page])] = &[
    ("Général", &[
        Page { id: "general", label: "Général" },
        Page { id: "appearance", label: "Apparence" },
        Page { id: "fonts", label: "Polices" },
    ]),
    ("Contenu", &[
        Page { id: "files", label: "Fichiers et vue en icônes" },
        Page { id: "notes", label: "Notes" },
        Page { id: "properties", label: "Propriétés" },
        Page { id: "rules", label: "Règles d'indexation" },
        Page { id: "terminal", label: "Terminal" },
    ]),
    ("Avancé", &[
        Page { id: "sheet", label: "Feuille de style" },
        Page { id: "debug", label: "Débogage" },
    ]),
];

/// The name of a page, for the titles of the search results
pub(super) fn page_label(id: &str) -> &'static str {
    GROUPS.iter().flat_map(|(_, pages)| pages.iter()).find(|p| p.id == id).map_or("", |p| p.label)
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

/// The title of the settings window
const TITLE: &str = "Réglages";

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
            if let Some(page) = PAGE_REQUEST.lock().ok().and_then(|mut p| p.take()) {
                self.settings.page = page;
                self.settings.query.clear();
            }
            if self.settings.open {
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            }
            self.settings.open = true;
        }
        if !self.settings.open {
            return;
        }
        let builder = egui::ViewportBuilder::default()
            .with_title(TITLE)
            // the title bar is transparent: the content goes under it (the title and the buttons stay)
            .with_fullsize_content_view(true)
            .with_titlebar_shown(true)
            .with_title_shown(false)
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
        // an opaque background: the panel fill of a sheet over a material of the system can be clear, and the
        // window would show what is behind it (the fill of the windows, else the panel fill of egui for the theme)
        let fill = {
            let visuals = ui.visuals();
            let default = if visuals.dark_mode { egui::Visuals::dark() } else { egui::Visuals::light() }.panel_fill;
            [visuals.window_fill, visuals.panel_fill].into_iter().find(|c| c.a() == 255).unwrap_or(default)
        };
        ui.painter().rect_filled(ui.max_rect(), 0.0, fill);
        egui::Panel::left("settings-sidebar").exact_size(WIDTH_SIDEBAR).resizable(false).show(ui, |ui| {
            // room for the window buttons, which are over the content
            ui.add_space(if cfg!(target_os = "macos") { 30.0 } else { 6.0 });
            let search = egui::TextEdit::singleline(&mut state.query).hint_text("Rechercher un réglage").desired_width(f32::INFINITY);
            ui.add(search);
            ui.add_space(6.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (group, pages) in GROUPS {
                    ui.add_space(8.0);
                    ui.label(RichText::new(group.to_uppercase()).small().weak());
                    for page in *pages {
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
                let query = state.query.clone();
                ui.heading("Résultats");
                ui.add_space(4.0);
                egui::ScrollArea::vertical().id_salt("settings-results").auto_shrink([false, false]).show(ui, |ui| self.settings_rows(ui, "", &query));
            } else {
                self.settings_page(ui, state.page);
            }
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, id: &str) {
        let label = GROUPS.iter().flat_map(|(_, pages)| pages.iter()).find(|p| p.id == id).map_or("", |p| p.label);
        ui.add_space(if cfg!(target_os = "macos") { 12.0 } else { 0.0 });
        ui.heading(label);
        ui.add_space(8.0);
        // the properties and the rules: their list and their panel take the page, each with its own scroll
        match id {
            "properties" => return crate::metaui::manager_page(self, ui),
            "rules" => return crate::metaui::rules_page(self, ui),
            _ => {}
        }
        egui::ScrollArea::vertical().id_salt(("settings-page", id)).auto_shrink([false, false]).show(ui, |ui| {
            match id {
                "debug" => {
                    ui.label(RichText::new("Le journal se règle au lancement : --debug, --log FICHIER ou FINDER_DEBUG=1.").weak());
                }
                "appearance" => self.appearance_page(ui),
                "terminal" => {
                    self.settings_rows(ui, id, "");
                    #[cfg(feature = "terminal")]
                    self.terminal_profiles_page(ui);
                }
                _ => self.settings_rows(ui, id, ""),
            }
        });
    }
}
