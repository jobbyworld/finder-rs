//! The index of the files and its rules, read and changed by name, for `finder-ctl` and its MCP server: what the index
//! knows of a folder, the indexation of a folder (the walk of the action "Indexer le dossier", with the rules of the
//! app), the folders the indexation leaves out ([`IgnoreRules`], kept in the base) and the rules of the properties
//! (folder names read into properties, [`Rule`]).
//!
//! Each change goes through the methods of [`TagStore`] or the functions of `tagstore`, as the app does; the app sees it
//! (it follows `PRAGMA data_version`).

use std::path::{Path, PathBuf};

use finder_notes::meta::Pattern;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::indexignore::IgnoreRules;
use crate::metastore::Rule;
use crate::ops::{normalize, Result};
use crate::tagstore::{key, IndexProgress, TagStore};

/// A time of the base (seconds since 1970) as a local date and time
fn when(seconds: Option<f64>) -> Option<String> {
    let s = seconds.filter(|s| *s > 0.0)?;
    let utc = chrono::DateTime::from_timestamp(s as i64, 0)?;
    Some(utc.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
}

/// The paths of the base under `folder` (a range of the primary key: the separator then any text)
fn range_of(folder: &str) -> (String, String) {
    let sep = std::path::MAIN_SEPARATOR;
    let base = folder.trim_end_matches(sep);
    let next = char::from_u32(sep as u32 + 1).unwrap_or(sep);
    (format!("{base}{sep}"), format!("{base}{next}"))
}

/// What the index holds under a folder: (entries, folders, folders never read)
fn counts_under(db: &rusqlite::Connection, folder: &str) -> (i64, i64, i64) {
    let (lo, hi) = range_of(folder);
    db.query_row(
        "SELECT COUNT(*), COALESCE(SUM(is_dir = 1), 0), COALESCE(SUM(is_dir = 1 AND last_full_scan IS NULL), 0) FROM files WHERE path >= ? AND path < ?",
        params![lo, hi],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap_or((0, 0, 0))
}

// what the index knows

#[derive(Serialize, Debug)]
pub struct FolderStatus {
    pub path: String,
    /// the base has a row for it
    pub known: bool,
    pub is_dir: bool,
    /// when the folder itself was last read (by a visit in the app or an indexation)
    pub last_read: Option<String>,
    /// the entries under it in the base, files and folders, at every depth
    pub entries: i64,
    pub folders: i64,
    /// folders under it the base lists but never read (an indexation reads them)
    pub folders_not_read: i64,
    /// the rule that leaves it out of a walk that passes through it, and the folder it applies to
    pub ignored_by: Option<String>,
    pub ignored_at: Option<String>,
}

#[derive(Serialize, Debug)]
pub struct RootStatus {
    pub path: String,
    pub last_read: Option<String>,
    pub entries: i64,
}

#[derive(Serialize, Debug)]
pub struct IndexStatus {
    pub files: i64,
    pub folders: i64,
    /// the folders read whose parent was never read: where the visits and the indexations started
    pub roots: Vec<RootStatus>,
    pub more_roots: bool,
    pub database: Option<String>,
}

/// What the index holds of one folder or file
pub fn folder_status(store: &TagStore, text: &str) -> Result<FolderStatus> {
    let path = normalize(text);
    let k = key(&path);
    let row: Option<(i64, Option<f64>)> = store.db.query_row("SELECT COALESCE(is_dir, 0), last_full_scan FROM files WHERE path = ?", [&k], |r| Ok((r.get(0)?, r.get(1)?))).ok();
    let (entries, folders, folders_not_read) = counts_under(&store.db, &k);
    let ignored = store.index_ignore().which_above(&path);
    Ok(FolderStatus {
        path: path.to_string_lossy().into_owned(),
        known: row.is_some(),
        is_dir: row.map(|r| r.0 != 0).unwrap_or_else(|| path.is_dir()),
        last_read: when(row.and_then(|r| r.1)),
        entries,
        folders,
        folders_not_read,
        ignored_by: ignored.as_ref().map(|i| i.0.clone()),
        ignored_at: ignored.map(|i| i.1.to_string_lossy().into_owned()),
    })
}

/// The whole index: its totals and the folders it started from
pub fn status(store: &TagStore, limit: usize) -> IndexStatus {
    let (files, folders) = store.db.query_row("SELECT COALESCE(SUM(is_dir = 0), 0), COALESCE(SUM(is_dir = 1), 0) FROM files WHERE is_dir IS NOT NULL", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap_or((0, 0));
    let limit = if limit == 0 { 50 } else { limit };
    let mut roots: Vec<(String, Option<f64>)> = store
        .db
        .prepare(
            "SELECT f.path, f.last_full_scan FROM files f WHERE f.is_dir = 1 AND f.last_full_scan IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM files p WHERE p.path = f.parent AND p.path != f.path AND p.last_full_scan IS NOT NULL)
             ORDER BY f.path",
        )
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()))
        .unwrap_or_default();
    let more_roots = roots.len() > limit;
    roots.truncate(limit);
    IndexStatus {
        files,
        folders,
        roots: roots.into_iter().map(|(path, last)| RootStatus { entries: counts_under(&store.db, &path).0, last_read: when(last), path }).collect(),
        more_roots,
        database: store.db.path().filter(|p| !p.is_empty()).map(str::to_owned),
    }
}

// the indexation

#[derive(Serialize, Debug)]
pub struct Ignored {
    pub path: String,
    pub rule: String,
}

#[derive(Serialize, Debug)]
pub struct IndexRun {
    pub path: String,
    pub dry_run: bool,
    /// files and folders recorded (or that would be)
    pub files: usize,
    pub folders: usize,
    /// what the rules left out (the first ones of a dry run; a walk does not list them)
    pub ignored: Vec<Ignored>,
    pub ignored_count: usize,
    /// values the rules of the properties wrote after the walk, and the properties they name that do not exist
    pub rule_values: usize,
    pub unknown_properties: Vec<String>,
    pub seconds: f64,
    pub warnings: Vec<String>,
}

/// Walks a folder as the indexation does, without writing: what it would record and what it leaves out
fn walk_dry(root: &Path, rules: &IgnoreRules, shown: usize) -> (usize, usize, Vec<Ignored>, usize) {
    let (mut files, mut folders, mut ignored, mut count) = (0, 0, Vec::new(), 0);
    let mut todo = vec![root.to_path_buf()];
    while let Some(folder) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let Ok(info) = std::fs::symlink_metadata(entry.path()) else { continue };
            let is_dir = info.is_dir();
            if let Some(rule) = rules.which(&entry.path(), &entry.file_name().to_string_lossy(), is_dir) {
                count += 1;
                if ignored.len() < shown {
                    ignored.push(Ignored { path: entry.path().to_string_lossy().into_owned(), rule });
                }
                continue;
            }
            if is_dir {
                folders += 1;
                todo.push(entry.path());
            } else {
                files += 1;
            }
        }
    }
    (files, folders, ignored, count)
}

/// Indexes a folder and everything under it with the rules of the base (the walk of the app: one transaction per
/// folder, links not followed, the front matter of the notes and the PDF metadata read), then applies the rules of
/// the properties. A dry run walks without writing and lists what the rules leave out.
pub fn index(store: &mut TagStore, text: &str, dry_run: bool) -> Result<IndexRun> {
    let path = normalize(text);
    if !path.is_dir() {
        return Err(format!("{}: pas un dossier", path.display()));
    }
    let started = std::time::Instant::now();
    let rules = store.index_ignore();
    let mut warnings = vec![];
    if let Some((rule, at)) = rules.which_above(&path) {
        warnings.push(format!("{} est exclu par la règle «{rule}»: une indexation qui le traverse le laisse de côté (celle-ci, qui part de lui, le lit)", at.display()));
    }
    let mut run = IndexRun {
        path: path.to_string_lossy().into_owned(),
        dry_run,
        files: 0,
        folders: 0,
        ignored: vec![],
        ignored_count: 0,
        rule_values: 0,
        unknown_properties: vec![],
        seconds: 0.0,
        warnings,
    };
    if dry_run {
        let (files, folders, ignored, count) = walk_dry(&path, &rules, 50);
        (run.files, run.folders, run.ignored, run.ignored_count) = (files, folders, ignored, count);
    } else {
        let db_path = store.db.path().filter(|p| !p.is_empty()).map(PathBuf::from).ok_or("la base est en mémoire: rien à indexer")?;
        let progress = IndexProgress::default();
        let files = crate::tagstore::index_tree(Some(&db_path), &path, &rules, &progress).ok_or_else(|| format!("{}: indexation impossible (base occupée?)", path.display()))?;
        let entries = progress.entries.load(std::sync::atomic::Ordering::Relaxed);
        (run.files, run.folders) = (files, entries.saturating_sub(files));
        if !store.meta_rules().is_empty() {
            (run.rule_values, run.unknown_properties) = store.apply_meta_rules();
        }
        store.changed();
    }
    run.seconds = (started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
    Ok(run)
}

// the folders left out

#[derive(Serialize, Debug)]
pub struct IgnoreInfo {
    /// the entries whose name starts with a dot are left out
    pub hidden: bool,
    /// names of folders (case ignored, `*` at the start or the end) and starts of paths (with a separator)
    pub names: Vec<String>,
    /// false: the base keeps none, these are the default ones
    pub stored: bool,
}

pub fn ignore_rules(store: &TagStore) -> IgnoreInfo {
    let stored = store.index_ignore_stored();
    let IgnoreRules { hidden, names } = stored.clone().unwrap_or_default();
    IgnoreInfo { hidden, names, stored: stored.is_some() }
}

#[derive(Deserialize, Default, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct IgnoreChange {
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub hidden: Option<bool>,
    /// back to the default rules first
    pub reset: bool,
    pub dry_run: bool,
}

#[derive(Serialize, Debug)]
pub struct IgnoreReport {
    pub dry_run: bool,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub hidden: Option<bool>,
    pub reset: bool,
    pub rules: IgnoreInfo,
}

/// Changes the folders the indexation leaves out (checked whole: an entry to remove that is not there writes nothing).
/// A folder already in the index stays there: index its parent again to drop it.
pub fn set_ignore(store: &mut TagStore, change: &IgnoreChange) -> Result<IgnoreReport> {
    let mut rules = if change.reset { IgnoreRules::default() } else { store.index_ignore() };
    let before = store.index_ignore();
    let mut removed = vec![];
    for entry in &change.remove {
        if !rules.remove(entry) {
            return Err(format!("«{entry}» n'est pas une règle ({})", rules.names.join(", ")));
        }
        removed.push(entry.trim().to_owned());
    }
    let mut added = vec![];
    for entry in &change.add {
        let entry = entry.trim();
        if entry.is_empty() {
            return Err("une règle vide".into());
        }
        if entry.contains('*') && entry.trim_matches('*').contains('*') {
            return Err(format!("«{entry}»: un * seulement au début et/ou à la fin"));
        }
        if !rules.names.iter().any(|n| n.eq_ignore_ascii_case(entry)) {
            rules.add(entry);
            added.push(entry.to_owned());
        }
    }
    let hidden = change.hidden.filter(|h| *h != rules.hidden);
    if let Some(h) = change.hidden {
        rules.hidden = h;
    }
    if !change.dry_run && (rules != before || store.index_ignore_stored().is_none()) {
        store.set_index_ignore(&rules);
    }
    let stored = !change.dry_run || store.index_ignore_stored().is_some();
    Ok(IgnoreReport { dry_run: change.dry_run, added, removed, hidden, reset: change.reset, rules: IgnoreInfo { hidden: rules.hidden, names: rules.names, stored } })
}

#[derive(Serialize, Debug)]
pub struct PathCheck {
    pub path: String,
    pub ignored: bool,
    pub rule: Option<String>,
    /// the folder (the path or one above it) the rule applies to
    pub at: Option<String>,
    pub indexed: bool,
}

/// Whether the indexation leaves out these paths (they or a folder above them), and whether the index has them
pub fn check(store: &TagStore, texts: &[String]) -> Result<Vec<PathCheck>> {
    if texts.is_empty() {
        return Err("aucun chemin".into());
    }
    let rules = store.index_ignore();
    Ok(texts
        .iter()
        .map(|t| {
            let path = normalize(t);
            let found = rules.which_above(&path);
            let indexed = store.db.query_row("SELECT 1 FROM files WHERE path = ?", [key(&path)], |_| Ok(())).is_ok();
            PathCheck {
                path: path.to_string_lossy().into_owned(),
                ignored: found.is_some(),
                rule: found.as_ref().map(|f| f.0.clone()),
                at: found.map(|f| f.1.to_string_lossy().into_owned()),
                indexed,
            }
        })
        .collect())
}

// the rules of the properties

#[derive(Serialize, Debug)]
pub struct RuleInfo {
    pub id: i64,
    pub name: String,
    pub root: String,
    pub pattern: String,
    pub enabled: bool,
    /// the pattern names at least one property
    pub valid: bool,
    pub properties: Vec<String>,
    /// properties the pattern names that do not exist (nothing is written to them)
    pub unknown: Vec<String>,
    /// the values it wrote
    pub values: i64,
}

fn rule_info(store: &TagStore, r: &Rule) -> RuleInfo {
    let parsed = Pattern::parse(&r.pattern);
    let properties: Vec<String> = parsed.as_ref().map(|p| p.names().into_iter().map(str::to_owned).collect()).unwrap_or_default();
    let defs = store.meta_defs();
    let unknown = properties.iter().filter(|n| !defs.iter().any(|d| d.name.to_lowercase() == n.to_lowercase())).cloned().collect();
    let values = store.db.query_row("SELECT COUNT(*) FROM meta_values WHERE source = ?", [format!("auto:{}", r.id)], |row| row.get(0)).unwrap_or(0);
    RuleInfo { id: r.id, name: r.name.clone(), root: r.root.clone(), pattern: r.pattern.clone(), enabled: r.enabled, valid: parsed.is_some(), properties, unknown, values }
}

pub fn rules(store: &TagStore) -> Vec<RuleInfo> {
    store.meta_rules().iter().map(|r| rule_info(store, r)).collect()
}

/// A rule by its number, its name or its pattern
fn find_rule(store: &TagStore, text: &str) -> Result<Rule> {
    let all = store.meta_rules();
    let t = text.trim().trim_start_matches('#');
    if let Ok(id) = t.parse::<i64>() {
        if let Some(r) = all.iter().find(|r| r.id == id) {
            return Ok(r.clone());
        }
    }
    let lower = t.to_lowercase();
    let found: Vec<&Rule> = all.iter().filter(|r| r.name.trim().to_lowercase() == lower || r.pattern.trim().to_lowercase() == lower).collect();
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!("pas de règle «{text}» ({})", all.iter().map(|r| format!("#{} {}", r.id, r.title())).collect::<Vec<_>>().join(", "))),
        _ => Err(format!("plusieurs règles «{text}»: donner son numéro")),
    }
}

#[derive(Serialize, Debug)]
pub struct PreviewValue {
    pub property: String,
    pub text: String,
    /// the property exists and takes this text
    pub accepted: bool,
}

#[derive(Serialize, Debug)]
pub struct PreviewFolder {
    /// relative to the root of the rule
    pub folder: String,
    pub values: Vec<PreviewValue>,
}

#[derive(Serialize, Debug)]
pub struct RulePreview {
    pub root: String,
    pub pattern: String,
    /// the folders of the index under the root that get something
    pub folders: usize,
    pub sample: Vec<PreviewFolder>,
    pub unknown: Vec<String>,
}

/// What a rule would give the folders the index knows under its root (index the root first)
pub fn preview(store: &TagStore, root: &str, pattern: &str, limit: usize) -> Result<RulePreview> {
    let parsed = Pattern::parse(pattern).ok_or_else(|| format!("«{pattern}»: le motif ne nomme aucune propriété ({{Nom}} par niveau de dossier)"))?;
    let root = normalize(root);
    let (folders, shown) = crate::metastore::preview_rule(&store.db, &root.to_string_lossy(), pattern, if limit == 0 { 20 } else { limit });
    let defs = store.meta_defs();
    let unknown = parsed.names().into_iter().filter(|n| !defs.iter().any(|d| d.name.to_lowercase() == n.to_lowercase())).map(str::to_owned).collect();
    Ok(RulePreview {
        root: root.to_string_lossy().into_owned(),
        pattern: pattern.trim().to_owned(),
        folders,
        sample: shown
            .into_iter()
            .map(|(folder, values)| PreviewFolder { folder, values: values.into_iter().map(|(property, text, accepted)| PreviewValue { property, text, accepted }).collect() })
            .collect(),
        unknown,
    })
}

#[derive(Serialize, Debug)]
pub struct RuleReport {
    pub dry_run: bool,
    /// added, changed, removed
    pub action: &'static str,
    pub rule: Option<RuleInfo>,
    /// the values the rules wrote once applied (all the rules are applied again)
    pub values_written: Option<usize>,
    pub warnings: Vec<String>,
}

fn applied(store: &mut TagStore, apply: bool, warnings: &mut Vec<String>) -> Option<usize> {
    if !apply {
        return None;
    }
    let (written, unknown) = store.apply_meta_rules();
    if !unknown.is_empty() {
        warnings.push(format!("propriétés inconnues, rien n'y est écrit: {}", unknown.join(", ")));
    }
    Some(written)
}

/// Adds a rule of the properties: under `root`, the folders are read with `pattern` (`{Client}/{Projet}`)
pub fn add_rule(store: &mut TagStore, root: &str, pattern: &str, name: &str, apply: bool, dry_run: bool) -> Result<RuleReport> {
    let path = normalize(root);
    if !path.is_dir() {
        return Err(format!("{}: pas un dossier", path.display()));
    }
    let shown = preview(store, root, pattern, 0)?;
    let mut warnings = vec![];
    if !shown.unknown.is_empty() {
        warnings.push(format!("propriétés inconnues (à créer, sinon rien n'y est écrit): {}", shown.unknown.join(", ")));
    }
    if shown.folders == 0 {
        warnings.push("aucun dossier de l'index ne correspond: indexer le dossier racine, ou revoir le motif".into());
    }
    if dry_run {
        let draft = Rule { id: 0, root: key(&path), pattern: pattern.trim().to_owned(), enabled: true, name: name.trim().to_owned() };
        return Ok(RuleReport { dry_run, action: "added", rule: Some(rule_info(store, &draft)), values_written: None, warnings });
    }
    let id = store.add_meta_rule(&path, pattern).ok_or("la règle n'a pas pu être ajoutée")?;
    if !name.trim().is_empty() {
        if let Some(mut r) = store.meta_rules().into_iter().find(|r| r.id == id) {
            r.name = name.trim().to_owned();
            store.update_meta_rule(&r);
        }
    }
    let values_written = applied(store, apply, &mut warnings);
    let rule = store.meta_rules().into_iter().find(|r| r.id == id).map(|r| rule_info(store, &r));
    Ok(RuleReport { dry_run, action: "added", rule, values_written, warnings })
}

#[derive(Deserialize, Default, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct RuleChange {
    pub enabled: Option<bool>,
    pub name: Option<String>,
    pub pattern: Option<String>,
    pub root: Option<String>,
}

/// Changes a rule (named by its number, name or pattern)
pub fn update_rule(store: &mut TagStore, rule: &str, change: &RuleChange, apply: bool, dry_run: bool) -> Result<RuleReport> {
    let mut r = find_rule(store, rule)?;
    let mut warnings = vec![];
    if let Some(p) = &change.pattern {
        Pattern::parse(p).ok_or_else(|| format!("«{p}»: le motif ne nomme aucune propriété"))?;
        r.pattern = p.trim().to_owned();
    }
    if let Some(root) = &change.root {
        let path = normalize(root);
        if !path.is_dir() {
            return Err(format!("{}: pas un dossier", path.display()));
        }
        r.root = key(&path);
    }
    if let Some(n) = &change.name {
        r.name = n.trim().to_owned();
    }
    if let Some(e) = change.enabled {
        r.enabled = e;
    }
    if !dry_run {
        store.update_meta_rule(&r);
    }
    let values_written = if dry_run { None } else { applied(store, apply, &mut warnings) };
    Ok(RuleReport { dry_run, action: "changed", rule: Some(rule_info(store, &r)), values_written, warnings })
}

/// Removes a rule and the values it wrote (the values typed by a person stay)
pub fn remove_rule(store: &mut TagStore, rule: &str, dry_run: bool) -> Result<RuleReport> {
    let r = find_rule(store, rule)?;
    let info = rule_info(store, &r);
    if !dry_run {
        store.delete_meta_rule(r.id);
    }
    Ok(RuleReport { dry_run, action: "removed", rule: Some(info), values_written: None, warnings: vec![] })
}

/// Applies every rule again to the folders of the index; (values written, unknown properties)
pub fn apply_rules(store: &mut TagStore) -> (usize, Vec<String>) {
    store.apply_meta_rules()
}

#[cfg(test)]
mod tests {
    use super::*;
    use finder_notes::meta::MetaType;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("indexops-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_folder_is_indexed_with_the_rules_of_the_base_and_its_status_read() {
        let dir = scratch("walk");
        for f in ["Dupont/P-12/a.txt", "Dupont/P-12/b.txt", "Martin/P-3/c.txt", "Martin/node_modules/x.js", "Martin/.cache/y"] {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        let db = dir.with_extension("db");
        let _ = std::fs::remove_file(&db);
        let mut store = TagStore::open(Some(&db)).unwrap();
        let root = dir.to_string_lossy().into_owned();

        let dry = index(&mut store, &root, true).unwrap();
        assert_eq!((dry.files, dry.folders, dry.ignored_count), (3, 4, 2), "{dry:?}");
        assert_eq!(status(&store, 0).files, 0, "a dry run writes nothing");

        let checked = check(&store, &[dir.join("Martin/node_modules/x.js").to_string_lossy().into_owned()]).unwrap();
        assert_eq!(checked[0].rule.as_deref(), Some("node_modules"));

        let change = IgnoreChange { remove: vec!["NODE_MODULES".into()], add: vec!["P-3".into()], ..Default::default() };
        let report = set_ignore(&mut store, &change).unwrap();
        assert_eq!((report.added.len(), report.removed.len(), report.rules.stored), (1, 1, true));
        assert!(set_ignore(&mut store, &IgnoreChange { remove: vec!["absent".into()], ..Default::default() }).is_err());

        let run = index(&mut store, &root, false).unwrap();
        assert_eq!((run.files, run.folders), (3, 4), "P-3 left out, node_modules read: {run:?}");
        let st = folder_status(&store, &root).unwrap();
        assert!(st.known && st.is_dir && st.last_read.is_some());
        assert_eq!((st.entries, st.folders, st.folders_not_read), (7, 4, 0));
        assert_eq!(status(&store, 0).roots.iter().filter(|r| r.path == key(&dir)).count(), 1);

        // a rule reads the folder names into the properties
        store.create_meta("Client", MetaType::Text).unwrap();
        let shown = preview(&store, &root, "{Client}/{Projet}", 0).unwrap();
        assert_eq!(shown.unknown, vec!["Projet".to_string()]);
        assert!(shown.folders >= 2);
        let added = add_rule(&mut store, &root, "{Client}/{Projet}", "Clients", true, false).unwrap();
        let rule = added.rule.unwrap();
        assert!(rule.values >= 2 && rule.unknown == vec!["Projet".to_string()], "{rule:?}");
        let off = update_rule(&mut store, "clients", &RuleChange { enabled: Some(false), ..Default::default() }, true, false).unwrap();
        assert_eq!(off.rule.map(|r| (r.enabled, r.values)), Some((false, 0)));
        remove_rule(&mut store, &rule.id.to_string(), false).unwrap();
        assert!(rules(&store).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&db);
    }
}
