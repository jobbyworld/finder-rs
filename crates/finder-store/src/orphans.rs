//! The tags and the values of the meta properties follow their file when it moves or is renamed outside the app.
//!
//! They are attached to a path (`items`, `meta_values`). When the indexation finds that a recorded entry has
//! vanished ([`vanished`], called by `record_folder`: at navigation and when a folder is indexed), it looks among the
//! files it knows for the same file elsewhere (same kind, the same name for a folder; the same size and date for a
//! file, the same name first) that has no tag nor value of its own: the tags and values move to it
//! ([`move_path`]). Without one the path is noted in the table `gone` with what identifies it; when an entry new to
//! a folder matches a noted one ([`appeared`]) they move to it then. Nothing is lost on the way: the rows of a gone
//! path stay until [`forget`] (the dedicated check, [`check`], lists them and the person confirms); a gone path is
//! left out of the tag views.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};

/// The paths that vanished while they had tags or values, with what identifies the file
pub const TABLE: &str = "CREATE TABLE IF NOT EXISTS gone (
    path TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    is_dir INTEGER NOT NULL,
    size INTEGER,
    modified REAL,
    gone_at REAL NOT NULL
)";

/// The tables whose rows are attached to a path (`files` also has `parent`)
const PATH_TABLES: [&str; 6] = ["items", "meta_values", "files", "fm_info", "pdf_info", "favorites"];

fn like_below(path: &str) -> String {
    let escaped = path.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("{escaped}{}%", std::path::MAIN_SEPARATOR)
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn table_exists(db: &Connection, table: &str) -> bool {
    db.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?", [table], |_| Ok(())).optional().ok().flatten().is_some()
}

/// Moves what is recorded of `from` and below it to `to`: tags, values, index rows, favorites. A row the new path
/// already has is kept (the moved one is dropped). Returns the tags and values moved.
pub fn move_path(db: &Connection, from: &str, to: &str) -> usize {
    if from == to {
        return 0;
    }
    let below = like_below(from);
    let cut = from.chars().count() as i64 + 1;
    let mut moved = 0;
    for table in PATH_TABLES {
        if !table_exists(db, table) {
            continue;
        }
        let one = db.execute(&format!("UPDATE OR IGNORE {table} SET path = ?1 WHERE path = ?2"), params![to, from]).unwrap_or(0);
        let under = db
            .execute(&format!("UPDATE OR IGNORE {table} SET path = ?1 || substr(path, ?2) WHERE path LIKE ?3 ESCAPE '\\'"), params![to, cut, below])
            .unwrap_or(0);
        let _ = db.execute(&format!("DELETE FROM {table} WHERE path = ?1 OR path LIKE ?2 ESCAPE '\\'"), params![from, below]);
        if matches!(table, "items" | "meta_values") {
            moved += one + under;
        }
    }
    if table_exists(db, "files") {
        let _ = db.execute("UPDATE files SET parent = ?1 WHERE parent = ?2", params![to, from]);
        let _ = db.execute("UPDATE files SET parent = ?1 || substr(parent, ?2) WHERE parent LIKE ?3 ESCAPE '\\'", params![to, cut, below]);
        if let Some(name) = Path::new(to).file_name() {
            let _ = db.execute("UPDATE files SET name = ? WHERE path = ?", params![name.to_string_lossy(), to]);
        }
    }
    if table_exists(db, "gone") {
        let _ = db.execute("DELETE FROM gone WHERE path = ?1 OR path LIKE ?2 ESCAPE '\\'", params![from, below]);
    }
    moved
}

/// Whether tags or values of the person (not the ones a front matter gives) are attached to the path, or below it
/// for a folder
pub fn has_data(db: &Connection, path: &str, is_dir: bool) -> bool {
    let below = if is_dir { like_below(path) } else { String::from("\u{0}") };
    let items: bool = db
        .query_row("SELECT EXISTS(SELECT 1 FROM items WHERE path = ?1 OR path LIKE ?2 ESCAPE '\\')", params![path, below], |r| r.get(0))
        .unwrap_or(false);
    items
        || db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM meta_values WHERE (path = ?1 OR path LIKE ?2 ESCAPE '\\') AND source != ?3)",
                params![path, below, crate::fmimport::SOURCE],
                |r| r.get(0),
            )
            .unwrap_or(false)
}

/// What identifies a file that moved: its kind, name, size and date
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    pub name: String,
    pub is_dir: bool,
    pub size: i64,
    pub modified: f64,
}

impl Identity {
    /// Whether `other` can be the same file: a folder by its name; a file by its size and date, and its name unless
    /// it has bytes (an empty file renamed cannot be told from another)
    fn matches(&self, other: &Identity) -> bool {
        if self.is_dir != other.is_dir {
            return false;
        }
        if self.is_dir {
            return self.name == other.name;
        }
        self.size == other.size && (self.modified - other.modified).abs() < 1e-3 && (self.name == other.name || self.size > 0)
    }
}

/// The one candidate that matches, the ones with the same name first; none when two are as good
fn pick<'a>(wanted: &Identity, candidates: &'a [(String, Identity)]) -> Option<&'a str> {
    let matching: Vec<&(String, Identity)> = candidates.iter().filter(|(_, c)| wanted.matches(c)).collect();
    let same_name: Vec<&&(String, Identity)> = matching.iter().filter(|(_, c)| c.name == wanted.name).collect();
    match (same_name.as_slice(), matching.as_slice()) {
        ([one], _) => Some(one.0.as_str()),
        ([], [one]) => Some(one.0.as_str()),
        _ => None,
    }
}

fn identity_of(db: &Connection, path: &str) -> Option<Identity> {
    db.query_row("SELECT COALESCE(name, ''), COALESCE(is_dir, 0), COALESCE(size, 0), COALESCE(modified, 0) FROM files WHERE path = ?", [path], |r| {
        Ok(Identity { name: r.get(0)?, is_dir: r.get::<_, i64>(1)? != 0, size: r.get(2)?, modified: r.get(3)? })
    })
    .optional()
    .ok()
    .flatten()
}

/// A recorded entry is no longer on the disk. When tags or values are attached to it, they go to the same file found
/// elsewhere in the index (`Some(new path)`), or the path is noted as gone. Call it before its rows of `files` go.
pub fn vanished(db: &Connection, path: &str, is_dir: bool) -> Option<String> {
    if !has_data(db, path, is_dir) {
        return None;
    }
    let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let identity = identity_of(db, path).unwrap_or(Identity { name, is_dir, size: 0, modified: 0.0 });
    let candidates: Vec<(String, Identity)> = {
        let sql = if is_dir {
            "SELECT path, name, is_dir, COALESCE(size, 0), COALESCE(modified, 0) FROM files WHERE is_dir = 1 AND name = ?1 AND path != ?2"
        } else {
            "SELECT path, name, is_dir, COALESCE(size, 0), COALESCE(modified, 0) FROM files WHERE is_dir = 0 AND size = ?3 AND abs(modified - ?4) < 0.001 AND path != ?2"
        };
        let Ok(mut statement) = db.prepare(sql) else { return None };
        let row = |r: &rusqlite::Row| Ok((r.get::<_, String>(0)?, Identity { name: r.get(1)?, is_dir: r.get::<_, i64>(2)? != 0, size: r.get(3)?, modified: r.get(4)? }));
        // a statement takes as many values as its highest number
        let rows = if is_dir { statement.query_map(params![identity.name, path], row) } else { statement.query_map(params![identity.name, path, identity.size, identity.modified], row) };
        rows.map(|rows| rows.flatten().filter(|(p, _)| Path::new(p).exists() && !has_data(db, p, is_dir)).collect()).unwrap_or_default()
    };
    if let Some(found) = pick(&identity, &candidates).map(str::to_owned) {
        let n = move_path(db, path, &found);
        finder_style::dlog!("sqlite", "moved outside the app: {path} -> {found} ({n} tags and values follow)");
        return Some(found);
    }
    if db.execute_batch(TABLE).is_ok() {
        let _ = db.execute(
            "INSERT OR REPLACE INTO gone (path, name, is_dir, size, modified, gone_at) VALUES (?, ?, ?, ?, ?, ?)",
            params![path, identity.name, is_dir, identity.size, identity.modified, now()],
        );
        finder_style::dlog!("sqlite", "gone with its tags or values: {path}");
    }
    None
}

/// Whether paths are noted as gone (then [`appeared`] is worth calling)
pub fn any_gone(db: &Connection) -> bool {
    table_exists(db, "gone") && db.query_row("SELECT EXISTS(SELECT 1 FROM gone)", [], |r| r.get(0)).unwrap_or(false)
}

/// An entry new to a folder: when it is a file noted as gone, its tags and values come to it. Returns the old path.
pub fn appeared(db: &Connection, path: &str, identity: &Identity) -> Option<String> {
    if !table_exists(db, "gone") || has_data(db, path, identity.is_dir) {
        return None;
    }
    let candidates: Vec<(String, Identity)> = {
        let mut statement = db.prepare("SELECT path, name, is_dir, COALESCE(size, 0), COALESCE(modified, 0) FROM gone WHERE is_dir = ?").ok()?;
        let rows = statement.query_map([identity.is_dir], |r| {
            Ok((r.get::<_, String>(0)?, Identity { name: r.get(1)?, is_dir: r.get::<_, i64>(2)? != 0, size: r.get(3)?, modified: r.get(4)? }))
        });
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    };
    let old = pick(identity, &candidates)?.to_owned();
    if old == path || Path::new(&old).exists() {
        // it came back where it was, or it is not gone after all
        let _ = db.execute("DELETE FROM gone WHERE path = ?", [&old]);
        return None;
    }
    let n = move_path(db, &old, path);
    finder_style::dlog!("sqlite", "found again: {old} -> {path} ({n} tags and values follow)");
    Some(old)
}

/// What the dedicated check found: the paths whose tags and values followed their file, and those still gone
#[derive(Debug, Default, PartialEq)]
pub struct Check {
    pub moved: Vec<(String, String)>,
    pub gone: Vec<String>,
}

/// Looks at every path that has tags or values: the missing ones follow their file when it is found in the index,
/// else they are noted as gone; a gone path that exists again is no longer gone. The rows of `fm_info` and `pdf_info`
/// of missing files are dropped (they are read again when the file comes back).
pub fn check(db: &Connection) -> Check {
    let _ = db.execute_batch(TABLE);
    let paths: Vec<String> = {
        let sql = format!("SELECT path FROM items UNION SELECT path FROM meta_values WHERE source != '{}' UNION SELECT path FROM gone", crate::fmimport::SOURCE);
        let Ok(mut statement) = db.prepare(&sql) else { return Check::default() };
        statement.query_map([], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
    };
    let mut out = Check::default();
    for path in paths {
        if Path::new(&path).exists() {
            let _ = db.execute("DELETE FROM gone WHERE path = ?", [&path]);
            continue;
        }
        let is_dir = identity_of(db, &path)
            .map(|i| i.is_dir)
            .or_else(|| db.query_row("SELECT is_dir FROM gone WHERE path = ?", [&path], |r| r.get::<_, i64>(0)).optional().ok().flatten().map(|d| d != 0))
            .unwrap_or(false);
        match vanished(db, &path, is_dir) {
            Some(to) => out.moved.push((path, to)),
            None => {
                if has_data(db, &path, is_dir) {
                    out.gone.push(path);
                }
            }
        }
    }
    for table in ["fm_info", "pdf_info"] {
        if !table_exists(db, table) {
            continue;
        }
        let missing: Vec<String> = db
            .prepare(&format!("SELECT path FROM {table}"))
            .and_then(|mut s| s.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().filter(|p| !Path::new(p).exists()).collect()))
            .unwrap_or_default();
        for path in missing {
            let _ = db.execute(&format!("DELETE FROM {table} WHERE path = ?"), [&path]);
        }
    }
    out.gone.sort();
    out.gone.dedup();
    out
}

/// The paths noted as gone, with the time they were found gone, oldest first
pub fn gone(db: &Connection) -> Vec<(String, f64)> {
    if !table_exists(db, "gone") {
        return vec![];
    }
    db.prepare("SELECT path, gone_at FROM gone ORDER BY gone_at, path")
        .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()))
        .unwrap_or_default()
}

/// Drops the tags and values of these paths (and below them), and their note of gone
pub fn forget(db: &Connection, paths: &[String]) {
    for path in paths {
        let below = like_below(path);
        for table in ["items", "meta_values", "gone"] {
            if table_exists(db, table) {
                let _ = db.execute(&format!("DELETE FROM {table} WHERE path = ?1 OR path LIKE ?2 ESCAPE '\\'"), params![path, below]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tagstore::{index_children, key, TagStore};

    fn setup(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("finder-orphans-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        let db = dir.join("tags.db");
        (dir, db)
    }

    #[test]
    fn a_file_moved_outside_the_app_keeps_its_tags_and_values() {
        let (dir, db) = setup("moved");
        let file = dir.join("a").join("rapport.txt");
        std::fs::write(&file, "contenu").unwrap();
        let mut store = TagStore::open(Some(&db)).unwrap();
        let tag = store.create("Client", "#ef4444", None).unwrap();
        store.tag(&file, tag);
        let def = store.create_meta("Statut", finder_notes::meta::MetaType::Text).unwrap();
        store.set_meta_value(&file, def, Some("fait"));
        index_children(Some(&db), &dir.join("a")).unwrap();
        index_children(Some(&db), &dir.join("b")).unwrap();

        // moved to b, the folder a seen first: the path is noted as gone, then found again in b
        let moved = dir.join("b").join("rapport.txt");
        std::fs::rename(&file, &moved).unwrap();
        index_children(Some(&db), &dir.join("a")).unwrap();
        assert_eq!(gone(&store.db).len(), 1);
        assert!(store.tagged_with(tag).is_empty(), "a gone path is left out of the tag views");
        index_children(Some(&db), &dir.join("b")).unwrap();
        assert!(gone(&store.db).is_empty());
        assert!(store.own(&moved).contains(&tag));
        assert_eq!(store.meta_value(&moved, def).as_deref(), Some("fait"));

        // renamed in its folder: found in one visit
        let renamed = dir.join("b").join("rapport final.txt");
        std::fs::rename(&moved, &renamed).unwrap();
        index_children(Some(&db), &dir.join("b")).unwrap();
        assert!(store.own(&renamed).contains(&tag));
        assert!(store.own(&moved).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_moved_takes_what_is_below_it_and_the_check_lists_what_is_lost() {
        let (dir, db) = setup("folder");
        let folder = dir.join("a").join("Projet");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("plan.md"), "x").unwrap();
        let mut store = TagStore::open(Some(&db)).unwrap();
        let tag = store.create("Suivi", "#22c55e", None).unwrap();
        store.tag(&folder.join("plan.md"), tag);
        index_children(Some(&db), &dir.join("a")).unwrap();
        index_children(Some(&db), &folder).unwrap();
        index_children(Some(&db), &dir.join("b")).unwrap();

        std::fs::rename(&folder, dir.join("b").join("Projet")).unwrap();
        index_children(Some(&db), &dir.join("b")).unwrap();
        index_children(Some(&db), &dir.join("a")).unwrap();
        assert!(store.own(&dir.join("b").join("Projet").join("plan.md")).contains(&tag));

        // deleted: the check lists it, and forgetting it drops its tag
        std::fs::remove_dir_all(dir.join("b").join("Projet")).unwrap();
        let found = check(&store.db);
        assert_eq!(found.gone, vec![key(&dir.join("b").join("Projet").join("plan.md"))]);
        forget(&store.db, &found.gone);
        assert!(store.tagged_with(tag).is_empty());
        assert!(gone(&store.db).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_files_as_good_are_not_guessed() {
        let a = Identity { name: "x.txt".into(), is_dir: false, size: 10, modified: 5.0 };
        let twin = |name: &str| Identity { name: name.into(), ..a.clone() };
        assert_eq!(pick(&a, &[("/1".into(), twin("y.txt"))]), Some("/1"));
        assert_eq!(pick(&a, &[("/1".into(), twin("y.txt")), ("/2".into(), twin("z.txt"))]), None);
        assert_eq!(pick(&a, &[("/1".into(), twin("y.txt")), ("/2".into(), twin("x.txt"))]), Some("/2"));
        let empty = Identity { size: 0, ..a.clone() };
        assert_eq!(pick(&empty, &[("/1".into(), Identity { name: "y.txt".into(), ..empty.clone() })]), None);
    }
}
