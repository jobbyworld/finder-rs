//! Methods of `FinderApp`: preview (the state is in `mod.rs`).

use super::*;

impl FinderApp {
    /// The outline of the tabs and panes: the "edge" of the style sheet (the one outline of every box), the stroke of
    /// the framework without a sheet
    pub fn outline(&self, visuals: &egui::Visuals, active: bool) -> (f32, egui::Color32) {
        let kind = if active { "active" } else { "inactive" };
        let chosen = self.looks[visuals.dark_mode as usize].regions.get("dock");
        let width = chosen.and_then(|r| r.get(&format!("tab_{kind}_width"))).and_then(|v| v.as_f64()).map(|v| v as f32);
        let color = chosen
            .and_then(|r| r.get(&format!("tab_{kind}_color")))
            .and_then(|v| v.as_str())
            .and_then(finder_notes::property_set::parse_hex_loose)
            .map(|[r, g, b, a]| egui::Color32::from_rgba_unmultiplied(r, g, b, a));
        let (base_width, base_color) = self.base_outline(visuals, active);
        (width.unwrap_or(base_width), color.unwrap_or(base_color))
    }

    /// The outline without the choice of the user: `tabs.active_stroke` / `tabs.inactive_stroke` of the style sheet, else
    /// the "edge" of the sheet (the one outline of every box), the stroke of the framework without a sheet
    pub(crate) fn base_outline(&self, visuals: &egui::Visuals, active: bool) -> (f32, egui::Color32) {
        let tokens = finder_widgets::tabs::tokens(visuals.dark_mode, false);
        if let Some(stroke) = if active { tokens.active_stroke } else { tokens.inactive_stroke } {
            return (stroke.width, stroke.color);
        }
        if crate::sheets::current().is_some() {
            crate::sheets::stroke("edge", visuals.dark_mode)
        } else {
            let s = visuals.widgets.noninteractive.bg_stroke;
            (s.width, s.color)
        }
    }

    /// The Properties of the notes open in this window (all its tabs) are written: the window closes
    pub fn finish_notes(&mut self) {
        if let Some(v) = self.viewer.as_mut() {
            v.finish();
        }
        for tab in self.parked_tabs.values_mut() {
            if let Some(v) = tab.viewer.as_mut() {
                v.finish();
            }
        }
        for (_, window) in self.windows.iter_mut() {
            window.finish_notes();
        }
    }

    /// The front matter of the note shown goes to the base when the note is opened or changes on the disk (typed in the
    /// viewer, written by another program); the values the app could not write in a note are told
    fn sync_front_matter(&mut self) {
        if let Some(store) = self.tags.as_mut() {
            let errors = store.take_sync_errors();
            if let Some(line) = errors.last() {
                self.notice = Some(line.clone());
            }
        }
        let Some(path) = self.viewer_path().map(Path::to_path_buf) else { return };
        if !finder_store::fmimport::is_markdown(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()) {
            return;
        }
        let stamp = std::fs::metadata(&path).ok().map(|m| (m.len(), m.modified().ok()));
        if self.fm_synced.as_ref().is_some_and(|(p, s)| *p == path && *s == stamp) {
            return;
        }
        // a note just opened is read whatever the base remembers of it; then only when it changes
        let opened = self.fm_synced.as_ref().is_none_or(|(p, _)| *p != path);
        if let Some(store) = self.tags.as_mut() {
            if store.import_front_matter(&path, opened) {
                finder_style::dlog!("sqlite", "front matter of {} read into the base", path.display());
            }
        }
        self.fm_synced = Some((path, stamp));
    }

    /// The central pane of the dock, with no title: the file open in the viewer, else the folder
    pub fn central_pane(&mut self, ui: &mut egui::Ui) {
        if let Some(line) = viewer::take_left_messages().pop() {
            self.notice = Some(line);
        }
        self.sync_front_matter();
        if let Some(mut viewer) = self.viewer.take() {
            let shown = viewer::show(&mut viewer, ui, &self.core);
            if shown.db_written {
                if let Some(store) = self.tags.as_mut() {
                    store.changed();
                }
            }
            if !shown.close {
                self.viewer = Some(viewer);
            }
            let new_tab = ui.input(|i| i.modifiers.command);
            for request in shown.opens {
                self.open_request(request, new_tab);
            }
            return;
        }
        self.tag_header(ui);
        views::show(self, ui);
    }

    #[cfg(feature = "pdf")]
    /// The pages, title and author of a PDF, and its first page
    pub(crate) fn pdf_preview(&mut self, ui: &mut egui::Ui, path: &Path) {
        if self.preview_pdf.as_ref().map(|(p, _)| p.as_path()) != Some(path) {
            let doc = finder_pdf::pdf_view::PdfDocument::open(path.to_string_lossy().into_owned(), None, false);
            self.preview_pdf = Some((path.to_path_buf(), doc));
        }
        if let Some((_, doc)) = self.preview_pdf.as_mut() {
            let info = doc.info();
            egui::Grid::new("pdf-infos").num_columns(2).show(ui, |ui| {
                ui.weak("Pages");
                ui.label(info.pages.map(|p| p.to_string()).unwrap_or_default());
                ui.end_row();
                for (label, value) in [("Titre", &info.title), ("Auteur", &info.author)] {
                    if let Some(v) = value {
                        ui.weak(label);
                        ui.label(v);
                        ui.end_row();
                    }
                }
            });
            ui.add_space(6.0);
            let options = finder_pdf::pdf_view::ThumbnailOptions { size: (ui.available_width() - 12.0).min(260.0), label: false, ..Default::default() };
            let _ = finder_pdf::pdf_view::pdf_thumbnail(ui, doc, 1, &options);
        }
    }

    #[cfg(not(feature = "pdf"))]
    pub(crate) fn pdf_preview(&mut self, _ui: &mut egui::Ui, _path: &Path) {}

    pub fn preview(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        let selection: Vec<&Entry> = self.items.iter().filter(|e| self.selected.contains(&e.path)).collect();
        match selection.as_slice() {
            [] => {
                ui.weak(model::count(self.items.len(), "élément", "éléments"));
            }
            [one] => {
                let e = (*one).clone();
                if let Some(uri) = icons::icon_uri(ui.ctx(), &e.path.to_string_lossy(), 96.0) {
                    ui.vertical_centered(|ui| ui.add(egui::Image::new(uri).fit_to_exact_size(egui::vec2(96.0, 96.0))));
                }
                ui.label(RichText::new(&e.name).strong());
                ui.weak(model::kind_of(&e));
                ui.separator();
                egui::Grid::new("infos").num_columns(2).show(ui, |ui| {
                    if !e.is_dir {
                        ui.weak("Taille");
                        ui.label(model::human_size(e.size));
                        ui.end_row();
                    }
                    ui.weak("Modifié");
                    ui.label(model::format_date(e.modified));
                    ui.end_row();
                });
                ui.separator();
                if e.path.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")) && cfg!(feature = "pdf") {
                    self.pdf_preview(ui, &e.path);
                } else if model::is_image(&e.path) {
                    let uri = file_uri(&e.path);
                    ui.add(egui::Image::new(uri).max_width(ui.available_width()).corner_radius(6.0));
                } else if model::is_text(&e.path) && e.size < 512 * 1024 {
                    if self.preview_text.as_ref().map(|(p, _)| p) != Some(&e.path) {
                        let text = std::fs::read_to_string(&e.path).unwrap_or_default();
                        let text: String = text.chars().take(6000).collect();
                        self.preview_text = Some((e.path.clone(), text));
                    }
                    if let Some((_, text)) = &self.preview_text {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(text).monospace().small()).wrap());
                        });
                    }
                }
            }
            many => {
                ui.label(RichText::new(format!("{} éléments", many.len())).strong());
                let total: u64 = many.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
                ui.weak(model::human_size(total));
            }
        }
    }
}
