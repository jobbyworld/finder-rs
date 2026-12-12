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

    /// What the preview shows: the one file selected when it is a PDF, a markdown note or a picture; nothing else
    /// (no selection, several, a folder, the file open in the viewer, another kind of file), and the section of the preview is then hidden
    pub fn preview_target(&self) -> Option<(PathBuf, PreviewKind)> {
        if self.selected.len() != 1 {
            return None;
        }
        let one = self.selected.iter().next()?;
        // a folder, or the file the viewer already shows
        if one.is_dir() || self.viewer_path() == Some(one.as_path()) {
            return None;
        }
        let ext = one.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        let kind = if ext == "pdf" && cfg!(feature = "pdf") {
            PreviewKind::Pdf
        } else if ext == "md" || ext == "markdown" {
            PreviewKind::Markdown
        } else if model::is_image(one) {
            PreviewKind::Image
        } else {
            return None;
        };
        Some((one.clone(), kind))
    }

    #[cfg(feature = "pdf")]
    /// The first page of a PDF, as wide as the section
    pub(crate) fn pdf_preview(&mut self, ui: &mut egui::Ui, path: &Path) {
        if self.preview_pdf.as_ref().map(|(p, _)| p.as_path()) != Some(path) {
            let doc = finder_pdf::pdf_view::PdfDocument::open(path.to_string_lossy().into_owned(), None, false);
            self.preview_pdf = Some((path.to_path_buf(), doc));
        }
        if let Some((_, doc)) = self.preview_pdf.as_mut() {
            let size = ui.available_width().min(ui.available_height().max(120.0) * 0.75).max(80.0);
            let options = finder_pdf::pdf_view::ThumbnailOptions { size, label: false, ..Default::default() };
            ui.vertical_centered(|ui| {
                let _ = finder_pdf::pdf_view::pdf_thumbnail(ui, doc, 1, &options);
            });
        }
    }

    #[cfg(not(feature = "pdf"))]
    pub(crate) fn pdf_preview(&mut self, _ui: &mut egui::Ui, _path: &Path) {}

    /// The preview of the file selected (see `preview_target`), in the height of its section (which the person sets
    /// and the layout keeps): the first page of a PDF, the note drawn, the picture
    pub fn preview(&mut self, ui: &mut egui::Ui) {
        let Some((path, kind)) = self.preview_target() else { return };
        ui.add_space(4.0);
        match kind {
            PreviewKind::Pdf => self.pdf_preview(ui, &path),
            PreviewKind::Image => {
                let room = ui.available_size();
                ui.vertical_centered(|ui| {
                    ui.add(egui::Image::new(file_uri(&path)).max_size(room).maintain_aspect_ratio(true).corner_radius(6.0));
                });
            }
            PreviewKind::Markdown => {
                if self.preview_text.as_ref().map(|(p, _)| p) != Some(&path) {
                    // the body of the note (not its front matter: the properties pane shows it), its first 200 Ko
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    let body = finder_notes::frontmatter::split(&text).body;
                    let mut end = body.len().min(200 * 1024);
                    while !body.is_char_boundary(end) {
                        end -= 1;
                    }
                    self.preview_text = Some((path.clone(), body[..end].to_owned()));
                }
                if let Some((_, text)) = &self.preview_text {
                    let options = finder_text::markdown::MarkdownOptions {
                        id: format!("preview-{}", path.display()),
                        open_links: false,
                        max_width: Some(ui.available_width()),
                        ..Default::default()
                    };
                    let text = text.clone();
                    egui::ScrollArea::vertical().id_salt("preview-note").auto_shrink([false, false]).show(ui, |ui| {
                        let _ = finder_text::markdown::show(ui, &text, &options);
                    });
                }
            }
        }
    }

}

/// The kinds of file the preview shows
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PreviewKind {
    Pdf,
    Markdown,
    Image,
}
