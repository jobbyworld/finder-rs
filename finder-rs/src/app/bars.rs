//! Methods of `FinderApp`: bars (the state is in `mod.rs`).

use super::*;

impl FinderApp {
    /// The toggle of the sidebar, just on the right of the window buttons
    pub(crate) fn sidebar_button(&mut self, ui: &mut egui::Ui) {
        let glyph = glyphs::by_name(if self.show_sidebar { "sidebar-open" } else { "sidebar-closed" });
        if glyphs::button(ui, glyph, 18.0, false, "Afficher / masquer la sidebar (⌘B)").clicked() {
            self.show_sidebar = !self.show_sidebar;
        }
    }

    /// The top band: the navigation and the name of the
    /// folder at the left, the free space moves the window, the view, the search, the terminal and
    /// the panes at the right (each group in a segmented control)
    pub(crate) fn toolbar(&mut self, ui: &mut egui::Ui) {
        // a terminal, the help or nothing in front: their own bar
        if !matches!(self.active_view, ActiveView::Folder | ActiveView::File) {
            return self.other_toolbar(ui, self.active_view);
        }
        let outer = ui.max_rect();
        let band = egui::Rect::from_min_size(outer.min, egui::vec2(outer.width(), TOP_H));
        let row = band.width();
        let search_width = (row - TOOLBAR_FIXED).min(SEARCH_WIDTH);
        let mut show_search = search_width >= SEARCH_MIN;
        // the views of the files are those of a folder: hidden while a file is in the viewer, where its modes take
        // their place
        let show_view = row >= TOOLBAR_FIXED - 120.0 && self.viewer.is_none();
        // what the right part takes, to keep the name of the folder out of it
        // the modes of a note, left of the views of the files (only while a markdown note is open)
        let note_mode = self.viewer.as_ref().and_then(Viewer::note_mode);
        // a base has the Vue and Source modes only
        let base_open = self.viewer.as_ref().is_some_and(Viewer::is_base);
        let modes_gap = crate::sheets::try_number("note_modes_gap", ui.visuals().dark_mode).unwrap_or(NOTE_MODES_GAP);
        let right_of = |search: bool| 3.0 * 34.0 + 20.0 + if note_mode.is_some() { (if base_open { 2.0 } else { 3.0 }) * 32.0 + modes_gap } else { 0.0 } + if search { search_width + 8.0 } else { 0.0 } + if show_view { 3.0 * 32.0 + 8.0 } else { 0.0 };
        let height = band.height();
        ui.spacing_mut().interact_size.y = glyphs::CONTROL_H;
        ui.allocate_ui_with_layout(egui::vec2(row, height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            // the room of the window buttons is kept by the shell when the sidebar is hidden
            if !self.show_sidebar {
                self.sidebar_button(ui);
                ui.add_space(6.0);
            }
            let parent = self.folder().parent();
            let reading = self.viewer.is_some();
            let nav = glyphs::segmented(ui, "nav", 16.0, &[
                glyphs::Cell { glyph: glyphs::CHEVRON_LEFT, on: false, enabled: self.history.can_back(), tip: "Précédent (⌘←)" },
                glyphs::Cell { glyph: glyphs::CHEVRON_RIGHT, on: false, enabled: self.history.can_forward(), tip: "Suivant (⌘→)" },
                if reading {
                    // ↑ keeps its meaning in the viewer: up one level, from the file to its folder (it closes the file)
                    glyphs::Cell { glyph: glyphs::CHEVRON_UP, on: false, enabled: true, tip: "Revenir au dossier (⌘↑, Échap)" }
                } else {
                    glyphs::Cell { glyph: glyphs::CHEVRON_UP, on: false, enabled: parent.is_some(), tip: "Dossier parent (⌘↑)" }
                },
            ]);
            match nav.clicked {
                Some(0) => self.back(),
                Some(1) => self.forward(),
                Some(2) => self.parent(),
                _ => {}
            }
            ui.add_space(8.0);
            let system = glyphs::segmented(ui, "system", 16.0, &[
                glyphs::Cell { glyph: glyphs::OPEN, on: false, enabled: self.system_target().is_some(), tip: "Ouvrir avec l'app système (fichier : app par défaut ; dossier : Finder, Explorer…)" },
            ]);
            if system.clicked.is_some() {
                self.open_in_system();
            }
            ui.add_space(8.0);
            // the search is hidden as soon as the whole combo of the folder no longer fits
            if show_search {
                let folder = self.viewer_path().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf());
                let name = folder.file_name().map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into_owned());
                let text = ui.painter().layout_no_wrap(name, egui::FontId::proportional(finder_style::scale::text::L), egui::Color32::WHITE).size().x;
                let natural = text + 6.0 + 16.0 + 6.0 + 6.0 + 12.0 + 6.0 + 8.0;
                if ui.available_width() - right_of(true) < natural {
                    show_search = false;
                }
            }
            let room = (ui.available_width() - right_of(show_search)).max(60.0);
            self.folder_name(ui, room);
            // the right part, from the edge: the terminal and the panes, the search, the view
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                // the theme and the settings: one button, its menu
                self.theme_control(ui);
                ui.add_space(8.0);
                self.panes_toggle(ui);
                ui.add_space(8.0);
                if show_search {
                    ui.add(egui::TextEdit::singleline(&mut self.search).id(egui::Id::unique("search-field")).hint_text("Rechercher").align(egui::Align2::LEFT_CENTER).desired_width(search_width));
                    ui.add_space(8.0);
                }
                if show_view {
                    let views = glyphs::segmented(ui, "view", 16.0, &[
                        glyphs::cell(glyphs::TREE, self.view == ViewMode::Tree, "Arbre (⌘1)"),
                        glyphs::cell(glyphs::LIST, self.view == ViewMode::List, "Liste (⌘2)"),
                        glyphs::cell(glyphs::GRID, self.view == ViewMode::Icons, "Icônes (⌘3)"),
                    ]);
                    match views.clicked {
                        Some(0) => self.view = ViewMode::Tree,
                        Some(1) => self.view = ViewMode::List,
                        Some(2) => self.view = ViewMode::Icons,
                        _ => {}
                    }
                    if note_mode.is_some() {
                        ui.add_space(modes_gap);
                    }
                }
                if let Some(current) = note_mode {
                    use crate::model::NoteMode;
                    // a `.vues`: Vue / Source; a note: Édition (WYSIWYG) / Source
                    let first = if base_open {
                        (glyphs::cell(glyphs::by_name("eye"), current == NoteMode::Render, "Vue"), NoteMode::Render)
                    } else {
                        (glyphs::cell(glyphs::by_name("pencil"), current == NoteMode::Edit, "Édition"), NoteMode::Edit)
                    };
                    let cells = vec![first.0, glyphs::cell(glyphs::by_name("code"), current == NoteMode::Source, "Source")];
                    let modes = glyphs::segmented(ui, "note-modes", 16.0, &cells);
                    // the click only asks: the viewer applies it at the start of its frame
                    let all = [first.1, NoteMode::Source];
                    let wanted = modes.clicked.map(|i| all[i]);
                    if let (Some(mode), Some(v)) = (wanted, self.viewer.as_mut()) {
                        v.requested = Some(mode);
                    }
                    // a note: the size of its text, beside the modes
                    if !base_open {
                        ui.add_space(modes_gap);
                        text_scale_menu(ui);
                    }
                }
            });
        });
    }

    /// The panel on the right (the tabs of the dock are in the menu of the theme): a click shows or hides it, its right
    /// click checks its sections
    pub(crate) fn panes_toggle(&mut self, ui: &mut egui::Ui) {
        let cells = [glyphs::cell(glyphs::by_name(if self.show_dock { "dock-open" } else { "dock-closed" }), false, "Afficher / masquer le panneau de droite (⌘J, clic droit : ses sections)")];
        let toggles = glyphs::segmented(ui, "panes", 18.0, &cells);
        if toggles.clicked.is_some() {
            self.show_dock = !self.show_dock;
        }
        egui::Popup::context_menu(&toggles.responses[0])
            .style(finder_style::style::menu_style())
            .show(|ui| {
                if ui.checkbox(&mut self.show_dock, "Afficher / Masquer").clicked() {
                    ui.close();
                }
                ui.separator();
                if let Some(tree) = self.dock.as_mut() {
                    dock::menu(tree, &mut self.side, ui);
                }
            });
    }

    /// The toolbar when a terminal, the help or nothing is in front: its icon, its name and what it is about at the
    /// left; at the right the theme, the panel and, for a terminal, its commands (follow the Finder, `cd` here, restart)
    fn other_toolbar(&mut self, ui: &mut egui::Ui, view: ActiveView) {
        let outer = ui.max_rect();
        let (row, height) = (outer.width(), TOP_H);
        ui.spacing_mut().interact_size.y = glyphs::CONTROL_H;
        let (glyph, title, detail) = match view {
            ActiveView::Terminal(n) => ("terminal", self.terminals.title(n), self.terminals.get(n).map(|i| i.folder.display().to_string()).unwrap_or_default()),
            ActiveView::Help => ("help", "Aide".to_owned(), crate::help::PAGES.get(self.help.page).map(|p| p.title.to_owned()).unwrap_or_default()),
            _ => ("panes", "Aucun onglet".to_owned(), "le + d'une barre d'onglets, ⌘⇧T ou ⌘T en ouvre un".to_owned()),
        };
        // the commands of a terminal at the right: follow the Finder, cd here, restart
        let terminal = match view {
            ActiveView::Terminal(n) if cfg!(feature = "terminal") => Some(n),
            _ => None,
        };
        let right = 3.0 * 34.0 + 20.0 + if terminal.is_some() { 3.0 * 32.0 + 16.0 } else { 0.0 };
        ui.allocate_ui_with_layout(egui::vec2(row, height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            if !self.show_sidebar {
                self.sidebar_button(ui);
                ui.add_space(6.0);
            }
            let room = (ui.available_width() - right).max(60.0);
            ui.allocate_ui_with_layout(egui::vec2(room, height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                ui.add(glyphs::image(glyphs::by_name(glyph), 16.0, ui.visuals().text_color()));
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(title).size(finder_style::scale::text::L).strong()).selectable(false));
                if !detail.is_empty() {
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(RichText::new(detail).weak()).truncate());
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                self.theme_control(ui);
                ui.add_space(8.0);
                self.panes_toggle(ui);
                #[cfg(feature = "terminal")]
                if let Some(n) = terminal {
                    ui.add_space(8.0);
                    let follow = self.terminals.get(n).is_some_and(|i| i.follow);
                    let cells = [
                        glyphs::cell(glyphs::by_name("link"), follow, "Suivre le dossier du Finder"),
                        glyphs::cell(glyphs::FOLDER_ENTER, false, "cd ici : aller au dossier affiché"),
                        glyphs::cell(glyphs::by_name("refresh"), false, "Redémarrer le terminal"),
                    ];
                    let commands = glyphs::segmented(ui, "terminal-commands", 16.0, &cells);
                    let folder = self.folder().to_path_buf();
                    match commands.clicked {
                        Some(0) => self.terminals.toggle_follow(n),
                        Some(1) => self.terminals.cd_here(n, &folder),
                        Some(2) => self.terminals.restart(n, None),
                        _ => {}
                    }
                }
            });
        });
    }

    /// The name of the folder with its icon, in a combo: a click opens the list of its parent folders
    pub(crate) fn folder_name(&mut self, ui: &mut egui::Ui, room: f32) {
        // the name of the folder, or of the file in the viewer
        let folder = self.viewer_path().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf());
        let options = ComboOptions { size: 15.0, max_width: Some(room), ..Default::default() };
        let out = combo(ui, &folder, &options);
        for (path, response) in out.hits {
            egui::Popup::context_menu(&response)
                .style(finder_style::style::menu_style())
                .show(|ui| self.path_menu(ui, &path));
        }
        if let Some(path) = out.clicked {
            self.go(PathBuf::from(path));
        }
    }

    /// The menu of a folder of the path bar or of the title
    pub(crate) fn path_menu(&mut self, ui: &mut egui::Ui, path: &str) {
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string());
        ui.label(RichText::new(name).strong());
        ui.separator();
        if ui.button("Ouvrir").clicked() {
            self.path_go(Path::new(path));
            ui.close();
        }
        if ui.button("Copier le chemin").clicked() {
            ui.ctx().copy_text(path.to_string());
            ui.close();
        }
    }

    /// The bottom band: the path at the left, the count at the right (the theme and the settings are in the toolbar)
    pub(crate) fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        let row = ui.max_rect();
        let height = BOTTOM_H;
        ui.spacing_mut().interact_size.y = glyphs::CONTROL_H;
        let right_width = 300.0_f32.min(row.width() * 0.5);
        ui.allocate_ui_with_layout(egui::vec2(row.width(), height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let left = egui::vec2((row.width() - right_width).max(60.0), height);
            ui.allocate_ui_with_layout(left, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                self.path_bar(ui);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                self.status_bar(ui);
            });
        });
    }

    /// The path of the file open in the viewer (the folder shown when none is), with the breadcrumb of finder-files: a click
    /// on a folder goes there (the viewer closes), a click on the last element types a path (Enter on a folder goes
    /// there, on a file opens it like a link does)
    pub(crate) fn path_bar(&mut self, ui: &mut egui::Ui) {
        match self.active_view {
            ActiveView::Folder | ActiveView::File => {}
            // the folder of the terminal: a click on a folder sends it there (`cd`)
            ActiveView::Terminal(n) => {
                let Some(folder) = self.terminals.get(n).map(|i| i.folder.clone()) else { return };
                let options = BreadcrumbOptions { max_width: ui.available_width().max(40.0), id: "finder-terminal-path".into(), ..Default::default() };
                let out = breadcrumb(ui, &folder, &options);
                #[cfg(feature = "terminal")]
                if let Some(path) = out.clicked {
                    let path = expand(Path::new(&path));
                    if path.is_dir() {
                        self.terminals.cd_here(n, &path);
                    }
                }
                #[cfg(not(feature = "terminal"))]
                let _ = out;
                return;
            }
            ActiveView::Help | ActiveView::Empty => return,
        }
        let here = path_bar_path(self.viewer_path(), &self.selected_paths(), self.folder(), |p| p.exists());
        if std::mem::take(&mut self.path_edit_request) {
            finder_files::path::begin_edit(ui, "finder-path", &here.to_string_lossy());
        }
        let options = BreadcrumbOptions { max_width: ui.available_width().max(40.0), id: "finder-path".into(), ..Default::default() };
        let out = breadcrumb(ui, &here, &options);
        self.path_editing = out.editing;
        for (path, response) in out.hits {
            egui::Popup::context_menu(&response)
                .style(finder_style::style::menu_style())
                .show(|ui| self.path_menu(ui, &path));
        }
        if let Some(path) = out.clicked {
            self.path_go(&expand(Path::new(&path)));
        }
    }

    /// What a click on a folder of the path bar or a path typed in it does: a folder is
    /// entered (the viewer closes), a file is shown in its folder, selected and opened in the viewer when it can be
    /// (history and guarded writes of `follow`)
    pub(crate) fn path_go(&mut self, path: &Path) {
        if path.is_dir() {
            self.go(path.to_path_buf());
        } else if path.exists() {
            self.follow(path);
        }
    }

    /// One row of the sidebar: the icon in the accent color (white when selected) and the name
    pub(crate) fn place_row(&self, ui: &mut egui::Ui, glyph: glyphs::Glyph, name: &str, on: bool) -> egui::Response {
        self.place_row_with(ui, glyph, name, on, egui::Sense::click())
    }

    pub(crate) fn place_row_with(&self, ui: &mut egui::Ui, glyph: glyphs::Glyph, name: &str, on: bool, sense: egui::Sense) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), sense);
        let accent = self.accent_color();
        if on {
            // the fill of the picked item: `select_fill` (the sheet, else the accent at 25 %), the text keeps its color
            ui.painter().rect_filled(rect, crate::sheets::number("item_rounding", ui.visuals().dark_mode), crate::sheets::select_fill(accent, ui.visuals().dark_mode));
        } else if response.hovered() {
            ui.painter().rect_filled(rect, crate::sheets::number("item_rounding", ui.visuals().dark_mode), crate::sheets::color("hover_fill", ui.visuals().dark_mode).unwrap_or_default());
        }
        glyphs::image(glyph, 16.0, accent).paint_at(ui, egui::Rect::from_center_size(egui::pos2(rect.left() + 16.0, rect.center().y), egui::vec2(16.0, 16.0)));
        let color = ui.visuals().text_color();
        ui.painter().text(egui::pos2(rect.left() + 32.0, rect.center().y), egui::Align2::LEFT_CENTER, name, egui::TextStyle::Body.resolve(ui.style()), color);
        response
    }

    /// The sidebar: a top band (the window buttons and the toggle), the favorites,
    /// the locations and the tags in a scroll area, a bottom band with the free space of the drive
    /// The top bar of the sidebar: the toggle, at the right (the shell keeps the room of the window buttons and
    /// moves the window by the free space)
    pub(crate) fn sidebar_top(&mut self, ui: &mut egui::Ui) {
        // open, the toggle is at the right of the sidebar; closed, it is next to the window buttons
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(6.0);
            self.sidebar_button(ui);
        });
    }

    /// The bottom bar of the sidebar: the free space of the disk
    pub(crate) fn sidebar_bottom(&mut self, ui: &mut egui::Ui) {
        let anchor = self.folder().ancestors().last().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("/"));
        if let Some(free) = free_space(&anchor) {
            ui.add_space(4.0);
            ui.add(glyphs::image(glyphs::DRIVE, 16.0, ui.visuals().text_color()));
            self.info_text(ui, format!("{:.0} Go libres", free as f64 / 1e9));
        }
    }

    /// The body of the sidebar: the favorites, the places and the tags
    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui) {
        // the panel takes the width it was given (or dragged to): without this it shrinks to its content
        ui.set_min_width(ui.available_width());
        let folder = self.folder().to_path_buf();
        ui.style_mut().spacing.scroll.fade.strength = 0.0; // no light band at the edge of the list
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let (open, header) = self.section(ui, "Favoris");
            if open {
                self.favorites_section(ui, header.top(), &folder);
            } else {
                self.fav_rect = None;
                self.fav_rows.clear();
            }
            ui.add_space(finder_widgets::section::look(ui.style()).gap);
            let drives: Vec<(String, PathBuf)> = if cfg!(windows) {
                ('A'..='Z').map(|c| (format!("{c}:"), PathBuf::from(format!("{c}:\\")))).filter(|(_, p)| is_dir_fast(p)).collect()
            } else {
                vec![(root_name(), PathBuf::from("/"))]
            };
            let mut open = !self.closed_sections.contains("Emplacements");
            finder_widgets::section::show(ui, &mut open, "Emplacements", |ui| {
                for (name, path) in drives {
                    if self.place_row(ui, glyphs::DRIVE, &name, folder == path).clicked() {
                        self.go(path);
                    }
                }
            });
            self.keep_section("Emplacements", open);
            let mut open = !self.closed_sections.contains("Étiquettes");
            finder_widgets::section::show(ui, &mut open, "Étiquettes", |ui| {
                let tags = self.tag_list();
                if tags.is_empty() {
                    ui.weak("Aucune étiquette");
                }
                self.tag_tree(ui, TagTreeMode::Filter, &tags);
            });
            self.keep_section("Étiquettes", open);
        });
    }

    /// A section of the sidebar whose content the caller draws after the title (the open state is `closed_sections`)
    pub(crate) fn section(&mut self, ui: &mut egui::Ui, title: &str) -> (bool, egui::Rect) {
        let mut open = !self.closed_sections.contains(title);
        let header = finder_widgets::section::header(ui, title, open);
        if header.clicked() {
            open = !open;
        }
        self.keep_section(title, open);
        (open, header.rect)
    }

    /// Whether the section called `title` is open
    pub(crate) fn section_open(&self, title: &str) -> bool {
        !self.closed_sections.contains(title)
    }

    pub(crate) fn keep_section(&mut self, title: &str, open: bool) {
        if open {
            self.closed_sections.remove(title);
        } else {
            self.closed_sections.insert(title.to_owned());
        }
    }

    /// The favorites (folders and files), kept in the database: a click opens it, a right click opens the menu (new window,
    /// new tab, remove), a drag reorders them, and a folder dropped on the section is added
    pub(crate) fn favorites_section(&mut self, ui: &mut egui::Ui, top: f32, folder: &Path) {
        enum Act {
            Open(PathBuf),
            Window(PathBuf),
            Tab(PathBuf),
            Remove(i64),
            Order(Vec<i64>),
        }
        let favorites: Vec<finder_store::tagstore::Favorite> = self
            .tags
            .as_ref()
            .map(|t| t.favorites())
            .unwrap_or_default()
            .into_iter()
            .filter(|f| exists_fast(Path::new(&f.path)))
            .collect();
        let mut rows = Vec::new();
        let mut act = None;
        for favorite in favorites.iter() {
            let path = PathBuf::from(&favorite.path);
            let response = self.place_row_with(ui, glyphs::by_name(&favorite.icon), &favorite.label, folder == path, egui::Sense::click_and_drag());
            rows.push(response.rect.center().y);
            if self.fav_drag == Some(favorite.id) {
                // the row being moved is faded
                ui.painter().rect_filled(response.rect, crate::sheets::number("item_rounding", ui.visuals().dark_mode), ui.visuals().panel_fill.gamma_multiply(0.6));
            }
            if response.clicked() {
                act = Some(Act::Open(path.clone()));
            }
            if response.drag_started() {
                self.fav_drag = Some(favorite.id);
            }
            egui::Popup::context_menu(&response)
                .style(finder_style::style::menu_style())
                .show(|ui| {
                    if ui.button("Ouvrir dans une nouvelle fenêtre").clicked() {
                        act = Some(Act::Window(path.clone()));
                        ui.close();
                    }
                    if ui.button("Ouvrir dans un nouvel onglet").clicked() {
                        act = Some(Act::Tab(path.clone()));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Retirer des favoris").clicked() {
                        act = Some(Act::Remove(favorite.id));
                        ui.close();
                    }
                });
        }
        let ids: Vec<i64> = favorites.iter().map(|f| f.id).collect();
        let bottom = ui.cursor().top();
        let area = ui.max_rect();
        self.fav_rect = Some(egui::Rect::from_min_max(egui::pos2(area.left(), top), egui::pos2(area.right(), bottom.max(top + 20.0))));
        // moving a favorite with the mouse: the place is under the pointer, the drop puts it there
        if let Some(moving) = self.fav_drag {
            let pointer = ui.ctx().pointer_latest_pos();
            if ui.ctx().input(|i| i.pointer.primary_down()) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                if let Some(p) = pointer {
                    self.fav_insert = Some(rows.iter().filter(|y| **y < p.y).count());
                    if let Some(favorite) = favorites.iter().find(|f| f.id == moving) {
                        // the name follows the pointer
                        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("fav-ghost"));
                        let painter = ui.ctx().layer_painter(layer);
                        painter.text(p + egui::vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, &favorite.label, egui::TextStyle::Body.resolve(ui.style()), ui.visuals().text_color());
                    }
                }
            } else {
                if let (Some(at), Some(from)) = (self.fav_insert, ids.iter().position(|i| *i == moving)) {
                    let mut order = ids.clone();
                    let id = order.remove(from);
                    order.insert(if at > from { at - 1 } else { at }.min(order.len()), id);
                    if order != ids {
                        act = Some(Act::Order(order));
                    }
                }
                self.fav_drag = None;
                self.fav_insert = None;
            }
        }
        // the line where the favorite goes
        if let Some(at) = self.fav_insert {
            if !rows.is_empty() {
                let y = if at == 0 {
                    rows[0] - 14.0
                } else if at >= rows.len() {
                    rows[rows.len() - 1] + 14.0
                } else {
                    (rows[at - 1] + rows[at]) / 2.0
                };
                ui.painter().line_segment([egui::pos2(area.left() + 6.0, y), egui::pos2(area.right() - 6.0, y)], egui::Stroke::new(2.0, self.accent_color()));
            }
        }
        self.fav_ids = ids;
        self.fav_rows = rows;
        match act {
            Some(Act::Open(path)) => self.open(&path),
            Some(Act::Window(path)) => self.new_window = Some(path),
            Some(Act::Tab(path)) => self.open_in_new_tab(path),
            Some(Act::Remove(id)) => {
                if let Some(store) = &mut self.tags {
                    store.remove_favorite(id);
                }
            }
            Some(Act::Order(order)) => {
                if let Some(store) = &mut self.tags {
                    store.set_favorite_order(&order);
                }
            }
            None => {}
        }
    }

    /// Folders and files dragged over the favorites are added there, at the place under the pointer; returns true
    /// when the files were for the favorites (the folder shown does not take them)
    pub(crate) fn favorites_drop(&mut self, ctx: &egui::Context, hovered: &[PathBuf], dropped: &[PathBuf]) -> bool {
        let pointer = finder_shell::native_dnd::native_pointer().or_else(|| ctx.pointer_latest_pos());
        let over = pointer.zip(self.fav_rect).filter(|(p, r)| r.contains(*p));
        let Some((pointer, _)) = over else {
            if self.fav_drag.is_none() {
                self.fav_insert = None;
            }
            return false;
        };
        if hovered.is_empty() && dropped.is_empty() {
            return false;
        }
        let at = self.fav_rows.iter().filter(|y| **y < pointer.y).count();
        if !hovered.is_empty() {
            self.fav_insert = Some(at);
        }
        if !dropped.is_empty() {
            self.fav_insert = None;
            let mut order = self.fav_ids.clone();
            let mut place = at.min(order.len());
            if let Some(store) = &mut self.tags {
                for folder in dropped.iter().filter(|p| p.exists()) {
                    if let Some(id) = store.add_favorite(folder) {
                        order.insert(place, id);
                        place += 1;
                    }
                }
                store.set_favorite_order(&order);
            }
        }
        true
    }

    pub(crate) fn info_text(&self, ui: &mut egui::Ui, text: impl Into<egui::RichText>) {
        ui.scope(|ui| {
            if let Some(size) = self.info_font_size {
                let body_size = egui::TextStyle::Body.resolve(ui.style()).size;
                finder_style::style::scale_text(ui, size / body_size);
            }
            ui.weak(text);
        });
    }

    pub(crate) fn status_bar(&self, ui: &mut egui::Ui) {
        // a terminal, the help, nothing: what it is, then the copies and the transfers, which are about the whole app
        let other = match self.active_view {
            ActiveView::Folder | ActiveView::File => None,
            ActiveView::Terminal(n) => Some(match self.terminals.get(n) {
                Some(i) => {
                    let follow = if i.follow { " — suit le dossier du Finder" } else { "" };
                    format!("{} — {} — {}{follow}", i.name, i.command, self.terminals.status(n))
                }
                None => "Terminal fermé".to_owned(),
            }),
            ActiveView::Help => Some(format!("Aide — {}", crate::help::PAGES.get(self.help.page).map_or("", |p| p.title))),
            ActiveView::Empty => Some("Aucun onglet ouvert".to_owned()),
        };
        if let Some(text) = other {
            self.info_text(ui, text);
            self.status_transfers(ui);
            return;
        }
        let folders = self.items.iter().filter(|e| e.is_dir).count();
        let files = self.items.len() - folders;
        // a file in the viewer: the bar speaks of it, not of the folder behind it
        let opened = self.viewer_path().and_then(|path| {
            let meta = std::fs::metadata(path).ok()?;
            let kind = finder_files::files::kind_of_path(path, meta.is_dir());
            Some(format!("{kind} — {}", model::human_size(meta.len())))
        });
        let mut text = if let Some(opened) = opened { opened } else { format!("{}, {}", model::count(folders, "dossier", "dossiers"), model::count(files, "fichier", "fichiers")) };
        if !self.selected.is_empty() {
            text += &format!(" — {}", model::count(self.selected.len(), "sélectionné", "sélectionnés"));
        }
        if let Some(error) = lock(&self.core).error() {
            text += &format!(" — surveillance indisponible : {error}");
        }
        self.info_text(ui, text);
        self.status_transfers(ui);
    }

    /// The files copied or cut, and the copies running
    fn status_transfers(&self, ui: &mut egui::Ui) {
        if let Some((paths, cut)) = &self.clipboard {
            self.info_text(ui, if *cut { model::count(paths.len(), "coupé", "coupés") } else { model::count(paths.len(), "copié", "copiés") });
        }
        if self.transfer.running() > 0 {
            self.info_text(ui, format!("{} en cours", self.transfer.running()));
            ui.add(egui::ProgressBar::new(self.transfer.progress() as f32).desired_width(100.0).animate(true));
        }
    }
}

/// One button and its menu: the size of the text of the notes (small, normal, large), kept between two runs
fn text_scale_menu(ui: &mut egui::Ui) {
    use finder_text::markdown::{set_text_scale, text_scale, TextScale};
    let current = text_scale();
    let button = glyphs::segmented(ui, "text-scale", 16.0, &[glyphs::cell(glyphs::by_name("text-size"), false, "Taille du texte des notes")]);
    egui::Popup::menu(&button.responses[0]).style(finder_style::style::menu_style()).show(|ui| {
        for scale in TextScale::ALL {
            if ui.add(egui::Button::selectable(scale == current, scale.label())).clicked() {
                set_text_scale(scale);
                ui.ctx().request_repaint();
                ui.close();
            }
        }
    });
}
