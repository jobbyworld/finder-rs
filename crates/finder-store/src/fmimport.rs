//! The front matter of the markdown notes and the meta properties, kept the same both ways.
//!
//! **Markdown → base** ([`import_rows`], [`import_note`]): when the files are indexed and when a note is shown, a key of
//! the front matter is a property of the same name (case ignored); a key without one makes it, with the type of its value
//! (a list: a choice with several answers and an open list, a boolean: yes / no, a number, a date, else a text). The
//! values go on the note itself, with the source `fm`, and the front matter wins: a value typed in the app or written by
//! a rule is replaced by the one of the key. A key that left the front matter takes its value away; a value of the base
//! whose property has no key in the note stays. A note is read again only when its size or its date is not the ones of
//! the last reading (`fm_info`), and only its first bytes are read.
//!
//! **Base → markdown** ([`write_property`]): a value changed in the app (a cell of a `.vues`, the properties pane) is
//! written in the front matter of the note, under the key that has the name of the property (the one already written,
//! whatever its case), by the guarded write; an empty value removes the key. The note is then read again, so the value
//! has the source `fm`.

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

/// The size and the date of a file as the index keeps them
fn stat(path: &Path) -> Option<(i64, f64)> {
    let m = std::fs::metadata(path).ok()?;
    let modified = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64();
    Some((m.len() as i64, modified))
}

/// Reads the front matter of one note into the base if it changed since it was last read, or always when `force` (a
/// note opened: what the base holds becomes what the note says). Returns the number of values written
pub fn import_note(db: &mut Connection, path: &Path, force: bool) -> usize {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some((size, modified)) = stat(path) else { return 0 };
    let key = crate::tagstore::key(path);
    if force {
        // the table may not exist yet
        let _ = db.execute("DELETE FROM fm_info WHERE path = ?", params![key]);
    }
    import_rows(db, &[(key, name, false, size, modified)])
}

/// The value of a property as the front matter writes it: a choice by its labels (a list when it has several answers),
/// a date as `2026-03-12` or `2026-03-12T14:30`, a range as the list of its two dates. None: nothing to write (a formula,
/// a value that does not read)
pub fn front_matter_value(def: &MetaDef, stored: &str) -> Option<Value> {
    Some(match def.ty {
        MetaType::Text | MetaType::LongText => Value::Text(stored.to_owned()),
        MetaType::Number => Value::Number(stored.trim().parse::<f64>().ok().filter(|n| n.is_finite())?),
        MetaType::Bool => Value::Bool(stored.trim() == "1"),
        MetaType::Date => {
            let one = |s: f64| {
                let d = chrono::DateTime::from_timestamp(s.floor() as i64, 0)?.naive_utc();
                Some(if def.config.time { d.format("%Y-%m-%dT%H:%M").to_string() } else { d.format("%Y-%m-%d").to_string() })
            };
            match finder_notes::meta::date_parts(stored) {
                (Some(a), Some(b)) => Value::List(vec![one(a)?, one(b)?]),
                (Some(a), None) if def.config.time => Value::DateTime(one(a)?),
                (Some(a), None) => Value::Date(one(a)?),
                _ => return None,
            }
        }
        MetaType::Choice => {
            let labels: Vec<String> = decode_ids(stored).into_iter().filter_map(|id| def.config.label_of(id).map(str::to_owned)).collect();
            if def.config.multiple {
                Value::List(labels)
            } else {
                Value::Text(labels.into_iter().next()?)
            }
        }
        MetaType::Formula => return None,
    })
}

/// Writes the value of the property `def` of the note `path`, as the base holds it, in the front matter of the note (see
/// the module). Ok(false): nothing written (not a markdown note, a note that is gone, the key already says it)
pub fn write_property(db: &mut Connection, path: &Path, def: i64) -> Result<bool, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !is_markdown(&name) || !path.is_file() {
        return Ok(false);
    }
    let Some(def) = defs(db).into_iter().find(|d| d.id == def) else { return Ok(false) };
    if def.ty == MetaType::Formula {
        return Ok(false);
    }
    let stored: Option<String> = db.query_row("SELECT value FROM meta_values WHERE path = ? AND def_id = ?", params![crate::tagstore::key(path), def.id], |r| r.get(0)).optional().ok().flatten();
    let value = stored.as_deref().and_then(|s| front_matter_value(&def, s));
    let written = crate::guarded_write::write_guarded(path, |disk| {
        if disk.starts_with("---") && frontmatter::split(disk).front.is_none() {
            return Err("le front matter n'est pas fermé".into());
        }
        let fm = frontmatter::read(disk);
        let entry = fm.entries.iter().find(|e| e.key.trim().to_lowercase() == def.name.to_lowercase());
        let edit = match (&value, entry) {
            (None, None) => return Ok(None),
            (None, Some(e)) => frontmatter::Edit::Remove { key: e.key.clone() },
            (Some(v), Some(e)) if dated(&e.value) == *v || e.value == *v => return Ok(None),
            (Some(v), e) => frontmatter::Edit::Set { key: e.map_or_else(|| def.name.clone(), |e| e.key.clone()), value: v.clone() },
        };
        frontmatter::apply(disk, &[edit]).map(Some).map_err(|e| format!("propriété « {} » : {e}", def.name))
    })?;
    // read again: the value now comes from the front matter
    import_note(db, path, false);
    Ok(written == crate::guarded_write::Written::Yes)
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
        MetaType::Date => {
            let one = |d: &String| if def.config.time { d.chars().take(16).collect::<String>().replace('T', " ") } else { d.chars().take(10).collect() };
            match items.as_slice() {
                // a range is written as a list of its two dates
                [a, b, ..] if def.config.range => vec![format!("{} → {}", one(a), one(b))],
                _ => items.iter().take(1).map(one).collect(),
            }
        }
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
        // the front matter wins over a value typed in the app or written by a rule
        written += tx
            .execute(
                "INSERT INTO meta_values (path, def_id, value, source) VALUES (?, ?, ?, ?) \
                 ON CONFLICT(path, def_id) DO UPDATE SET value = excluded.value, source = excluded.source \
                 WHERE meta_values.value IS NOT excluded.value OR meta_values.source IS NOT excluded.source",
                params![path, def.id, value, SOURCE],
            )
            .unwrap_or(0);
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
    fn an_existing_property_is_used_the_front_matter_wins_and_a_changed_note_is_read_again() {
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
        assert_eq!(value_of(&store, &b, "statut").as_deref(), Some("du fichier"), "the front matter wins over a typed value");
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
    fn a_value_changed_in_the_app_is_written_in_the_front_matter() {
        let (dir, db) = setup("fmimport_write");
        let note = dir.join("a.md");
        std::fs::write(&note, "---\nSTATUT: ouvert\ntitre: garde\n---\n# Corps\n").unwrap();
        index_children(Some(&db), &dir).unwrap();
        let mut store = TagStore::open(Some(&db)).unwrap();
        let def = |store: &TagStore, n: &str| store.meta_defs().into_iter().find(|d| d.name.to_lowercase() == n).unwrap().id;
        // the key keeps its case and its place; the body and the other keys stay
        store.set_meta_value(&note, def(&store, "statut"), Some("fermé"));
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "---\nSTATUT: fermé\ntitre: garde\n---\n# Corps\n");
        assert_eq!(value_of(&store, &note, "statut").as_deref(), Some("fermé"));
        // a property the note does not have is added, a number, a date, a choice of several answers
        let prix = store.create_meta("Prix", MetaType::Number).unwrap();
        store.set_meta_value(&note, prix, Some("12.5"));
        let quand = store.create_meta("Quand", MetaType::Date).unwrap();
        store.set_meta_value(&note, quand, Some(&chrono::NaiveDate::from_ymd_opt(2026, 3, 12).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp().to_string()));
        let tags = store.create_meta("Thèmes", MetaType::Choice).unwrap();
        let mut d = store.meta_def(tags).unwrap();
        d.config.multiple = true;
        let (x, y) = (d.config.add_option("x").unwrap(), d.config.add_option("y z").unwrap());
        store.update_meta(&d);
        store.set_meta_value(&note, tags, Some(&encode_ids(&[x, y], true)));
        let fm = frontmatter::read(&std::fs::read_to_string(&note).unwrap());
        assert_eq!(fm.get("Prix").map(|e| e.value.clone()), Some(Value::Number(12.5)));
        assert_eq!(fm.get("Quand").map(|e| dated(&e.value)), Some(Value::Date("2026-03-12".into())));
        assert_eq!(fm.get("Thèmes").map(|e| e.value.clone()), Some(Value::List(vec!["x".into(), "y z".into()])));
        // removing an option takes it out of the note too
        store.remove_choice_option(tags, x);
        let fm = frontmatter::read(&std::fs::read_to_string(&note).unwrap());
        assert_eq!(fm.get("Thèmes").map(|e| e.value.clone()), Some(Value::List(vec!["y z".into()])));
        // an empty value removes the key; the values read back from the note are the same
        store.set_meta_value(&note, def(&store, "statut"), None);
        assert!(!std::fs::read_to_string(&note).unwrap().contains("STATUT"));
        drop(store);
        index_children(Some(&db), &dir).unwrap();
        let store = TagStore::open(Some(&db)).unwrap();
        assert_eq!(value_of(&store, &note, "statut"), None);
        assert_eq!(value_of(&store, &note, "prix").as_deref(), Some("12.50"));
        assert_eq!(store.meta_value(&note, quand).as_deref(), Some("1773273600"), "12/03/2026");
        // a front matter that is not closed is not written: the app is told
        let mut store = store;
        std::fs::write(&note, "---\nstatut: x\n# pas fermé\n").unwrap();
        store.set_meta_value(&note, prix, Some("3"));
        assert_eq!(store.take_sync_errors().len(), 1);
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "---\nstatut: x\n# pas fermé\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_note_opened_is_read_again_even_when_unchanged() {
        let (dir, db) = setup("fmimport_open");
        let note = dir.join("a.md");
        std::fs::write(&note, "---\nstatut: du fichier\n---\n").unwrap();
        index_children(Some(&db), &dir).unwrap();
        let mut store = TagStore::open(Some(&db)).unwrap();
        let def = store.meta_defs().into_iter().find(|d| d.name == "statut").unwrap().id;
        // a value of the base that differs from the note (written before the notes were kept in step)
        store.db.execute("UPDATE meta_values SET value = 'ancien', source = 'user' WHERE def_id = ?", params![def]).unwrap();
        assert!(!store.import_front_matter(&note, false), "unchanged note: not read");
        assert_eq!(store.meta_value(&note, def).as_deref(), Some("ancien"));
        assert!(store.import_front_matter(&note, true), "opened: read");
        assert_eq!(store.meta_value(&note, def).as_deref(), Some("du fichier"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_range_of_dates_goes_to_the_front_matter_and_back() {
        let (dir, db) = setup("fmimport_range");
        let note = dir.join("a.md");
        std::fs::write(&note, "# Corps\n").unwrap();
        let mut store = TagStore::open(Some(&db)).unwrap();
        let p = store.create_meta("Période", MetaType::Date).unwrap();
        let mut d = store.meta_def(p).unwrap();
        d.config.range = true;
        store.update_meta(&d);
        let at = |m, day| chrono::NaiveDate::from_ymd_opt(2026, m, day).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
        let stored = finder_notes::meta::encode_date(at(3, 12), Some(at(3, 20)));
        store.set_meta_value(&note, p, Some(&stored));
        let text = std::fs::read_to_string(&note).unwrap();
        assert!(text.starts_with("---\n") && text.ends_with("# Corps\n"), "{text}");
        assert_eq!(frontmatter::read(&text).get("Période").map(|e| e.value.clone()), Some(Value::List(vec!["2026-03-12".into(), "2026-03-20".into()])));
        assert_eq!(store.meta_value(&note, p).as_deref(), Some(stored.as_str()), "read back the same");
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
