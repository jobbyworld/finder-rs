//! The cells of a `.base` view that the person edited, written to the notes they belong to.
//!
//! `base_view` writes nothing: it gives a [`CellChange`] only for an explicit edit of a cell. Each change is applied to
//! the text the disk has now (`frontmatter::apply`), through the same atomic write as the properties block of the
//! notes (`notes::write_atomic`), with guards so that a write never loses anything:
//!
//! * the file is read twice (a program writing it makes the two reads differ), is not empty and has a closed front matter;
//! * the value of the key on the disk is still the one the cell started from (`previous`): else the note changed
//!   meanwhile, the cell is not written over and the person is told;
//! * after the edit, every other key of the properties reads exactly as before (a safety net against a list emptied
//!   by mistake), else nothing is written.

use std::path::PathBuf;

use pyegui_core::base_edit::{self, BaseEdit};
use pyegui_core::base_view::{CellChange, NewNoteRequest};
use pyegui_core::frontmatter::{self, Edit, Value};

use crate::notes::{read_twice, write_atomic};

/// What a write did
#[derive(Debug, PartialEq)]
pub enum Written {
    /// the file was written
    Yes,
    /// the disk already had the value
    Already,
}

/// The text with the change applied to `disk` (the fresh text of the file, not the one the cell was drawn from), or why
/// it must not be written. None: the disk already holds the value. The reasons are the words of the line shown
/// after « {name} » non modifiée :
pub fn apply_guarded(disk: &str, change: &CellChange) -> Result<Option<String>, String> {
    if disk.trim().is_empty() {
        return Err("le fichier est vide".into());
    }
    if disk.starts_with("---") && frontmatter::split(disk).front.is_none() {
        return Err("le front matter n'est pas fermé".into());
    }
    let before = frontmatter::read(disk);
    if let Some(error) = &before.error {
        return Err(format!("front matter illisible : {error}"));
    }
    if before.get(&change.key).map(|e| &e.value).unwrap_or(&Value::Empty) == &change.value {
        return Ok(None);
    }
    // the note changed since the cell was drawn: not written over (the values are those `frontmatter::read` gives, as
    // the cell was built from)
    if before.get(&change.key).map(|e| &e.value).unwrap_or(&Value::Empty) != &change.previous {
        return Err("la note a changé depuis l'affichage de la cellule".into());
    }
    let new = match frontmatter::apply(disk, &[change.edit()]) {
        Ok(new) => new,
        Err(error) => return Err(format!("!Propriété « {} » non modifiée : {error}", change.key)),
    };
    let after = frontmatter::read(&new);
    let others_kept = before.entries.iter().filter(|e| e.key != change.key).all(|e| after.get(&e.key).is_some_and(|a| a.value == e.value))
        && after.entries.iter().filter(|e| e.key != change.key).all(|a| before.get(&a.key).is_some());
    if !others_kept {
        return Err("l'écriture aurait changé une autre propriété".into());
    }
    if after.get(&change.key).map(|e| &e.value) != Some(&change.value) {
        return Err("l'écriture aurait changé une autre propriété".into());
    }
    Ok(Some(new))
}

fn stamp(path: &std::path::Path) -> Option<(Option<std::time::SystemTime>, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok(), m.len()))
}

/// Reads the file twice, lets `make` turn its text into the new one (None: nothing to write; an error that starts with
/// `!` is already the whole line), then writes it through a temporary file after checking that mtime and size did not
/// move since the read. The error is the line to show: « {name} » non modifiée : {reason}
pub fn write_guarded(path: &std::path::Path, make: impl FnOnce(&str) -> Result<Option<String>, String>) -> Result<Written, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let refused = |reason: &str| format!("« {name} » non modifiée : {reason}");
    let first = stamp(path);
    let disk = match read_twice(path) {
        Ok(Some(text)) => text,
        Ok(None) => return Err(refused("le fichier change pendant la lecture")),
        Err(error) => return Err(refused(&error.to_string())),
    };
    let new = match make(&disk) {
        Ok(None) => return Ok(Written::Already),
        Ok(Some(new)) => new,
        Err(reason) => {
            return Err(match reason.strip_prefix('!') {
                Some(line) => line.to_owned(),
                None => refused(&reason),
            })
        }
    };
    // mtime and size did not move since the read: nobody wrote the file meanwhile
    if first.is_none() || stamp(path) != first {
        return Err(refused("le fichier a changé sur le disque, recommencez"));
    }
    write_atomic(path, &new).map_err(|e| refused(&e.to_string()))?;
    Ok(Written::Yes)
}

/// Writes one cell edit to its note, at once. The line to show when it fails is in the error
pub fn write_change(change: &CellChange) -> Result<Written, String> {
    let written = write_guarded(&change.path, |disk| apply_guarded(disk, change))?;
    pyegui_core::dlog!("base", "{} <- {}", change.path.display(), change.key);
    Ok(written)
}

/// The edits of the configuration of a base, applied in order to the text the disk has now, in one write
pub fn write_config(path: &std::path::Path, edits: &[BaseEdit]) -> Result<Written, String> {
    let written = write_guarded(path, |disk| match if disk.trim().is_empty() { Err(base_edit::EditError::Invalid("le fichier est vide".into())) } else { base_edit::apply(disk, edits) } {
        Ok(new) if new == disk => Ok(None),
        Ok(new) => Ok(Some(new)),
        Err(error) => Err(error.to_string()),
    })?;
    pyegui_core::dlog!("base", "{} configured ({} edits)", path.display(), edits.len());
    Ok(written)
}

/// Creates the note a view asked for (never over a file), its front matter made of the properties the filters imply.
/// The path of the note is given back
pub fn create_note(request: &NewNoteRequest) -> Result<PathBuf, String> {
    let exists = || format!("La note « {} » existe déjà", request.name);
    let file = crate::notelinks::base_note_target(&request.base, request.folder.as_deref(), &request.name)?;
    if file.exists() {
        return Err(exists());
    }
    let mut text = String::new();
    for (key, value) in &request.properties {
        text = frontmatter::apply(&text, &[Edit::Set { key: key.clone(), value: value.clone() }]).map_err(|e| format!("Propriété « {key} » non écrite : {e}"))?;
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    use std::io::Write;
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&file) {
        Ok(mut f) => {
            if let Err(error) = f.write_all(text.as_bytes()) {
                drop(f);
                let _ = std::fs::remove_file(&file);
                return Err(error.to_string());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(exists()),
        Err(e) => return Err(e.to_string()),
    }
    pyegui_core::dlog!("base", "note created {}", file.display());
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &std::path::Path, key: &str, value: Value, previous: Value) -> CellChange {
        CellChange { path: PathBuf::from(path), key: key.into(), value, previous }
    }

    fn list(items: &[&str]) -> Value {
        Value::List(items.iter().map(|s| s.to_string()).collect())
    }

    const NOTE: &str = "---\ntitle: A\ntags:\n  - one\n  - two\ntest: [x, y]\nstatus: todo\n---\nBody text\n";

    #[test]
    fn a_cell_edit_keeps_the_other_keys_and_the_lists() {
        let c = change(std::path::Path::new("a.md"), "status", Value::Text("done".into()), Value::Text("todo".into()));
        let new = apply_guarded(NOTE, &c).unwrap().unwrap();
        let f = frontmatter::read(&new);
        assert_eq!(f.get("status").unwrap().value, Value::Text("done".into()));
        assert_eq!(f.get("tags").unwrap().value, list(&["one", "two"]));
        assert_eq!(f.get("test").unwrap().value, list(&["x", "y"]));
        assert_eq!(f.get("title").unwrap().value, Value::Text("A".into()));
        assert!(new.ends_with("---\nBody text\n"));
    }

    #[test]
    fn a_list_cell_edit_changes_only_that_list() {
        let c = change(std::path::Path::new("a.md"), "tags", list(&["one", "two", "three"]), list(&["one", "two"]));
        let new = apply_guarded(NOTE, &c).unwrap().unwrap();
        let f = frontmatter::read(&new);
        assert_eq!(f.get("tags").unwrap().value, list(&["one", "two", "three"]));
        assert_eq!(f.get("test").unwrap().value, list(&["x", "y"]));
    }

    #[test]
    fn the_edit_goes_on_the_fresh_disk_text_not_on_the_text_drawn() {
        // another program changed `title` after the cell was drawn: it is kept, only `status` is set
        let disk = NOTE.replace("title: A", "title: Z");
        let c = change(std::path::Path::new("a.md"), "status", Value::Text("done".into()), Value::Text("todo".into()));
        let f = frontmatter::read(&apply_guarded(&disk, &c).unwrap().unwrap());
        assert_eq!(f.get("title").unwrap().value, Value::Text("Z".into()));
        assert_eq!(f.get("status").unwrap().value, Value::Text("done".into()));
    }

    #[test]
    fn nothing_is_written_for_an_empty_file_an_open_front_matter_or_the_same_value() {
        let c = change(std::path::Path::new("a.md"), "status", Value::Text("done".into()), Value::Text("todo".into()));
        assert!(apply_guarded("", &c).is_err());
        assert!(apply_guarded("---\nstatus: todo\nbody", &c).is_err());
        let same = change(std::path::Path::new("a.md"), "status", Value::Text("todo".into()), Value::Text("todo".into()));
        assert_eq!(apply_guarded(NOTE, &same).unwrap(), None);
    }

    #[test]
    fn a_note_changed_since_the_cell_was_drawn_is_refused_and_untouched() {
        let dir = std::env::temp_dir().join(format!("finder-basewrite-prev-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("n.md");
        std::fs::write(&path, NOTE.replace("status: todo", "status: wip")).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        let c = change(&path, "status", Value::Text("done".into()), Value::Text("todo".into()));
        let error = write_change(&c).unwrap_err();
        assert!(error.contains("la note a changé depuis l'affichage de la cellule") && error.contains("non modifiée"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        // unchanged since drawn: written
        std::fs::write(&path, NOTE).unwrap();
        assert_eq!(write_change(&c), Ok(Written::Yes));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn previous_is_read_the_same_for_block_and_flow_lists_and_numbers() {
        // the cell started from what frontmatter::read gives, whatever the style of the list
        for note in [NOTE, "---
tags: [one, two]
price: 3
---
B
"] {
            let read = frontmatter::read(note);
            let previous = read.get("tags").unwrap().value.clone();
            let c = change(std::path::Path::new("a.md"), "tags", list(&["one", "two", "three"]), previous);
            assert!(apply_guarded(note, &c).unwrap().is_some());
        }
        let note = "---
price: 3
---
B
";
        let previous = frontmatter::read(note).get("price").unwrap().value.clone();
        let c = change(std::path::Path::new("a.md"), "price", Value::Number(4.0), previous);
        assert!(apply_guarded(note, &c).unwrap().is_some());
        // a key absent from the disk starts from Empty
        let c = change(std::path::Path::new("a.md"), "due", Value::Text("x".into()), Value::Empty);
        assert!(apply_guarded(note, &c).unwrap().is_some());
    }

    #[test]
    fn a_new_key_is_added_and_crlf_is_kept() {
        let note = "---\r\ntags: [a, b]\r\n---\r\nBody\r\n";
        let c = change(std::path::Path::new("a.md"), "due", Value::Date("2026-12-01".into()), Value::Empty);
        let new = apply_guarded(note, &c).unwrap().unwrap();
        assert!(new.contains("due: 2026-12-01\r\n"));
        assert!(new.contains("tags: [a, b]\r\n"));
        assert!(!new.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn write_change_writes_the_file_and_refuses_a_bad_disk() {
        let dir = std::env::temp_dir().join(format!("finder-basewrite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("n.md");
        std::fs::write(&path, NOTE).unwrap();
        let c = change(&path, "status", Value::Text("done".into()), Value::Text("todo".into()));
        assert_eq!(write_change(&c), Ok(Written::Yes));
        let disk = std::fs::read_to_string(&path).unwrap();
        assert_eq!(frontmatter::read(&disk).get("tags").unwrap().value, list(&["one", "two"]));
        // the same edit again: the disk already holds the value
        assert_eq!(write_change(&c), Ok(Written::Already));
        // a file that reads empty is not written over
        std::fs::write(&path, "").unwrap();
        assert!(write_change(&c).unwrap_err().contains("le fichier est vide"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        // the front matter is not closed
        std::fs::write(&path, "---\nstatus: todo\nbody").unwrap();
        assert!(write_change(&c).unwrap_err().contains("front matter"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "---\nstatus: todo\nbody");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("finder-basewrite-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_config_edit_keeps_the_rest_of_a_real_base_byte_identical() {
        // `PYEGUI_TEST_VAULT`: a vault with TaskNotes/Views/tasks-default.base (read only: the test works on a copy)
        let Some(vault) = std::env::var_os("PYEGUI_TEST_VAULT") else { return };
        let real = PathBuf::from(vault).join("TaskNotes").join("Views").join("tasks-default.base");
        let Ok(original) = std::fs::read_to_string(real) else { return };
        let dir = temp("config");
        let path = dir.join("tasks-default.base");
        std::fs::write(&path, &original).unwrap();
        let edits = [BaseEdit::SetDisplayName { id: "note.zzz_new".into(), name: Some("Zzz".into()) }, BaseEdit::SetLimit { view: 0, limit: Some(7) }];
        assert_eq!(write_config(&path, &edits), Ok(Written::Yes));
        let new = std::fs::read_to_string(&path).unwrap();
        assert!(new.contains("zzz_new") && new.contains("Zzz"));
        // every line of the original that is not the limit is still there, in the same order
        let mut rest = new.split('\n');
        for line in original.split('\n').filter(|l| !l.trim_start().starts_with("limit:")) {
            assert!(rest.any(|l| l == line), "line lost: {line}");
        }
        // the formulas are written as they were, byte for byte
        let formulas = |t: &str| t.split("\nviews:").next().unwrap().to_owned();
        assert!(formulas(&new).starts_with(formulas(&original).trim_end()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_config_edit_on_an_empty_base_is_refused() {
        let dir = temp("config-empty");
        let path = dir.join("a.base");
        std::fs::write(&path, "  \n").unwrap();
        let error = write_config(&path, &[BaseEdit::AddView { kind: "table".into(), name: "T".into() }]).unwrap_err();
        assert!(error.contains("le fichier est vide"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "  \n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_config_edit_that_fails_writes_nothing() {
        let dir = temp("config-bad");
        let path = dir.join("a.base");
        let text = "views:\n  - type: table\n    name: T\n";
        std::fs::write(&path, text).unwrap();
        let error = write_config(&path, &[BaseEdit::DeleteView { view: 5 }]).unwrap_err();
        assert!(error.contains("non modifiée"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_changed_between_the_read_and_the_write_is_not_overwritten() {
        let dir = temp("race");
        let path = dir.join("a.base");
        std::fs::write(&path, "views:\n  - type: table\n    name: T\n").unwrap();
        let other = "views:\n  - type: table\n    name: Other\n    limit: 1\n";
        // `make` runs after the read: another program writes the file then
        let result = write_guarded(&path, |disk| {
            std::fs::write(&path, other).unwrap();
            Ok(Some(disk.replace("name: T", "name: Mine")))
        });
        assert!(result.unwrap_err().contains("a changé sur le disque"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), other);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_note_is_created_with_the_properties_and_never_over_a_file() {
        let dir = temp("create");
        std::fs::create_dir_all(dir.join(".obsidian")).unwrap();
        let base = dir.join("Views").join("t.base");
        std::fs::create_dir_all(base.parent().unwrap()).unwrap();
        std::fs::write(&base, "views: []\n").unwrap();
        let request = NewNoteRequest {
            base: base.clone(),
            view: 0,
            name: "Neuve".into(),
            folder: Some("Notes".into()),
            properties: vec![("tags".into(), Value::List(vec!["task".into()])), ("status".into(), Value::Text("todo".into()))],
        };
        let file = create_note(&request).unwrap();
        assert_eq!(file, dir.join("Notes").join("Neuve.md"));
        let text = std::fs::read_to_string(&file).unwrap();
        let f = frontmatter::read(&text);
        assert_eq!(f.get("tags").unwrap().value, Value::List(vec!["task".into()]));
        assert_eq!(f.get("status").unwrap().value, Value::Text("todo".into()));
        // the second time the note exists: refused, and what is there is not touched
        std::fs::write(&file, "mine").unwrap();
        assert_eq!(create_note(&request).unwrap_err(), "La note « Neuve » existe déjà");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
        // no folder: next to the base; a folder that goes up is refused
        let root = NewNoteRequest { folder: None, name: "Racine".into(), properties: vec![], ..request.clone() };
        assert_eq!(create_note(&root).unwrap(), dir.join("Views").join("Racine.md"));
        assert_eq!(std::fs::read_to_string(dir.join("Views").join("Racine.md")).unwrap(), "");
        let up = NewNoteRequest { folder: Some("../dehors".into()), ..request.clone() };
        assert!(create_note(&up).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
