//! The document viewer that takes the place of the folder: markdown (rendered, or its source), source
//! code, images and PDF files (page, zoom, search, text selection). It reads the file again when it
//! changes on the disk, keeping its place.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};
use finder_text::markdown::{self, MarkdownOptions, TableFit};
#[cfg(feature = "pdf")]
use finder_pdf::pdf_nav::{Bookmark, Target};
#[cfg(feature = "pdf")]
use finder_pdf::pdf_view::{self, PdfDocument, PdfView, PdfViewOptions, ThumbnailOptions};
use finder_files::watcher::{lock, Core};

use finder_notes::note_view::{self, NoteBodyOptions, OpenRequest};

use crate::model::{self, NoteMode, ViewState};
use crate::notes::NoteEditor;
use crate::notelinks;

pub enum Body {
    Markdown { text: String, mode: NoteMode, notes: Box<NoteEditor> },
    Code { text: String, lang: String },
    Image,
    #[cfg(feature = "pdf")]
    Pdf(Box<PdfBody>),
    Vues(Box<crate::vuesbody::VuesBody>),
}

/// The text of a `.vues` in the Source mode. It is written only by the "Enregistrer" button, and only when the disk is
/// still what the typing started from
pub(crate) struct Source {
    text: String,
    /// the text of the disk (line endings as LF) the typing started from
    disk: String,
    crlf: bool,
    /// the disk changed under the typing: the person chooses
    conflict: bool,
    /// the text `errors` were computed for
    checked: String,
    errors: Vec<(usize, usize, String)>,
}

/// Lines for the status of the app, from the viewers that were dropped (a Source left with typing in it)
static LEFT: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A line for the status of the app, from a viewer that was dropped
pub(crate) fn push_left(line: String) {
    LEFT.lock().unwrap_or_else(|e| e.into_inner()).push(line);
}

/// What the viewers that were left said (drained by the app, shown in its status line)
pub fn take_left_messages() -> Vec<String> {
    std::mem::take(&mut *LEFT.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The Source of a `.vues` is left (the viewer closes, the app quits): typing that is not saved is written when the file reads
/// back as a `.vues` and the disk is what it started from; else it goes to a file next to it that is NOT a `.vues`. Says what happened
pub(crate) fn leave_source(source: &mut Option<Source>, path: &Path) -> Option<String> {
    {
        let src = source.take().filter(|s| s.dirty())?;
        let mut src = src;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if src.validate().is_empty() && src.save(path, false).is_ok() {
            return Some(format!("« {name} » enregistré"));
        }
        let time = chrono::Local::now().format("%H%M%S");
        for n in 0..100 {
            let more = if n == 0 { String::new() } else { format!(" {}", n + 1) };
            let target = path.with_file_name(format!("{name} (saisie non enregistrée {time}{more}).txt"));
            let text = if src.crlf { src.text.replace('\n', "\r\n") } else { src.text.clone() };
            let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
            match made {
                Ok(()) => return Some(format!("Saisie de « {name} » gardée dans « {} »", target.file_name().unwrap_or_default().to_string_lossy())),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    eprintln!("base: saisie perdue : {e}\n{}", src.text);
                    return Some(format!("Saisie de « {name} » perdue : {e}"));
                }
            }
        }
        None
    }
}

const CONFLICT: &str = "le fichier a changé sur le disque";
const MAX_ERRORS: usize = 6;

impl Source {
    pub(crate) fn open(path: &Path) -> Option<Source> {
        let raw = std::fs::read_to_string(path).ok()?;
        let text = raw.replace("\r\n", "\n");
        Some(Source { crlf: raw.contains("\r\n"), disk: text.clone(), text, conflict: false, checked: String::new(), errors: Vec::new() })
    }

    /// The errors of the text as a `.vues` reads it: (line, column, message)
    fn validate(&self) -> Vec<(usize, usize, String)> {
        finder_notes::vues::validate(&self.text).into_iter().map(|e| (e.line, e.col, e.message)).collect()
    }

    pub(crate) fn dirty(&self) -> bool {
        self.text != self.disk
    }

    /// Writes the text: only when the disk is still the one the typing started from (`overwrite`: whatever it is, the
    /// person chose), through the guarded write. The line to show is the error
    fn save(&mut self, path: &Path, overwrite: bool) -> Result<(), String> {
        let out = if self.crlf { self.text.replace('\n', "\r\n") } else { self.text.clone() };
        let disk = self.disk.clone();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let result = finder_store::guarded_write::write_guarded(path, |now| {
            if !overwrite && now.replace("\r\n", "\n") != disk {
                return Err(format!("!« {name} » non modifiée : {CONFLICT}"));
            }
            Ok((now != out).then_some(out))
        });
        match result {
            Ok(_) => {
                self.disk = self.text.clone();
                self.conflict = false;
                Ok(())
            }
            Err(line) => {
                self.conflict = line.contains(CONFLICT) && !line.contains("recommencez");
                Err(line)
            }
        }
    }

    pub(crate) fn reload(&mut self, path: &Path) {
        if let Some(new) = Source::open(path) {
            *self = new;
        }
    }
}

const MESSAGE_SECONDS: f32 = 8.0;

#[cfg(feature = "pdf")]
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
    /// the round button of the table of contents of the rendered note
    toc: finder_text::markdown::FloatingToc,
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
    /// the views of a `.vues` wrote the database (tags, meta values): the caches of the app are stale
    pub db_written: bool,
}

#[cfg(feature = "pdf")]
fn open_pdf(path: &Path) -> Arc<Mutex<PdfDocument>> {
    Arc::new(Mutex::new(PdfDocument::open(path.to_string_lossy().into_owned(), None, false)))
}

/// True when the viewer shows this kind of file (PDF, image, markdown, text)
pub fn can_view(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    path.is_file() && (cfg!(feature = "pdf") && ext == "pdf" || matches!(ext.as_str(), "md" | "markdown" | "vues") || model::is_image(path) || model::is_text(path))
}

#[cfg(feature = "pdf")]
fn pdf_body_new(path: &Path) -> Option<Body> {
    let doc = open_pdf(path);
    let view = PdfView::new(Some(doc.clone()), "width", 1.0, true, 1).ok()?;
    Some(Body::Pdf(Box::new(PdfBody {
        doc,
        view,
        query: String::new(),
        password: String::new(),
        grid: false,
        thumb_size: 140.0,
        outline_open: false,
        outline: None,
    })))
}

/// Without the PDF reader the system opens a PDF
#[cfg(not(feature = "pdf"))]
fn pdf_body_new(_path: &Path) -> Option<Body> {
    None
}

impl Viewer {
    /// A viewer for a file, None when the file has no viewer here (the system opens it)
    pub fn open(path: &Path, core: &Arc<Mutex<Core>>) -> Option<Viewer> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let body = if cfg!(feature = "pdf") && ext == "pdf" {
            pdf_body_new(path)?
        } else if ext == "vues" {
            Body::Vues(Box::new(crate::vuesbody::VuesBody::new(path)))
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
        Some(Viewer { path: path.to_path_buf(), body, scroll: 0.0, set_scroll: None, toc: Default::default(), requested: None })
    }

    /// The mode of the note shown (None when the viewer shows no markdown note): what the topbar offers to change
    pub fn note_mode(&self) -> Option<NoteMode> {
        match &self.body {
            Body::Markdown { mode, .. } => Some(self.requested.unwrap_or(*mode)),
            Body::Vues(v) => Some(self.requested.map_or(v.mode, |m| if m == NoteMode::Source { m } else { NoteMode::Render })),
            _ => None,
        }
    }

    /// The viewer shows a `.vues`: two modes (Vue, Source)
    pub fn is_base(&self) -> bool {
        matches!(self.body, Body::Vues(_))
    }

    /// The items selected in the view of a `.vues` (none for another file)
    pub fn vues_selection(&self) -> Vec<std::path::PathBuf> {
        match &self.body {
            Body::Vues(v) => v.selection.clone(),
            _ => Vec::new(),
        }
    }

    /// What the history keeps of the file shown: where to come back to
    pub fn view_state(&self) -> ViewState {
        let mode = match &self.body {
            Body::Markdown { mode, .. } => *mode,
            Body::Vues(v) => v.mode,
            _ => NoteMode::Render,
        };
        let base_view = match &self.body {
            Body::Vues(v) => v.state.view,
            _ => 0,
        };
        ViewState { path: self.path.clone(), mode, scroll: self.scroll, base_view }
    }

    /// Comes back to a mode and a place (the history)
    pub fn restore(&mut self, view: &ViewState) {
        self.set_scroll = Some(view.scroll);
        self.scroll = view.scroll;
        if let Body::Vues(v) = &mut self.body {
            v.state.view = view.base_view;
            v.mode = if view.mode == NoteMode::Source { NoteMode::Source } else { NoteMode::Render };
            if v.mode == NoteMode::Source {
                v.source = Source::open(&self.path);
            }
        }
        if let Body::Markdown { text, mode, notes } = &mut self.body {
            *mode = view.mode;
            if view.mode == NoteMode::Edit || view.mode == NoteMode::Source {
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
            Body::Vues(v) => {
                v.message = Some((line, std::time::Instant::now()));
                true
            }
            _ => false,
        }
    }

    /// What was typed in the Properties block and is not written yet goes to the file (the window closes)
    pub fn finish(&mut self) {
        match &mut self.body {
            Body::Markdown { notes, .. } => notes.finish(),
            Body::Vues(v) => {
                if let Some(line) = v.leave() {
                    LEFT.lock().unwrap_or_else(|e| e.into_inner()).push(line);
                }
            }
            _ => {}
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
            #[cfg(feature = "pdf")]
            Body::Pdf(p) => {
                // same page, zoom, rotation and scroll: the view keeps its place
                let new = open_pdf(&self.path);
                p.view.replace_doc(Some(new.clone()));
                p.doc = new;
                p.outline = None;
            }
            Body::Vues(v) => v.reload(),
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
    match (viewer.requested.take(), &mut viewer.body) {
        (Some(wanted), Body::Markdown { mode, .. }) => *mode = wanted,
        (Some(wanted), Body::Vues(v)) => v.set_mode(wanted),
        _ => {}
    }
    // the name of the file and the close button are in the topbar of the window
    #[cfg(feature = "pdf")]
    {
        ui.horizontal_wrapped(|ui| {
            if let Body::Pdf(p) = &mut viewer.body {
                pdf_bar(ui, p);
            }
        });
    }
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
                if before == NoteMode::Edit || before == NoteMode::Source {
                    notes.edit_stop(text);
                }
                if *mode == NoteMode::Edit {
                    notes.edit_start(text);
                } else if *mode == NoteMode::Source {
                    notes.edit_start(text);
                }
            }
            if *mode == NoteMode::Source {
                notes.tick(ui.ctx(), dark, text); // a body that waits is written
                notes.edit_source(ui, text, "viewer-source");
            } else {
                let options = MarkdownOptions {
                    max_width: Some(if crate::notes::narrow_column() { 640.0 } else { 820.0 }),
                    align: 0.5,
                    policies: markdown::Policies { table: if crate::notes::scroll_overflow() { TableFit::Scroll } else { TableFit::Reformat }, code_wide: false, image_wide: false, mermaid_wide: false },
                    heading_numbers: crate::notes::heading_numbers(),
                    fold_sections: crate::notes::fold_sections(),
                    floating_toc: crate::notes::floating_toc(),
                    fold_key: Some(path.to_string_lossy().into_owned()),
                    ..Default::default()
                };
                // the Properties block of the front matter above the body, which is shown without it
                // the Properties block is for the Édition mode: the Rendu shows the note, not its front matter
                let shown = if *mode == NoteMode::Edit {
                    let shown = notes.show(ui, text);
                    ui.add_space(notes.edit_gap(dark));
                    shown
                } else {
                    notes.show_without_properties(ui.ctx(), text)
                };
                if *mode != NoteMode::Edit {
                    notes.conflict_ui(ui, text); // the choice is offered in the Rendu mode too
                }
                if *mode == NoteMode::Edit {
                    notes.edit_body(ui, text, core, &mut out.opens);
                    let (opens, written) = crate::vuesbody::take_embedded();
                    out.opens.extend(opens);
                    out.db_written |= written;
                } else {
                    let mut body_options = NoteBodyOptions::new(format!("reader {}", path.display()));
                    body_options.markdown = options;
                    body_options.max_depth = crate::sheets::try_number("note_embed_depth", dark).unwrap_or(5.0) as usize;
                    body_options.refresh = std::time::Duration::from_secs_f32(crate::sheets::try_number("note_embed_refresh", dark).unwrap_or(1.0));
                    body_options.vues_label = "Vues".into();
                    body_options.vues_renderer = Some(Box::new(|ui, path, section, height| crate::vuesbody::show_embedded(ui, path, section, height)));
                    body_options.missing_text = "Introuvable".into();
                    body_options.circular_text = "Intégration circulaire".into();
                    body_options.too_deep_text = "Intégration trop profonde".into();
                    // the scroll offset belongs to the file: it is kept when the file is read again
                    let mut area = egui::ScrollArea::vertical().id_salt(("viewer-md", &path)).auto_shrink([false, false]);
                    if let Some(y) = set_scroll {
                        area = area.vertical_scroll_offset(y);
                    }
                    let _ = markdown::toc_take();
                    let result = area.show(ui, |ui| {
                        notelinks::with_index(&path, core, dark, |index| note_view::note_body(ui, &mut notes.body_state, &shown, &path, index, &body_options))
                    });
                    scroll = result.state.clamped_offset().y;
                    // the round button of the table of contents: a click goes to the heading
                    let toc_items = markdown::toc_take();
                    if crate::notes::floating_toc() {
                        if let Some(k) = viewer.toc.show(ui, result.inner_rect, scroll, &toc_items) {
                            viewer.set_scroll = Some((scroll + toc_items[k].y - result.inner_rect.top() - 8.0).max(0.0));
                            ui.ctx().request_repaint();
                        }
                    }
                    out.opens = result.inner.opens;
                    let (opens, written) = crate::vuesbody::take_embedded();
                    out.opens.extend(opens);
                    out.db_written |= written;
                }
            }
        }
        Body::Code { text, lang } => markdown::code_view(ui, text, lang, true, "viewer-code"),
        Body::Image => {
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                ui.add(egui::Image::new(crate::app::file_uri(&path)).max_width(ui.available_width()));
            });
        }
        #[cfg(feature = "pdf")]
        Body::Pdf(p) => pdf_body(ui, p),
        Body::Vues(v) => {
            crate::vuesbody::show(v, ui, &mut out.opens);
            out.db_written = std::mem::take(&mut v.written);
        }
    }
    viewer.scroll = scroll;
    if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) && !ui.ctx().text_edit_focused() {
        out.close = true;
    }
    out
}

/// The Source mode of a `.vues`. True when the text was saved (the view has to read it again)
pub(crate) fn source_ui(ui: &mut egui::Ui, source: &mut Option<Source>, message: &mut Option<(String, std::time::Instant)>, path: &Path) -> bool {
    let mut saved = false;
    let Some(src) = source.as_mut() else { return false };
    if src.text != src.checked {
        src.errors = src.validate();
        src.checked = src.text.clone();
    }
    let mut save = None;
    let mut reload = false;
    ui.horizontal(|ui| {
        if ui.add_enabled(src.dirty(), egui::Button::new("Enregistrer")).clicked() {
            save = Some(false);
        }
        if src.conflict {
            ui.label(RichText::new("Le fichier a changé sur le disque").color(crate::app::ERROR_COLOR));
            if ui.button("Écraser avec ma saisie").clicked() {
                save = Some(true);
            }
            if ui.button("Recharger le fichier").clicked() {
                reload = true;
            }
        }
    });
    if let Some((line, since)) = message.as_ref() {
        if since.elapsed().as_secs_f32() < MESSAGE_SECONDS {
            ui.label(RichText::new(line).color(crate::app::ERROR_COLOR));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        } else {
            *message = None;
        }
    }
    if let Some(overwrite) = save {
        match src.save(path, overwrite) {
            Ok(()) => {
                *message = None;
                saved = true;
            }
            Err(line) => *message = Some((line, std::time::Instant::now())),
        }
    }
    if reload {
        src.reload(path);
        *message = None;
    }
    if !src.errors.is_empty() {
        egui::Panel::bottom("base-source-errors").show(ui, |ui| {
            for (line, col, message) in src.errors.iter().take(MAX_ERRORS) {
                ui.label(RichText::new(format!("Ligne {line}, col {col} : {message}")).color(crate::app::ERROR_COLOR));
            }
        });
    }
    egui::ScrollArea::vertical().id_salt(("base-source", path)).auto_shrink([false, false]).show(ui, |ui| {
        let rows = ((ui.available_height() / 15.0) as usize).max(6);
        ui.add(egui::TextEdit::multiline(&mut src.text).code_editor().desired_width(f32::INFINITY).desired_rows(rows));
    });
    saved
}

#[cfg(feature = "pdf")]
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

#[cfg(feature = "pdf")]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_of_a_vues_is_saved_only_over_the_disk_it_started_from_and_keeps_crlf() {
        let dir = std::env::temp_dir().join(format!("finder-source-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.vues");
        std::fs::write(&path, "views:\r\n  - type: table\r\n").unwrap();
        let mut src = Source::open(&path).unwrap();
        src.text.push_str("    name: T\n");
        src.save(&path, false).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "views:\r\n  - type: table\r\n    name: T\r\n");
        // the disk changes under the typing: not written, the person chooses
        std::fs::write(&path, "views: []\n").unwrap();
        src.text.push_str("x\n");
        let error = src.save(&path, false).unwrap_err();
        assert!(src.conflict && error.contains("non modifiée"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "views: []\n");
        src.save(&path, true).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().ends_with("x\r\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_vues_source_is_never_written_over_a_moved_disk_and_a_draft_is_never_named_vues() {
        let dir = std::env::temp_dir().join(format!("finder-vues-source-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v.vues");
        std::fs::write(&path, "version: 1\nviews: []\n").unwrap();
        let mut src = Source::open(&path).unwrap();
        src.text.push_str("# a\n");
        std::fs::write(&path, "version: 1\n# moved\n").unwrap();
        assert!(src.save(&path, false).is_err() && src.conflict);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "version: 1\n# moved\n");
        // the errors are those of a `.vues`
        src.text = "a: [".into();
        assert!(!src.validate().is_empty());
        // left with typing that does not read: kept aside, as a .txt
        let mut body = crate::vuesbody::VuesBody::new(&path);
        body.set_mode(NoteMode::Source);
        body.source.as_mut().unwrap().text = "a: [bad".into();
        let line = body.leave().unwrap();
        assert!(line.contains("gardée"), "{line}");
        let kept: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n != "v.vues").collect();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].starts_with("v.vues (saisie non enregistrée ") && kept[0].ends_with(").txt"), "{kept:?}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "version: 1\n# moved\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finishing_a_viewer_with_a_source_that_is_not_saved_writes_or_keeps_it_as_on_quit() {
        let dir = std::env::temp_dir().join(format!("finder-exit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.vues");
        std::fs::write(&path, "views: []\n").unwrap();
        let mut body = crate::vuesbody::VuesBody::new(&path);
        body.set_mode(NoteMode::Source);
        body.source.as_mut().unwrap().text = "views: [bad".into();
        let mut viewer = Viewer { path: path.clone(), body: Body::Vues(Box::new(body)), scroll: 0.0, set_scroll: None, toc: Default::default(), requested: None };
        let _ = take_left_messages();
        viewer.finish(); // what `on_exit` calls through `finish_notes`
        assert!(take_left_messages().iter().any(|l| l.contains("gardée")));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "views: []\n");
        assert!(std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(").txt")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
