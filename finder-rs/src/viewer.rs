//! The document viewer that takes the place of the folder: markdown (rendered, or its source), source
//! code, images and PDF files (page, zoom, search, text selection). It reads the file again when it
//! changes on the disk, keeping its place.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};
use pyegui_core::markdown::{self, MarkdownOptions, TableFit};
use pyegui_core::pdf_nav::{Bookmark, Target};
use pyegui_core::pdf_view::{self, PdfDocument, PdfView, PdfViewOptions, ThumbnailOptions};
use pyegui_core::watcher::{lock, Core};

use pyegui_core::note_view::{self, NoteBodyOptions, OpenRequest};

use crate::model::{self, NoteMode, ViewState};
use crate::notes::NoteEditor;
use crate::notelinks;

pub enum Body {
    Markdown { text: String, mode: NoteMode, notes: Box<NoteEditor> },
    Code { text: String, lang: String },
    Image,
    Pdf(Box<PdfBody>),
}

/// A PDF: the document, its view and what the tools hold (thumbnails, bookmarks, search)
pub struct PdfBody {
    doc: Arc<Mutex<PdfDocument>>,
    view: PdfView,
    query: String,
    password: String,
    /// the thumbnails of all the pages in place of the pages
    grid: bool,
    thumb_size: f32,
    /// the bookmarks in a column at the left (None until read from the document)
    outline_open: bool,
    outline: Option<Vec<Bookmark>>,
}

pub struct Viewer {
    pub path: PathBuf,
    pub body: Body,
    /// the vertical scroll offset of the rendered note at the last frame, and the one to give it at the next
    scroll: f32,
    set_scroll: Option<f32>,
    /// the mode chosen in the topbar, applied at the start of the next frame of the viewer (it belongs to this note)
    pub requested: Option<NoteMode>,
}

/// What the viewer asks of the app after a frame
#[derive(Default)]
pub struct Shown {
    /// the viewer is closed
    pub close: bool,
    /// the links and the boxes of the note that were clicked
    pub opens: Vec<OpenRequest>,
}

fn open_pdf(path: &Path) -> Arc<Mutex<PdfDocument>> {
    Arc::new(Mutex::new(PdfDocument::open(path.to_string_lossy().into_owned(), None, false)))
}

/// True when the viewer shows this kind of file (PDF, image, markdown, text)
pub fn can_view(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    path.is_file() && (ext == "pdf" || matches!(ext.as_str(), "md" | "markdown") || model::is_image(path) || model::is_text(path))
}

impl Viewer {
    /// A viewer for a file, None when the file has no viewer here (the system opens it)
    pub fn open(path: &Path, core: &Arc<Mutex<Core>>) -> Option<Viewer> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let body = if ext == "pdf" {
            let doc = open_pdf(path);
            let view = PdfView::new(Some(doc.clone()), "width", 1.0, true, 1).ok()?;
            Body::Pdf(Box::new(PdfBody {
                doc,
                view,
                query: String::new(),
                password: String::new(),
                grid: false,
                thumb_size: 140.0,
                outline_open: false,
                outline: None,
            }))
        } else if model::is_image(path) {
            Body::Image
        } else if matches!(ext.as_str(), "md" | "markdown") {
            Body::Markdown { text: std::fs::read_to_string(path).ok()?, mode: NoteMode::Render, notes: Box::new(NoteEditor::new(path)) }
        } else if model::is_text(path) {
            Body::Code { text: std::fs::read_to_string(path).ok()?, lang: ext }
        } else {
            return None;
        };
        lock(core).watch_path(path);
        Some(Viewer { path: path.to_path_buf(), body, scroll: 0.0, set_scroll: None, requested: None })
    }

    /// The mode of the note shown (None when the viewer shows no markdown note): what the topbar offers to change
    pub fn note_mode(&self) -> Option<NoteMode> {
        match &self.body {
            Body::Markdown { mode, .. } => Some(self.requested.unwrap_or(*mode)),
            _ => None,
        }
    }

    /// What the history keeps of the file shown: where to come back to
    pub fn view_state(&self) -> ViewState {
        let mode = match &self.body {
            Body::Markdown { mode, .. } => *mode,
            _ => NoteMode::Render,
        };
        ViewState { path: self.path.clone(), mode, scroll: self.scroll }
    }

    /// Comes back to a mode and a place (the history)
    pub fn restore(&mut self, view: &ViewState) {
        self.set_scroll = Some(view.scroll);
        self.scroll = view.scroll;
        if let Body::Markdown { text, mode, notes } = &mut self.body {
            *mode = view.mode;
            if view.mode == NoteMode::Edit {
                notes.edit_start(text);
            }
        }
    }

    /// For the checks (FINDER_TYPE): a text typed at the end of the body in the Édition mode
    pub fn type_for_checks(&mut self, typed: &str) {
        if let Body::Markdown { notes, .. } = &mut self.body {
            notes.type_for_checks(typed);
        }
    }

    /// A line for a few seconds under the properties of the note (false: the viewer shows no note)
    pub fn say(&mut self, line: String) -> bool {
        match &mut self.body {
            Body::Markdown { notes, .. } => {
                notes.say(line);
                true
            }
            _ => false,
        }
    }

    /// What was typed in the Properties block and is not written yet goes to the file (the window closes)
    pub fn finish(&mut self) {
        if let Body::Markdown { notes, .. } = &mut self.body {
            notes.finish();
        }
    }

    /// Reads the file again when it changed on the disk
    fn reload(&mut self) {
        match &mut self.body {
            Body::Markdown { text, .. } | Body::Code { text, .. } => {
                if let Ok(new) = std::fs::read_to_string(&self.path) {
                    *text = new;
                }
            }
            Body::Pdf(p) => {
                // same page, zoom, rotation and scroll: the view keeps its place
                let new = open_pdf(&self.path);
                p.view.replace_doc(Some(new.clone()));
                p.doc = new;
                p.outline = None;
            }
            Body::Image => {}
        }
    }
}

/// Draws the viewer; says what the app has to do (close it, open what a link points at)
pub fn show(viewer: &mut Viewer, ui: &mut egui::Ui, core: &Arc<Mutex<Core>>) -> Shown {
    if lock(core).has_changed(&viewer.path) {
        viewer.reload();
        ui.ctx().forget_image(&crate::app::file_uri(&viewer.path));
    }
    let mut out = Shown::default();
    let mode_before = match &viewer.body {
        Body::Markdown { mode, .. } => Some(*mode),
        _ => None,
    };
    // the mode asked in the topbar: the transitions below write the typing first
    if let (Some(wanted), Body::Markdown { mode, .. }) = (viewer.requested.take(), &mut viewer.body) {
        *mode = wanted;
    }
    ui.horizontal_wrapped(|ui| {
        // the name of the file and the close button are in the topbar of the window
        if let Body::Pdf(p) = &mut viewer.body {
            pdf_bar(ui, p);
        }
    });
    if mode_before.is_none() {
        ui.separator();
    }
    let path = viewer.path.clone();
    let dark = ui.visuals().dark_mode;
    let set_scroll = viewer.set_scroll.take();
    let mut scroll = viewer.scroll;
    match &mut viewer.body {
        Body::Markdown { text, mode, notes } => {
            if let Some(before) = mode_before.filter(|b| b != mode) {
                // the typing goes to the file before the mode changes; Édition starts from what waits
                if before == NoteMode::Edit {
                    notes.edit_stop(text);
                }
                if *mode == NoteMode::Edit {
                    notes.edit_start(text);
                } else if *mode == NoteMode::Source {
                    notes.flush_now(text);
                }
            }
            if *mode == NoteMode::Source {
                notes.tick(ui.ctx(), dark, text); // a body that waits is written, and the file is shown as it is
                markdown::code_view(ui, text, "md", true, "viewer-source");
            } else {
                let options = MarkdownOptions {
                    max_width: Some(820.0),
                    align: 0.5,
                    policies: markdown::Policies { table: TableFit::Reformat, code_wide: false, image_wide: false, mermaid_wide: false },
                    ..Default::default()
                };
                // the Properties block of the front matter above the body, which is shown without it
                let shown = notes.show(ui, text);
                ui.add_space(notes.edit_gap(dark));
                if *mode != NoteMode::Edit {
                    notes.conflict_ui(ui, text); // the choice is offered in the Rendu mode too
                }
                if *mode == NoteMode::Edit {
                    notes.edit_body(ui, text);
                } else {
                    let mut body_options = NoteBodyOptions::new(format!("reader {}", path.display()));
                    body_options.markdown = options;
                    body_options.max_depth = crate::sheets::try_number("note_embed_depth", dark).unwrap_or(5.0) as usize;
                    body_options.refresh = std::time::Duration::from_secs_f32(crate::sheets::try_number("note_embed_refresh", dark).unwrap_or(1.0));
                    body_options.base_label = "Base".into();
                    body_options.missing_text = "Introuvable".into();
                    body_options.circular_text = "Intégration circulaire".into();
                    body_options.too_deep_text = "Intégration trop profonde".into();
                    // the scroll offset belongs to the file: it is kept when the file is read again
                    let mut area = egui::ScrollArea::vertical().id_salt(("viewer-md", &path)).auto_shrink([false, false]);
                    if let Some(y) = set_scroll {
                        area = area.vertical_scroll_offset(y);
                    }
                    let result = area.show(ui, |ui| {
                        notelinks::with_index(&path, core, dark, |index| {
                            let out = note_view::note_body(ui, &mut notes.body_state, &shown, &path, index, &body_options);
                            if index.truncated() {
                                ui.label(RichText::new(format!("Index tronqué : seuls les {} premiers fichiers sont connus", thousands(pyegui_core::embed::MAX_SCAN_ENTRIES))).weak());
                            }
                            out
                        })
                    });
                    scroll = result.state.clamped_offset().y;
                    out.opens = result.inner.opens;
                }
            }
        }
        Body::Code { text, lang } => markdown::code_view(ui, text, lang, true, "viewer-code"),
        Body::Image => {
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                ui.add(egui::Image::new(crate::app::file_uri(&path)).max_width(ui.available_width()));
            });
        }
        Body::Pdf(p) => pdf_body(ui, p),
    }
    viewer.scroll = scroll;
    if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) && !ui.ctx().text_edit_focused() {
        out.close = true;
    }
    out
}

fn pdf_body(ui: &mut egui::Ui, p: &mut PdfBody) {
    let (loading, needs_password, error, pages) = {
        let mut d = p.doc.lock().unwrap_or_else(|e| e.into_inner());
        (d.loading(), d.needs_password(), d.error(), d.pages())
    };
    if loading {
        ui.label(RichText::new("Ouverture…").weak());
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        return;
    }
    if needs_password {
        ui.label("🔒 Ce PDF est protégé par un mot de passe.");
        return;
    }
    if let Some(error) = error {
        ui.colored_label(ui.visuals().error_fg_color, format!("⚠ {error}"));
        return;
    }
    if p.outline_open {
        if p.outline.is_none() {
            p.outline = Some(p.doc.lock().unwrap_or_else(|e| e.into_inner()).outline());
        }
        egui::Panel::left("viewer-pdf-outline").resizable(true).default_size(220.0).show(ui, |ui| {
            let marks = p.outline.as_deref().unwrap_or(&[]);
            if marks.is_empty() {
                ui.label(RichText::new("Pas de signets").weak());
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for mark in marks {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0 * mark.level as f32);
                        let go = ui.add(egui::Button::new(&mark.title).frame(false).wrap_mode(egui::TextWrapMode::Truncate));
                        if go.clicked() {
                            if let Some(Target::Page { page, y }) = &mark.target {
                                p.view.go_to(page + 1, y.unwrap_or(0.0));
                                p.grid = false;
                            }
                        }
                    });
                }
            });
        });
    }
    if p.grid && pages > 0 {
        // a click on a thumbnail goes back to the pages, at that page, one at a time
        let mut chosen = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut d = p.doc.lock().unwrap_or_else(|e| e.into_inner());
                for n in 1..=pages {
                    let options = ThumbnailOptions { size: p.thumb_size, selected: n == p.view.page(), label: true, dark: p.view.dark() };
                    if pdf_view::pdf_thumbnail(ui, &mut d, n, &options).unwrap_or(false) {
                        chosen = Some(n);
                    }
                }
            });
        });
        if let Some(n) = chosen {
            p.view.set_page(n);
            p.view.set_continuous(false);
            p.grid = false;
        }
        return;
    }
    let background = if ui.visuals().dark_mode { egui::Color32::from_rgb(0x4a, 0x4b, 0x50) } else { egui::Color32::from_rgb(0xd4, 0xd5, 0xd9) };
    pdf_view::pdf_view(ui, &mut p.view, &PdfViewOptions { background: Some(background), ..Default::default() });
}

fn pdf_bar(ui: &mut egui::Ui, p: &mut PdfBody) {
    let PdfBody { doc, view, query, password, grid, thumb_size, outline_open, .. } = p;
    let (loading, needs_password, error) = {
        let mut d = doc.lock().unwrap_or_else(|e| e.into_inner());
        (d.loading(), d.needs_password(), d.error())
    };
    if loading || error.is_some() {
        return;
    }
    if needs_password {
        ui.separator();
        let edit = ui.add(egui::TextEdit::singleline(password).password(true).hint_text("Mot de passe").desired_width(140.0));
        if (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || ui.button("Ouvrir").clicked() {
            doc.lock().unwrap_or_else(|e| e.into_inner()).unlock(password);
            password.clear();
            view.set_doc(Some(doc.clone()));
        }
        return;
    }
    ui.separator();
    if crate::glyphs::button(ui, crate::glyphs::GRID, 15.0, *grid, if *grid { "Pages" } else { "Miniatures" }).clicked() {
        *grid = !*grid;
    }
    if crate::glyphs::button(ui, crate::glyphs::by_name("bookmark"), 15.0, *outline_open, "Signets").clicked() {
        *outline_open = !*outline_open;
    }
    if *grid {
        let pages = doc.lock().unwrap_or_else(|e| e.into_inner()).pages();
        ui.label(RichText::new(format!("{pages} pages")).weak());
        ui.add(egui::Slider::new(thumb_size, 80.0..=320.0).text("Taille"));
        return;
    }
    ui.separator();
    if crate::glyphs::small(ui, crate::glyphs::CHEVRON_LEFT, "Page précédente").clicked() {
        view.previous_page();
    }
    ui.label(format!("{} / {}", view.page(), view.pages()));
    if crate::glyphs::small(ui, crate::glyphs::CHEVRON_RIGHT, "Page suivante").clicked() {
        view.next_page();
    }
    ui.separator();
    if crate::glyphs::small(ui, crate::glyphs::ZOOM_OUT, "Réduire").clicked() {
        view.set_zoom(view.zoom() / 1.25);
    }
    ui.label(format!("{:.0} %", view.zoom() * 100.0));
    if crate::glyphs::small(ui, crate::glyphs::ZOOM_IN, "Agrandir").clicked() {
        view.set_zoom(view.zoom() * 1.25);
    }
    if crate::glyphs::button(ui, crate::glyphs::by_name("fit-width"), 15.0, view.fit() == "width", "Ajuster à la largeur").clicked() {
        let _ = view.set_fit("width");
    }
    if crate::glyphs::button(ui, crate::glyphs::by_name("zoom-fit"), 15.0, view.fit() == "page", "Ajuster à la page").clicked() {
        let _ = view.set_fit("page");
    }
    if crate::glyphs::small(ui, crate::glyphs::ROTATE, "Pivoter de 90°").clicked() {
        view.rotate(90);
    }
    let hand = view.tool() == "hand";
    if crate::glyphs::button(ui, crate::glyphs::by_name("text-select"), 15.0, !hand, "Sélectionner du texte").clicked() {
        let _ = view.set_tool("select");
    }
    if crate::glyphs::button(ui, crate::glyphs::by_name("hand"), 15.0, hand, "Déplacer la page").clicked() {
        let _ = view.set_tool("hand");
    }
    let continuous = view.continuous();
    if crate::glyphs::button(ui, crate::glyphs::by_name("continuous"), 15.0, continuous, "Défilement continu").clicked() {
        view.set_continuous(!continuous);
    }
    let dark = view.dark();
    if crate::glyphs::button(ui, crate::glyphs::MOON, 15.0, dark, "Pages sombres").clicked() {
        view.set_dark(!dark);
    }
    if view.busy() {
        ui.label(RichText::new("…").weak());
    }
    ui.separator();
    ui.add(crate::glyphs::image(crate::glyphs::SEARCH, 15.0, ui.visuals().text_color()));
    let edit = ui.add(egui::TextEdit::singleline(query).hint_text("Rechercher dans le PDF").desired_width(160.0));
    if edit.changed() {
        view.search(query, false);
    }
    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        if ui.input(|i| i.modifiers.shift) { view.previous_match() } else { view.next_match() }
        edit.request_focus();
    }
    if !query.is_empty() {
        if view.matches() > 0 {
            ui.label(format!("{} / {}{}", view.match_index(), view.matches(), if view.searching() { "+" } else { "" }));
        } else {
            ui.label(RichText::new(if view.searching() { "recherche…" } else { "aucun résultat" }).weak());
        }
        if crate::glyphs::small(ui, crate::glyphs::CHEVRON_UP, "Résultat précédent").clicked() {
            view.previous_match();
        }
        if crate::glyphs::small(ui, crate::glyphs::CHEVRON_DOWN, "Résultat suivant").clicked() {
            view.next_match();
        }
    }
    if !view.selected_text().is_empty() && crate::glyphs::small(ui, crate::glyphs::COPY, "Copier la sélection").clicked() {
        view.copy_selection();
    }
}

/// 20000 as "20 000"
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}
