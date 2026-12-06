//! The links of a note, like `note_index`, `note_create_target` and `note_create_do` of `examples/finder.py`: the
//! files that a `[[link]]` or a `![[embed]]` points at are found in the table `files` of the SQLite database (no walk
//! of the disk: what the Finder has indexed), and the note a link points at is created only after the person
//! confirmed, never over a file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use finder_notes::embed::{self, sanitize_note_name, LinkIndex};
use finder_notes::frontmatter;
use finder_files::watcher::{lock, Core};
use rusqlite::Connection;

use crate::sheets;

/// `note_refresh` of `APP_STYLE`: seconds at least between two forgettings of the answers after the disk changed
const REFRESH: f32 = 1.5;

/// The folder whose files the links of a note are looked for in: its vault, else its folder
pub fn root(path: &Path) -> PathBuf {
    frontmatter::find_vault(path).or_else(|| path.parent().map(Path::to_path_buf)).unwrap_or_default()
}

/// What the database answered, kept until the disk changes: a note asks for each of its links at every frame
struct Memo {
    conn: Option<Connection>,
    answers: HashMap<(String, Option<PathBuf>), Option<PathBuf>>,
    /// the version of the watcher of each root when the answers were last forgotten
    versions: HashMap<PathBuf, (u64, Instant)>,
}

static MEMO: Mutex<Option<Memo>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(1);

/// The links of the notes, asked of the database
pub struct SqlIndex<'a> {
    memo: &'a Mutex<Option<Memo>>,
}

/// `text` as a LIKE pattern that matches it literally (with `ESCAPE '\'`)
fn like_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// The files of the table `files` a link `name` could mean, before the ranking of the core
fn query(conn: &Connection, name: &str) -> Vec<PathBuf> {
    let q = name.trim().replace('\\', "/");
    let q = q.trim_start_matches('/');
    if q.is_empty() {
        return vec![];
    }
    let rows = |sql: &str, args: &[&dyn rusqlite::ToSql]| -> Vec<PathBuf> {
        let Ok(mut s) = conn.prepare_cached(sql) else { return vec![] };
        s.query_map(args, |r| r.get::<_, String>(0)).map(|r| r.flatten().map(PathBuf::from).collect()).unwrap_or_default()
    };
    if q.contains('/') {
        let tail = like_escape(q);
        rows(
            "SELECT path FROM files WHERE COALESCE(is_dir, 0) = 0 AND (path LIKE ?1 ESCAPE '\\' OR path LIKE ?2 ESCAPE '\\')",
            &[&format!("%/{tail}"), &format!("%/{tail}.md")],
        )
    } else {
        rows(
            "SELECT path FROM files WHERE COALESCE(is_dir, 0) = 0 AND (name = ?1 COLLATE NOCASE OR name = ?2 COLLATE NOCASE)",
            &[&q, &format!("{q}.md")],
        )
    }
}

/// The file `name` (a path from the folder of the note, with or without `.md`), when it exists on the disk
fn next_to(name: &str, from: Option<&Path>) -> Option<PathBuf> {
    let dir = from?.parent()?;
    let name = name.trim().trim_start_matches("./");
    if name.is_empty() || name.starts_with('/') || name.split('/').any(|p| p == "..") {
        return None;
    }
    let plain = dir.join(name);
    if plain.is_file() {
        return Some(plain);
    }
    let md = dir.join(format!("{name}.md"));
    md.is_file().then_some(md)
}

impl LinkIndex for SqlIndex<'_> {
    fn resolve(&self, name: &str, from: Option<&Path>) -> Option<PathBuf> {
        let mut guard = self.memo.lock().unwrap_or_else(|e| e.into_inner());
        let memo = guard.as_mut()?;
        let key = (name.to_owned(), from.map(Path::to_path_buf));
        if let Some(answer) = memo.answers.get(&key) {
            return answer.clone();
        }
        let found = memo.conn.as_ref().and_then(|conn| {
            let all = query(conn, name);
            // what the database found, filtered and ranked by the rules of the core (case, accents, folders)
            embed::nearest(embed::candidates(all.iter(), name), from)
        });
        // a file the database does not know yet (a folder not visited) is still found next to the note, as the Édition
        // mode does: the two modes agree on what a link points at
        let found = found.or_else(|| next_to(name, from));
        memo.answers.insert(key, found.clone());
        found
    }

    fn generation(&self) -> u64 {
        GENERATION.load(Ordering::Relaxed)
    }
}

/// Runs `f` with the links of the note answered by the database. The answers are forgotten when the watcher says the
/// folder of the note changed (at most once in `note_refresh` seconds), so a note indexed meanwhile is found
pub fn with_index<R>(path: &Path, core: &Arc<Mutex<Core>>, dark: bool, f: impl FnOnce(&SqlIndex) -> R) -> R {
    let root = root(path);
    let version = lock(core).generation_of(&root);
    let refresh = Duration::from_secs_f32(sheets::try_number("note_refresh", dark).unwrap_or(REFRESH));
    {
        let mut guard = MEMO.lock().unwrap_or_else(|e| e.into_inner());
        let memo = guard.get_or_insert_with(|| Memo {
            conn: crate::tagstore::open_links(),
            answers: HashMap::new(),
            versions: HashMap::new(),
        });
        match memo.versions.get(&root) {
            None => {
                lock(core).watch_path(&root);
                memo.versions.insert(root.clone(), (version, Instant::now()));
            }
            Some((seen, at)) if *seen != version && at.elapsed() >= refresh => {
                memo.versions.insert(root.clone(), (version, Instant::now()));
                memo.answers.clear();
                GENERATION.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
    }
    f(&SqlIndex { memo: &MEMO })
}

/// Records the folder of the note in the database again and forgets the answers (a note was created)
pub fn refresh(path: &Path, _core: &Arc<Mutex<Core>>) {
    if let Some(folder) = path.parent() {
        crate::tagstore::index_children(None, folder);
    }
    if let Some(memo) = MEMO.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        memo.answers.clear();
    }
    GENERATION.fetch_add(1, Ordering::Relaxed);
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
    fn the_links_are_found_in_the_files_table_nearest_first() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE files (path TEXT PRIMARY KEY, name TEXT, is_dir INTEGER)").unwrap();
        for (path, dir) in [("/v/a/Note.md", 0), ("/v/b/note.md", 0), ("/v/b/img/Photo.png", 0), ("/v/b", 1), ("/v/b/50%_off.md", 0)] {
            let name = path.rsplit('/').next().unwrap();
            db.execute("INSERT INTO files (path, name, is_dir) VALUES (?, ?, ?)", rusqlite::params![path, name, dir]).unwrap();
        }
        let found = |name: &str, from: &str| embed::nearest(embed::candidates(query(&db, name).iter(), name), Some(Path::new(from)));
        // a note without its extension, case apart; of two, the one nearest to the note
        assert_eq!(found("note", "/v/a/x.md"), Some(PathBuf::from("/v/a/Note.md")));
        assert_eq!(found("NOTE", "/v/b/x.md"), Some(PathBuf::from("/v/b/note.md")));
        // another file by its extension, a name with a folder, a folder is never a target
        assert_eq!(found("Photo.png", "/v/a/x.md"), Some(PathBuf::from("/v/b/img/Photo.png")));
        assert_eq!(found("img/photo", "/v/a/x.md"), None);
        assert_eq!(found("img/Photo.png", "/v/a/x.md"), Some(PathBuf::from("/v/b/img/Photo.png")));
        assert_eq!(found("b", "/v/a/x.md"), None);
        // `%` and `_` of a name are not wildcards
        assert_eq!(found("50%_off", "/v/a/x.md"), Some(PathBuf::from("/v/b/50%_off.md")));
        assert_eq!(found("5_%off", "/v/a/x.md"), None);
        assert_eq!(found("absent", "/v/a/x.md"), None);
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
