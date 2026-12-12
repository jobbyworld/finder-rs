//! What the indexation of a folder leaves out: the hidden entries and the folders named in a list
//! (`.git`, `node_modules`, `Local Settings`...), kept between two runs.
//!
//! An entry of the list is a name (matched on the name of a folder, case ignored, a `*` at the start
//! and/or the end stands for any text: `*.app`, `cache*`) or, if it holds a separator, the start of a path
//! (`/Volumes/Backup`: everything under it).
//!
//! The rules are kept in the base (table `settings`, key `index_ignore`), so that `finder-ctl` reads and changes the
//! ones the app uses; a base that has none uses [`IgnoreRules::default`].

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct IgnoreRules {
    /// the entries whose name starts with a dot (and on Windows the hidden and system ones are not read: a dot is enough)
    pub hidden: bool,
    pub names: Vec<String>,
}

impl Default for IgnoreRules {
    fn default() -> Self {
        let names = [
            // the settings and the caches of the systems and of the tools
            "Local Settings", "AppData", "Application Data", "Library", "$RECYCLE.BIN", "System Volume Information",
            "node_modules", "__pycache__", "target", "venv", "site-packages", "*.app", "*.photoslibrary",
        ];
        IgnoreRules { hidden: true, names: names.iter().map(|n| n.to_string()).collect() }
    }
}

impl IgnoreRules {
    /// Whether the indexation leaves out this entry (a file or a folder) found while it walks
    pub fn ignores(&self, path: &Path, name: &str, is_dir: bool) -> bool {
        self.which(path, name, is_dir).is_some()
    }

    /// The rule that leaves out this entry: `.*` for a hidden one, else the entry of the list
    pub fn which(&self, path: &Path, name: &str, is_dir: bool) -> Option<String> {
        if self.hidden && name.starts_with('.') {
            return Some(".*".into());
        }
        if !is_dir {
            return None;
        }
        let name_l = name.to_lowercase();
        let path_s = path.to_string_lossy();
        self.names
            .iter()
            .find(|entry| {
                let entry = entry.trim();
                if entry.is_empty() {
                    return false;
                }
                if entry.contains('/') || entry.contains('\\') {
                    let prefix = entry.trim_end_matches(['/', '\\']);
                    return path_s.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']));
                }
                glob(&entry.to_lowercase(), &name_l)
            })
            .cloned()
    }

    /// The rule that leaves out `path` or one of the folders above it, for a walk that starts above them (a walk
    /// that starts inside a left out folder still reads it)
    pub fn which_above(&self, path: &Path) -> Option<(String, std::path::PathBuf)> {
        let is_dir = path.is_dir() || !path.exists();
        let mut at = Some(path);
        let mut first = true;
        while let Some(p) = at {
            if let Some(name) = p.file_name() {
                if let Some(rule) = self.which(p, &name.to_string_lossy(), is_dir || !first) {
                    return Some((rule, p.to_path_buf()));
                }
            }
            first = false;
            at = p.parent();
        }
        None
    }

    /// Takes an entry off (case ignored); false if it was not there
    pub fn remove(&mut self, entry: &str) -> bool {
        let before = self.names.len();
        self.names.retain(|n| !n.trim().eq_ignore_ascii_case(entry.trim()));
        self.names.len() != before
    }

    /// Adds an entry (trimmed, once)
    pub fn add(&mut self, entry: &str) {
        let entry = entry.trim();
        if !entry.is_empty() && !self.names.iter().any(|n| n.eq_ignore_ascii_case(entry)) {
            self.names.push(entry.to_string());
        }
    }
}

impl crate::tagstore::TagStore {
    /// The rules kept in the base, None if it has none yet
    pub fn index_ignore_stored(&self) -> Option<IgnoreRules> {
        let text: String = self.db.query_row("SELECT value FROM settings WHERE key = 'index_ignore'", [], |r| r.get(0)).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// The rules of the indexation: the ones kept in the base, else the default ones
    pub fn index_ignore(&self) -> IgnoreRules {
        self.index_ignore_stored().unwrap_or_default()
    }

    /// Keeps the rules in the base (the app and `finder-ctl` read them there)
    pub fn set_index_ignore(&mut self, rules: &IgnoreRules) {
        if self.index_ignore_stored().as_ref() == Some(rules) {
            return;
        }
        let Ok(text) = serde_json::to_string(rules) else { return };
        let _ = self.db.execute("INSERT INTO settings (key, value) VALUES ('index_ignore', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value", [text]);
        finder_style::dlog!("sqlite", "index rules: {} entries, hidden {}", rules.names.len(), rules.hidden);
        self.changed();
    }
}

/// `*` at the start and/or the end of the pattern stands for any text
fn glob(pattern: &str, name: &str) -> bool {
    match (pattern.strip_prefix('*'), pattern.strip_suffix('*')) {
        (Some(_), Some(_)) if pattern.len() > 1 => name.contains(pattern.trim_matches('*')),
        (Some(rest), _) => name.ends_with(rest),
        (_, Some(rest)) => name.starts_with(rest),
        _ => name == pattern,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn rules(names: &[&str]) -> IgnoreRules {
        IgnoreRules { hidden: false, names: names.iter().map(|n| n.to_string()).collect() }
    }

    #[test]
    fn hidden_entries_follow_the_option() {
        let on = IgnoreRules { hidden: true, names: vec![] };
        assert!(on.ignores(&PathBuf::from("/a/.git"), ".git", true));
        assert!(on.ignores(&PathBuf::from("/a/.env"), ".env", false));
        assert!(!rules(&[]).ignores(&PathBuf::from("/a/.git"), ".git", true));
    }

    #[test]
    fn names_ignore_the_case_and_only_folders() {
        let r = rules(&["Local Settings"]);
        assert!(r.ignores(&PathBuf::from("/u/local settings"), "local settings", true));
        assert!(!r.ignores(&PathBuf::from("/u/Local Settings"), "Local Settings", false));
        assert!(!r.ignores(&PathBuf::from("/u/Local"), "Local", true));
    }

    #[test]
    fn stars_and_paths() {
        let r = rules(&["*.app", "cache*", "*tmp*", "/Volumes/Backup"]);
        assert!(r.ignores(&PathBuf::from("/Applications/X.app"), "X.app", true));
        assert!(r.ignores(&PathBuf::from("/a/cache-1"), "cache-1", true));
        assert!(r.ignores(&PathBuf::from("/a/my_tmp_dir"), "my_tmp_dir", true));
        assert!(r.ignores(&PathBuf::from("/Volumes/Backup"), "Backup", true));
        assert!(r.ignores(&PathBuf::from("/Volumes/Backup/x"), "x", true));
        assert!(!r.ignores(&PathBuf::from("/Volumes/Backups"), "Backups", true));
        assert_eq!(r.which(&PathBuf::from("/a/cache-1"), "cache-1", true).as_deref(), Some("cache*"));
    }

    #[test]
    fn the_rules_are_kept_in_the_base_and_read_above_a_path() {
        let mut store = crate::tagstore::TagStore::open(Some(Path::new(":memory:"))).unwrap();
        assert_eq!(store.index_ignore_stored(), None);
        assert_eq!(store.index_ignore(), IgnoreRules::default());
        let mut r = rules(&["node_modules"]);
        r.add("Node_Modules");
        assert_eq!(r.names.len(), 1, "added once, case ignored");
        store.set_index_ignore(&r);
        assert_eq!(store.index_ignore(), r);
        let (rule, at) = r.which_above(&PathBuf::from("/nowhere/app/node_modules/x/y.js")).unwrap();
        assert_eq!((rule.as_str(), at), ("node_modules", PathBuf::from("/nowhere/app/node_modules")));
        assert!(r.remove("NODE_MODULES"));
        assert!(!r.remove("node_modules"));
    }
}
