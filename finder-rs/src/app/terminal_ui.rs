//! Methods of `FinderApp`: the terminals (the state is in `mod.rs`): open one from a profile, its pane, its tab, the
//! actions on the terminal in front, and the editor of the profiles in *Réglages › Terminal*.

use super::*;
use crate::dock::Spot;
#[cfg(feature = "terminal")]
use crate::terminal_profiles::{self, Place, Profile};

impl FinderApp {
    /// Opens a terminal of the profile `profile`: at `spot`, else at the place of the profile. Its tab is put in the
    /// dock at the next frame (`apply_dock_requests`), in front, with the keyboard.
    pub fn open_terminal(&mut self, profile: u64, spot: Option<Spot>) {
        let Some(profile) = self.terminal_profiles.iter().find(|p| p.id == profile).cloned() else { return };
        let folder = if profile.here { self.folder().to_path_buf() } else { home() };
        if let Some(id) = self.terminals.spawn(&profile, &folder, None) {
            self.dock_requests.push(DockRequest::Terminal(id, spot.unwrap_or_else(|| profile.place.into())));
        }
    }

    /// The first profile (the action *Ouvrir un terminal* run by its shortcut)
    #[cfg(feature = "terminal")]
    pub fn open_first_terminal(&mut self) {
        if let Some(id) = self.terminal_profiles.first().map(|p| p.id) {
            self.open_terminal(id, None);
        }
    }

    /// The tab of a terminal is closed: its program ends
    pub fn close_terminal(&mut self, id: u64) {
        self.terminals.close(id);
        if self.last_terminal == Some(id) {
            self.last_terminal = None;
        }
    }

    pub fn terminal_title(&self, id: u64) -> String {
        self.terminals.title(id)
    }

    /// The pane of a terminal of the dock
    pub fn terminal_pane(&mut self, ui: &mut egui::Ui, id: u64) {
        let (opacity, size) = (self.terminal_opacity, self.terminal_font_size);
        self.terminals.ui(id, ui, opacity, size);
    }

    /// The terminal the actions of the terminal act on: the one in front, else the last one that was, else the first
    #[cfg(feature = "terminal")]
    pub fn current_terminal(&self) -> Option<u64> {
        if let ActiveView::Terminal(n) = self.active_view {
            return Some(n);
        }
        self.last_terminal.filter(|n| self.terminals.get(*n).is_some()).or_else(|| self.terminals.list.keys().next().copied())
    }

    /// Terminal actions: the terminal follows the folder shown (toggle)
    #[cfg(feature = "terminal")]
    pub fn toggle_follow_terminal(&mut self) {
        if let Some(id) = self.current_terminal() {
            self.terminals.toggle_follow(id);
        }
    }

    /// Terminal actions: `cd` to the folder shown
    #[cfg(feature = "terminal")]
    pub fn terminal_cd_here(&mut self) {
        let folder = self.folder().to_path_buf();
        if let Some(id) = self.current_terminal() {
            self.terminals.cd_here(id, &folder);
        }
    }

    /// Terminal actions: its program again, in the folder it was in
    #[cfg(feature = "terminal")]
    pub fn restart_terminal(&mut self) {
        if let Some(id) = self.current_terminal() {
            self.terminals.restart(id, None);
        }
    }

    /// The tabs asked for (a terminal, a folder) are put in the dock; the new one is in front, with the focus
    pub(crate) fn apply_dock_requests(&mut self, tree: &mut egui_tiles::Tree<Pane>) {
        for request in std::mem::take(&mut self.dock_requests) {
            match request {
                DockRequest::Terminal(id, spot) => {
                    let tile = dock::place(tree, Pane::Terminal(id), spot);
                    self.focus_tile = Some(tile);
                    self.terminals.focus(id);
                }
                DockRequest::Folder(target, spot) => {
                    let id = self.park_new_tab(target);
                    match spot {
                        Some(spot) => {
                            dock::place(tree, Pane::Central(id), spot);
                        }
                        None => dock::add_central(tree, id, self.current_tab),
                    }
                    self.focus_tile = tree.tiles.find_pane(&Pane::Central(id));
                    self.focus_tab(id);
                    self.show_dock = true;
                }
            }
        }
    }

    /// The terminals whose tab is gone (the layout reset, a tab dropped) end
    pub(crate) fn drop_lost_terminals(&mut self, tree: &egui_tiles::Tree<Pane>) {
        let pending: Vec<u64> = self.dock_requests.iter().filter_map(|r| match r {
            DockRequest::Terminal(id, _) => Some(*id),
            _ => None,
        }).collect();
        self.terminals.retain(|id| pending.contains(&id) || tree.tiles.find_pane(&Pane::Terminal(id)).is_some());
    }

    /// What is in front, for the toolbar and the bottom bar: the tile that has the focus (the last clicked), else the
    /// folder of the active tab, else a terminal or the help shown
    pub(crate) fn compute_active_view(&mut self, folder_shown: bool) -> ActiveView {
        let folder = if self.viewer.is_some() { ActiveView::File } else { ActiveView::Folder };
        let Some(tree) = self.dock.as_ref() else { return folder };
        let pane_of = |tile: egui_tiles::TileId| match tree.tiles.get(tile) {
            Some(egui_tiles::Tile::Pane(p)) => Some(*p),
            _ => None,
        };
        let view = match self.focus_tile.and_then(pane_of) {
            Some(Pane::Terminal(n)) => ActiveView::Terminal(n),
            Some(Pane::Help) => ActiveView::Help,
            Some(Pane::Central(_)) => folder,
            _ if folder_shown => folder,
            _ => {
                let shown: Vec<Pane> = tree.active_tiles().into_iter().filter_map(pane_of).collect();
                if let Some(n) = shown.iter().find_map(|p| if let Pane::Terminal(n) = p { Some(*n) } else { None }) {
                    ActiveView::Terminal(n)
                } else if shown.contains(&Pane::Help) {
                    ActiveView::Help
                } else {
                    ActiveView::Empty
                }
            }
        };
        if let ActiveView::Terminal(n) = view {
            self.last_terminal = Some(n);
        }
        view
    }

    /// *Réglages › Terminal*: the profiles, each in a card (its name, its command and its arguments, whether it starts
    /// in the folder shown, the place of its tab), moved up and down, removed, added
    #[cfg(feature = "terminal")]
    pub(crate) fn terminal_profiles_page(&mut self, ui: &mut egui::Ui) {
        ui.add_space(14.0);
        ui.label(RichText::new("TERMINAUX").small().weak());
        ui.add_space(2.0);
        ui.weak("Les terminaux de l'action « Ouvrir un terminal » (⌘T ouvre le premier) et du + des barres d'onglets.");
        ui.add_space(6.0);
        enum Act {
            Up(usize),
            Down(usize),
            Remove(usize),
            Open(u64),
        }
        let mut act = None;
        let count = self.terminal_profiles.len();
        for (i, profile) in self.terminal_profiles.iter_mut().enumerate() {
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.add(glyphs::image(glyphs::by_name("terminal"), 16.0, ui.visuals().text_color()));
                        ui.label(RichText::new(if profile.name.trim().is_empty() { "Sans nom" } else { profile.name.as_str() }).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if glyphs::button(ui, glyphs::TRASH, 14.0, false, "Supprimer ce terminal").clicked() {
                                act = Some(Act::Remove(i));
                            }
                            if ui.add_enabled(i + 1 < count, egui::Button::new("↓")).on_hover_text("Descendre").clicked() {
                                act = Some(Act::Down(i));
                            }
                            if ui.add_enabled(i > 0, egui::Button::new("↑")).on_hover_text("Monter (le premier est celui de ⌘T)").clicked() {
                                act = Some(Act::Up(i));
                            }
                            if ui.button("Ouvrir").clicked() {
                                act = Some(Act::Open(profile.id));
                            }
                        });
                    });
                    ui.add_space(4.0);
                    egui::Grid::new(("terminal-profile", profile.id)).num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("Nom");
                        ui.add(egui::TextEdit::singleline(&mut profile.name).desired_width(f32::INFINITY));
                        ui.end_row();
                        ui.label("Commande");
                        ui.add(egui::TextEdit::singleline(&mut profile.command).hint_text("vide : le shell de l'utilisateur").desired_width(f32::INFINITY));
                        ui.end_row();
                        ui.label("Arguments");
                        ui.add(egui::TextEdit::singleline(&mut profile.args).hint_text("séparés par des espaces, \"entre guillemets\" pour un argument avec des espaces").desired_width(f32::INFINITY));
                        ui.end_row();
                        ui.label("Dossier");
                        ui.checkbox(&mut profile.here, "Démarrer dans le dossier courant (sinon le dossier personnel)");
                        ui.end_row();
                        ui.label("Position");
                        egui::ComboBox::from_id_salt(("terminal-place", profile.id)).selected_text(profile.place.label()).show_ui(ui, |ui| {
                            for place in Place::ALL {
                                ui.selectable_value(&mut profile.place, place, place.label());
                            }
                        });
                        ui.end_row();
                    });
                });
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            if ui.button("Ajouter un terminal").clicked() {
                let id = terminal_profiles::next_id(&self.terminal_profiles);
                self.terminal_profiles.push(Profile { id, name: format!("Terminal {id}"), ..Default::default() });
            }
            if ui.button("Rétablir Shell et Python").on_hover_text("Ajoute les terminaux de départ qui manquent").clicked() {
                for profile in terminal_profiles::defaults() {
                    if !self.terminal_profiles.iter().any(|p| p.id == profile.id) {
                        self.terminal_profiles.push(profile);
                    }
                }
            }
        });
        match act {
            Some(Act::Up(i)) => self.terminal_profiles.swap(i, i - 1),
            Some(Act::Down(i)) => self.terminal_profiles.swap(i, i + 1),
            Some(Act::Remove(i)) => {
                self.terminal_profiles.remove(i);
            }
            Some(Act::Open(id)) => {
                self.open_terminal(id, None);
                ui.ctx().request_repaint();
            }
            None => {}
        }
    }
}
