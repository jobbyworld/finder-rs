//! The "Propriétés" block of a markdown note (its front matter), like `note_view` of `examples/finder.py`.
//!
//! What is typed is kept as a list of changes bound to the path of the note, and written to the file a moment
//! after the last one (and when the note is left: the editor is dropped), applied to the text the disk has then,
//! so an edit made by another program meanwhile is not lost. The block itself is `pyegui_core::note_properties`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32};
use pyegui_core::frontmatter::{self, PropType, Value};
use pyegui_core::note_properties::{self, NoteChange, NotePropertiesOptions, NotePropertiesState};

use crate::sheets;

/// The values of `APP_STYLE` of finder.py (the sheet, in its "app" section, may give others)
const MAX_HEIGHT: f32 = 360.0;
const ROW_HEIGHT: f32 = 28.0;
const DEBOUNCE: f32 = 0.6;
const GAP: f32 = 8.0;
const SCAN_FILES: f32 = 300.0;
const DANGER: Color32 = Color32::from_rgb(0xdc, 0x3c, 0x3c);

/// The types chosen for notes that are in no vault: kept in memory (`loose_types` of finder.py)
static LOOSE_TYPES: Mutex<Option<HashMap<String, PropType>>> = Mutex::new(None);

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
    message: Option<(String, Instant)>,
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

/// The whole file as it is (line endings kept), read twice: None when the two reads differ (a program is
/// writing it)
fn read_twice(path: &Path) -> std::io::Result<Option<String>> {
    let first = std::fs::read_to_string(path)?;
    std::thread::sleep(Duration::from_millis(20));
    let second = std::fs::read_to_string(path)?;
    Ok((first == second).then_some(first))
}

/// The text with the changes written one by one (the ones that cannot be were refused when they were queued)
fn apply(text: &str, changes: &[NoteChange]) -> String {
    let mut text = text.to_owned();
    for change in changes {
        if let Ok(new) = frontmatter::apply(&text, &note_properties::edits(std::slice::from_ref(change))) {
            text = new;
        }
    }
    text
}

/// Writes the text to the file (a link is followed: it stays a link) through a temporary file next to it, with the
/// rights of the file; the temporary file is removed when anything fails
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let target = std::fs::canonicalize(path)?;
    let mut name = target.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".tmp-finder");
    let temp = target.with_file_name(name);
    let result = (|| {
        std::fs::write(&temp, text)?;
        std::fs::set_permissions(&temp, std::fs::metadata(&target)?.permissions())?;
        std::fs::rename(&temp, &target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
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
            message: None,
        }
    }

    /// a line under the block for a few seconds (and on the terminal)
    fn say(&mut self, text: String) {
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
    /// they are dropped with a message
    fn flush(&mut self, last: bool, text: Option<&mut String>) {
        if self.pending.is_empty() {
            return;
        }
        let problem = match read_twice(&self.path) {
            Err(error) => error.to_string(),
            Ok(None) => "le fichier change pendant la lecture".to_owned(),
            Ok(Some(disk)) if disk.trim().is_empty() && self.seen => "le fichier est vide".to_owned(),
            Ok(Some(disk)) if disk.starts_with("---") && frontmatter::split(&disk).front.is_none() => "le front matter n'est pas fermé".to_owned(),
            Ok(Some(disk)) => {
                let new = apply(&disk, &self.pending);
                match if new != disk { write_atomic(&self.path, &new) } else { Ok(()) } {
                    Ok(()) => {
                        self.pending.clear();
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
            self.pending.clear();
            self.say(format!("Modifications de « {name} » perdues : {problem}"));
        } else {
            self.since = Instant::now() + Duration::from_secs(3); // tried again a little later
            self.say(format!("Enregistrement de « {name} » reporté : {problem}"));
        }
    }

    /// Draws the block above the body of the note and returns the body to draw (the text without its front matter)
    pub fn show(&mut self, ui: &mut egui::Ui, text: &mut String) -> String {
        let dark = ui.visuals().dark_mode;
        // the pending changes are written once the debounce time has passed
        if !self.pending.is_empty() {
            let wait = Duration::from_secs_f32(number("note_debounce", DEBOUNCE, dark));
            let due = self.since + wait;
            if Instant::now() >= due {
                self.flush(false, Some(text));
            } else {
                ui.ctx().request_repaint_after(due - Instant::now() + Duration::from_millis(20));
            }
        }
        if !text.trim().is_empty() {
            self.seen = true;
        }
        let shown = if self.pending.is_empty() { text.clone() } else { apply(text, &self.pending) };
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
        let changes = note_properties::note_properties(ui, &mut self.state, &fm, &self.types, &options);
        let mut shown = shown;
        if !changes.is_empty() {
            self.queue(changes, &shown);
            shown = apply(text, &self.pending);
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
        frontmatter::split(&shown).body.to_owned()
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
}
