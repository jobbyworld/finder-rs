//! Methods of `FinderApp`: the daily note and the notes made from a template (the state is in `mod.rs`, the
//! templates and the dates in `finder_notes::templates`).

use super::*;
use finder_notes::templates;

/// The folders and the formats of the daily note and of the templates (*Réglages › Notes*), kept between two runs.
/// An empty folder is the default one, in the Documents of the user.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct NoteFiles {
    /// the folder of the daily notes
    pub daily_folder: String,
    /// the name of a daily note, a format of Moment.js (`YYYY-MM-DD` when empty; a `/` makes sub-folders)
    pub daily_format: String,
    /// the template of a new daily note (its name in the folder of the templates; empty: none)
    pub daily_template: String,
    /// the folder of the templates
    pub templates_folder: String,
}

/// The Documents of the user (the home when there is no such folder)
fn documents() -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
    let documents = home.join("Documents");
    if documents.is_dir() { documents } else { home }
}

/// A folder of the settings: the path typed (a `~` at its start is the home), else `default` in the Documents
fn folder_or(typed: &str, default: &str) -> PathBuf {
    let typed = typed.trim();
    if typed.is_empty() {
        return documents().join(default);
    }
    if let Some(rest) = typed.strip_prefix('~') {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
        return home.join(rest.trim_start_matches(['/', '\\']));
    }
    PathBuf::from(typed)
}

impl NoteFiles {
    pub fn daily_dir(&self) -> PathBuf {
        folder_or(&self.daily_folder, "Journal")
    }
    pub fn templates_dir(&self) -> PathBuf {
        folder_or(&self.templates_folder, "Modèles")
    }
}

/// The date and the time of now, on the clock of the computer
fn now() -> chrono::NaiveDateTime {
    chrono::Local::now().naive_local()
}

impl FinderApp {
    /// *Note journalière*: the note of today opened in the viewer; made first when it does not exist (with the template
    /// chosen, else the date as its title), never over a file
    pub fn daily_note(&mut self) {
        let at = now();
        let path = templates::daily_path(&self.note_files.daily_dir(), &self.note_files.daily_format, at);
        if !path.exists() {
            let dir = self.note_files.templates_dir();
            let title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let text = match templates::find(&dir, &self.note_files.daily_template) {
                Some(template) => match std::fs::read_to_string(&template) {
                    Ok(source) => templates::render(&source, &title, at),
                    Err(e) => {
                        self.notice = Some(format!("Impossible de lire le modèle {}: {e}", template.display()));
                        return;
                    }
                },
                None => templates::default_daily(at),
            };
            if let Err(e) = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| write_new(&path, &text)) {
                // made by another program since the check: it is opened as it is
                if e.kind() != std::io::ErrorKind::AlreadyExists {
                    self.notice = Some(format!("Impossible de créer la note journalière: {e}"));
                    return;
                }
            }
        }
        self.follow(&path);
    }

    /// The templates of the folder of the templates, with their names
    pub(crate) fn note_templates(&self) -> Vec<(String, PathBuf)> {
        let dir = self.note_files.templates_dir();
        templates::list(&dir).into_iter().map(|p| (templates::name(&dir, &p), p)).collect()
    }

    /// A new note in the current folder, opened in the viewer: named `name` (else after the template, else "note sans
    /// titre"), with the text of `template` and its variables replaced (none: empty). Never over a file: the next
    /// name is taken (`Réunion 2.md`).
    pub(crate) fn new_note_from(&mut self, template: Option<&Path>, name: &str) {
        let folder = self.folder().to_path_buf();
        let source = match template.map(std::fs::read_to_string) {
            Some(Ok(text)) => Some(text),
            Some(Err(e)) => {
                self.notice = Some(format!("Impossible de lire le modèle: {e}"));
                return;
            }
            None => None,
        };
        let base = match name.trim() {
            "" => template.and_then(Path::file_stem).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "note sans titre".to_owned()),
            typed => typed.strip_suffix(".md").unwrap_or(typed).to_owned(),
        };
        let base = templates::sanitize(&base);
        let at = now();
        for n in 1..1000 {
            let stem = if n == 1 { base.clone() } else { format!("{base} {n}") };
            let path = folder.join(format!("{stem}.md"));
            let text = source.as_deref().map(|s| templates::render(s, &stem, at)).unwrap_or_default();
            match write_new(&path, &text) {
                Ok(()) => {
                    self.follow(&path);
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    self.notice = Some(format!("Impossible de créer la note: {e}"));
                    return;
                }
            }
        }
    }
}

/// Writes a file that must not exist yet (`create_new`: a file made since the name was chosen is never overwritten)
fn write_new(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new().write(true).create_new(true).open(path)?.write_all(text.as_bytes())
}
