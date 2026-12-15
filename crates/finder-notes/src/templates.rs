//! The templates of the notes and the daily note: the templates are the `.md` files of a folder of the user, their
//! variables are those of the Templates plugin of Obsidian (`{{title}}`, `{{date}}`, `{{time}}`, `{{date:FORMAT}}`,
//! `{{time:FORMAT}}`), the formats those of Moment.js (`YYYY-MM-DD`, `dddd D MMMM YYYY`), the names of the days and of
//! the months in French. Nothing is drawn here.

use std::path::{Path, PathBuf};

use chrono::{Datelike, NaiveDateTime, Timelike};

/// The format of the name of a daily note when none is set (the one of Obsidian)
pub const DAILY_FORMAT: &str = "YYYY-MM-DD";
/// The format of `{{date}}` and of `{{time}}` without a format (those of Obsidian)
const DATE_FORMAT: &str = "YYYY-MM-DD";
const TIME_FORMAT: &str = "HH:mm";

const DAYS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
const MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
const DAYS_SHORT: [&str; 7] = ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."];
const MONTHS_SHORT: [&str; 12] = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];

/// The templates of `dir`: its `.md` files and those of its sub-folders (not the hidden ones), by name.
/// A folder that does not exist has none.
pub fn list(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                if depth < 4 {
                    walk(&path, depth + 1, out);
                }
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 0, &mut out);
    out.sort_by_key(|p| name(dir, p).to_lowercase());
    out
}

/// The name of a template shown to the user: its path from the folder of the templates, without `.md`
pub fn name(dir: &Path, template: &Path) -> String {
    let relative = template.strip_prefix(dir).unwrap_or(template).with_extension("");
    relative.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// The template named `wanted` in `dir` (its name as `name` gives it), if it exists
pub fn find(dir: &Path, wanted: &str) -> Option<PathBuf> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return None;
    }
    list(dir).into_iter().find(|p| name(dir, p) == wanted)
}

/// A date written with a format of Moment.js: `YYYY` `YY` the year, `MMMM` `MMM` `MM` `M` the month, `DD` `D` the day,
/// `dddd` `ddd` the day of the week, `HH` `H` `mm` `ss` the time, `[texte]` copied as is. Any other character is kept.
pub fn format(fmt: &str, at: NaiveDateTime) -> String {
    let chars: Vec<char> = fmt.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '[' {
            // a text between brackets is copied without its brackets
            match chars[i + 1..].iter().position(|&x| x == ']') {
                Some(end) => {
                    out.extend(&chars[i + 1..i + 1 + end]);
                    i += end + 2;
                }
                None => {
                    out.extend(&chars[i..]);
                    i = chars.len();
                }
            }
            continue;
        }
        let run = chars[i..].iter().take_while(|&&x| x == c).count();
        let day = at.weekday().num_days_from_monday() as usize;
        let month = at.month0() as usize;
        let (text, used) = match (c, run) {
            ('Y', n) if n >= 4 => (format!("{:04}", at.year()), 4),
            ('Y', n) if n >= 2 => (format!("{:02}", at.year().rem_euclid(100)), 2),
            ('M', n) if n >= 4 => (MONTHS[month].to_owned(), 4),
            ('M', 3) => (MONTHS_SHORT[month].to_owned(), 3),
            ('M', 2) => (format!("{:02}", at.month()), 2),
            ('M', 1) => (at.month().to_string(), 1),
            ('D', n) if n >= 2 => (format!("{:02}", at.day()), 2),
            ('D', 1) => (at.day().to_string(), 1),
            ('d', n) if n >= 4 => (DAYS[day].to_owned(), 4),
            ('d', 3) => (DAYS_SHORT[day].to_owned(), 3),
            ('H', n) if n >= 2 => (format!("{:02}", at.hour()), 2),
            ('H', 1) => (at.hour().to_string(), 1),
            ('m', n) if n >= 2 => (format!("{:02}", at.minute()), 2),
            ('s', n) if n >= 2 => (format!("{:02}", at.second()), 2),
            _ => (c.to_string(), 1),
        };
        out.push_str(&text);
        i += used;
    }
    out
}

/// The text of a template with its variables replaced: `{{title}}` by `title`, `{{date}}` and `{{time}}` by the date
/// and the time of `at`, `{{date:FORMAT}}` and `{{time:FORMAT}}` written with their format. Spaces inside the braces
/// and the case of the names do not count; an unknown variable is left as it is.
pub fn render(text: &str, title: &str, at: NaiveDateTime) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = after[..end].trim();
        let (key, fmt) = match inner.split_once(':') {
            Some((k, f)) => (k.trim().to_lowercase(), Some(f.trim())),
            None => (inner.to_lowercase(), None),
        };
        match key.as_str() {
            "title" => out.push_str(title),
            "date" => out.push_str(&format(fmt.unwrap_or(DATE_FORMAT), at)),
            "time" => out.push_str(&format(fmt.unwrap_or(TIME_FORMAT), at)),
            _ => out.push_str(&rest[start..start + 2 + end + 2]),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// The file of the daily note of `at` in `folder`: the name written with `fmt` (empty: `YYYY-MM-DD`), with `.md`.
/// A `/` of the format makes sub-folders (`YYYY/MM/YYYY-MM-DD`).
pub fn daily_path(folder: &Path, fmt: &str, at: NaiveDateTime) -> PathBuf {
    let fmt = if fmt.trim().is_empty() { DAILY_FORMAT } else { fmt.trim() };
    let written = format(fmt, at);
    let mut path = folder.to_path_buf();
    for part in written.split(['/', '\\']).filter(|p| !p.is_empty() && *p != "." && *p != "..") {
        path.push(sanitize(part));
    }
    let name = path.file_name().map(|n| format!("{}.md", n.to_string_lossy())).unwrap_or_else(|| "note.md".to_owned());
    path.set_file_name(name);
    path
}

/// A name that every system accepts: the characters forbidden by Windows become `-`
pub fn sanitize(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { '-' } else { c }).collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    if trimmed.is_empty() { "note".to_owned() } else { trimmed.to_owned() }
}

/// The text of a new daily note when no template is chosen: the date as its title
pub fn default_daily(at: NaiveDateTime) -> String {
    let title = format("dddd D MMMM YYYY", at);
    let mut chars = title.chars();
    let title = chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default();
    format!("# {title}\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap().and_hms_opt(9, 7, 3).unwrap()
    }

    #[test]
    fn formats_like_moment_in_french() {
        assert_eq!(format("YYYY-MM-DD", at()), "2026-12-05");
        assert_eq!(format("dddd D MMMM YYYY", at()), "samedi 5 décembre 2026");
        assert_eq!(format("ddd D MMM YY", at()), "sam. 5 déc. 26");
        assert_eq!(format("HH:mm:ss", at()), "09:07:03");
        assert_eq!(format("[Semaine du] DD/MM", at()), "Semaine du 05/12");
        assert_eq!(format("YYYY/MM/YYYY-MM-DD", at()), "2026/12/2026-12-05");
    }

    #[test]
    fn renders_the_variables_of_obsidian() {
        let text = "# {{title}}\nLe {{date}} à {{ time }}, {{date:dddd}} — {{inconnu}} {{Date:YYYY}}";
        assert_eq!(render(text, "Réunion", at()), "# Réunion\nLe 2026-12-05 à 09:07, samedi — {{inconnu}} 2026");
        assert_eq!(render("ouvert {{title", "x", at()), "ouvert {{title");
    }

    #[test]
    fn the_daily_path_can_have_sub_folders() {
        let root = Path::new("/notes");
        assert_eq!(daily_path(root, "", at()), root.join("2026-12-05.md"));
        assert_eq!(daily_path(root, "YYYY/MM/YYYY-MM-DD", at()), root.join("2026").join("12").join("2026-12-05.md"));
        assert_eq!(daily_path(root, "../DD:MM", at()), root.join("05-12.md"));
    }

    #[test]
    fn lists_the_templates_by_name() {
        let dir = std::env::temp_dir().join(format!("finder-templates-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Travail")).unwrap();
        std::fs::write(dir.join("Journal.md"), "").unwrap();
        std::fs::write(dir.join("Travail").join("Réunion.md"), "").unwrap();
        std::fs::write(dir.join("image.png"), "").unwrap();
        std::fs::create_dir_all(dir.join(".cache")).unwrap();
        std::fs::write(dir.join(".cache").join("x.md"), "").unwrap();
        let names: Vec<String> = list(&dir).iter().map(|p| name(&dir, p)).collect();
        assert_eq!(names, ["Journal", "Travail/Réunion"]);
        assert_eq!(find(&dir, "Travail/Réunion"), Some(dir.join("Travail").join("Réunion.md")));
        assert_eq!(find(&dir, ""), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
