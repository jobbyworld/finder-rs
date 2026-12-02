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

use pyegui_core::base_view::{self, BaseTexts, BaseViewOptions, BaseViewState};
use pyegui_core::note_view::{self, NoteBodyOptions, OpenRequest};

use crate::model::{self, NoteMode, ViewState};
use crate::notes::NoteEditor;
use crate::notelinks;

pub enum Body {
    Markdown { text: String, mode: NoteMode, notes: Box<NoteEditor> },
    Code { text: String, lang: String },
    Image,
    Pdf(Box<PdfBody>),
    Base(Box<BaseBody>),
    Vues(Box<crate::vuesbody::VuesBody>),
}

/// A `.base`: the state of its view (the tab shown, the table) and the line about the last write
pub struct BaseBody {
    state: BaseViewState,
    message: Option<(String, std::time::Instant)>,
    /// Vue (Render) or Source
    mode: NoteMode,
    path: PathBuf,
    /// the text of the Source mode: kept while it holds typing that is not saved
    source: Option<Source>,
}

/// The text of a `.base` in the Source mode. It is written only by the "Enregistrer" button, and only when the disk is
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
    /// a `.vues` (its errors come from `vues::validate`), else a `.base`
    vues: bool,
    /// a markdown note: no errors to show
    markdown: bool,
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

impl BaseBody {
    /// The Source is left (the viewer closes, the app quits): typing that is not saved is written when the file reads
    /// back as a base and the disk is what it started from; else it goes to a file next to the base that is NOT a
    /// `.base` (a broken base must not land in the vault as one). Says what happened
    fn leave(&mut self) -> Option<String> {
        leave_source(&mut self.source, &self.path)
    }
}

/// What `BaseBody::leave` does, for a `.base` or a `.vues`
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

impl Drop for BaseBody {
    fn drop(&mut self) {
        if let Some(line) = self.leave() {
            LEFT.lock().unwrap_or_else(|e| e.into_inner()).push(line);
        }
    }
}

const CONFLICT: &str = "le fichier a changé sur le disque";
const MAX_ERRORS: usize = 6;

impl Source {
    pub(crate) fn open(path: &Path) -> Option<Source> {
        let raw = std::fs::read_to_string(path).ok()?;
        let text = raw.replace("\r\n", "\n");
        let vues = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vues"));
        let markdown = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"));
        Some(Source { crlf: raw.contains("\r\n"), disk: text.clone(), text, conflict: false, checked: String::new(), errors: Vec::new(), vues, markdown })
    }

    /// The errors of the text as its kind of file reads it: (line, column, message)
    fn validate(&self) -> Vec<(usize, usize, String)> {
        if self.markdown {
            Vec::new()
        } else if self.vues {
            pyegui_core::vues::validate(&self.text).into_iter().map(|e| (e.line, e.col, e.message)).collect()
        } else {
            pyegui_core::base_edit::validate(&self.text).into_iter().map(|e| (e.line, e.col, e.message)).collect()
        }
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
        let result = crate::basewrite::write_guarded(path, |now| {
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
    /// the headings of a markdown note are numbered, and its `[TOC]` lines are made (set by the app each frame)
    pub number_headings: bool,
    pub toc: bool,
    /// a heading to scroll to (its id) and the line of the body to show in the Édition mode: asked by the Sommaire pane
    scroll_heading: Option<String>,
    scroll_line: Option<usize>,
    /// the headings of the text shown, with the hash of the text they were read from
    outline: Option<(u64, Vec<pyegui_core::md_outline::Heading>)>,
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

fn open_pdf(path: &Path) -> Arc<Mutex<PdfDocument>> {
    Arc::new(Mutex::new(PdfDocument::open(path.to_string_lossy().into_owned(), None, false)))
}

/// True when the viewer shows this kind of file (PDF, image, markdown, text)
pub fn can_view(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    path.is_file() && (ext == "pdf" || matches!(ext.as_str(), "md" | "markdown" | "base" | "vues") || model::is_image(path) || model::is_text(path))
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
        } else if ext == "base" {
            Body::Base(Box::new(BaseBody { state: BaseViewState::new(), message: None, mode: NoteMode::Render, path: path.to_path_buf(), source: None }))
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
        Some(Viewer { path: path.to_path_buf(), body, scroll: 0.0, set_scroll: None, requested: None, number_headings: false, toc: true, scroll_heading: None, scroll_line: None, outline: None })
    }

    /// The mode of the note shown (None when the viewer shows no markdown note): what the topbar offers to change
    /// The headings of the markdown shown (what is typed included), numbered like the view if it is: empty for another file
    pub fn outline(&mut self) -> Vec<pyegui_core::md_outline::Heading> {
        use std::hash::{Hash, Hasher};
        let Body::Markdown { text, notes, .. } = &self.body else { return Vec::new() };
        let shown = notes.shown(text);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        shown.hash(&mut hasher);
        self.number_headings.hash(&mut hasher);
        let key = hasher.finish();
        if let Some((k, headings)) = &self.outline {
            if *k == key {
                return headings.clone();
            }
        }
        let mut headings = pyegui_core::md_outline::headings(&shown);
        if self.number_headings {
            pyegui_core::md_outline::number(&mut headings, Default::default());
        }
        self.outline = Some((key, headings.clone()));
        headings
    }

    /// Brings a heading into view: in Vue by its id, in Édition by its line
    pub fn goto_heading(&mut self, slug: &str, line: usize) {
        if let Body::Markdown { text, notes, .. } = &self.body {
            self.scroll_heading = Some(slug.to_owned());
            self.scroll_line = Some(NoteEditor::body_line(&notes.shown(text), line));
        }
    }

    pub fn note_mode(&self) -> Option<NoteMode> {
        match &self.body {
            Body::Markdown { mode, .. } => Some(self.requested.unwrap_or(*mode)),
            Body::Base(b) => Some(self.requested.map_or(b.mode, |m| if m == NoteMode::Source { m } else { NoteMode::Render })),
            Body::Vues(v) => Some(self.requested.map_or(v.mode, |m| if m == NoteMode::Source { m } else { NoteMode::Render })),
            _ => None,
        }
    }

    /// The viewer shows a `.base` or a `.vues`: two modes (Vue, Source)
    pub fn is_base(&self) -> bool {
        matches!(self.body, Body::Base(_) | Body::Vues(_))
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
            Body::Base(b) => b.mode,
            Body::Vues(v) => v.mode,
            _ => NoteMode::Render,
        };
        let base_view = match &self.body {
            Body::Base(b) => b.state.view,
            Body::Vues(v) => v.state.view,
            _ => 0,
        };
        ViewState { path: self.path.clone(), mode, scroll: self.scroll, base_view }
    }

    /// Comes back to a mode and a place (the history)
    pub fn restore(&mut self, view: &ViewState) {
        self.set_scroll = Some(view.scroll);
        self.scroll = view.scroll;
        if let Body::Base(b) = &mut self.body {
            b.state.view = view.base_view;
            b.mode = if view.mode == NoteMode::Source { NoteMode::Source } else { NoteMode::Render };
            if b.mode == NoteMode::Source {
                b.source = Source::open(&self.path);
            }
        }
        if let Body::Vues(v) = &mut self.body {
            v.state.view = view.base_view;
            v.mode = if view.mode == NoteMode::Source { NoteMode::Source } else { NoteMode::Render };
            if v.mode == NoteMode::Source {
                v.source = Source::open(&self.path);
            }
        }
        if let Body::Markdown { text, mode, notes } = &mut self.body {
            *mode = view.mode;
            if matches!(view.mode, NoteMode::Edit | NoteMode::Live) {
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
            Body::Base(b) => {
                b.message = Some((line, std::time::Instant::now()));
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
            Body::Markdown { notes, .. } => {
                notes.finish();
                if let Some(line) = leave_source(&mut notes.source, &self.path) {
                    LEFT.lock().unwrap_or_else(|e| e.into_inner()).push(line);
                }
            }
            Body::Base(b) => {
                if let Some(line) = b.leave() {
                    LEFT.lock().unwrap_or_else(|e| e.into_inner()).push(line);
                }
            }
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
            Body::Pdf(p) => {
                // same page, zoom, rotation and scroll: the view keeps its place
                let new = open_pdf(&self.path);
                p.view.replace_doc(Some(new.clone()));
                p.doc = new;
                p.outline = None;
            }
            // the view reads the base and the notes again by itself; the Source shows the disk unless it holds typing
            Body::Base(b) => {
                if b.source.as_ref().is_some_and(|s| !s.dirty()) {
                    if let Some(s) = b.source.as_mut() {
                        s.reload(&self.path);
                    }
                }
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
        (Some(wanted), Body::Base(b)) => {
            let wanted = if wanted == NoteMode::Source { NoteMode::Source } else { NoteMode::Render };
            if wanted != b.mode {
                b.mode = wanted;
                if wanted == NoteMode::Source {
                    if b.source.is_none() {
                        b.source = Source::open(&viewer.path);
                    }
                } else {
                    // back to the view: typing that is not saved stays in the Source; the view reads the disk
                    if b.source.as_ref().is_some_and(|s| !s.dirty()) {
                        b.source = None;
                    }
                    b.state.invalidate();
                }
            }
        }
        _ => {}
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
    let (number_headings, toc) = (viewer.number_headings, viewer.toc);
    let scroll_heading = viewer.scroll_heading.take();
    let scroll_line = viewer.scroll_line.take();
    match &mut viewer.body {
        Body::Markdown { text, mode, notes } => {
            if let Some(before) = mode_before.filter(|b| b != mode) {
                // the typing goes to the file before the mode changes; Édition starts from what waits
                if matches!(before, NoteMode::Edit | NoteMode::Live) {
                    notes.edit_stop(text);
                    notes.live.reset();
                }
                if before == NoteMode::Source {
                    // what was typed in the file goes to the disk, and the note is read again from it
                    if let Some(line) = leave_source(&mut notes.source, &path) {
                        push_left(line);
                    }
                    if let Ok(read) = std::fs::read_to_string(&path) {
                        *text = read;
                    }
                }
                if matches!(*mode, NoteMode::Edit | NoteMode::Live) {
                    notes.edit_start(text);
                } else if *mode == NoteMode::Source {
                    notes.flush_now(text);
                }
            }
            if *mode == NoteMode::Source {
                notes.tick(ui.ctx(), dark, text); // a body that waits is written, and the file is shown as it is
                if notes.source.is_none() {
                    notes.source = Source::open(&path);
                }
                source_ui(ui, &mut notes.source, &mut notes.source_message, &path);
            } else {
                let options = MarkdownOptions {
                    max_width: Some(820.0),
                    align: 0.5,
                    policies: markdown::Policies { table: TableFit::Reformat, code_wide: false, image_wide: false, mermaid_wide: false },
                    number_headings: number_headings.then(Default::default),
                    toc,
                    scroll_to: scroll_heading,
                    ..Default::default()
                };
                // the Properties block of the front matter above the body, which is shown without it
                let shown = notes.show(ui, text);
                ui.add_space(notes.edit_gap(dark));
                if !matches!(*mode, NoteMode::Edit | NoteMode::Live) {
                    notes.conflict_ui(ui, text); // the choice is offered in the Rendu mode too
                }
                if *mode == NoteMode::Edit {
                    notes.scroll_line = scroll_line;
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
                    if *mode == NoteMode::Live {
                        // each block of the note is drawn by itself, and a click on it turns it into a field
                        let live = pyegui_core::note_live::LiveOptions {
                            number: body_options.markdown.number_headings,
                            toc: body_options.markdown.toc,
                            toc_depth: body_options.markdown.toc_depth,
                            new_block_text: "Cliquer pour écrire…".into(),
                            style: None,
                        };
                        body_options.markdown.number_headings = None;
                        body_options.markdown.toc = false;
                        let mut offset = scroll;
                        let mut opens = Vec::new();
                        notes.live_body(ui, text, |ui, body, state| {
                            let result = area.show(ui, |ui| {
                                notelinks::with_index(&path, core, dark, |index| pyegui_core::note_live::note_live(ui, state, body, &path, index, &body_options, &live))
                            });
                            offset = result.state.clamped_offset().y;
                            opens = result.inner.opens;
                            result.inner.body
                        });
                        scroll = offset;
                        out.opens = opens;
                    } else {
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
        }
        Body::Code { text, lang } => markdown::code_view(ui, text, lang, true, "viewer-code"),
        Body::Image => {
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                ui.add(egui::Image::new(crate::app::file_uri(&path)).max_width(ui.available_width()));
            });
        }
        Body::Pdf(p) => pdf_body(ui, p),
        Body::Base(b) => base_body(ui, b, &path, core, &mut out),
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

/// The texts of the view of a base
fn base_texts() -> BaseTexts {
    BaseTexts {
        loading: "Lecture des notes…".into(),
        no_rows: "Aucune note ne correspond".into(),
        foreign_view: "Vue de type {kind}, affichée en tableau".into(),
        empty_group: "(vide)".into(),
        count: "{n} notes".into(),
        excluded: "{n} notes écartées par un filtre en erreur".into(),
        properties: "Propriétés".into(),
        sort: "Trier".into(),
        group: "Grouper".into(),
        filters: "Filtres".into(),
        formulas: "Formules".into(),
        view_options: "Vue".into(),
        new_note: "Nouvelle note".into(),
        new_note_hint: "Nom de la note".into(),
        invalid_note_name: "Nom de note invalide".into(),
        create: "Créer".into(),
        cancel: "Annuler".into(),
        add: "Ajouter".into(),
        remove: "Retirer".into(),
        hide: "Masquer".into(),
        add_property: "Ajouter une propriété".into(),
        add_sort: "Ajouter un tri".into(),
        ascending: "Croissant".into(),
        descending: "Décroissant".into(),
        none: "Aucun".into(),
        all_of: "Toutes les conditions".into(),
        any_of: "Au moins une condition".into(),
        none_of: "Aucune des conditions".into(),
        condition_hint: "Expression, ex. status == \"todo\"".into(),
        add_condition: "Ajouter une condition".into(),
        add_group: "Ajouter un groupe".into(),
        view_filters: "Filtres de cette vue".into(),
        global_filters: "Filtres de toutes les vues".into(),
        show_column: "Afficher la colonne".into(),
        invalid_name: "Nom invalide".into(),
        name_exists: "Ce nom existe déjà".into(),
        delete_formula: "Supprimer la formule".into(),
        add_formula: "Ajouter une formule".into(),
        formula_name_hint: "Nom".into(),
        formula_expr_hint: "Formule".into(),
        preview_busy: "Calcul…".into(),
        view_name: "Nom de la vue".into(),
        view_type: "Type".into(),
        type_table: "Tableau".into(),
        type_cards: "Cartes".into(),
        type_list: "Liste".into(),
        limit: "Limite".into(),
        no_limit: "Sans limite".into(),
        duplicate: "Dupliquer".into(),
        copy_suffix: " (copie)".into(),
        new_view: "Nouvelle vue".into(),
        new_view_name: "Vue".into(),
        delete_view: "Supprimer la vue".into(),
        confirm_delete: "Supprimer ?".into(),
        add_item_hint: "Ajouter…".into(),
        remove_item: "Retirer".into(),
    }
}

/// A base: the view of the core, then each cell edited is written to its note (`basewrite`), only when the person
/// edited it; what is refused or fails is said in a line above the view
fn base_body(ui: &mut egui::Ui, b: &mut BaseBody, path: &Path, core: &Arc<Mutex<Core>>, out: &mut Shown) {
    let dark = ui.visuals().dark_mode;
    if b.mode == NoteMode::Source && b.source.is_none() {
        b.source = Source::open(path);
    }
    if b.mode == NoteMode::Source && b.source.is_some() {
        source_body(ui, b, path);
        return;
    }
    if let Some((line, since)) = &b.message {
        if since.elapsed().as_secs_f32() < MESSAGE_SECONDS {
            ui.label(RichText::new(line).color(crate::app::ERROR_COLOR));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        } else {
            b.message = None;
        }
    }
    let mut options = BaseViewOptions::new(format!("base {}", path.display()));
    options.texts = base_texts();
    let result = notelinks::with_index(path, core, dark, |index| base_view::base_view(ui, &mut b.state, path, None, index, &options));
    out.opens = result.opens;
    let mut lines = Vec::new();
    for rejected in &result.rejected {
        lines.push(format!("Valeur refusée pour « {} » : {}", rejected.key, rejected.reason));
    }
    // a cell edited is written at once; the state is invalidated only after a write that succeeded
    let mut written = false;
    for change in &result.changes {
        match crate::basewrite::write_change(change) {
            Ok(_) => written = true,
            Err(line) => lines.push(line),
        }
    }
    // the configuration edited in the view: one write for the edits of the frame, the view shows the disk after it
    if !result.config.is_empty() {
        if let Err(line) = crate::basewrite::write_config(path, &result.config) {
            lines.push(line);
            b.state.drop_overlay(); // the view shows the disk, not the edit that was refused
        }
        written = true;
    }
    if let Some(request) = &result.create {
        match crate::basewrite::create_note(request) {
            Ok(file) => {
                notelinks::refresh(path, core);
                out.opens.push(OpenRequest { path: Some(file), name: request.name.clone(), heading: None, block: None });
                written = true;
            }
            Err(line) => lines.push(line),
        }
    }
    if written {
        b.state.invalidate();
    }
    if !lines.is_empty() {
        b.message = Some((lines.join(" ; "), std::time::Instant::now()));
    }
}

/// The Source mode of a base: the text in a code editor, "Enregistrer", the choice after a conflict, and the errors
/// of the file under the editor (`Ligne {line}, col {col} : {message}`, six at most)
fn source_body(ui: &mut egui::Ui, b: &mut BaseBody, path: &Path) {
    if source_ui(ui, &mut b.source, &mut b.message, path) {
        b.state.invalidate(); // the view shows what was saved
    }
}

/// The Source mode of a `.base` or of a `.vues`. True when the text was saved (the view has to read it again)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_of_a_base_is_saved_only_over_the_disk_it_started_from_and_keeps_crlf() {
        let dir = std::env::temp_dir().join(format!("finder-source-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.base");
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

    fn body(path: &Path) -> BaseBody {
        BaseBody { state: BaseViewState::new(), message: None, mode: NoteMode::Source, path: path.to_path_buf(), source: Source::open(path) }
    }

    #[test]
    fn typing_left_in_the_source_is_saved_when_it_reads_back_else_kept_beside_and_never_as_a_base() {
        let dir = std::env::temp_dir().join(format!("finder-leave-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.base");
        std::fs::write(&path, "views:\n  - type: table\n").unwrap();
        // a text that reads back as a base: written
        let mut b = body(&path);
        b.source.as_mut().unwrap().text.push_str("    name: T\n");
        assert!(b.leave().unwrap().contains("enregistré"));
        assert!(std::fs::read_to_string(&path).unwrap().ends_with("name: T\n"));
        // a broken text: the file is not touched, the text goes to a file that is not a .base
        let before = std::fs::read_to_string(&path).unwrap();
        let mut b = body(&path);
        b.source.as_mut().unwrap().text = "views: [unclosed\n".into();
        let line = b.leave().unwrap();
        assert!(line.contains("gardée"), "{line}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        let kept: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n != "a.base").collect();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].ends_with(".txt") && !kept[0].ends_with(".base"), "{kept:?}");
        // the disk changed under valid typing: kept beside, the disk is not written over
        let mut b = body(&path);
        b.source.as_mut().unwrap().text.push_str("    limit: 3\n");
        std::fs::write(&path, "views: []\n").unwrap();
        assert!(b.leave().unwrap().contains("gardée"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "views: []\n");
        // nothing typed: nothing said; dropped with typing: the line goes to the status
        let mut b = body(&path);
        assert!(b.leave().is_none());
        let mut b = body(&path);
        b.source.as_mut().unwrap().text = "views: [bad".into();
        drop(b);
        assert!(take_left_messages().iter().any(|l| l.contains("gardée")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_vues_source_is_never_written_over_a_moved_disk_and_a_draft_is_never_named_vues() {
        let dir = std::env::temp_dir().join(format!("finder-vues-source-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v.vues");
        std::fs::write(&path, "version: 1\nviews: []\n").unwrap();
        let mut src = Source::open(&path).unwrap();
        assert!(src.vues);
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
        let path = dir.join("a.base");
        std::fs::write(&path, "views: []\n").unwrap();
        let mut viewer = Viewer { path: path.clone(), body: Body::Base(Box::new(body(&path))), scroll: 0.0, set_scroll: None, requested: None, number_headings: false, toc: true, scroll_heading: None, scroll_line: None, outline: None };
        if let Body::Base(b) = &mut viewer.body {
            b.source.as_mut().unwrap().text = "views: [bad".into();
        }
        let _ = take_left_messages();
        viewer.finish(); // what `on_exit` calls through `finish_notes`
        assert!(take_left_messages().iter().any(|l| l.contains("gardée")));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "views: []\n");
        assert!(std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(").txt")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
