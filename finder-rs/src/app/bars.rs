//! Methods of `FinderApp`: bars (the state is in `mod.rs`).

use super::*;

/// The room of the button of the settings of the icon view in the bottom band
const ICON_CONTROLS_W: f32 = 40.0;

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
        let outer = ui.max_rect();
        let band = egui::Rect::from_min_size(outer.min, egui::vec2(outer.width(), TOP_H));
        let row = band.width();
        let search_width = (row - TOOLBAR_FIXED).min(SEARCH_WIDTH);
        let mut show_search = search_width >= SEARCH_MIN;
        let show_view = row >= TOOLBAR_FIXED - 120.0;
        // what the right part takes, to keep the name of the folder out of it
        // the modes of a note, left of the views of the files (only while a markdown note is open)
        let note_mode = self.viewer.as_ref().and_then(Viewer::note_mode);
        // a base has the Vue and Source modes only
        let base_open = self.viewer.as_ref().is_some_and(Viewer::is_base);
        let modes_gap = crate::sheets::try_number("note_modes_gap", ui.visuals().dark_mode).unwrap_or(NOTE_MODES_GAP);
        let right_of = |search: bool| 2.0 * 34.0 + 12.0 + if note_mode.is_some() { (if base_open { 2.0 } else { 3.0 }) * 32.0 + modes_gap } else { 0.0 } + if search { search_width + 8.0 } else { 0.0 } + if show_view { 3.0 * 32.0 + 8.0 } else { 0.0 };
        let height = band.height();
        ui.spacing_mut().interact_size.y = glyphs::CONTROL_H;
        ui.allocate_ui_with_layout(egui::vec2(row, height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            // the room of the window buttons is kept by the shell when the sidebar is hidden
            if !self.show_sidebar {
                self.sidebar_button(ui);
                ui.add_space(6.0);
            }
            let parent = self.folder().parent().map(Path::to_path_buf);
            let reading = self.viewer.is_some();
            let nav = glyphs::segmented(ui, "nav", 16.0, &[
                glyphs::Cell { glyph: glyphs::CHEVRON_LEFT, on: false, enabled: self.history.can_back(), tip: "Précédent (⌘[)" },
                glyphs::Cell { glyph: glyphs::CHEVRON_RIGHT, on: false, enabled: self.history.can_forward(), tip: "Suivant (⌘])" },
                if reading {
                    // in the viewer the button that goes up a folder closes the file
                    glyphs::Cell { glyph: glyphs::CLOSE, on: false, enabled: true, tip: "Fermer (Échap)" }
                } else {
                    glyphs::Cell { glyph: glyphs::CHEVRON_UP, on: false, enabled: parent.is_some(), tip: "Dossier parent (⌘↑)" }
                },
            ]);
            match nav.clicked {
                Some(0) => self.back(),
                Some(1) => self.forward(),
                Some(2) if reading => self.viewer = None,
                Some(2) => {
                    if let Some(p) = parent {
                        self.go(p);
                    }
                }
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
                let text = ui.painter().layout_no_wrap(name, egui::FontId::proportional(15.0), egui::Color32::WHITE).size().x;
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
                // the terminal toggle only exists with the feature `terminal`
                let dock_cell = usize::from(cfg!(feature = "terminal"));
                let mut cells = Vec::new();
                #[cfg(feature = "terminal")]
                cells.push(glyphs::cell(glyphs::TERMINAL, self.show_terminal, "Terminal (⌘T)"));
                cells.push(glyphs::cell(glyphs::by_name(if self.show_dock { "dock-open" } else { "dock-closed" }), false, "Afficher / masquer les volets (⌘J, clic droit : gérer)"));
                let toggles = glyphs::segmented(ui, "panes", 18.0, &cells);
                match toggles.clicked {
                    Some(i) if i == dock_cell => self.show_dock = !self.show_dock,
                    Some(_) => self.show_terminal = !self.show_terminal,
                    _ => {}
                }
                egui::Popup::context_menu(&toggles.responses[dock_cell])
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

    /// The bottom band: the path at the left, at the right the count, the theme and the look
    pub(crate) fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        let row = ui.max_rect();
        let height = BOTTOM_H;
        ui.spacing_mut().interact_size.y = glyphs::CONTROL_H;
        // the icon view has its size and its thumbnails at the right
        let sizes = self.view == ViewMode::Icons && self.viewer.is_none();
        let right_width = (380.0 + if sizes { ICON_CONTROLS_W } else { 0.0 }).min(row.width() * 0.5);
        ui.allocate_ui_with_layout(egui::vec2(row.width(), height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let left = egui::vec2((row.width() - right_width).max(60.0), height);
            ui.allocate_ui_with_layout(left, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                self.path_bar(ui);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.theme_control(ui);
                ui.add_space(4.0);
                if sizes {
                    self.icon_controls(ui);
                    ui.add_space(8.0);
                }
                self.status_bar(ui);
            });
        });
    }

    /// The settings of the icon view, in a popup of the bottom band: the size of the icons, what is drawn in place of
    /// them (the icon of the system, or the thumbnail of a picture, an SVG or a PDF), the kinds shown (several can be
    /// checked) and the grouping. The popup stays open until the pointer leaves it or its cross is clicked. The
    /// `.vues` that show icons follow the choice of the thumbnails
    pub(crate) fn icon_controls(&mut self, ui: &mut egui::Ui) {
        let button = glyphs::button(ui, glyphs::by_name("sliders"), 14.0, self.icon_menu_open, "Réglages de la vue en icônes").on_hover_cursor(egui::CursorIcon::PointingHand);
        if button.clicked() {
            self.icon_menu_open = !self.icon_menu_open;
        }
        if !self.icon_menu_open {
            return;
        }
        let mut open = true;
        let shown = egui::Popup::from_response(&button)
            .open_bool(&mut open)
            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
            .style(finder_style::style::menu_style())
            .show(|ui| {
                ui.set_min_width(260.0);
                ui.horizontal(|ui| {
                    if glyphs::button(ui, glyphs::CLOSE, 12.0, false, "Fermer").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.icon_menu_open = false;
                    }
                    ui.label(RichText::new("Vue en icônes").strong());
                });
                ui.separator();
                ui.label(RichText::new("Taille des icônes").strong().small());
                let mut size = self.icon_view_size.unwrap_or(crate::views::ICON_SIZE);
                let (min, max) = finder_files::files::ICON_SIZES;
                let slider = egui::Slider::new(&mut size, min..=max).step_by(4.0).suffix(" px").trailing_fill(true);
                if ui.add(slider).changed() {
                    self.icon_view_size = Some(size);
                }
                ui.separator();
                ui.label(RichText::new("Afficher").strong().small());
                if ui.radio(!self.icon_thumbnails, "Les icônes").clicked() {
                    self.icon_thumbnails = false;
                }
                if ui.radio(self.icon_thumbnails, "Les miniatures (images, SVG, PDF)").clicked() {
                    self.icon_thumbnails = true;
                }
                ui.separator();
                ui.label(RichText::new("Filtrer par type").strong().small());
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
                ui.separator();
                ui.label(RichText::new("Grouper par").strong().small());
                for (group, label) in [(finder_files::kinds::GroupBy::None, "Aucun"), (finder_files::kinds::GroupBy::Kind, "Type"), (finder_files::kinds::GroupBy::Modified, "Date de modification")] {
                    if ui.radio(self.icon_group == group, label).clicked() {
                        self.icon_group = group;
                    }
                }
            });
        // out of the popup (and of its button): closed, unless a button of the mouse is held (a slider being dragged)
        if let Some(shown) = shown {
            let zone = shown.response.rect.expand(14.0);
            let (pointer, held) = ui.input(|i| (i.pointer.hover_pos(), i.pointer.any_down()));
            let inside = pointer.is_some_and(|p| zone.contains(p) || button.rect.expand(4.0).contains(p));
            if !inside && !held && pointer.is_some() && !button.clicked() {
                self.icon_menu_open = false;
            }
        }
        if !open {
            self.icon_menu_open = false;
        }
    }

    /// The path of the file open in the viewer (the folder shown when none is), with the breadcrumb of finder-files: a click
    /// on a folder goes there (the viewer closes), a click on the last element types a path (Enter on a folder goes
    /// there, on a file opens it like a link does)
    pub(crate) fn path_bar(&mut self, ui: &mut egui::Ui) {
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
        let folders = self.items.iter().filter(|e| e.is_dir).count();
        let files = self.items.len() - folders;
        let mut text = format!("{folders} dossiers, {files} fichiers");
        if !self.selected.is_empty() {
            text += &format!(" — {} sélectionné(s)", self.selected.len());
        }
        if let Some(error) = lock(&self.core).error() {
            text += &format!(" — ⚠ surveillance indisponible: {error}");
        }
        self.info_text(ui, text);
        if let Some((paths, cut)) = &self.clipboard {
            self.info_text(ui, format!("{} {}", paths.len(), if *cut { "coupé(s)" } else { "copié(s)" }));
        }
        if self.transfer.running() > 0 {
            self.info_text(ui, format!("{} en cours", self.transfer.running()));
            ui.add(egui::ProgressBar::new(self.transfer.progress() as f32).desired_width(100.0).animate(true));
        }
    }
}
