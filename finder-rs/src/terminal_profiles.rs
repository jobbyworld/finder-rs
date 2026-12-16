//! The terminals the user can open (*Réglages › Terminal*): a name, a command and its arguments, whether it starts in
//! the folder shown, and where its tab goes in the dock. Data only (no egui, no `alacritty_terminal`): the profiles are
//! saved with the state of the window in every build, and opened by `terminals.rs` when the feature `terminal` is on.

// without the feature `terminal` the profiles are only kept with the state: nothing splits their arguments nor edits them
#![cfg_attr(not(feature = "terminal"), allow(dead_code))]

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Where the tab of a terminal opens when nothing else says it (the + of a bar of tabs puts it in that bar)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    /// the drawer below the folders
    #[default]
    Drawer,
    /// a tab beside the folders, in their bar
    Central,
    /// tabs at the right of the folders, with the tools
    Right,
}

impl Place {
    pub const ALL: [Place; 3] = [Place::Drawer, Place::Central, Place::Right];

    pub fn label(self) -> &'static str {
        match self {
            Place::Drawer => "Tiroir du bas",
            Place::Central => "Vue centrale",
            Place::Right => "À droite",
        }
    }
}

/// A terminal the user can open
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// stable: the tabs saved name their profile by it
    pub id: u64,
    pub name: String,
    /// the program; empty: the shell of the user
    pub command: String,
    /// its arguments, split as a shell would (spaces, quotes ' and ")
    pub args: String,
    /// starts in the folder shown, else in the home folder
    pub here: bool,
    pub place: Place,
}

impl Default for Profile {
    fn default() -> Self {
        Profile { id: 0, name: "Terminal".into(), command: String::new(), args: String::new(), here: true, place: Place::Drawer }
    }
}

/// The id of the profile of the shell, and of the Python prompt, in the profiles made at first (the panes `Shell` and
/// `Python` of the layouts saved before the profiles become tabs of them)
pub const SHELL_ID: u64 = 1;
pub const PYTHON_ID: u64 = 2;

/// The profiles at first: the shell of the user, and the newest Python found with the feature `python`
pub fn defaults() -> Vec<Profile> {
    let mut list = vec![Profile { id: SHELL_ID, name: "Shell".into(), ..Default::default() }];
    if cfg!(feature = "python") {
        list.push(Profile { id: PYTHON_ID, name: "Python".into(), command: newest_python(), args: "-q".into(), ..Default::default() });
    }
    list
}

/// A new id for a profile added to `list`
pub fn next_id(list: &[Profile]) -> u64 {
    list.iter().map(|p| p.id).max().unwrap_or(0) + 1
}

/// The arguments of a profile as a shell splits them: by spaces, a quoted part (' or ") is one word, `\` escapes the
/// next character outside single quotes
pub fn split_args(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('\''), c) => word.push(c),
            (_, '\\') => {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
                started = true;
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                started = false;
            }
            (None, c) => word.push(c),
        }
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

/// The newest Python found (since 3.13 its prompt has colors, since 3.14 it colors the code), else its plain name
pub fn newest_python() -> String {
    let extra = ["/opt/homebrew/bin", "/usr/local/bin", "/Library/Frameworks/Python.framework/Versions/Current/bin", "/usr/bin"];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).chain(extra.iter().map(PathBuf::from)).collect();
    let exe = if cfg!(windows) { ".exe" } else { "" };
    for minor in (8..=20).rev() {
        for dir in &dirs {
            let candidate = dir.join(format!("python3.{minor}{exe}"));
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
        }
    }
    if cfg!(windows) { "python".to_owned() } else { "python3".to_owned() }
}

/// A terminal tab kept from one run to the next: its number (the one of its pane), its profile and its folder
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub id: u64,
    pub profile: u64,
    pub folder: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arguments_are_split_as_a_shell_does() {
        assert_eq!(split_args(""), Vec::<String>::new());
        assert_eq!(split_args("  -q  -X dev "), vec!["-q", "-X", "dev"]);
        assert_eq!(split_args("-c 'print(1 + 1)'"), vec!["-c", "print(1 + 1)"]);
        assert_eq!(split_args(r#"--name "a b" c\ d"#), vec!["--name", "a b", "c d"]);
        assert_eq!(split_args("''"), vec![""]);
    }

    #[test]
    fn a_new_profile_takes_a_new_id() {
        let list = defaults();
        assert!(list.iter().all(|p| p.id != next_id(&list)));
        assert_eq!(next_id(&[]), 1);
    }
}
