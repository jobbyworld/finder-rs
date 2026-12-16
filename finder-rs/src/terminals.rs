//! The terminals: tabs of the dock (`Pane::Terminal(n)`), each one a program of a profile of *Réglages › Terminal*
//! (`terminal_profiles.rs`) running in a pseudo terminal. They are kept here by the number of their pane.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, FontFamily};

use finder_terminal::terminal::{self, Scheme, Terminal, TerminalOptions};

use crate::terminal_profiles::{split_args, Profile, SavedTab};

/// A terminal open in a tab
pub struct Instance {
    /// the profile it was opened with, and its name then
    pub profile: u64,
    pub name: String,
    /// the program and its arguments, as started
    pub command: String,
    pub term: Terminal,
    /// the folder it started in or was last sent to (`cd`)
    pub folder: PathBuf,
    /// it goes to the folder of the Finder at each change (action *Suivre le dossier du Finder*)
    pub follow: bool,
}

pub struct Terminals {
    pub list: BTreeMap<u64, Instance>,
    next: u64,
    font: Option<String>,
    light: Scheme,
    dark: Scheme,
    /// the family of the Nerd Font installed, if any
    pub font_family: Option<FontFamily>,
}

fn hex(text: &str) -> Option<Color32> {
    let t = text.trim_start_matches('#');
    let v = u32::from_str_radix(t, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn scheme(background: &str, foreground: &str, cursor: &str, selection: &str, palette: [&str; 16]) -> Scheme {
    let mut s = Scheme { background: hex(background), foreground: hex(foreground), cursor: hex(cursor), selection: hex(selection), ..Default::default() };
    for (i, c) in palette.iter().enumerate() {
        s.palette[i] = hex(c);
    }
    s
}

/// A terminal has the focus: the keys go to its shell, not to the shortcuts of the app
pub fn focused(ctx: &egui::Context) -> bool {
    terminal::terminal_focused(ctx)
}

/// The colors of a terminal given by a style sheet: {"background", "foreground", "cursor", "selection", "palette"}.
/// What the sheet does not give is the color of the theme of egui, like `Terminal.set_colors` of finder.py.
fn scheme_of(value: &serde_json::Value) -> Scheme {
    let color = |key: &str| value.get(key).and_then(|v| finder_shell::sheet::color(v).ok());
    let mut s = Scheme { background: color("background"), foreground: color("foreground"), cursor: color("cursor"), selection: color("selection"), ..Default::default() };
    if let Some(palette) = value.get("palette").and_then(|p| p.as_array()) {
        for (i, c) in palette.iter().take(16).enumerate() {
            s.palette[i] = finder_shell::sheet::color(c).ok();
        }
    }
    s
}

/// One Light
fn light() -> Scheme {
    scheme("#fafafa", "#383a42", "#526fff", "#e5e5e6", [
        "#383a42", "#e45649", "#50a14f", "#c18401", "#4078f2", "#a626a4", "#0184bc", "#a0a1a7",
        "#696c77", "#e45649", "#50a14f", "#c18401", "#4078f2", "#a626a4", "#0184bc", "#fafafa",
    ])
}

/// One Dark
fn dark() -> Scheme {
    scheme("#282c34", "#abb2bf", "#528bff", "#3e4451", [
        "#3f4451", "#e06c75", "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2", "#d7dae0",
        "#4f5666", "#be5046", "#98c379", "#d19a66", "#61afef", "#c678dd", "#56b6c2", "#e6e6e6",
    ])
}

/// An installed Nerd Font, its Mono variant (icons one cell wide), for the icons of the prompt
pub fn nerd_font() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut folders = vec![PathBuf::from("/Library/Fonts")];
    if let Some(home) = home {
        folders.push(home.join("Library/Fonts"));
        folders.push(home.join(".local/share/fonts"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        folders.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
    }
    for folder in folders {
        let Ok(read) = std::fs::read_dir(folder) else { continue };
        let mut found: Vec<PathBuf> = read
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                name.contains("NerdFontMono-Regular") && (name.ends_with(".ttf") || name.ends_with(".otf"))
            })
            .collect();
        found.sort();
        if let Some(first) = found.into_iter().next() {
            return Some(first);
        }
    }
    None
}

pub fn cd_command(folder: &Path) -> String {
    if cfg!(windows) {
        // PowerShell, the shell of the terminal on Windows (`cd /d` is the syntax of cmd.exe); the quotes
        // of the path are doubled and nothing in it is read as a wildcard
        format!("Set-Location -LiteralPath '{}'", folder.to_string_lossy().replace('\'', "''"))
    } else {
        // the leading space keeps it out of the history
        format!(" cd '{}'", folder.to_string_lossy().replace('\'', "'\\''"))
    }
}

impl Terminals {
    pub fn new(font_path: Option<&Path>) -> Self {
        Terminals {
            list: BTreeMap::new(),
            next: 1,
            font: font_path.map(|p| p.to_string_lossy().into_owned()),
            light: light(),
            dark: dark(),
            // the family "nerd" is always defined (the font chosen, the Nerd Font installed, else the monospace one)
            font_family: Some(FontFamily::Name("nerd".into())),
        }
    }

    /// Opens a terminal of `profile` in `folder`: its number (the one of its pane). `id` gives the number of a tab
    /// saved by the last run.
    pub fn spawn(&mut self, profile: &Profile, folder: &Path, id: Option<u64>) -> Option<u64> {
        let id = id.filter(|n| !self.list.contains_key(n)).unwrap_or(self.next);
        self.next = self.next.max(id + 1);
        let program = Some(profile.command.trim().to_owned()).filter(|c| !c.is_empty());
        let args = split_args(&profile.args);
        let command = match &program {
            Some(p) => std::iter::once(p.clone()).chain(args.iter().cloned()).collect::<Vec<_>>().join(" "),
            None => "shell de l'utilisateur".to_owned(),
        };
        let term = Terminal::new(Some(folder.to_path_buf()), program, args, Default::default(), 10_000, 13.0, self.font.clone(), self.light.clone(), self.dark.clone());
        self.list.insert(id, Instance { profile: profile.id, name: profile.name.clone(), command, term, folder: folder.to_path_buf(), follow: false });
        Some(id)
    }

    /// Stops the terminal of the tab `id` (its program gets the end of its pseudo terminal)
    pub fn close(&mut self, id: u64) {
        self.list.remove(&id);
    }

    /// Keeps only the terminals whose tab is still there
    pub fn retain(&mut self, keep: impl Fn(u64) -> bool) {
        self.list.retain(|id, _| keep(*id));
    }

    /// The colors of the terminals: the ones of the style sheet (its "app" section, key "terminal"), else One Light
    /// and One Dark
    pub fn apply_sheet(&mut self) {
        self.light = crate::sheets::terminal(false).map(|v| scheme_of(&v)).unwrap_or_else(light);
        self.dark = crate::sheets::terminal(true).map(|v| scheme_of(&v)).unwrap_or_else(dark);
        for instance in self.list.values_mut() {
            instance.term.light = self.light.clone();
            instance.term.dark = self.dark.clone();
        }
    }

    /// The terminals that follow the folder of the Finder go there
    pub fn follow(&mut self, folder: &Path) {
        for instance in self.list.values_mut().filter(|i| i.follow && i.folder != folder) {
            instance.folder = folder.to_path_buf();
            instance.term.run(&cd_command(folder));
        }
    }

    fn options(&self, opacity: f32) -> TerminalOptions {
        let mut options = TerminalOptions::new();
        options.opacity = Some(opacity);
        options.font_family = self.font_family.clone();
        options
    }

    /// The pane of the terminal `id`: the terminal alone (its commands are the actions of the "Terminal" category)
    pub fn ui(&mut self, id: u64, ui: &mut egui::Ui, opacity: f32, font_size: f32) {
        let options = self.options(opacity);
        let Some(instance) = self.list.get_mut(&id) else {
            ui.weak("Ce terminal est fermé.");
            return;
        };
        instance.term.font_size = font_size;
        if let Err(error) = terminal::show(ui, &mut instance.term, options) {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    pub fn get(&self, id: u64) -> Option<&Instance> {
        self.list.get(&id)
    }

    /// The title of its tab: the name of its profile
    pub fn title(&self, id: u64) -> String {
        self.list.get(&id).map(|i| i.name.clone()).unwrap_or_else(|| "Terminal".into())
    }

    /// `cd` to the folder shown, once
    pub fn cd_here(&mut self, id: u64, folder: &Path) {
        if let Some(instance) = self.list.get_mut(&id) {
            instance.term.run(&cd_command(folder));
            instance.folder = folder.to_path_buf();
        }
    }

    /// A new program in `folder`, the one it had when None
    pub fn restart(&mut self, id: u64, folder: Option<&Path>) {
        if let Some(instance) = self.list.get_mut(&id) {
            instance.term.restart(folder.map(Path::to_path_buf));
            if let Some(folder) = folder {
                instance.folder = folder.to_path_buf();
            }
        }
    }

    pub fn toggle_follow(&mut self, id: u64) {
        if let Some(instance) = self.list.get_mut(&id) {
            instance.follow = !instance.follow;
        }
    }

    /// Gives the keyboard to the terminal the next time it is drawn
    pub fn focus(&mut self, id: u64) {
        if let Some(instance) = self.list.get_mut(&id) {
            instance.term.focus();
        }
    }

    /// What the bottom bar says of the program: running, ended (its code), not started yet
    pub fn status(&self, id: u64) -> String {
        let Some(instance) = self.list.get(&id) else { return String::new() };
        let term = &instance.term;
        if term.running() {
            "en cours".into()
        } else if term.exited() {
            match term.exit_code() {
                Some(code) => format!("terminé (code {code}) : Entrée le relance"),
                None => "terminé : Entrée le relance".into(),
            }
        } else {
            "pas encore démarré".into()
        }
    }

    /// The tabs to open again at the next run
    pub fn saved(&self) -> Vec<SavedTab> {
        self.list.iter().map(|(id, i)| SavedTab { id: *id, profile: i.profile, folder: i.folder.clone() }).collect()
    }
}
