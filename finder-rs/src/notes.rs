//! The "Propriétés" block of a markdown note (its front matter).
//!
//! What is typed is kept as a list of changes bound to the path of the note, and written to the file a moment
//! after the last one (and when the note is left: the editor is dropped), applied to the text the disk has then,
//! so an edit made by another program meanwhile is not lost. The block itself is `finder_notes::note_properties`.
//!
//! The body typed in the "Édition" mode goes through the same queue (one pending body next to the changes of the
//! properties, bound to the path, written after the same debounce, with the same guards). It is written only when the
//! body of the disk is still the one the typing started from; else it is a conflict, the person chooses ("Écraser avec
//! ma saisie" / "Recharger le fichier"), and a typing that cannot be written when the note is left goes to a file
//! next to the note.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32};
use finder_notes::embed::body_with_front;
use finder_notes::frontmatter::{self, PropType, Value};
use finder_notes::note_view::OpenRequest;
use finder_files::watcher::Core;
use finder_notes::note_properties::{self, NoteChange, NotePropertiesOptions, NotePropertiesState};
use finder_store::guarded_write::{read_twice, write_atomic};

use crate::sheets;

/// The values of `APP_STYLE` (the sheet, in its "app" section, may give others)
const MAX_HEIGHT: f32 = 360.0;
const ROW_HEIGHT: f32 = 28.0;
const DEBOUNCE: f32 = 0.6;
const GAP: f32 = 8.0;
const SCAN_FILES: f32 = 300.0;
const EDIT_GAP: f32 = 6.0;
const DANGER: Color32 = Color32::from_rgb(0xdc, 0x3c, 0x3c);

/// The types chosen for notes that are in no vault: kept in memory
/// The headings of the notes are numbered in the margin (`Affichage > Numéroter les titres`), kept between two runs
static HEADING_NUMBERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The sections of the headings can be folded
static FOLD_SECTIONS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn heading_numbers() -> bool {
    HEADING_NUMBERS.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn fold_sections() -> bool {
    FOLD_SECTIONS.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_heading_numbers(on: bool) {
    HEADING_NUMBERS.store(on, std::sync::atomic::Ordering::Relaxed);
}
/// A round button opens the table of contents while a note is scrolled in the editor
static FLOATING_TOC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn floating_toc() -> bool {
    FLOATING_TOC.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_floating_toc(on: bool) {
    FLOATING_TOC.store(on, std::sync::atomic::Ordering::Relaxed);
}
/// The block of the properties above the body of a note (`Notes > Bloc Propriétés dans la note`): off, the properties
/// pane is the one list of the properties (it shows the keys of the front matter, marked « dans le fichier »)
static PROPERTIES_BLOCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The panes are hidden: the block is shown whatever the setting, it is then the only place of the properties
static PANES_HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn properties_block() -> bool {
    PROPERTIES_BLOCK.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_properties_block(on: bool) {
    PROPERTIES_BLOCK.store(on, std::sync::atomic::Ordering::Relaxed);
}
pub fn set_panes_hidden(hidden: bool) {
    PANES_HIDDEN.store(hidden, std::sync::atomic::Ordering::Relaxed);
}
fn block_shown() -> bool {
    properties_block() || PANES_HIDDEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// The text of the notes is in a column of 640 points (`Notes > Colonne 640 px`)
static NARROW_COLUMN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// What is wider than the column scrolls instead of shrinking
static SCROLL_OVERFLOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn narrow_column() -> bool {
    NARROW_COLUMN.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_narrow_column(on: bool) {
    NARROW_COLUMN.store(on, std::sync::atomic::Ordering::Relaxed);
}
pub fn scroll_overflow() -> bool {
    SCROLL_OVERFLOW.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_scroll_overflow(on: bool) {
    SCROLL_OVERFLOW.store(on, std::sync::atomic::Ordering::Relaxed);
}
pub fn set_fold_sections(on: bool) {
    FOLD_SECTIONS.store(on, std::sync::atomic::Ordering::Relaxed);
}

static LOOSE_TYPES: Mutex<Option<HashMap<String, PropType>>> = Mutex::new(None);

/// What egui-md asks of the vault: does a note exist (the color of a link), the text of a note to embed
struct VaultHost {
    path: PathBuf,
    core: Arc<Mutex<Core>>,
    dark: bool,
}

impl egui_md::WikiHost for VaultHost {
    fn exists(&self, target: &str) -> Option<bool> {
        if target.is_empty() {
            return Some(true); // `[[#Heading]]`: this note
        }
        Some(crate::notelinks::with_index(&self.path, &self.core, self.dark, |index| finder_notes::embed::LinkIndex::resolve(index, target, Some(&self.path)).is_some()))
    }
}

/// The files embedded in a note of the Édition mode that are drawn, not linked: a `.vues` by the views of the
/// viewer, a PDF as an excerpt of a page (`![[doc.pdf#page=3&viewrect=72,100,300,200|400]]`, see `finder_pdf::pdf_excerpt`)
struct FileEmbeds;

thread_local! {
    /// the excerpts of PDF clicked since the editor was last drawn: the file, and the page and zone of the link
    static PDF_CLICKS: RefCell<Vec<OpenRequest>> = const { RefCell::new(Vec::new()) };
}

impl egui_md::EmbedHost for FileEmbeds {
    fn handles(&self, ext: &str) -> bool {
        ext == "vues" || (cfg!(feature = "pdf") && ext == "pdf")
    }
    fn show(&self, ui: &mut egui::Ui, cx: &egui_md::EmbedCtx<'_>) {
        let Some(path) = cx.path.as_deref().filter(|p| p.is_file()) else {
            ui.label("Introuvable");
            return;
        };
        #[cfg(feature = "pdf")]
        if cx.ext == "pdf" {
            let response = finder_pdf::pdf_excerpt::show(ui, path, cx.section, cx.size);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let page = finder_pdf::pdf_excerpt::Excerpt::parse(cx.section).map(|e| e.page).unwrap_or(1);
            let response = response.on_hover_text(format!("{name}, page {page} : un clic l’ouvre")).on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                let request = OpenRequest { path: Some(path.to_path_buf()), name, heading: cx.section.map(str::to_owned), block: None };
                PDF_CLICKS.with_borrow_mut(|c| c.push(request));
            }
            return;
        }
        // the height of the link: `|400` in points, `|auto` is 0
        let height = match cx.height {
            egui_md::EmbedHeight::Default => None,
            egui_md::EmbedHeight::Auto => Some(0),
            egui_md::EmbedHeight::Points(h) => Some(h.round().max(1.0) as u32),
        };
        crate::vuesbody::show_embedded(ui, path, cx.section, height);
    }
}

/// The notes read for the embeds, kept while their modification time is the same
type EmbedCache = HashMap<PathBuf, (Option<std::time::SystemTime>, Option<String>)>;

fn embed_text(host: &VaultHost, cache: &RefCell<EmbedCache>, name: &str) -> Option<String> {
    let file = crate::notelinks::with_index(&host.path, &host.core, host.dark, |index| finder_notes::embed::LinkIndex::resolve(index, name, Some(&host.path)))?;
    let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    let mut cache = cache.borrow_mut();
    match cache.get(&file) {
        Some((when, text)) if *when == modified => text.clone(),
        _ => {
            let text = std::fs::read_to_string(&file).ok();
            cache.insert(file, (modified, text.clone()));
            text
        }
    }
}

/// A heading as a link names it: case, `-`, `_` and the spaces around ignored (`#plus-bas` is « Plus bas »)
fn heading_key(text: &str) -> String {
    text.trim().trim_start_matches('#').replace(['-', '_'], " ").split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The heading asked by a link: the editor scrolls to the first one of that text; the headings of a note just opened
/// are known after a frame or two, so it is looked for a few frames, then dropped
fn seek_heading(ui: &egui::Ui, editor: &mut egui_md::MarkdownEditor, pending: &mut Option<(String, u8)>) {
    let Some((heading, tries)) = pending.as_mut() else { return };
    let key = heading_key(heading);
    let items = editor.toc_items();
    if let Some(item) = items.iter().find(|t| heading_key(&t.text) == key) {
        editor.scroll_to_heading(item.index);
        *pending = None;
        ui.ctx().request_repaint();
    } else if *tries >= 30 || !items.is_empty() && *tries >= 3 {
        *pending = None;
    } else {
        *tries += 1;
        ui.ctx().request_repaint();
    }
}

/// The request to open what a `[[target#section]]` of egui-md points at
fn open_request(path: &Path, core: &Arc<Mutex<Core>>, dark: bool, link: &str) -> OpenRequest {
    let (name, section) = match link.split_once('#') {
        Some((name, section)) => (name, Some(section)),
        None => (link, None),
    };
    let (heading, block) = match section {
        Some(s) if s.starts_with('^') => (None, Some(s[1..].to_owned())),
        Some(s) if !s.is_empty() => (Some(s.to_owned()), None),
        _ => (None, None),
    };
    let found = if name.is_empty() {
        Some(path.to_owned())
    } else {
        crate::notelinks::with_index(path, core, dark, |index| finder_notes::embed::LinkIndex::resolve(index, name, Some(path)))
    };
    OpenRequest { path: found, name: name.to_owned(), heading, block }
}

pub struct NoteEditor {
    path: PathBuf,
    state: NotePropertiesState,
    /// what was typed and is not written yet (never a `SetType`)
    pending: Vec<NoteChange>,
    since: Instant,
    types: HashMap<String, PropType>,
    vault: Option<PathBuf>,
    suggest: HashMap<String, Vec<String>>,
    /// the note has had a text: a file that then reads empty is not written over
    seen: bool,
    /// the folded sections the editor held at the last frame (see `markdown::folds_before`)
    folds: Vec<usize>,
    message: Option<(String, Instant)>,
    /// the body typed and not written yet (one, the last)
    body: Option<String>,
    /// the body of the disk (line endings as LF) the typing started from
    base: String,
    /// the body field of the "Édition" mode, and what it held at the last frame
    edit_text: String,
    last: String,
    /// the WYSIWYG editor of the body (egui-md) and the text it was last given or gave back
    md: Option<egui_md::MarkdownEditor>,
    md_text: String,
    /// the disk changed under the typing: the body waits for the person to choose
    conflict: bool,
    /// the "Source" mode: the whole file as a text (LF), the text of the disk it started from, what was typed and
    /// is not written yet, and whether the disk changed under it
    src: Option<String>,
    /// the editor of the Source mode: egui-md in source mode, on the whole file (front matter included)
    src_md: Option<egui_md::MarkdownEditor>,
    /// the scroll offset to give back to the editor (the history), and the last one read from it
    pending_scroll: Option<f32>,
    /// a heading to scroll to (a link `#Titre`, `[[Note#Titre]]`), and the frames it was looked for: the headings of
    /// a note just opened are known after its first frame
    pending_heading: Option<(String, u8)>,
    scroll: f32,
    src_base: String,
    src_pending: Option<String>,
    src_conflict: bool,
}

fn norm(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn number(name: &str, default: f32, dark: bool) -> f32 {
    sheets::try_number(name, dark).unwrap_or(default)
}

/// The values already used by the lists of the notes of a folder: none for a big folder
fn suggestions(root: &Path, limit: usize) -> HashMap<String, Vec<String>> {
    let mut found: HashMap<String, Vec<String>> = HashMap::new();
    let mut count = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&folder) else { continue };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if !name.starts_with('.') {
                    stack.push(path);
                }
                continue;
            }
            let lower = name.to_lowercase();
            if !(lower.ends_with(".md") || lower.ends_with(".markdown")) {
                continue;
            }
            count += 1;
            if count > limit {
                return HashMap::new();
            }
            use std::io::Read;
            let mut head = Vec::new();
            if std::fs::File::open(&path).and_then(|f| f.take(16384).read_to_end(&mut head)).is_err() {
                continue;
            }
            let head = String::from_utf8_lossy(&head);
            if !head.starts_with("---") {
                continue;
            }
            for entry in frontmatter::read(&head).entries {
                if let Value::List(items) = entry.value {
                    found.entry(entry.key).or_default().extend(items);
                }
            }
        }
    }
    for values in found.values_mut() {
        values.sort_by_key(|v| v.to_lowercase());
        values.dedup();
    }
    found
}

/// The text with the changes written one by one (the ones that cannot be were refused when they were queued), then
/// the body typed under the properties as they are now
fn apply(text: &str, changes: &[NoteChange], body: Option<&str>) -> String {
    let mut text = text.to_owned();
    for change in changes {
        if let Ok(new) = frontmatter::apply(&text, &note_properties::edits(std::slice::from_ref(change))) {
            text = new;
        }
    }
    match body {
        Some(body) => body_with_front(&text, body),
        None => text,
    }
}

impl NoteEditor {
    pub fn new(path: &Path) -> NoteEditor {
        let vault = frontmatter::find_vault(path);
        let types = match &vault {
            Some(v) => frontmatter::read_types(v),
            None => LOOSE_TYPES.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default(),
        };
        let limit = number("note_scan_files", SCAN_FILES, false) as usize;
        let root = vault.clone().or_else(|| path.parent().map(Path::to_path_buf)).unwrap_or_default();
        let suggest = suggestions(&root, limit);
        NoteEditor {
            path: path.to_path_buf(),
            state: NotePropertiesState::default(),
            pending: Vec::new(),
            since: Instant::now(),
            types,
            vault,
            suggest,
            seen: false,
            folds: Vec::new(),
            message: None,
            body: None,
            base: String::new(),
            edit_text: String::new(),
            last: String::new(),
            md: None,
            md_text: String::new(),
            conflict: false,
            src: None,
            src_md: None,
            pending_scroll: None,
            pending_heading: None,
            scroll: 0.0,
            src_base: String::new(),
            src_pending: None,
            src_conflict: false,
        }
    }


    /// a line under the block for a few seconds (and on the terminal)
    pub fn say(&mut self, text: String) {
        eprintln!("note: {text}");
        self.message = Some((text, Instant::now() + Duration::from_secs(8)));
    }

    /// the type of a property: in the `types.json` of the vault, in memory only when the note is in none
    fn set_type(&mut self, key: &str, ty: PropType) {
        self.types.insert(key.to_owned(), ty);
        let Some(vault) = &self.vault else {
            LOOSE_TYPES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key.to_owned(), ty);
            return;
        };
        let target = vault.join(".obsidian").join("types.json");
        let old = std::fs::read_to_string(&target).unwrap_or_default();
        if let Err(error) = std::fs::write(&target, frontmatter::types_set(&old, key, Some(ty))) {
            eprintln!("types.json: {error}");
        }
    }

    /// keeps the changes to write; one the text refuses (a name already there, a key that cannot be written) is
    /// dropped with a message
    fn queue(&mut self, changes: Vec<NoteChange>, shown: &str) {
        let mut shown = shown.to_owned();
        for change in changes {
            if let NoteChange::SetType { key, ty } = &change {
                self.set_type(key, *ty);
                continue;
            }
            match frontmatter::apply(&shown, &note_properties::edits(std::slice::from_ref(&change))) {
                Ok(new) => shown = new,
                Err(error) => {
                    let line = match &change {
                        NoteChange::Rename { to, .. } => format!("« {to} » existe déjà : propriété non renommée"),
                        NoteChange::Set { key, .. } | NoteChange::Remove { key } => format!("Propriété « {key} » non modifiée : {error}"),
                        NoteChange::SetType { .. } => unreachable!(),
                    };
                    self.say(line);
                    continue;
                }
            }
            match (&change, self.pending.last_mut()) {
                // the keystrokes of one field make one change
                (NoteChange::Set { key, .. }, Some(NoteChange::Set { key: last, .. })) if key == last => *self.pending.last_mut().unwrap() = change,
                _ => self.pending.push(change),
            }
            self.since = Instant::now();
        }
    }

    /// Writes the changes waiting to the note they were made on; `text` is what the viewer shows, and becomes what was
    /// written. Nothing is written when the file looks half-written (empty while it was not, read twice differently, a
    /// front matter that is not closed): the changes wait and are tried again, unless `last` (the note is left): then
    /// they are dropped with a message. The body typed is written only when the body of the disk is still the one it
    /// was typed from; else the disk changed meanwhile: the person chooses, and when `last` the body goes to a file
    /// next to the note
    fn flush(&mut self, last: bool, mut text: Option<&mut String>) {
        if self.src_pending.is_some() {
            self.flush_src(last, text.as_deref_mut());
        }
        if self.pending.is_empty() && self.body.is_none() {
            return;
        }
        let mut typed = self.body.clone();
        let problem = match read_twice(&self.path) {
            Err(error) => error.to_string(),
            Ok(None) => "le fichier change pendant la lecture".to_owned(),
            Ok(Some(disk)) if disk.trim().is_empty() && self.seen => "le fichier est vide".to_owned(),
            Ok(Some(disk)) if disk.starts_with("---") && frontmatter::split(&disk).front.is_none() => "le front matter n'est pas fermé".to_owned(),
            Ok(Some(disk)) => {
                let mut write_body = typed.clone();
                if let Some(t) = typed.clone() {
                    let disk_body = norm(frontmatter::split(&disk).body);
                    if disk_body == t {
                        // already what was typed
                        write_body = None;
                        typed = None;
                        self.base = disk_body;
                        self.conflict = false;
                    } else if disk_body != self.base {
                        // the disk changed under the typing: not written over
                        write_body = None;
                        self.conflict = true;
                        if !last {
                            self.say("Le fichier a changé sur le disque : votre saisie est gardée, choisissez".to_owned());
                        }
                    } else {
                        self.conflict = false; // the disk is back to what the typing started from
                    }
                }
                let new = apply(&disk, &self.pending, write_body.as_deref());
                match if new != disk { write_atomic(&self.path, &new) } else { Ok(()) } {
                    Ok(()) => {
                        if let (Some(t), false) = (&typed, self.conflict) {
                            self.base = t.clone();
                        }
                        let kept = if self.conflict { typed } else { None };
                        self.pending.clear();
                        match kept {
                            Some(body) if last => {
                                self.aside(&body);
                                self.body = None;
                            }
                            kept => self.body = kept,
                        }
                        if let Some(text) = text {
                            *text = new;
                        }
                        return;
                    }
                    Err(error) => error.to_string(),
                }
            }
        };
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if last {
            if let Some(body) = typed {
                self.aside(&body);
            }
            self.pending.clear();
            self.body = None;
            self.say(format!("Modifications de « {name} » perdues : {problem}"));
        } else {
            self.since = Instant::now() + Duration::from_secs(3); // tried again a little later
            self.say(format!("Enregistrement de « {name} » reporté : {problem}"));
        }
    }

    /// A body that could not be written is kept in a file next to the note, so that what was typed is never lost
    fn aside(&mut self, body: &str) {
        let stem = self.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = self.path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let time = chrono::Local::now().format("%H%M%S");
        for n in 0..100 {
            let more = if n == 0 { String::new() } else { format!(" {}", n + 1) };
            let target = self.path.with_file_name(format!("{stem} (saisie non enregistrée {time}{more}){ext}"));
            let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).and_then(|mut f| std::io::Write::write_all(&mut f, body.as_bytes()));
            match made {
                Ok(()) => {
                    let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.say(format!("Saisie de « {name} » gardée dans « {} »", target.file_name().unwrap_or_default().to_string_lossy()));
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    eprintln!("note: saisie perdue : {e}\n{body}");
                    return;
                }
            }
        }
    }

    /// The text with what waits to be written (what the viewer shows)
    pub fn shown(&self, text: &str) -> String {
        if self.pending.is_empty() && self.body.is_none() {
            text.to_owned()
        } else {
            apply(text, &self.pending, self.body.as_deref())
        }
    }

    /// The pending changes are written once the debounce time has passed (a body that waits for the person to
    /// choose is not tried again)
    pub fn tick(&mut self, ctx: &egui::Context, dark: bool, text: &mut String) {
        let src_waits = self.src_pending.is_some() && !self.src_conflict;
        if !src_waits && self.pending.is_empty() && (self.body.is_none() || self.conflict) {
            return;
        }
        let wait = Duration::from_secs_f32(number("note_debounce", DEBOUNCE, dark));
        let due = self.since + wait;
        if Instant::now() >= due {
            self.flush(false, Some(text));
        } else {
            ctx.request_repaint_after(due - Instant::now() + Duration::from_millis(20));
        }
    }

    /// Enters the "Édition" mode: the body typed so far (if a change waits) or the one of the disk
    /// The vertical scroll offset of the editor (kept by the history)
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// Gives a scroll offset back to the editor at its next frame (a return in the history)
    pub fn set_scroll(&mut self, y: f32) {
        self.pending_scroll = Some(y);
        self.scroll = y;
    }

    /// Scrolls to a heading of the note (its text, case and `-` ignored: `plus-bas` is « Plus bas ») at the next frames
    pub fn go_to_heading(&mut self, heading: &str) {
        self.pending_heading = Some((heading.to_owned(), 0));
    }

    pub fn edit_start(&mut self, text: &str) {
        self.md = None;
        self.src = None;
        self.src_md = None;
        if !self.conflict {
            self.base = norm(frontmatter::split(text).body); // a conflict keeps the base the typing started from
        }
        self.edit_text = norm(frontmatter::split(&self.shown(text)).body);
        self.last = self.edit_text.clone();
    }

    /// Leaves the "Édition" mode: the body typed goes to the file now
    pub fn edit_stop(&mut self, text: &mut String) {
        self.md = None;
        self.flush(false, Some(text));
        if self.src_pending.is_none() {
            self.src = None;
        }
    }

    /// the body typed: one change waits, the last one; none when it is back to what the disk has
    fn queue_body(&mut self, new: String) {
        self.body = None;
        if new != self.base {
            self.body = Some(new);
            self.since = Instant::now();
        }
    }

    /// The body typed is compared with the disk (a change made elsewhere is shown, or is a conflict) and the choice of a
    /// conflict is offered
    fn sync_with_disk(&mut self, ui: &mut egui::Ui, text: &str) {
        let disk_body = norm(frontmatter::split(text).body);
        let typed = self.edit_text != self.base;
        self.settle_conflict(text);
        if disk_body != self.base {
            if typed {
                self.conflict = true; // the file changed elsewhere while there is a typing: neither is lost
            } else {
                // nothing typed: the new text is shown
                self.base = disk_body.clone();
                self.edit_text = disk_body.clone();
                self.last = disk_body.clone();
            }
        } else if !typed {
            self.conflict = false;
        }
        self.conflict_ui(ui, text);
    }

    /// The file as plain text in a code field (the "Source" mode): the front matter is part of it. What is typed is
    /// written, after the debounce time, only if the disk still has the text the typing started from
    pub fn edit_source(&mut self, ui: &mut egui::Ui, text: &str, id: &str) {
        let disk = norm(text);
        if self.src.is_none() {
            self.src = Some(norm(&self.shown(text)));
            self.src_base = disk.clone();
            self.src_pending = None;
            self.src_conflict = false;
        }
        if disk != self.src_base {
            if self.src_pending.is_none() {
                self.src = Some(disk.clone()); // changed elsewhere, nothing typed: the new text is shown
                self.src_base = disk.clone();
            } else if self.src_pending.as_deref() != Some(disk.as_str()) {
                self.src_conflict = true; // neither is lost
            }
        } else if self.src_pending.is_none() {
            self.src_conflict = false;
        }
        if self.src_conflict {
            ui.horizontal(|ui| {
                ui.colored_label(ui.visuals().error_fg_color, "Le fichier a changé sur le disque pendant la saisie");
                if ui.button("Écraser avec ma saisie").clicked() {
                    self.src_base = disk.clone();
                    self.src_conflict = false;
                    self.since = Instant::now();
                }
                if ui.button("Recharger le fichier").clicked() {
                    self.src = Some(disk.clone());
                    self.src_base = disk.clone();
                    self.src_pending = None;
                    self.src_conflict = false;
                }
            });
        }
        let mut buffer = self.src.take().unwrap_or_default();
        let before = buffer.clone();
        // egui-md in source mode: every mark visible, the same undo, search and line moves as the Édition
        let editor = self.src_md.get_or_insert_with(|| {
            let mut e = egui_md::MarkdownEditor::new(&buffer).id_salt(id.to_owned());
            e.set_source_mode(true);
            e.set_slash_menu(false);
            e
        });
        if editor.text() != buffer {
            editor.set_markdown(&buffer); // the text changed outside the editor (a reload, a conflict resolved)
        }
        if let Some(y) = self.pending_scroll.take() {
            editor.set_scroll_offset(y);
        }
        editor.set_text_size(finder_text::markdown::text_size(ui));
        let changed = editor.show(ui).changed;
        self.scroll = editor.scroll_offset();
        seek_heading(ui, editor, &mut self.pending_heading);
        if changed {
            buffer = editor.to_markdown();
        }
        if buffer != before {
            self.src_pending = if buffer != self.src_base { Some(buffer.clone()) } else { None };
            self.since = Instant::now();
        }
        self.src = Some(buffer);
    }

    /// Writes the file typed in the "Source" mode, if the disk is still what the typing started from
    fn flush_src(&mut self, last: bool, text: Option<&mut String>) {
        let Some(typed) = self.src_pending.clone() else { return };
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let problem = match read_twice(&self.path) {
            Err(error) => error.to_string(),
            Ok(None) => "le fichier change pendant la lecture".to_owned(),
            Ok(Some(disk)) => {
                let plain = norm(&disk);
                if plain == typed {
                    self.src_base = plain;
                    self.src_pending = None;
                    self.src_conflict = false;
                    return;
                }
                if plain != self.src_base {
                    self.src_conflict = true;
                    if last {
                        self.aside(&typed);
                        self.src_pending = None;
                    }
                    return;
                }
                let new = if disk.contains("\r\n") { typed.replace('\n', "\r\n") } else { typed.clone() };
                match write_atomic(&self.path, &new) {
                    Ok(()) => {
                        self.src_base = typed;
                        self.src_pending = None;
                        self.src_conflict = false;
                        if let Some(text) = text {
                            *text = new;
                        }
                        return;
                    }
                    Err(error) => error.to_string(),
                }
            }
        };
        if last {
            self.aside(&typed);
            self.src_pending = None;
            self.say(format!("Modifications de « {name} » perdues : {problem}"));
        } else {
            self.since = Instant::now() + Duration::from_secs(3);
            self.say(format!("Enregistrement de « {name} » reporté : {problem}"));
        }
    }

    /// The multiline field of the body; what is typed is queued to be written, never written at once. `text` is the
    /// file as the disk has it
    pub fn edit_body(&mut self, ui: &mut egui::Ui, text: &str, core: &Arc<Mutex<Core>>, opens: &mut Vec<OpenRequest>) {
        let dark = ui.visuals().dark_mode;
        self.sync_with_disk(ui, text);
        // the body is edited by egui-md; the text it gives back goes through the same guarded queue
        if self.md.is_none() {
            let mut editor = egui_md::MarkdownEditor::new(&self.edit_text);
            if let Some(dir) = self.path.parent() {
                editor.set_base_dir(dir);
            }
            editor.set_document_path(self.path.clone());
            // the links and the embeds of the vault: the same index as the Rendu mode
            let host = |dark| VaultHost { path: self.path.clone(), core: core.clone(), dark };
            editor.set_wikilink_host(host(dark));
            let (resolver, cache) = (host(dark), RefCell::new(EmbedCache::new()));
            editor.set_embed_host(FileEmbeds);
            editor.set_include_resolver(move |name| embed_text(&resolver, &cache, name));
            self.md_text = self.edit_text.clone();
            self.md = Some(editor);
        }
        let editor = self.md.as_mut().expect("the editor was just made");
        if self.edit_text != self.md_text {
            // the text changed outside the editor (a reload after a conflict, the checks): it is given again
            editor.set_markdown(&self.edit_text);
            self.md_text = self.edit_text.clone();
        }
        editor.set_heading_numbers(heading_numbers());
        editor.set_fold_sections(fold_sections());
        editor.set_floating_toc(floating_toc());
        editor.set_text_size(finder_text::markdown::text_size(ui));
        editor.set_max_width(narrow_column().then_some(640.0));
        editor.set_overflow(if scroll_overflow() { egui_md::Overflow::Scroll } else { egui_md::Overflow::Shrink });
        // tasks as Obsidian's Tasks plugin: `✅ date` when checked, the next occurrence of a recurring one; local date
        editor.set_task_tracking(true);
        editor.set_today(Some(&finder_text::markdown::today()));
        // the task window of egui-md: a click on a pill (📅, 🔁…), « Modifier la tâche… » on a box, « Tâche… » in `/`
        editor.set_task_editor(true);
        // the menu of the right click: undo, cut, copy, paste, plain text, formatting, link, block (egui-md)
        editor.set_context_menu(true);
        let fold_key = self.path.to_string_lossy().into_owned();
        if fold_sections() {
            finder_text::markdown::folds_before(editor, Some(&fold_key), 0, &mut self.folds);
        }
        if let Some(y) = self.pending_scroll.take() {
            editor.set_scroll_offset(y);
        }
        let out = editor.show(ui);
        let (inserted, said) = attach(ui.ctx(), editor, &self.path, &out);
        self.scroll = editor.scroll_offset();
        seek_heading(ui, editor, &mut self.pending_heading);
        if fold_sections() {
            finder_text::markdown::folds_after(editor, Some(&fold_key), 0, &mut self.folds);
        }
        opens.extend(PDF_CLICKS.with_borrow_mut(std::mem::take));
        if let Some(link) = out.wikilink_clicked {
            opens.push(open_request(&self.path, core, dark, &link));
        }
        if let Some(url) = out.link_clicked {
            // `[text](url)` (a click in the editor): a relative link is a file next to the note, else the system opens it
            if finder_notes::note_view::is_relative_link(&url) {
                let (file, anchor) = url.split_once('#').unwrap_or((&url, ""));
                let file = file.split('?').next().unwrap_or("").replace("%20", " ");
                let path = self.path.parent().map(|d| d.join(&file)).filter(|p| !file.is_empty() && p.exists());
                let heading = (!anchor.is_empty()).then(|| anchor.replace('-', " "));
                let path = path.or_else(|| file.is_empty().then(|| self.path.clone()));
                opens.push(OpenRequest { path, name: file, heading, block: None });
            } else {
                finder_style::links::open_link(ui.ctx(), &url);
            }
        }
        if out.changed || inserted {
            let typed = norm(&editor.to_markdown());
            self.md_text = typed.clone();
            self.edit_text = typed;
        }
        if let Some(text) = said {
            self.say(text);
        }
        if self.edit_text != self.last {
            self.last = self.edit_text.clone();
            let new = self.edit_text.clone();
            self.queue_body(new);
        }
    }

    /// For the checks (FINDER_TYPE): what a person would type at the end of the field
    pub fn type_for_checks(&mut self, typed: &str) {
        self.edit_text.push_str(&typed.replace("\\n", "\n"));
    }

    /// A conflict is lifted when the disk body is back to the base or is what was typed (a transient read of another
    /// program)
    pub fn settle_conflict(&mut self, text: &str) {
        if !self.conflict {
            return;
        }
        let disk_body = norm(frontmatter::split(text).body);
        if disk_body == self.base {
            self.conflict = false;
        } else if self.body.as_deref() == Some(disk_body.as_str()) {
            self.conflict = false;
            self.body = None;
            self.base = disk_body;
        }
    }

    /// The message and the two choices of a conflict (in every mode, while it lasts)
    pub fn conflict_ui(&mut self, ui: &mut egui::Ui, text: &str) {
        self.settle_conflict(text);
        if !self.conflict {
            return;
        }
        let dark = ui.visuals().dark_mode;
        let disk_body = norm(frontmatter::split(text).body);
        let color = sheets::color("danger", dark).unwrap_or(DANGER);
        ui.colored_label(color, "Le fichier a changé sur le disque : votre saisie est gardée.");
        ui.horizontal(|ui| {
            if ui.button("Écraser avec ma saisie").clicked() {
                self.overwrite(&disk_body);
            }
            if ui.button("Recharger le fichier").clicked() {
                self.reload(&disk_body);
            }
        });
    }

    /// What is typed is written over the new text, the person said so
    fn overwrite(&mut self, disk_body: &str) {
        self.base = disk_body.to_owned();
        self.conflict = false;
        self.since = Instant::now().checked_sub(Duration::from_secs(3600)).unwrap_or_else(Instant::now);
    }

    /// The typing is dropped, the file as it is on the disk is shown
    fn reload(&mut self, disk_body: &str) {
        self.base = disk_body.to_owned();
        self.edit_text = disk_body.to_owned();
        self.last = disk_body.to_owned();
        self.body = None;
        self.conflict = false;
    }

    /// The space between the bar of the note and what follows
    pub fn edit_gap(&self, dark: bool) -> f32 {
        number("note_edit_gap", EDIT_GAP, dark)
    }

    /// Draws the block of the properties above the body (when it is asked, see `properties_block`) and returns the text
    /// to draw (the whole file, with what waits to
    /// be written)
    pub fn show(&mut self, ui: &mut egui::Ui, text: &mut String) -> String {
        let dark = ui.visuals().dark_mode;
        self.tick(ui.ctx(), dark, text);
        if !text.trim().is_empty() {
            self.seen = true;
        }
        let shown = self.shown(text);
        let mut options = NotePropertiesOptions::new(ui.scope_id().with(("note-properties", &self.path)));
        options.key = self.path.to_string_lossy().into_owned();
        options.title = "Propriétés".to_owned();
        options.max_height = number("note_max_height", MAX_HEIGHT, dark);
        options.row_height = number("note_row_height", ROW_HEIGHT, dark);
        options.suggestions = self.suggest.clone();
        options.type_labels = ["Texte", "Liste", "Nombre", "Case à cocher", "Date", "Date et heure", "Étiquettes", "Alias"].map(str::to_owned);
        options.add_label = "Ajouter une propriété".to_owned();
        options.name_hint = "Nom de la propriété".to_owned();
        options.rename_label = "Renommer".to_owned();
        options.remove_label = "Supprimer".to_owned();
        options.type_menu_label = "Type de propriété".to_owned();
        options.empty_text = "Vide".to_owned();
        options.invalid_text = "Valeur non valide".to_owned();
        options.exists_text = "Cette propriété existe déjà".to_owned();
        options.date_hint = "jj/mm/aaaa".to_owned();
        options.datetime_hint = "jj/mm/aaaa hh:mm".to_owned();
        options.list_hint = "Ajouter…".to_owned();
        let fm = frontmatter::read(&shown);
        let unclosed = shown.starts_with("---") && frontmatter::split(&shown).front.is_none();
        if unclosed || fm.error.is_some() {
            let why = if unclosed { "le front matter n'est pas fermé (--- manquant)".to_owned() } else { fm.error.clone().unwrap_or_default() };
            let color = sheets::color("danger", dark).unwrap_or(DANGER);
            ui.colored_label(color, format!("Front matter non valide : {why}. Corrigez-le dans le mode Source."));
        }
        // the block, or nothing: the properties pane shows the same keys
        let changes = if block_shown() { note_properties::note_properties(ui, &mut self.state, &fm, &self.types, &options) } else { Vec::new() };
        let mut shown = shown;
        if !changes.is_empty() {
            self.queue(changes, &shown);
            shown = self.shown(text);
        }
        if let Some((message, until)) = self.message.clone() {
            let now = Instant::now();
            if now < until {
                let color = sheets::color("danger", dark).unwrap_or(DANGER);
                ui.colored_label(color, message);
                ui.ctx().request_repaint_after(until - now + Duration::from_millis(50));
            }
        }
        ui.add_space(number("note_gap", GAP, dark));
        shown
    }

    /// What was typed last is written: the note is left or the window closes
    pub fn finish(&mut self) {
        self.flush(true, None);
    }
}

impl Drop for NoteEditor {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heading_is_found_whatever_the_way_a_link_writes_it() {
        assert_eq!(heading_key("Plus bas"), heading_key("#plus-bas"));
        assert_eq!(heading_key("  Plus   bas "), "plus bas");
        assert_eq!(heading_key("Été_2026"), "été 2026");
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("finder-notes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn set(key: &str, v: &str) -> NoteChange {
        NoteChange::Set { key: key.into(), value: Value::Text(v.into()) }
    }

    #[test]
    fn a_note_without_properties_gets_its_front_matter_at_the_top() {
        let d = dir("create");
        let p = d.join("n.md");
        std::fs::write(&p, "# T\n\ncorps\n").unwrap();
        let mut e = NoteEditor::new(&p);
        e.seen = true;
        let mut text = "# T\n\ncorps\n".to_owned();
        e.queue(vec![set("auteur", "moi")], &text);
        assert_eq!(e.shown(&text), "---\nauteur: moi\n---\n# T\n\ncorps\n");
        e.flush(false, Some(&mut text));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "---\nauteur: moi\n---\n# T\n\ncorps\n");
        assert_eq!(text, "---\nauteur: moi\n---\n# T\n\ncorps\n", "the viewer shows what was written");
    }

    #[test]
    fn writes_only_the_front_matter_and_removes_the_temp_file() {
        let d = dir("ok");
        let p = d.join("n.md");
        std::fs::write(&p, "---\na: 1\n---\n\nBody\r\n").unwrap();
        let mut e = NoteEditor::new(&p);
        e.seen = true;
        e.queue(vec![set("b", "x"), set("b", "y")], "---\na: 1\n---\n\nBody\r\n");
        assert_eq!(e.pending.len(), 1);
        e.flush(false, None);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "---\na: 1\nb: y\n---\n\nBody\r\n");
        assert!(e.pending.is_empty());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
    }

    #[test]
    fn nothing_written_when_empty_or_not_closed_and_a_rename_to_a_taken_name_is_refused() {
        let d = dir("bad");
        let p = d.join("n.md");
        std::fs::write(&p, "---\na: 1\nb: 2\n---\nX").unwrap();
        let mut e = NoteEditor::new(&p);
        e.seen = true;
        e.queue(vec![NoteChange::Rename { from: "a".into(), to: "b".into() }], "---\na: 1\nb: 2\n---\nX");
        assert!(e.pending.is_empty() && e.message.is_some());
        e.queue(vec![set("c", "z")], "---\na: 1\nb: 2\n---\nX");
        std::fs::write(&p, "").unwrap();
        e.flush(false, None);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "");
        assert_eq!(e.pending.len(), 1);
        std::fs::write(&p, "---\na: 1\nbody").unwrap();
        e.flush(false, None);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "---\na: 1\nbody");
        e.finish();
        assert!(e.pending.is_empty());
    }

    fn typed(e: &mut NoteEditor, text: &str, body: &str) {
        e.edit_start(text);
        e.queue_body(body.to_owned());
    }

    #[test]
    fn the_body_is_written_under_the_properties_and_with_the_line_endings_of_the_note() {
        let d = dir("body");
        let p = d.join("n.md");
        let text = "---\r\na: 1\r\n---\r\nvieux\r\n";
        std::fs::write(&p, text).unwrap();
        let mut e = NoteEditor::new(&p);
        e.seen = true;
        typed(&mut e, text, "nouveau\nlignes\n");
        e.queue(vec![set("b", "x")], text);
        // properties and body do not overwrite one another
        e.flush(false, None);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "---\r\na: 1\r\nb: x\r\n---\r\nnouveau\r\nlignes\r\n");
        assert!(e.body.is_none() && e.pending.is_empty() && !e.conflict);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        // back to the disk text: nothing waits
        let on_disk = std::fs::read_to_string(&p).unwrap();
        e.edit_start(&on_disk);
        e.queue_body("nouveau\nlignes\n".into());
        assert!(e.body.is_none());
    }

    #[test]
    fn a_body_is_not_written_over_a_disk_that_changed_and_the_person_chooses() {
        let d = dir("conflict");
        let p = d.join("n.md");
        std::fs::write(&p, "---\na: 1\n---\nA\n").unwrap();
        let mut e = NoteEditor::new(&p);
        e.seen = true;
        typed(&mut e, "---\na: 1\n---\nA\n", "ma saisie\n");
        std::fs::write(&p, "---\na: 1\n---\nB\n").unwrap(); // another program
        e.flush(false, None);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "---\na: 1\n---\nB\n");
        assert!(e.conflict && e.body.as_deref() == Some("ma saisie\n"));
        // "Écraser avec ma saisie": the base becomes the disk body
        e.base = "B\n".into();
        e.conflict = false;
        e.flush(false, None);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "---\na: 1\n---\nma saisie\n");
        assert!(e.body.is_none());
        // a typing in conflict when the note is left goes to a file next to it, the note keeps the disk
        let disk = std::fs::read_to_string(&p).unwrap();
        typed(&mut e, &disk, "encore\n");
        std::fs::write(&p, "---\na: 1\n---\nC\n").unwrap();
        e.finish();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "---\na: 1\n---\nC\n");
        let aside: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("saisie non enregistrée")).collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(std::fs::read_to_string(d.join(&aside[0])).unwrap(), "encore\n");
        assert!(e.body.is_none());
    }

    #[test]
    fn a_body_is_not_written_when_the_file_is_empty_or_the_front_matter_not_closed() {
        let d = dir("guards");
        let p = d.join("n.md");
        std::fs::write(&p, "---\na: 1\n---\nA\n").unwrap();
        let mut e = NoteEditor::new(&p);
        e.seen = true;
        typed(&mut e, "---\na: 1\n---\nA\n", "Z\n");
        std::fs::write(&p, "").unwrap();
        e.flush(false, None);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "");
        assert!(e.body.is_some());
        std::fs::write(&p, "---\na: 1\nA\n").unwrap();
        e.flush(false, None);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "---\na: 1\nA\n");
        // left for good: the typing is kept aside
        e.finish();
        assert!(std::fs::read_dir(&d).unwrap().count() == 2);
    }

    #[test]
    fn body_with_front_keeps_the_front_matter_and_the_line_endings() {
        assert_eq!(body_with_front("---\na: 1\n---\nvieux", "neuf\n"), "---\na: 1\n---\nneuf\n");
        assert_eq!(body_with_front("---\r\na: 1\r\n---\r\nvieux\r\n", "a\nb"), "---\r\na: 1\r\n---\r\na\r\nb");
        assert_eq!(body_with_front("sans front\n", "neuf"), "neuf");
        assert_eq!(body_with_front("---\na: 1\n---\n", ""), "---\na: 1\n---\n");
    }

    #[test]
    fn a_conflict_is_lifted_when_the_disk_comes_back_to_the_base_or_to_the_typing() {
        let d = dir("lift");
        let p = d.join("n.md");
        let a = "---\na: 1\n---\nA\n";
        std::fs::write(&p, a).unwrap();
        let mut e = NoteEditor::new(&p);
        e.seen = true;
        typed(&mut e, a, "ma saisie\n");
        std::fs::write(&p, "---\na: 1\n---\nB\n").unwrap(); // a transient read of another program
        e.flush(false, None);
        assert!(e.conflict);
        // the disk is back to the base: the typing is written
        std::fs::write(&p, a).unwrap();
        e.flush(false, None);
        assert!(!e.conflict && e.body.is_none());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "---\na: 1\n---\nma saisie\n");
        // a conflict ends without a write when the disk becomes what was typed
        typed(&mut e, "---\na: 1\n---\nma saisie\n", "autre\n");
        e.conflict = true;
        e.settle_conflict("---\na: 1\n---\nautre\n");
        assert!(!e.conflict && e.body.is_none());
        // and when it is back to the base
        typed(&mut e, "---\na: 1\n---\nautre\n", "encore\n");
        e.conflict = true;
        e.settle_conflict("---\na: 1\n---\nautre\n");
        assert!(!e.conflict && e.body.is_some());
    }
}

thread_local! {
    /// The rectangle of the note edited at a frame (its number): files dropped there go into the note
    static EDITOR_RECT: std::cell::Cell<Option<(u64, egui::Rect)>> = const { std::cell::Cell::new(None) };
}

/// The pointer of the system during a drag of files (the window gets no pointer event then), else egui's
fn drag_pointer(ctx: &egui::Context) -> Option<egui::Pos2> {
    finder_shell::native_dnd::native_pointer().or_else(|| ctx.pointer_latest_pos())
}

/// Files are dragged over the note edited at this frame: the drop goes into the note, not into the folder (`drops`)
pub fn files_over_note(ctx: &egui::Context) -> bool {
    let frame = ctx.cumulative_frame_nr();
    EDITOR_RECT.get().filter(|(n, _)| *n == frame).is_some_and(|(_, rect)| drag_pointer(ctx).is_some_and(|p| rect.contains(p)))
}

/// What is pasted (⌘V, *Coller* of the menu) or dropped on the note: a picture is written in `images/` next to the
/// note (PNG), a picture from elsewhere is copied there, and their links go to the caret, relative to the note
/// (`egui_md::attach`). Gives whether the text changed, and the message to show.
fn attach(ctx: &egui::Context, editor: &mut egui_md::MarkdownEditor, note: &Path, out: &egui_md::Output) -> (bool, Option<String>) {
    use egui_md::attach;
    EDITOR_RECT.set(Some((ctx.cumulative_frame_nr(), out.response.rect)));
    let Some(dir) = note.parent() else { return (false, None) };
    let (mut inserted, mut said) = (false, None);
    if let Some(img) = &out.pasted_image {
        match attach::save_image(img, dir) {
            Ok(p) => {
                editor.insert_on_own_line(&attach::markdown_for(&p, Some(dir)));
                inserted = true;
                said = Some(format!("Image enregistrée : {}", attach::link_path(&p, Some(dir)).replace("%20", " ")));
            }
            Err(e) => said = Some(format!("Image non collée : {e}")),
        }
    }
    let mut files = out.pasted_files.clone();
    let dropped = finder_shell::native_dnd::dropped_files(ctx);
    if !dropped.is_empty() && drag_pointer(ctx).is_some_and(|p| out.response.rect.contains(p)) {
        // taken by the note: `drops` does not copy them into the folder
        ctx.input_mut(|i| i.raw.dropped_files.clear());
        files.extend(dropped);
    }
    if files.is_empty() {
        return (inserted, said);
    }
    let mut links = vec![];
    for p in files {
        let p = if attach::is_image(&p) {
            match attach::bring_image(&p, dir) {
                Ok(to) => to,
                Err(e) => {
                    said = Some(format!("Copie d'image impossible : {e}"));
                    p
                }
            }
        } else {
            p
        };
        links.push(attach::markdown_for(&p, Some(dir)));
    }
    let text = links.join("\n");
    if links.iter().any(|l| l.starts_with('!')) {
        editor.insert_on_own_line(&text);
    } else {
        editor.run(egui_md::Command::InsertText(text));
    }
    (true, said)
}
