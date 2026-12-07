//! The kinds of items (folders, pictures, PDF files, documents…) and the groups of the icon view: the filter by
//! kind, and the grouping by kind or by date of change. No drawing here.

use std::time::SystemTime;

use crate::watcher::Entry;

/// What an item is, from its extension
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Folder,
    Image,
    Pdf,
    Document,
    Audio,
    Video,
    Archive,
    Code,
    Other,
}

/// The kinds in the order of the groups and of the menu, with their names
pub const KINDS: [(Kind, &str, &str); 9] = [
    (Kind::Folder, "folder", "Dossiers"),
    (Kind::Image, "image", "Images"),
    (Kind::Pdf, "pdf", "PDF"),
    (Kind::Document, "document", "Documents"),
    (Kind::Audio, "audio", "Audio"),
    (Kind::Video, "video", "Vidéos"),
    (Kind::Archive, "archive", "Archives"),
    (Kind::Code, "code", "Code"),
    (Kind::Other, "other", "Autres"),
];

impl Kind {
    pub fn label(self) -> &'static str {
        KINDS.iter().find(|k| k.0 == self).map_or("", |k| k.2)
    }

    /// The name that is saved
    pub fn key(self) -> &'static str {
        KINDS.iter().find(|k| k.0 == self).map_or("", |k| k.1)
    }

    pub fn from_key(key: &str) -> Option<Kind> {
        KINDS.iter().find(|k| k.1 == key).map(|k| k.0)
    }

    fn rank(self) -> u8 {
        KINDS.iter().position(|k| k.0 == self).unwrap_or(KINDS.len()) as u8
    }
}

/// The kind of an item
pub fn kind_of(e: &Entry) -> Kind {
    if e.is_dir {
        return Kind::Folder;
    }
    let ext = e.path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "heic" | "tif" | "tiff" | "ico" | "icns" | "avif" | "psd" => Kind::Image,
        "pdf" => Kind::Pdf,
        "md" | "markdown" | "txt" | "rtf" | "doc" | "docx" | "odt" | "pages" | "ppt" | "pptx" | "key" | "odp" | "xls" | "xlsx" | "ods" | "numbers" | "csv" | "tsv" | "vues" | "epub" => Kind::Document,
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "aiff" | "opus" => Kind::Audio,
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "wmv" => Kind::Video,
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "dmg" | "iso" => Kind::Archive,
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "html" | "css" | "json" | "toml" | "yml" | "yaml" | "c" | "h" | "cpp" | "hpp" | "go" | "java" | "kt" | "swift" | "sh" | "rb" | "php" | "sql" | "lua" => Kind::Code,
        _ => Kind::Other,
    }
}

/// How the icon view groups its items
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupBy {
    #[default]
    None,
    Kind,
    Modified,
}

impl GroupBy {
    pub fn key(self) -> &'static str {
        match self {
            GroupBy::None => "none",
            GroupBy::Kind => "kind",
            GroupBy::Modified => "modified",
        }
    }

    pub fn from_key(key: &str) -> GroupBy {
        match key {
            "kind" => GroupBy::Kind,
            "modified" => GroupBy::Modified,
            _ => GroupBy::None,
        }
    }
}

/// The group of an item: its place among the groups and its title
pub fn group_of(e: &Entry, by: GroupBy, today: chrono::NaiveDate) -> (u8, &'static str) {
    match by {
        GroupBy::None => (0, ""),
        GroupBy::Kind => {
            let k = kind_of(e);
            (k.rank(), k.label())
        }
        GroupBy::Modified => {
            let Some(modified) = e.modified else { return (5, "Sans date") };
            let day = chrono::DateTime::<chrono::Local>::from(modified).date_naive();
            match today.signed_duration_since(day).num_days() {
                d if d <= 0 => (0, "Aujourd’hui"),
                1 => (1, "Hier"),
                2..=7 => (2, "7 derniers jours"),
                8..=30 => (3, "30 derniers jours"),
                _ => (4, "Plus ancien"),
            }
        }
    }
}

/// The items of the `kinds` only (all of them when none is given), then ordered by group, each group in the order it had
pub fn filter_and_group(entries: Vec<Entry>, kinds: &[Kind], by: GroupBy, now: SystemTime) -> Vec<Entry> {
    let mut entries: Vec<Entry> = if kinds.is_empty() { entries } else { entries.into_iter().filter(|e| kinds.contains(&kind_of(e))).collect() };
    if by != GroupBy::None {
        let today = chrono::DateTime::<chrono::Local>::from(now).date_naive();
        entries.sort_by_key(|e| group_of(e, by, today).0);
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    fn entry(name: &str, is_dir: bool, age_days: Option<u64>, now: SystemTime) -> Entry {
        Entry { path: PathBuf::from(name), name: name.into(), is_dir, size: 0, modified: age_days.map(|d| now - Duration::from_secs(d * 86_400 + 60)), hidden: false }
    }

    #[test]
    fn the_kind_comes_from_the_extension_and_folders_come_first() {
        let now = SystemTime::now();
        assert_eq!(kind_of(&entry("a.PNG", false, None, now)), Kind::Image);
        assert_eq!(kind_of(&entry("a.pdf", false, None, now)), Kind::Pdf);
        assert_eq!(kind_of(&entry("a.xyz", false, None, now)), Kind::Other);
        assert_eq!(kind_of(&entry("a.png", true, None, now)), Kind::Folder);
        assert_eq!(Kind::from_key(Kind::Video.key()), Some(Kind::Video));
    }

    #[test]
    fn a_filter_keeps_one_kind_and_a_group_keeps_the_order_inside() {
        let now = SystemTime::now();
        let list = vec![entry("b.png", false, None, now), entry("d", true, None, now), entry("a.png", false, None, now), entry("c.pdf", false, None, now)];
        let only: Vec<_> = filter_and_group(list.clone(), &[Kind::Image], GroupBy::None, now).into_iter().map(|e| e.name).collect();
        assert_eq!(only, ["b.png", "a.png"]);
        let two: Vec<_> = filter_and_group(list.clone(), &[Kind::Image, Kind::Pdf], GroupBy::None, now).into_iter().map(|e| e.name).collect();
        assert_eq!(two, ["b.png", "a.png", "c.pdf"]);
        let grouped: Vec<_> = filter_and_group(list, &[], GroupBy::Kind, now).into_iter().map(|e| e.name).collect();
        assert_eq!(grouped, ["d", "b.png", "a.png", "c.pdf"]);
    }

    #[test]
    fn the_date_groups_go_from_today_to_older() {
        let now = SystemTime::now();
        let today = chrono::DateTime::<chrono::Local>::from(now).date_naive();
        let label = |age| group_of(&entry("f", false, age, now), GroupBy::Modified, today).1;
        assert_eq!(label(Some(0)), "Aujourd’hui");
        assert_eq!(label(Some(1)), "Hier");
        assert_eq!(label(Some(5)), "7 derniers jours");
        assert_eq!(label(Some(20)), "30 derniers jours");
        assert_eq!(label(Some(200)), "Plus ancien");
        assert_eq!(label(None), "Sans date");
    }
}
