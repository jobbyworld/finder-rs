//! The links of a note, like `note_index`, `note_create_target` and `note_create_do` of `examples/finder.py`: the
//! `VaultIndex` of each vault (made once, walked again after the disk changed), and the creation of the note a link
//! points at (only after the person confirmed, never over a file).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pyegui_core::embed::{sanitize_note_name, VaultIndex};
use pyegui_core::frontmatter;
use pyegui_core::watcher::{lock, Core};

use crate::sheets;

/// `note_refresh` of `APP_STYLE`: seconds at least between two walks of the vault after the disk changed
const REFRESH: f32 = 1.5;

struct Entry {
    index: VaultIndex,
    version: u64,
}

static INDEXES: Mutex<Option<HashMap<PathBuf, Entry>>> = Mutex::new(None);

/// The folder whose files the embeds and the links of a note are looked for in: its vault, else its folder
pub fn root(path: &Path) -> PathBuf {
    frontmatter::find_vault(path).or_else(|| path.parent().map(Path::to_path_buf)).unwrap_or_default()
}

/// Runs `f` with the index of the vault of the note (of the folder of the note when it is in none: the core then
/// indexes the files of that folder only): made once per vault, walked again after the disk changed (the watcher says
/// it, at most once in `note_refresh` seconds)
pub fn with_index<R>(path: &Path, core: &Arc<Mutex<Core>>, dark: bool, f: impl FnOnce(&VaultIndex) -> R) -> R {
    let root = root(path);
    let version = lock(core).generation_of(&root);
    let refresh = Duration::from_secs_f32(sheets::try_number("note_refresh", dark).unwrap_or(REFRESH));
    let mut all = INDEXES.lock().unwrap_or_else(|e| e.into_inner());
    let entry = match all.get_or_insert_with(HashMap::new).entry(root.clone()) {
        std::collections::hash_map::Entry::Occupied(e) => {
            let e = e.into_mut();
            // not walked yet when it was too soon: the version is kept to ask again
            if e.version != version && e.index.refresh_throttled(refresh) {
                e.version = version;
            }
            e
        }
        std::collections::hash_map::Entry::Vacant(v) => {
            lock(core).watch_path(&root);
            v.insert(Entry { index: VaultIndex::scan(&root), version })
        }
    };
    f(&entry.index)
}

/// Walks the vault of the note again now (a note was created)
pub fn refresh(path: &Path, core: &Arc<Mutex<Core>>) {
    let root = root(path);
    let version = lock(core).generation_of(&root);
    if let Some(entry) = INDEXES.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.get_mut(&root)) {
        entry.index.refresh();
        entry.version = version;
    }
}

/// The path with its links resolved as far as it exists (the rest as it is): what `realpath` does
fn real(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut here = path.to_path_buf();
    loop {
        if let Ok(done) = std::fs::canonicalize(&here) {
            return rest.iter().rev().fold(done, |p, part: &std::ffi::OsString| p.join(part));
        }
        match (here.file_name().map(|n| n.to_owned()), here.parent().map(Path::to_path_buf)) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                here = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// The file to create for the name of a link of the note `note`, or the problem: next to the note, or under its vault
/// when the name has a path (`dossier/nom`). The name is cleaned by the core (`sanitize_note_name`: a name that goes up
/// (`..`), is empty or reserved is refused); one that leaves its folder by a link is refused here
pub fn create_target(name: &str, note: &Path) -> Result<PathBuf, String> {
    let Some((folder, file)) = sanitize_note_name(name) else { return Err("nom refusé (vide, « .. » ou nom réservé)".into()) };
    let base = if folder.is_some() { root(note) } else { note.parent().map(Path::to_path_buf).unwrap_or_default() };
    let mut path = base.clone();
    for part in folder.iter().flat_map(|f| f.split('/')) {
        path.push(part);
    }
    path.push(file);
    if !real(&path).starts_with(real(&base)) {
        return Err("nom refusé (hors du dossier)".into());
    }
    Ok(path)
}

/// The file of a note created from a base: `name.md` in `folder` (from the root of the vault of the base), else next
/// to the base. The name has no folder, the folder cannot go up (`..`) nor leave the root by a link
pub fn base_note_target(base: &Path, folder: Option<&str>, name: &str) -> Result<PathBuf, String> {
    match sanitize_note_name(name) {
        Some((None, file)) => {
            let root = root(base);
            let mut path = if folder.is_some() { root.clone() } else { base.parent().map(Path::to_path_buf).unwrap_or_else(|| root.clone()) };
            for part in folder.iter().flat_map(|f| f.split(['/', '\\'])).filter(|p| !p.is_empty() && *p != ".") {
                if part == ".." {
                    return Err("dossier refusé (hors du coffre)".into());
                }
                path.push(part);
            }
            path.push(file);
            if !real(&path).starts_with(real(&root)) {
                return Err("dossier refusé (hors du coffre)".into());
            }
            Ok(path)
        }
        _ => Err("nom de note refusé".into()),
    }
}

/// Creates the empty note (never over a file: `create_new`), the folders above it as needed. An existing file is
/// left as it is
pub fn create(file: &Path) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::OpenOptions::new().write(true).create_new(true).open(file) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()), // created meanwhile: opened as it is
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("finder-links-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join(".obsidian")).unwrap();
        std::fs::create_dir_all(d.join("Ranger")).unwrap();
        std::fs::write(d.join("Ranger/Source.md"), "x").unwrap();
        std::fs::write(d.join("Ranger/Note.md"), "x").unwrap();
        d
    }

    #[test]
    fn the_target_of_a_created_note() {
        let v = vault("target");
        let note = v.join("Ranger/Note.md");
        let here = v.join("Ranger");
        assert_eq!(create_target("Nouvelle", &note), Ok(here.join("Nouvelle.md")));
        assert_eq!(create_target("Doss/Sous/Neuf", &note), Ok(v.join("Doss/Sous/Neuf.md")));
        assert!(create_target("../x", &note).is_err());
        assert!(create_target("a/../../x", &note).is_err());
        assert!(create_target("./x", &note).is_err());
        assert_eq!(create_target("bad:na*me?", &note), Ok(here.join("badname.md")));
        assert_eq!(create_target("Source", &note), Ok(here.join("Source.md")));
        assert_eq!(create_target("Déjà.MD", &note), Ok(here.join("Déjà.md")));
        assert!(create_target("", &note).is_err());
        assert!(create_target(" / ?? ", &note).is_err());
        assert!(create_target(".md", &note).is_err());
        assert!(create_target("CON", &note).is_err());
        assert!(create_target("Doss/com1.md", &note).is_err());
        assert_eq!(create_target("Nom.md", &note), Ok(here.join("Nom.md")));
        // a folder that is a link to the outside is refused
        #[cfg(unix)]
        {
            let outside = std::env::temp_dir().join(format!("finder-links-out-{}", std::process::id()));
            std::fs::create_dir_all(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, v.join("Lien")).unwrap();
            assert!(create_target("Lien/x", &note).is_err());
            let _ = std::fs::remove_dir_all(&outside);
        }
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn creating_never_writes_over_a_file() {
        let v = vault("create");
        let existing = v.join("Ranger/Source.md");
        create(&existing).unwrap();
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "x");
        let new = v.join("Doss/Sous/Neuf.md");
        create(&new).unwrap();
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "");
        let _ = std::fs::remove_dir_all(&v);
    }
}
