//! The meta properties in the base: their definitions (`meta_defs`) and the values put on files and folders
//! (`meta_values`). What a value means is in `finder_notes::meta`.

use std::collections::HashMap;
use std::path::Path;

use finder_notes::meta::{decode_ids, encode_ids, parse_input, Config, MetaDef, MetaType, Pattern};
use rusqlite::{params, OptionalExtension};

use crate::tagstore::{key, TagStore};

/// The shared lists of a base: their options, mode and next id, in a `Config` (the other fields unused)
fn lists_in(db: &rusqlite::Connection) -> HashMap<i64, (String, Config)> {
    let Ok(mut statement) = db.prepare("SELECT id, name, config FROM meta_lists") else { return HashMap::new() };
    statement
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, (r.get::<_, String>(1)?, Config::parse(&r.get::<_, String>(2)?)))))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

/// Writes the configuration of a property: the options, mode and next id of a property on a shared list go to the list
/// (the property keeps the rest), so every property of the list sees them
pub fn save_config(db: &rusqlite::Connection, def: i64, config: &Config) {
    let mut own = config.clone();
    if let Some(list) = config.list {
        let shared = Config { mode: config.mode, options: config.options.clone(), next_id: config.next_id, ..Default::default() };
        let _ = db.execute("UPDATE meta_lists SET config = ? WHERE id = ?", params![shared.to_json(), list]);
        own.options.clear();
    }
    let _ = db.execute("UPDATE meta_defs SET config = ? WHERE id = ?", params![own.to_json(), def]);
}

/// After `from` changed its options (a label added), the other properties of its shared list in `defs` get them too,
/// so two of them never give the same id to two labels
pub fn share_options(defs: &mut [MetaDef], from: i64) {
    let Some(source) = defs.iter().find(|d| d.id == from).map(|d| d.config.clone()) else { return };
    let Some(list) = source.list else { return };
    for d in defs.iter_mut().filter(|d| d.id != from && d.config.list == Some(list)) {
        d.config.mode = source.mode;
        d.config.options = source.options.clone();
        d.config.next_id = source.next_id;
    }
}

/// Puts the options of its shared list in the configuration of a property (nothing for a list that is gone)
fn fill_from_list(config: &mut Config, lists: &HashMap<i64, (String, Config)>) {
    let Some((_, shared)) = config.list.and_then(|l| lists.get(&l)) else {
        config.list = None;
        return;
    };
    config.mode = shared.mode;
    config.options = shared.options.clone();
    config.next_id = shared.next_id;
}

/// The definitions of a base, in their order
pub fn defs_in(db: &rusqlite::Connection) -> Vec<MetaDef> {
    let lists = lists_in(db);
    let Ok(mut statement) = db.prepare("SELECT id, name, type, description, config FROM meta_defs ORDER BY position, id") else { return vec![] };
        statement
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))
            .map(|rows| {
                rows.flatten()
                    .filter_map(|(id, name, ty, description, config)| {
                        let mut config = Config::parse(&config);
                        fill_from_list(&mut config, &lists);
                        Some(MetaDef { id, name, ty: MetaType::parse(&ty)?, description, config })
                    })
                    .collect()
            })
            .unwrap_or_default()
}

/// The rules of a base, as they are stored
pub fn rules_in(db: &rusqlite::Connection) -> Vec<Rule> {
    let Ok(mut statement) = db.prepare("SELECT id, root, pattern, enabled, name FROM meta_rules ORDER BY id") else { return vec![] };
    statement
        .query_map([], |r| Ok(Rule { id: r.get(0)?, root: r.get(1)?, pattern: r.get(2)?, enabled: r.get::<_, i64>(3)? != 0, name: r.get(4)? }))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

/// Writes what a rule gives one folder, the values already there kept (typed, or from a more precise rule); a new
/// label of an open list joins it. Returns the values written.
fn write_rule_values(db: &rusqlite::Connection, rule: &Rule, pattern: &Pattern, folder: &str, defs: &mut [MetaDef], today: chrono::NaiveDate) -> usize {
    let mut written = 0;
    for (name, text) in pattern.assign(&rule.root, folder, std::path::MAIN_SEPARATOR) {
        let Some(def) = defs.iter_mut().find(|d| d.name.to_lowercase() == name.to_lowercase()) else { continue };
        let before = def.config.clone();
        let Some(value) = parse_input(def, &text, today) else { continue };
        let id = def.id;
        if def.config != before {
            save_config(db, id, &def.config);
            share_options(defs, id);
        }
        // OR IGNORE: a value that is already there (typed, or from another rule) stays
        written += db.execute("INSERT OR IGNORE INTO meta_values (path, def_id, value, source) VALUES (?, ?, ?, ?)", params![folder, id, value, format!("auto:{}", rule.id)]).unwrap_or(0);
    }
    written
}

/// The rules applied to some folders only (the folder shown and its sub-folders, at navigation): their values of
/// the rules are put again, the others stay. Returns the values written.
pub fn apply_rules_to(db: &rusqlite::Connection, folders: &[String]) -> usize {
    let rules = rules_in(db);
    if rules.iter().all(|r| !r.enabled) || folders.is_empty() {
        return 0;
    }
    let mut defs = defs_in(db);
    let today = chrono::Local::now().date_naive();
    let ordered: Vec<(&Rule, Pattern)> = TagStore::by_precision(&rules).into_iter().filter(|r| r.enabled).filter_map(|r| Some((r, Pattern::parse(&r.pattern)?))).collect();
    let _ = db.execute_batch("BEGIN");
    let mut written = 0;
    for folder in folders {
        let _ = db.execute("DELETE FROM meta_values WHERE path = ? AND source LIKE 'auto:%'", [folder]);
        for (rule, pattern) in &ordered {
            written += write_rule_values(db, rule, pattern, folder, &mut defs, today);
        }
    }
    let _ = db.execute_batch("COMMIT");
    written
}

/// What a rule (its folder and its pattern, saved or being typed) gives the folders the index knows under its
/// folder: the number of folders that get something, and the first `limit` of them with their (property, text,
/// accepted) values; a value is not accepted when the property does not exist or the text is not of its type.
pub fn preview_rule(db: &rusqlite::Connection, root: &str, pattern: &str, limit: usize) -> (usize, Vec<(String, Vec<(String, String, bool)>)>) {
    let Some(pattern) = Pattern::parse(pattern) else { return (0, vec![]) };
    let sep = std::path::MAIN_SEPARATOR;
    let root = key(Path::new(root.trim()));
    let prefix = format!("{}{sep}", root.trim_end_matches(sep));
    let folders: Vec<String> = match db.prepare("SELECT path FROM files WHERE is_dir = 1 AND substr(path, 1, ?) = ? ORDER BY path") {
        Ok(mut st) => st.query_map(params![prefix.chars().count() as i64, prefix], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default(),
        Err(_) => return (0, vec![]),
    };
    let defs = defs_in(db);
    let today = chrono::Local::now().date_naive();
    let mut count = 0;
    let mut shown = Vec::new();
    for folder in folders {
        let values = pattern.assign(&root, &folder, sep);
        if values.is_empty() {
            continue;
        }
        count += 1;
        if shown.len() < limit {
            let checked = values
                .into_iter()
                .map(|(name, text)| {
                    let ok = defs.iter().find(|d| d.name.to_lowercase() == name.to_lowercase()).is_some_and(|d| parse_input(&mut d.clone(), &text, today).is_some());
                    (name, text, ok)
                })
                .collect();
            let relative = folder.strip_prefix(&prefix).unwrap_or(&folder).to_owned();
            shown.push((relative, checked));
        }
    }
    (count, shown)
}

impl TagStore {
    /// The definitions, in their order
    pub fn meta_defs(&self) -> Vec<MetaDef> {
        defs_in(&self.db)
    }

    pub fn meta_def(&self, id: i64) -> Option<MetaDef> {
        self.meta_defs().into_iter().find(|d| d.id == id)
    }

    /// Makes a property; None if the name is empty or taken (case ignored)
    pub fn create_meta(&mut self, name: &str, ty: MetaType) -> Option<i64> {
        let name = name.trim();
        if name.is_empty() || self.meta_defs().iter().any(|d| d.name.to_lowercase() == name.to_lowercase()) {
            return None;
        }
        let position: i64 = self.db.query_row("SELECT COALESCE(MAX(position) + 1, 0) FROM meta_defs", [], |r| r.get(0)).unwrap_or(0);
        self.db.execute("INSERT INTO meta_defs (name, type, config, position) VALUES (?, ?, ?, ?)", params![name, ty.name(), Config::default().to_json(), position]).ok()?;
        let id = self.db.last_insert_rowid();
        self.changed();
        Some(id)
    }

    /// Writes the name, the description and the configuration of a property (its type stays). False if the
    /// name is empty or another property has it.
    pub fn update_meta(&mut self, def: &MetaDef) -> bool {
        let name = def.name.trim();
        if name.is_empty() || self.meta_defs().iter().any(|d| d.id != def.id && d.name.to_lowercase() == name.to_lowercase()) {
            return false;
        }
        let done = self.db.execute("UPDATE meta_defs SET name = ?, description = ? WHERE id = ?", params![name, def.description, def.id]).is_ok();
        save_config(&self.db, def.id, &def.config);
        self.changed();
        done
    }

    // the shared lists

    /// The shared lists: id, name and the names of the properties that use each
    pub fn meta_lists(&self) -> Vec<(i64, String, Vec<String>)> {
        let defs = self.meta_defs();
        let mut lists: Vec<(i64, String, Vec<String>)> =
            lists_in(&self.db).into_iter().map(|(id, (name, _))| (id, name.clone(), defs.iter().filter(|d| d.config.list == Some(id)).map(|d| d.name.clone()).collect())).collect();
        lists.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        lists
    }

    /// Makes a shared list named `name` of the options of a list property, which then uses it. None when the name is
    /// empty or taken, or the property is not a list.
    pub fn share_list(&mut self, def: i64, name: &str) -> Option<i64> {
        let mut d = self.meta_def(def).filter(|d| d.ty == MetaType::Choice)?;
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        self.db.execute("INSERT INTO meta_lists (name) VALUES (?)", [name]).ok()?;
        let list = self.db.last_insert_rowid();
        d.config.list = Some(list);
        save_config(&self.db, d.id, &d.config);
        self.changed();
        Some(list)
    }

    /// A list property takes the options of a shared list: its values are kept by their labels (a label the list does
    /// not have joins it)
    pub fn use_list(&mut self, def: i64, list: i64) -> bool {
        let Some(d) = self.meta_def(def).filter(|d| d.ty == MetaType::Choice) else { return false };
        let Some((_, shared)) = lists_in(&self.db).remove(&list) else { return false };
        let mut target = d.config.clone();
        target.list = Some(list);
        target.mode = shared.mode;
        target.options = shared.options;
        target.next_id = shared.next_id;
        // the ids of the values of the property, by their labels, in the list
        let mut map: HashMap<i64, i64> = HashMap::new();
        for option in &d.config.options {
            if let Some(id) = target.add_option(&option.label) {
                map.insert(option.id, id);
                if let Some(o) = target.options.iter_mut().find(|o| o.id == id).filter(|o| o.color.is_empty()) {
                    o.color = option.color.clone();
                }
            }
        }
        let multiple = d.config.multiple;
        let _ = self.db.execute_batch("BEGIN");
        for (path, ids) in self.choice_rows(def) {
            let moved: Vec<i64> = ids.iter().filter_map(|i| map.get(i).copied()).collect();
            let text = encode_ids(&moved, multiple);
            let _ = self.db.execute("UPDATE meta_values SET value = ? WHERE path = ? AND def_id = ?", params![text, path, def]);
        }
        save_config(&self.db, def, &target);
        let _ = self.db.execute_batch("COMMIT");
        self.changed();
        true
    }

    /// A property leaves its shared list and keeps a copy of its options (the values stay as they are); a list that no
    /// property uses any more is deleted
    pub fn leave_list(&mut self, def: i64) {
        let Some(mut d) = self.meta_def(def) else { return };
        if let Some(list) = d.config.list.take() {
            save_config(&self.db, def, &d.config);
            self.delete_list(list);
            self.changed();
        }
    }

    /// Renames a shared list; false when the name is empty or taken
    pub fn rename_list(&mut self, list: i64, name: &str) -> bool {
        let name = name.trim();
        let done = !name.is_empty() && self.db.execute("UPDATE meta_lists SET name = ? WHERE id = ?", params![name, list]).is_ok_and(|n| n > 0);
        self.changed();
        done
    }

    /// Deletes a shared list that no property uses; false otherwise
    pub fn delete_list(&mut self, list: i64) -> bool {
        if self.meta_defs().iter().any(|d| d.config.list == Some(list)) {
            return false;
        }
        let done = self.db.execute("DELETE FROM meta_lists WHERE id = ?", [list]).is_ok_and(|n| n > 0);
        self.changed();
        done
    }

    /// The properties that share the options of `def`: itself, and the others of its list
    fn list_members(&self, def: i64) -> Vec<MetaDef> {
        let defs = self.meta_defs();
        let list = defs.iter().find(|d| d.id == def).and_then(|d| d.config.list);
        defs.into_iter().filter(|d| d.id == def || (list.is_some() && d.config.list == list)).collect()
    }

    /// Deletes a property and, with it, all its values (and its shared list when it was the last one to use it)
    pub fn delete_meta(&mut self, id: i64) {
        let list = self.meta_def(id).and_then(|d| d.config.list);
        let _ = self.db.execute("DELETE FROM meta_defs WHERE id = ?", params![id]);
        // its shared list goes when no other property uses it
        if let Some(list) = list {
            self.delete_list(list);
        }
        self.changed();
    }

    /// Moves a property by `delta` places in the list
    pub fn move_meta(&mut self, id: i64, delta: isize) {
        let mut ids: Vec<i64> = self.meta_defs().iter().map(|d| d.id).collect();
        let Some(at) = ids.iter().position(|i| *i == id) else { return };
        let to = (at as isize + delta).clamp(0, ids.len() as isize - 1) as usize;
        let moved = ids.remove(at);
        ids.insert(to, moved);
        for (position, id) in ids.iter().enumerate() {
            let _ = self.db.execute("UPDATE meta_defs SET position = ? WHERE id = ?", params![position as i64, id]);
        }
        self.changed();
    }

    /// The stored value of a property on an item (its own, not an inherited one)
    pub fn meta_value(&self, path: &Path, def: i64) -> Option<String> {
        self.db.query_row("SELECT value FROM meta_values WHERE path = ? AND def_id = ?", params![key(path), def], |r| r.get(0)).optional().ok().flatten()
    }

    /// All the own values of an item, by property
    pub fn meta_values_of(&self, path: &Path) -> HashMap<i64, String> {
        let Ok(mut statement) = self.db.prepare("SELECT def_id, value FROM meta_values WHERE path = ?") else { return HashMap::new() };
        statement.query_map(params![key(path)], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// The properties whose own value on an item comes from its front matter (the source `fm`): the others were typed
    /// in the app or written by a rule, and are kept in the base only
    pub fn meta_from_file(&self, path: &Path) -> std::collections::HashSet<i64> {
        let Ok(mut statement) = self.db.prepare("SELECT def_id FROM meta_values WHERE path = ? AND source = ?") else { return Default::default() };
        statement.query_map(params![key(path), crate::fmimport::SOURCE], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Every own value of a property, by stored path (what inheritance and summaries are computed from)
    pub fn meta_all(&self, def: i64) -> std::collections::BTreeMap<String, String> {
        let Ok(mut statement) = self.db.prepare("SELECT path, value FROM meta_values WHERE def_id = ?") else { return Default::default() };
        statement.query_map(params![def], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Puts a value on an item; `None` or a blank text removes it
    pub fn set_meta_value(&mut self, path: &Path, def: i64, value: Option<&str>) {
        match value.filter(|v| !v.trim().is_empty()) {
            None => {
                let _ = self.db.execute("DELETE FROM meta_values WHERE path = ? AND def_id = ?", params![key(path), def]);
            }
            Some(v) => {
                let _ = self.db.execute(
                    "INSERT INTO meta_values (path, def_id, value, source) VALUES (?, ?, ?, 'user') \
                     ON CONFLICT(path, def_id) DO UPDATE SET value = excluded.value, source = 'user'",
                    params![key(path), def, v],
                );
            }
        }
        self.write_front_matter(path, def);
        self.changed();
    }

    /// A markdown note gets the value in its front matter (see `fmimport`); what fails is kept for the app
    fn write_front_matter(&mut self, path: &Path, def: i64) {
        if let Err(line) = crate::fmimport::write_property(&mut self.db, path, def) {
            finder_style::dlog!("sqlite", "front matter not written: {line}");
            self.sync_errors.push(line);
        }
    }

    /// The front matters that could not be written since the last call
    pub fn take_sync_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sync_errors)
    }

    /// Reads the front matter of a note into the base when it changed since the last reading (a note written), or always
    /// when `force` (a note opened); true when values changed
    pub fn import_front_matter(&mut self, path: &Path, force: bool) -> bool {
        let written = crate::fmimport::import_note(&mut self.db, path, force) > 0;
        if written {
            self.changed();
        }
        written
    }

    /// How many items hold a value of a property
    pub fn meta_usage(&self, def: i64) -> usize {
        self.db.query_row("SELECT COUNT(*) FROM meta_values WHERE def_id = ?", params![def], |r| r.get::<_, i64>(0)).unwrap_or(0) as usize
    }

    /// Adds an option to a choice (an open list grows as people type); its id, or the one that exists
    pub fn add_choice_option(&mut self, def: i64, label: &str) -> Option<i64> {
        let mut d = self.meta_def(def).filter(|d| d.ty == MetaType::Choice)?;
        let id = d.config.add_option(label)?;
        self.update_meta(&d).then_some(id)
    }

    /// The values that hold an option: how many items would lose it (in every property of a shared list)
    pub fn choice_usage(&self, def: i64, option: i64) -> usize {
        self.list_members(def).iter().map(|d| self.choice_rows(d.id).iter().filter(|(_, ids)| ids.contains(&option)).count()).sum()
    }

    fn choice_rows(&self, def: i64) -> Vec<(String, Vec<i64>)> {
        let Ok(mut statement) = self.db.prepare("SELECT path, value FROM meta_values WHERE def_id = ?") else { return vec![] };
        statement.query_map(params![def], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map(|rows| rows.flatten().map(|(p, v)| (p, decode_ids(&v))).collect()).unwrap_or_default()
    }

    /// Removes an option from the list and from the values that hold it (a value left empty goes away)
    pub fn remove_choice_option(&mut self, def: i64, option: i64) {
        self.replace_choice_option(def, option, None);
    }

    /// Merges an option into another: the items that held `from` hold `into` (once) and `from` leaves the list
    pub fn merge_choice_option(&mut self, def: i64, from: i64, into: i64) {
        if from != into {
            self.replace_choice_option(def, from, Some(into));
        }
    }

    fn replace_choice_option(&mut self, def: i64, from: i64, into: Option<i64>) {
        let Some(mut d) = self.meta_def(def).filter(|d| d.ty == MetaType::Choice) else { return };
        // on a shared list the option leaves every property of the list
        for member in self.list_members(def) {
            self.replace_in_values(&member, from, into);
        }
        d.config.remove_option(from);
        self.update_meta(&d);
    }

    fn replace_in_values(&mut self, d: &MetaDef, from: i64, into: Option<i64>) {
        let def = d.id;
        let multiple = d.config.multiple;
        let mut touched = vec![];
        for (path, mut ids) in self.choice_rows(def) {
            if !ids.contains(&from) {
                continue;
            }
            let at = ids.iter().position(|i| *i == from).unwrap_or(0);
            match into {
                Some(to) if !ids.contains(&to) => ids[at] = to,
                _ => {
                    ids.remove(at);
                }
            }
            let text = encode_ids(&ids, multiple);
            touched.push(path.clone());
            if text.is_empty() {
                let _ = self.db.execute("DELETE FROM meta_values WHERE path = ? AND def_id = ?", params![path, def]);
            } else {
                let _ = self.db.execute("UPDATE meta_values SET value = ? WHERE path = ? AND def_id = ?", params![text, path, def]);
            }
        }
        // the notes say the labels that are left
        for path in touched {
            self.write_front_matter(Path::new(&path), def);
        }
    }
}

/// A rule of the indexation: under `root`, the folders are read with `pattern` (`{project}/{entreprise}`) and what
/// they are called goes in the properties of those names
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub id: i64,
    pub root: String,
    pub pattern: String,
    pub enabled: bool,
    /// what the list shows (the pattern when empty)
    pub name: String,
}

impl Rule {
    /// The name of the rule, or its pattern when it has none
    pub fn title(&self) -> &str {
        if self.name.trim().is_empty() { &self.pattern } else { &self.name }
    }
}

impl TagStore {
    /// The rules, the most precise first: more fixed names in the pattern, then a deeper root, then the older
    pub(crate) fn by_precision(rules: &[Rule]) -> Vec<&Rule> {
        let mut order: Vec<&Rule> = rules.iter().collect();
        order.sort_by_key(|r| (std::cmp::Reverse(Pattern::parse(&r.pattern).map_or(0, |p| p.specificity())), std::cmp::Reverse(r.root.len()), r.id));
        order
    }

    /// The enabled rules with a valid pattern, the most precise first: what `rule_value` reads
    pub fn ordered_rules(&self) -> finder_notes::meta::RuleSet {
        let rules = self.meta_rules();
        Self::by_precision(&rules).into_iter().filter(|r| r.enabled).filter_map(|r| Some((r.root.clone(), Pattern::parse(&r.pattern)?))).collect()
    }

    pub fn meta_rules(&self) -> Vec<Rule> {
        rules_in(&self.db)
    }

    /// Adds a rule; None if the pattern names nothing
    pub fn add_meta_rule(&mut self, root: &Path, pattern: &str) -> Option<i64> {
        Pattern::parse(pattern)?;
        self.db.execute("INSERT INTO meta_rules (root, pattern, enabled) VALUES (?, ?, 1)", params![key(root), pattern.trim()]).ok()?;
        self.changed();
        Some(self.db.last_insert_rowid())
    }

    pub fn update_meta_rule(&mut self, rule: &Rule) {
        let _ = self.db.execute("UPDATE meta_rules SET root = ?, pattern = ?, enabled = ?, name = ? WHERE id = ?", params![rule.root, rule.pattern.trim(), rule.enabled as i64, rule.name.trim(), rule.id]);
        self.changed();
    }

    /// Deletes a rule and the values it wrote
    pub fn delete_meta_rule(&mut self, id: i64) {
        let _ = self.db.execute("DELETE FROM meta_values WHERE source = ?", params![format!("auto:{id}")]);
        let _ = self.db.execute("DELETE FROM meta_rules WHERE id = ?", params![id]);
        self.changed();
    }

    /// Reads the folders known to the index again with every rule and writes the values they give, on the folders
    /// themselves (the items below inherit them). A value typed by the person is never replaced: the values a rule
    /// wrote (source `auto:<id>`) are removed first and put again, the others stay. Returns the number of values
    /// written and the names of the properties that a pattern uses and that do not exist.
    pub fn apply_meta_rules(&mut self) -> (usize, Vec<String>) {
        let rules = self.meta_rules();
        let mut defs = self.meta_defs();
        let today = chrono::Local::now().date_naive();
        let sep = std::path::MAIN_SEPARATOR;
        let (mut written, mut unknown) = (0, Vec::new());
        let _ = self.db.execute_batch("BEGIN");
        for rule in &rules {
            let _ = self.db.execute("DELETE FROM meta_values WHERE source = ?", params![format!("auto:{}", rule.id)]);
        }
        // the most precise rule writes first (OR IGNORE below leaves the folder to it)
        for rule in Self::by_precision(&rules) {
            let Some(pattern) = Pattern::parse(&rule.pattern).filter(|_| rule.enabled) else { continue };
            for name in pattern.names() {
                if !defs.iter().any(|d| d.name.to_lowercase() == name.to_lowercase()) && !unknown.iter().any(|u: &String| u.to_lowercase() == name.to_lowercase()) {
                    unknown.push(name.to_owned());
                }
            }
            let prefix = format!("{}{sep}", rule.root.trim_end_matches(sep));
            let folders: Vec<String> = match self.db.prepare("SELECT path FROM files WHERE is_dir = 1 AND substr(path, 1, ?) = ?") {
                Ok(mut st) => st.query_map(params![prefix.chars().count() as i64, prefix], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default(),
                Err(_) => continue,
            };
            for folder in folders {
                written += write_rule_values(&self.db, rule, &pattern, &folder, &mut defs, today);
            }
        }
        let _ = self.db.execute_batch("COMMIT");
        self.changed();
        (written, unknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A path of the fixtures, written with `/` and no drive, as the one of the platform (an absolute path with a drive, in lower case like `tagstore::key`, on Windows)
    fn native(path: &str) -> String {
        if cfg!(windows) { format!("c:{}", path.replace('/', "\\")).to_lowercase() } else { path.to_owned() }
    }

    fn np(path: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(native(path))
    }

    fn store() -> TagStore {
        TagStore::open(Some(Path::new(":memory:"))).unwrap()
    }

    #[test]
    fn a_property_is_made_once_per_name_and_keeps_its_order() {
        let mut s = store();
        let a = s.create_meta("Statut", MetaType::Choice).unwrap();
        let b = s.create_meta("Prix", MetaType::Number).unwrap();
        assert_eq!(s.create_meta("statut", MetaType::Text), None, "name taken, case ignored");
        assert_eq!(s.create_meta("  ", MetaType::Text), None);
        assert_eq!(s.meta_defs().iter().map(|d| d.id).collect::<Vec<_>>(), vec![a, b]);
        s.move_meta(b, -1);
        assert_eq!(s.meta_defs().iter().map(|d| d.id).collect::<Vec<_>>(), vec![b, a]);
    }

    #[test]
    fn a_definition_is_edited_but_not_renamed_onto_another() {
        let mut s = store();
        let a = s.create_meta("Statut", MetaType::Text).unwrap();
        s.create_meta("Prix", MetaType::Number).unwrap();
        let mut d = s.meta_def(a).unwrap();
        d.description = "où en est le dossier".into();
        d.name = "Prix".into();
        assert!(!s.update_meta(&d));
        d.name = "État".into();
        assert!(s.update_meta(&d));
        let back = s.meta_def(a).unwrap();
        assert_eq!((back.name.as_str(), back.description.as_str()), ("État", "où en est le dossier"));
    }

    #[test]
    fn values_are_set_read_and_removed_and_follow_their_property() {
        let mut s = store();
        let def = s.create_meta("Prix", MetaType::Number).unwrap();
        let file = &np("/tmp/a.txt");
        assert_eq!(s.meta_value(file, def), None);
        s.set_meta_value(file, def, Some("12"));
        s.set_meta_value(file, def, Some("15"));
        assert_eq!(s.meta_value(file, def).as_deref(), Some("15"));
        assert_eq!(s.meta_values_of(file).get(&def).map(String::as_str), Some("15"));
        assert_eq!(s.meta_usage(def), 1);
        s.set_meta_value(file, def, Some("  "));
        assert_eq!(s.meta_value(file, def), None, "a blank number is no value");
        s.set_meta_value(file, def, Some("1"));
        s.delete_meta(def);
        assert_eq!(s.meta_values_of(file).len(), 0, "the values of a deleted property go with it");
    }

    #[test]
    fn a_choice_grows_and_removing_or_merging_an_option_updates_the_values() {
        let mut s = store();
        let def = s.create_meta("Tags", MetaType::Choice).unwrap();
        let mut d = s.meta_def(def).unwrap();
        d.config.multiple = true;
        assert!(s.update_meta(&d));
        let (a, b, c) = (s.add_choice_option(def, "a").unwrap(), s.add_choice_option(def, "b").unwrap(), s.add_choice_option(def, "c").unwrap());
        assert_eq!(s.add_choice_option(def, "A"), Some(a));
        let (f1, f2, f3) = (&np("/tmp/1"), &np("/tmp/2"), &np("/tmp/3"));
        s.set_meta_value(f1, def, Some(&encode_ids(&[a, b], true)));
        s.set_meta_value(f2, def, Some(&encode_ids(&[b], true)));
        s.set_meta_value(f3, def, Some(&encode_ids(&[a, c], true)));
        assert_eq!(s.choice_usage(def, b), 2);
        s.merge_choice_option(def, b, a);
        assert_eq!(decode_ids(&s.meta_value(f1, def).unwrap()), vec![a], "a was already there: no duplicate");
        assert_eq!(decode_ids(&s.meta_value(f2, def).unwrap()), vec![a]);
        assert!(s.meta_def(def).unwrap().config.option(b).is_none());
        s.remove_choice_option(def, a);
        assert_eq!(s.meta_value(f1, def), None, "an emptied value goes away");
        assert_eq!(decode_ids(&s.meta_value(f3, def).unwrap()), vec![c]);
    }

    #[test]
    fn all_the_values_of_a_property_resolve_through_the_folders() {
        use finder_notes::meta::{resolve, Resolved};
        let mut s = store();
        let def = s.create_meta("Client", MetaType::Text).unwrap();
        s.set_meta_value(&np("/tmp/p"), def, Some("ACME"));
        s.set_meta_value(&np("/tmp/q/x"), def, Some("Zed"));
        let all = s.meta_all(def);
        assert_eq!(all.len(), 2);
        let found = resolve(&all, &crate::tagstore::key(&np("/tmp/p/a/b.txt")), std::path::MAIN_SEPARATOR, || false);
        assert!(matches!(found, Resolved::Inherited { ref value, .. } if value == "ACME"));
        assert!(matches!(resolve(&all, &crate::tagstore::key(&np("/tmp/q")), std::path::MAIN_SEPARATOR, || true), Resolved::Summary(_)));
    }

    #[test]
    fn a_rule_reads_the_folder_names_and_never_replaces_a_typed_value() {
        let mut s = store();
        let project = s.create_meta("Project", MetaType::Choice).unwrap();
        let mut d = s.meta_def(project).unwrap();
        d.config.mode = finder_notes::meta::ListMode::Open;
        s.update_meta(&d);
        let year = s.create_meta("Year", MetaType::Number).unwrap();
        for (path, dir) in [("/data/Alpha", true), ("/data/Alpha/2024", true), ("/data/Alpha/2024/f.txt", false), ("/data/Beta", true), ("/data/Beta/xx", true), ("/other/Gamma", true)] {
            s.db.execute("INSERT INTO files (path, is_dir) VALUES (?, ?)", params![native(path), dir as i64]).unwrap();
        }
        let rule = s.add_meta_rule(&np("/data"), "{project}/{year}").unwrap();
        assert_eq!(s.add_meta_rule(&np("/data"), "no names"), None);
        s.set_meta_value(&np("/data/Beta"), project, Some("1"));
        let (written, unknown) = s.apply_meta_rules();
        assert!(unknown.is_empty());
        assert_eq!(written, 2, "Alpha and Alpha/2024; Beta is typed and Beta/xx is not a number");
        let label = |p: &str| s.meta_value(&np(p), project).and_then(|v| finder_notes::meta::decode_ids(&v).first().copied()).and_then(|id| s.meta_def(project).unwrap().config.label_of(id).map(str::to_owned));
        // the keys of the paths are in lower case on Windows, and so are the names read from them
        assert_eq!(label("/data/Alpha").map(|l| l.to_lowercase()).as_deref(), Some("alpha"));
        assert_eq!(s.meta_value(&np("/data/Alpha/2024"), year).as_deref(), Some("2024"));
        assert_eq!(s.meta_value(&np("/other/Gamma"), project), None, "outside the root");
        assert_eq!(s.meta_value(&np("/data/Beta"), project).as_deref(), Some("1"), "typed value kept");
        // applying again changes nothing; disabling a rule takes its values away
        assert_eq!(s.apply_meta_rules().0, 2);
        let mut r = s.meta_rules()[0].clone();
        r.enabled = false;
        s.update_meta_rule(&r);
        s.apply_meta_rules();
        assert_eq!(s.meta_value(&np("/data/Alpha/2024"), year), None);
        assert_eq!(s.meta_value(&np("/data/Beta"), project).as_deref(), Some("1"));
        s.delete_meta_rule(rule);
        assert!(s.meta_rules().is_empty());
    }

    #[test]
    fn two_properties_share_a_list_of_options() {
        let mut s = store();
        let owner = s.create_meta("Responsable", MetaType::Choice).unwrap();
        let checker = s.create_meta("Validé par", MetaType::Choice).unwrap();
        let marie = s.add_choice_option(owner, "Marie").unwrap();
        let paul_own = s.add_choice_option(checker, "Paul").unwrap();
        let marie_own = s.add_choice_option(checker, "marie").unwrap();
        s.set_meta_value(&np("/d/a"), owner, Some(&marie.to_string()));
        s.set_meta_value(&np("/d/b"), checker, Some(&format!("{paul_own}")));
        s.set_meta_value(&np("/d/c"), checker, Some(&format!("{marie_own}")));

        let list = s.share_list(owner, "Personnes").unwrap();
        assert_eq!(s.share_list(checker, "Personnes"), None, "name taken");
        assert!(s.use_list(checker, list));
        // the values of « Validé par » keep their labels, in the ids of the list
        let label = |s: &TagStore, p: &str, def: i64| s.meta_value(&np(p), def).and_then(|v| decode_ids(&v).first().copied()).and_then(|id| s.meta_def(def).unwrap().config.label_of(id).map(str::to_owned));
        assert_eq!(label(&s, "/d/b", checker).as_deref(), Some("Paul"));
        assert_eq!(label(&s, "/d/c", checker).as_deref(), Some("Marie"), "the same label, case ignored, is the same option");
        assert_eq!(s.meta_value(&np("/d/c"), checker), s.meta_value(&np("/d/a"), owner));
        // an option added to one is in the other; renamed in one, renamed in both
        let lea = s.add_choice_option(checker, "Léa").unwrap();
        assert_eq!(s.meta_def(owner).unwrap().config.label_of(lea), Some("Léa"));
        let mut d = s.meta_def(owner).unwrap();
        assert!(d.config.rename_option(marie, "Marie D."));
        s.update_meta(&d);
        assert_eq!(label(&s, "/d/c", checker).as_deref(), Some("Marie D."));
        assert_eq!(s.meta_lists(), vec![(list, "Personnes".to_owned(), vec!["Responsable".to_owned(), "Validé par".to_owned()])]);
        // removed from one, it leaves the values of both
        assert_eq!(s.choice_usage(owner, marie), 2);
        s.remove_choice_option(owner, marie);
        assert_eq!(s.meta_value(&np("/d/a"), owner), None);
        assert_eq!(s.meta_value(&np("/d/c"), checker), None);
        // leaving keeps a copy; a list in use is not deleted
        assert!(!s.delete_list(list));
        s.leave_list(checker);
        assert_eq!(s.meta_def(checker).unwrap().config.label_of(lea), Some("Léa"));
        s.add_choice_option(checker, "Zoé");
        assert_eq!(s.meta_def(owner).unwrap().config.find("Zoé"), None, "no longer shared");
        assert!(s.rename_list(list, "Équipe"));
        s.leave_list(owner);
        assert!(s.meta_lists().is_empty(), "the last property that leaves it deletes it");
    }

    #[test]
    fn a_rule_is_previewed_and_applied_to_the_folders_of_a_visit() {
        let mut s = store();
        let client = s.create_meta("Client", MetaType::Text).unwrap();
        let num = s.create_meta("Num", MetaType::Number).unwrap();
        for path in ["/d/Acme", "/d/Acme/P-12", "/d/Acme/P-x", "/d/Acme/Notes", "/d/Zed"] {
            s.db.execute("INSERT INTO files (path, is_dir) VALUES (?, 1)", params![native(path)]).unwrap();
        }
        s.add_meta_rule(&np("/d"), "{Client}/P-{Num}").unwrap();
        let (count, shown) = preview_rule(&s.db, &native("/d"), "{Client}/P-{Num}", 10);
        assert_eq!(count, 4, "Acme, Zed, P-12 and P-x");
        let px = shown.iter().find(|(f, _)| f.ends_with("P-x")).unwrap();
        assert_eq!(px.1, vec![("Num".to_owned(), "x".to_owned(), false)], "not a number: shown, not accepted");
        assert_eq!(preview_rule(&s.db, &native("/d"), "{Inconnu}", 10).1[0].1[0].2, false, "a property that does not exist");
        assert_eq!(preview_rule(&s.db, &native("/d"), "sans nom", 10), (0, vec![]));
        // a visit of /d/Acme: the folder and its sub-folders, not the others
        let folders: Vec<String> = ["/d/Acme", "/d/Acme/P-12", "/d/Acme/P-x", "/d/Acme/Notes"].iter().map(|p| native(p)).collect();
        assert_eq!(apply_rules_to(&s.db, &folders), 2);
        assert!(s.meta_value(&np("/d/Acme"), client).is_some());
        assert_eq!(s.meta_value(&np("/d/Acme/P-12"), num).as_deref(), Some("12"));
        assert_eq!(s.meta_value(&np("/d/Zed"), client), None, "not visited");
        s.set_meta_value(&np("/d/Acme"), client, Some("Tapé"));
        apply_rules_to(&s.db, &folders);
        assert_eq!(s.meta_value(&np("/d/Acme"), client).as_deref(), Some("Tapé"), "a typed value stays");
    }

    #[test]
    fn a_pattern_that_names_a_missing_property_is_reported() {
        let mut s = store();
        s.add_meta_rule(&np("/data"), "{Client}/{x}").unwrap();
        s.create_meta("client", MetaType::Text).unwrap();
        assert_eq!(s.apply_meta_rules(), (0, vec!["x".to_owned()]));
    }

    #[test]
    fn two_rules_with_a_fixed_folder_set_a_value_on_it_and_name_the_repos() {
        let mut s = store();
        s.create_meta("Repo", MetaType::Text).unwrap();
        let privacy = s.create_meta("privacy", MetaType::Choice).unwrap();
        let mut d = s.meta_def(privacy).unwrap();
        d.config.mode = finder_notes::meta::ListMode::Open;
        let (perso, pro) = (d.config.add_option("perso").unwrap(), d.config.add_option("pro").unwrap());
        s.update_meta(&d);
        for (path, dir) in [("/V", true), ("/V/Github", true), ("/V/Github/a", true), ("/V/Github/a/x", false), ("/V/Github-pro", true), ("/V/Github-pro/b", true)] {
            s.db.execute("INSERT INTO files (path, is_dir) VALUES (?, ?)", params![native(path), dir as i64]).unwrap();
        }
        s.add_meta_rule(&np("/V"), "github[privacy=perso]/{repo}").unwrap();
        s.add_meta_rule(&np("/V"), "github-pro[privacy=pro]/{repo}").unwrap();
        let (_, unknown) = s.apply_meta_rules();
        assert!(unknown.is_empty());
        let get = |p: &str, def| s.meta_value(&np(p), def);
        assert_eq!(get("/V/Github", privacy), Some(perso.to_string()));
        assert_eq!(get("/V/Github-pro", privacy), Some(pro.to_string()));
        assert_eq!(get("/V/Github/a", 1).as_deref(), Some("a"));
        assert_eq!(get("/V/Github-pro/b", 1).as_deref(), Some("b"));
    }
}
