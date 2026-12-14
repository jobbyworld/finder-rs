//! The journal of the Activités pane: the changes the watcher saw (in French, the bursts of one file merged) and the
//! messages of the app (indexing, rules of the properties, warnings), newest first, filtered by kind and by text.

use std::collections::VecDeque;
use std::path::PathBuf;

use chrono::{DateTime, Local, TimeZone};

/// The entries kept
const SIZE: usize = 500;
/// The same change of the same paths within this time is one entry (an editor writes a file in several steps)
const BURST: f64 = 2.0;
/// The entries looked back at for a burst
const LOOK_BACK: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Created,
    Modified,
    Renamed,
    Removed,
    /// the system lost events: the folders are read again
    Rescan,
    Error,
    Warning,
    Indexing,
    Rules,
    Info,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Created => "Créé",
            Kind::Modified => "Modifié",
            Kind::Renamed => "Renommé",
            Kind::Removed => "Supprimé",
            Kind::Rescan => "Relecture",
            Kind::Error => "Erreur",
            Kind::Warning => "Attention",
            Kind::Indexing => "Indexation",
            Kind::Rules => "Règles",
            Kind::Info => "Info",
        }
    }

    /// The name of its icon in `assets/icons`
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Created => "folder-plus",
            Kind::Modified => "pencil",
            Kind::Renamed => "rename",
            Kind::Removed => "trash",
            Kind::Rescan => "refresh",
            Kind::Error | Kind::Warning => "alert",
            Kind::Indexing => "search",
            Kind::Rules => "property",
            Kind::Info => "info",
        }
    }

    /// A change of a file seen by the watcher
    pub fn is_file(self) -> bool {
        matches!(self, Kind::Created | Kind::Modified | Kind::Renamed | Kind::Removed | Kind::Rescan)
    }

    pub fn is_problem(self) -> bool {
        matches!(self, Kind::Error | Kind::Warning)
    }
}

/// The filters of the head of the journal
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Files,
    Indexing,
    Problems,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::All, Filter::Files, Filter::Indexing, Filter::Problems];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "Tout",
            Filter::Files => "Fichiers",
            Filter::Indexing => "Indexation",
            Filter::Problems => "Alertes",
        }
    }

    fn keeps(self, kind: Kind) -> bool {
        match self {
            Filter::All => true,
            Filter::Files => kind.is_file(),
            Filter::Indexing => matches!(kind, Kind::Indexing | Kind::Rules),
            Filter::Problems => kind.is_problem(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    /// when it happened (the last time, for a burst)
    pub time: DateTime<Local>,
    pub kind: Kind,
    /// the paths of a change (two for a rename: from, to)
    pub paths: Vec<PathBuf>,
    /// the message of the app, or the reason of an error
    pub text: String,
    /// how many times it happened in the burst
    pub count: u32,
}

/// What a kind of notify (`Create(File)`, `Modify(Name(From))`, `Error(…)`, `… (rescan)`) is in the journal
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    /// reading a file: not in the journal
    Skip,
    Change(Kind),
    RenameFrom,
    RenameTo,
}

fn seen(kind: &str) -> Seen {
    if kind.ends_with("(rescan)") {
        return Seen::Change(Kind::Rescan);
    }
    match kind {
        k if k.starts_with("Access") => Seen::Skip,
        k if k.starts_with("Error") => Seen::Change(Kind::Error),
        k if k.starts_with("Create") => Seen::Change(Kind::Created),
        k if k.starts_with("Remove") => Seen::Change(Kind::Removed),
        "Modify(Name(From))" => Seen::RenameFrom,
        "Modify(Name(To))" => Seen::RenameTo,
        k if k.starts_with("Modify(Name") => Seen::Change(Kind::Renamed),
        _ => Seen::Change(Kind::Modified),
    }
}

#[derive(Default)]
pub struct Journal {
    /// oldest first
    entries: VecDeque<Entry>,
    pub filter: Filter,
    /// the text typed in the head of the journal
    pub query: String,
}

fn local(seconds: f64) -> DateTime<Local> {
    Local.timestamp_opt(seconds.floor() as i64, ((seconds.fract()) * 1e9) as u32).single().unwrap_or_else(Local::now)
}

fn seconds_between(a: &DateTime<Local>, b: &DateTime<Local>) -> f64 {
    (*a - *b).num_milliseconds().abs() as f64 / 1000.0
}

impl Journal {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// A message of the app, now
    pub fn note(&mut self, kind: Kind, text: impl Into<String>, paths: Vec<PathBuf>) {
        self.push(Entry { time: Local::now(), kind, paths, text: text.into(), count: 1 });
    }

    pub fn info(&mut self, text: impl Into<String>, paths: Vec<PathBuf>) {
        self.note(Kind::Info, text, paths);
    }

    pub fn warn(&mut self, text: impl Into<String>, paths: Vec<PathBuf>) {
        self.note(Kind::Warning, text, paths);
    }

    /// An event of the watcher: `time` in seconds since the epoch, `kind` as `watcher::Event` gives it
    pub fn event(&mut self, time: f64, kind: &str, paths: Vec<PathBuf>) {
        let time = local(time);
        let text = kind.strip_prefix("Error(").and_then(|k| k.strip_suffix(')')).unwrap_or_default().to_owned();
        match seen(kind) {
            Seen::Skip => {}
            Seen::Change(kind) => {
                // a file written just after it was created: the creation says it
                if kind == Kind::Modified && self.recent(&time).any(|e| e.kind == Kind::Created && e.paths == paths) {
                    return;
                }
                self.push(Entry { time, kind, paths, text, count: 1 })
            }
            Seen::RenameFrom => self.push(Entry { time, kind: Kind::Renamed, paths, text, count: 1 }),
            Seen::RenameTo => {
                // the second half of a rename (Windows gives the old name, then the new one)
                if let Some(last) = self.entries.back_mut() {
                    if last.kind == Kind::Renamed && last.paths.len() == 1 && seconds_between(&last.time, &time) <= BURST {
                        last.paths.extend(paths);
                        last.time = time;
                        return;
                    }
                }
                self.push(Entry { time, kind: Kind::Renamed, paths, text, count: 1 })
            }
        }
    }

    /// The last entries, within a burst of `time`
    fn recent<'a>(&'a self, time: &'a DateTime<Local>) -> impl Iterator<Item = &'a Entry> + 'a {
        self.entries.iter().rev().take(LOOK_BACK).filter(move |e| seconds_between(&e.time, time) <= BURST)
    }

    fn push(&mut self, entry: Entry) {
        // the same change of the same paths in a burst: counted on the entry there
        if entry.kind.is_file() && entry.kind != Kind::Renamed {
            let time = entry.time;
            if let Some(same) = self
                .entries
                .iter_mut()
                .rev()
                .take(LOOK_BACK)
                .filter(|e| seconds_between(&e.time, &time) <= BURST)
                .find(|e| e.kind == entry.kind && e.paths == entry.paths)
            {
                same.count += 1;
                same.time = same.time.max(time);
                return;
            }
        }
        if self.entries.len() == SIZE {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    /// The entries the filter and the text keep, newest first
    pub fn shown(&self) -> impl Iterator<Item = &Entry> {
        let query = self.query.trim().to_lowercase();
        let filter = self.filter;
        self.entries.iter().rev().filter(move |e| {
            filter.keeps(e.kind)
                && (query.is_empty()
                    || e.text.to_lowercase().contains(&query)
                    || e.kind.label().to_lowercase().contains(&query)
                    || e.paths.iter().any(|p| p.to_string_lossy().to_lowercase().contains(&query)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(j: &Journal) -> Vec<(Kind, u32, usize)> {
        j.shown().map(|e| (e.kind, e.count, e.paths.len())).collect()
    }

    #[test]
    fn the_kinds_of_notify_are_said_in_french() {
        assert_eq!(seen("Create(File)"), Seen::Change(Kind::Created));
        assert_eq!(seen("Modify(Data(Content))"), Seen::Change(Kind::Modified));
        assert_eq!(seen("Modify(Metadata(Any))"), Seen::Change(Kind::Modified));
        assert_eq!(seen("Modify(Name(From))"), Seen::RenameFrom);
        assert_eq!(seen("Modify(Name(To))"), Seen::RenameTo);
        assert_eq!(seen("Modify(Name(Both))"), Seen::Change(Kind::Renamed));
        assert_eq!(seen("Remove(Any)"), Seen::Change(Kind::Removed));
        assert_eq!(seen("Access(Open(Any))"), Seen::Skip);
        assert_eq!(seen("Any (rescan)"), Seen::Change(Kind::Rescan));
        assert_eq!(seen("Error(disque plein)"), Seen::Change(Kind::Error));
        assert_eq!(Kind::Removed.label(), "Supprimé");
    }

    #[test]
    fn a_burst_of_one_file_is_one_entry() {
        let mut j = Journal::default();
        let a = vec![PathBuf::from("/d/a.md")];
        j.event(100.0, "Modify(Data(Content))", a.clone());
        j.event(100.5, "Modify(Data(Content))", a.clone());
        j.event(101.0, "Modify(Metadata(Any))", a.clone());
        // another file in between does not cut the burst
        j.event(101.2, "Create(File)", vec![PathBuf::from("/d/b.md")]);
        j.event(101.4, "Modify(Data(Content))", a.clone());
        // later: a new entry
        j.event(110.0, "Modify(Data(Content))", a.clone());
        assert_eq!(kinds(&j), [(Kind::Modified, 1, 1), (Kind::Created, 1, 1), (Kind::Modified, 4, 1)]);
    }

    #[test]
    fn a_file_written_just_after_its_creation_is_one_creation() {
        let mut j = Journal::default();
        let a = vec![PathBuf::from("/d/a.md")];
        j.event(100.0, "Create(File)", a.clone());
        j.event(100.1, "Modify(Data(Any))", a.clone());
        assert_eq!(kinds(&j), [(Kind::Created, 1, 1)]);
    }

    #[test]
    fn the_two_halves_of_a_rename_are_one_entry() {
        let mut j = Journal::default();
        j.event(100.0, "Modify(Name(From))", vec![PathBuf::from("/d/old.md")]);
        j.event(100.0, "Modify(Name(To))", vec![PathBuf::from("/d/new.md")]);
        assert_eq!(kinds(&j), [(Kind::Renamed, 1, 2)]);
        assert_eq!(j.shown().next().unwrap().paths[1], PathBuf::from("/d/new.md"));
    }

    #[test]
    fn the_filter_and_the_text_choose_the_entries() {
        let mut j = Journal::default();
        j.event(100.0, "Create(File)", vec![PathBuf::from("/d/rapport.pdf")]);
        j.note(Kind::Indexing, "Indexation de /d terminée", vec![]);
        j.warn("Lecteur réseau absent", vec![PathBuf::from(r"\\nas\docs")]);
        j.event(100.0, "Error(refusé)", vec![]);
        j.filter = Filter::Problems;
        assert_eq!(j.shown().count(), 2);
        assert_eq!(j.shown().next().unwrap().text, "refusé");
        j.filter = Filter::Files;
        assert_eq!(j.shown().count(), 1);
        j.filter = Filter::All;
        j.query = "RAPPORT".into();
        assert_eq!(j.shown().count(), 1);
        j.query = "nas".into();
        assert_eq!(j.shown().next().unwrap().kind, Kind::Warning);
    }

    #[test]
    fn the_journal_keeps_the_last_entries() {
        let mut j = Journal::default();
        for n in 0..SIZE + 10 {
            j.info(format!("{n}"), vec![]);
        }
        assert_eq!(j.shown().count(), SIZE);
        assert_eq!(j.shown().next().unwrap().text, format!("{}", SIZE + 9));
    }
}
