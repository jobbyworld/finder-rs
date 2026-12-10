//! The front matter of the markdown notes, read into the meta properties when the files are indexed.
//!
//! A key of the front matter is a property of the same name (case ignored); a key without one makes it, with the type of
//! its value (a list: a choice with several answers and an open list, a boolean: yes / no, a number, a date, else a text).
//! The values go on the note itself, with the source `fm`. A value typed by the person, or written by a rule of the
//! folders, is never replaced; the values of `fm` are written again when the note changes (a key that left the front
//! matter takes its value away). A note is read again only when its size or its date is not the ones of the last reading
//! (`fm_info`), and only its first bytes are read.

use std::io::Read;
use std::path::Path;

use finder_notes::frontmatter::{self, Value};
use finder_notes::meta::{decode_ids, encode_ids, parse_input, Config, ListMode, MetaDef, MetaType};
use rusqlite::{params, Connection, OptionalExtension};

/// `meta_values.source` of what comes from a front matter
pub const SOURCE: &str = "fm";

/// How much of a note is read: the front matter is at its top
const HEAD: u64 = 256 * 1024;

const TABLE: &str = "CREATE TABLE IF NOT EXISTS fm_info (path TEXT PRIMARY KEY, size INTEGER, mtime REAL)";

pub fn is_markdown(name: &str) -> bool {
    let name = name.to_lowercase();
    name.ends_with(".md") || name.ends_with(".markdown")
}

fn defs(db: &Connection) -> Vec<MetaDef> {
    let Ok(mut statement) = db.prepare("SELECT id, name, type, description, config FROM meta_defs ORDER BY position, id") else { return vec![] };
    statement
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))
        .map(|rows| rows.flatten().filter_map(|(id, name, ty, description, config)| Some(MetaDef { id, name, ty: MetaType::parse(&ty)?, description, config: Config::parse(&config) })).collect())
        .unwrap_or_default()
}

/// Reads the front matter of the notes among `rows` (path, name, is a folder, size, date) that are new or changed since
/// they were last read, and writes the properties and the values they give. Returns the number of values written.
pub fn import_rows(db: &mut Connection, rows: &[(String, String, bool, i64, f64)]) -> usize {
    let notes: Vec<&(String, String, bool, i64, f64)> = rows.iter().filter(|r| !r.2 && is_markdown(&r.1)).collect();
    if notes.is_empty() || db.execute_batch(TABLE).is_err() {
        return 0;
    }
    let pending: Vec<_> = notes
        .into_iter()
        .filter(|(path, _, _, size, modified)| {
            let seen = db
                .query_row("SELECT size, mtime FROM fm_info WHERE path = ?", params![path], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<f64>>(1)?)))
                .optional()
                .ok()
                .flatten();
            seen != Some((Some(*size), Some(*modified)))
        })
        .collect();
    if pending.is_empty() {
        return 0;
    }
    let mut defs = defs(db);
    let today = chrono::Local::now().date_naive();
    let Ok(tx) = db.transaction() else { return 0 };
    let mut written = 0;
    for (path, _, _, size, modified) in pending {
        // a note that cannot be read now is tried again at the next visit
        let Some(text) = head(Path::new(path)) else { continue };
        written += import_text(&tx, &mut defs, path, &text, today);
        let _ = tx.execute("INSERT OR REPLACE INTO fm_info (path, size, mtime) VALUES (?, ?, ?)", params![path, size, modified]);
    }
    let _ = tx.commit();
    if written > 0 {
        finder_style::dlog!("sqlite", "front matter: {written} values written");
    }
    written
}

fn head(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(HEAD).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// A quoted date (`'2027-02-15'`, as the exports of Fibery write them) is a text for the YAML, and a date for a property
fn dated(value: &Value) -> Value {
    match value {
        Value::Text(t) if frontmatter::is_datetime(t.trim()) => Value::DateTime(t.trim().to_owned()),
        Value::Text(t) if frontmatter::is_date(t.trim()) => Value::Date(t.trim().to_owned()),
        other => other.clone(),
    }
}

/// The type a property gets from the first value that names it
fn type_of(value: &Value) -> (MetaType, Config) {
    match value {
        Value::List(_) => (MetaType::Choice, Config { mode: ListMode::Open, multiple: true, ..Config::default() }),
        Value::Bool(_) => (MetaType::Bool, Config::default()),
        Value::Number(_) => (MetaType::Number, Config::default()),
        Value::Date(_) => (MetaType::Date, Config::default()),
        Value::DateTime(_) => (MetaType::Date, Config { time: true, ..Config::default() }),
        _ => (MetaType::Text, Config::default()),
    }
}

/// The text of a value as `parse_input` of a property of this type reads it
fn input_of(def: &MetaDef, value: &Value) -> Vec<String> {
    let items = match value {
        Value::List(items) => items.iter().map(|i| i.trim().to_owned()).filter(|i| !i.is_empty()).collect(),
        Value::Empty | Value::Other(_) => vec![],
        other => vec![other.to_text().trim().to_owned()],
    };
    match def.ty {
        // a list goes in one text, a choice takes the items one by one
        MetaType::Text | MetaType::LongText if items.len() > 1 => vec![items.join(", ")],
        // the day and the minute: the seconds and the zone are not kept
        MetaType::Date => items.into_iter().take(1).map(|d| if def.config.time { d.chars().take(16).collect::<String>().replace('T', " ") } else { d.chars().take(10).collect() }).collect(),
        MetaType::Choice if !def.config.multiple => items.into_iter().take(1).collect(),
        _ => items,
    }
}

fn import_text(tx: &Connection, defs: &mut Vec<MetaDef>, path: &str, text: &str, today: chrono::NaiveDate) -> usize {
    // what the last reading wrote goes first: a key that left the front matter takes its value away
    let _ = tx.execute("DELETE FROM meta_values WHERE path = ? AND source = ?", params![path, SOURCE]);
    let fm = frontmatter::read(text);
    let mut written = 0;
    for entry in fm.entries.iter().filter(|e| !e.duplicate) {
        let name = entry.key.trim();
        let value = dated(&entry.value);
        if name.is_empty() || matches!(value, Value::Empty | Value::Other(_)) {
            continue;
        }
        let at = match defs.iter().position(|d| d.name.to_lowercase() == name.to_lowercase()) {
            Some(at) => at,
            None => {
                let (ty, config) = type_of(&value);
                let position: i64 = tx.query_row("SELECT COALESCE(MAX(position) + 1, 0) FROM meta_defs", [], |r| r.get(0)).unwrap_or(0);
                if tx.execute("INSERT INTO meta_defs (name, type, config, position) VALUES (?, ?, ?, ?)", params![name, ty.name(), config.to_json(), position]).is_err() {
                    continue;
                }
                finder_style::dlog!("sqlite", "front matter: property {name} created ({})", ty.name());
                defs.push(MetaDef { id: tx.last_insert_rowid(), name: name.to_owned(), ty, description: String::new(), config });
                defs.len() - 1
            }
        };
        let def = &mut defs[at];
        let before = def.config.clone();
        let mut ids = Vec::new();
        let mut single = None;
        for input in input_of(def, &value) {
            let Some(stored) = parse_input(def, &input, today) else { continue };
            if def.ty == MetaType::Choice {
                for id in decode_ids(&stored) {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            } else {
                single = Some(stored);
            }
        }
        if def.config != before {
            let _ = tx.execute("UPDATE meta_defs SET config = ? WHERE id = ?", params![def.config.to_json(), def.id]);
        }
        let value = if def.ty == MetaType::Choice { Some(encode_ids(&ids, def.config.multiple)).filter(|v| !v.is_empty()) } else { single };
        let Some(value) = value else { continue };
        // DO NOTHING: a value that is there (typed, or from a rule) stays
        written += tx.execute("INSERT INTO meta_values (path, def_id, value, source) VALUES (?, ?, ?, ?) ON CONFLICT(path, def_id) DO NOTHING", params![path, def.id, value, SOURCE]).unwrap_or(0);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tagstore::{index_children, TagStore};

    fn setup(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("{name}{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = std::env::temp_dir().join(format!("{name}{}.db", std::process::id()));
        let _ = std::fs::remove_file(&db);
        TagStore::open(Some(&db)).unwrap();
        (dir, db)
    }

    fn value_of(store: &TagStore, note: &Path, name: &str) -> Option<String> {
        let def = store.meta_defs().into_iter().find(|d| d.name.to_lowercase() == name.to_lowercase())?;
        let text = store.meta_value(note, def.id)?;
        Some(finder_notes::meta::display(&def, &text))
    }

    #[test]
    fn the_front_matter_makes_the_properties_and_their_values() {
        let (dir, db) = setup("fmimport");
        let note = dir.join("a.md");
        std::fs::write(&note, "---\nstatut: en cours\nprix: 12,5\nfini: true\ntags:\n  - a\n  - b\nnote: 7\ncree: 2024-01-31\nlimite: '2027-02-15'\n---\n# Titre\n").unwrap();
        std::fs::write(dir.join("b.txt"), "---\nstatut: ignoré\n---\n").unwrap();
        index_children(Some(&db), &dir).unwrap();
        let store = TagStore::open(Some(&db)).unwrap();
        let ty = |n: &str| store.meta_defs().into_iter().find(|d| d.name == n).map(|d| d.ty);
        assert_eq!(ty("statut"), Some(MetaType::Text));
        assert_eq!(ty("fini"), Some(MetaType::Bool));
        assert_eq!(ty("note"), Some(MetaType::Number));
        assert_eq!(ty("tags"), Some(MetaType::Choice));
        assert_eq!(ty("cree"), Some(MetaType::Date));
        assert_eq!(ty("limite"), Some(MetaType::Date), "a quoted date is a date too");
        assert_eq!(value_of(&store, &note, "statut").as_deref(), Some("en cours"));
        assert_eq!(value_of(&store, &note, "fini").as_deref(), Some("Oui"));
        assert_eq!(value_of(&store, &note, "note").as_deref(), Some("7"));
        assert_eq!(value_of(&store, &note, "tags").as_deref(), Some("a, b"));
        assert!(store.meta_value(&note, store.meta_defs().iter().find(|d| d.name == "cree").unwrap().id).is_some(), "an ISO date is a date");
        assert_eq!(value_of(&store, &dir.join("b.txt"), "statut"), None, "only the markdown files are read");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_existing_property_is_used_a_typed_value_stays_and_a_changed_note_is_read_again() {
        let (dir, db) = setup("fmimport2");
        let (a, b) = (dir.join("a.md"), dir.join("b.md"));
        let mut store = TagStore::open(Some(&db)).unwrap();
        let status = store.create_meta("Statut", MetaType::Text).unwrap();
        store.set_meta_value(&b, status, Some("typé"));
        drop(store);
        std::fs::write(&a, "---\nSTATUT: ouvert\nautre: x\n---\n").unwrap();
        std::fs::write(&b, "---\nstatut: du fichier\n---\n").unwrap();
        index_children(Some(&db), &dir).unwrap();
        let mut store = TagStore::open(Some(&db)).unwrap();
        assert_eq!(store.meta_defs().iter().filter(|d| d.name.to_lowercase() == "statut").count(), 1, "the name is found whatever its case");
        assert_eq!(value_of(&store, &a, "statut").as_deref(), Some("ouvert"));
        assert_eq!(value_of(&store, &b, "statut").as_deref(), Some("typé"), "a typed value is never replaced");
        // a key that leaves the front matter takes its value away (the size changes, so the note is read again)
        drop(store);
        std::fs::write(&a, "---\nstatut: fermé\n---\ncorps plus long\n").unwrap();
        index_children(Some(&db), &dir).unwrap();
        store = TagStore::open(Some(&db)).unwrap();
        assert_eq!(value_of(&store, &a, "statut").as_deref(), Some("fermé"));
        assert_eq!(value_of(&store, &a, "autre"), None);
        // and a note whose front matter is gone has no value left
        drop(store);
        std::fs::write(&a, "# Plus de propriétés, et un corps plus long encore\n").unwrap();
        index_children(Some(&db), &dir).unwrap();
        let store = TagStore::open(Some(&db)).unwrap();
        assert_eq!(value_of(&store, &a, "statut"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_closed_list_only_takes_its_options_and_an_open_one_grows() {
        let (dir, db) = setup("fmimport3");
        let note = dir.join("a.md");
        let mut store = TagStore::open(Some(&db)).unwrap();
        let closed = store.create_meta("Phase", MetaType::Choice).unwrap();
        let mut d = store.meta_def(closed).unwrap();
        d.config.add_option("une");
        store.update_meta(&d);
        drop(store);
        std::fs::write(&note, "---\nphase: deux\ntags: [x, y]\n---\n").unwrap();
        index_children(Some(&db), &dir).unwrap();
        let store = TagStore::open(Some(&db)).unwrap();
        assert_eq!(value_of(&store, &note, "phase"), None, "a closed list does not have `deux`");
        assert_eq!(store.meta_def(closed).unwrap().config.options.len(), 1);
        assert_eq!(value_of(&store, &note, "tags").as_deref(), Some("x, y"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// By hand: `FM_DIR=<folder> cargo test -p finder-store real_folder -- --ignored --nocapture` reads a real folder into a scratch base
#[cfg(test)]
mod real {
    use crate::tagstore::{index_tree, IndexProgress, TagStore};

    #[test]
    #[ignore]
    fn real_folder() {
        let Some(dir) = std::env::var_os("FM_DIR") else { return };
        let db = std::env::temp_dir().join(format!("fmreal{}.db", std::process::id()));
        let _ = std::fs::remove_file(&db);
        TagStore::open(Some(&db)).unwrap();
        let started = std::time::Instant::now();
        let rules = crate::indexignore::IgnoreRules::default();
        let files = index_tree(Some(&db), std::path::Path::new(&dir), &rules, &IndexProgress::default());
        println!("indexed {files:?} files in {:?}", started.elapsed());
        let store = TagStore::open(Some(&db)).unwrap();
        for d in store.meta_defs() {
            println!("{:<22} {:<8} multiple={} options={:<3} values={}", d.name, d.ty.name(), d.config.multiple, d.config.options.len(), store.meta_usage(d.id));
        }
        let again = std::time::Instant::now();
        index_tree(Some(&db), std::path::Path::new(&dir), &rules, &IndexProgress::default());
        println!("second pass (nothing changed): {:?}", again.elapsed());
        let _ = std::fs::remove_file(&db);
    }
}
