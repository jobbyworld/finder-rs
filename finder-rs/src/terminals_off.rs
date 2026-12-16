//! The build without the feature `terminal`: no terminal, no `alacritty_terminal`. The same names as `terminals.rs`,
//! doing nothing (no terminal is ever opened), so that the app does not change; the actions and the settings of the
//! terminals are left out where they are declared (`#[cfg(feature = "terminal")]`).

use std::path::{Path, PathBuf};

use eframe::egui;

use crate::terminal_profiles::{Profile, SavedTab};

/// What the app reads of a terminal open
pub struct Instance {
    pub name: String,
    pub command: String,
    pub folder: PathBuf,
    pub follow: bool,
}

#[derive(Default)]
pub struct Terminals {
    pub list: std::collections::BTreeMap<u64, Instance>,
}

/// No Nerd Font is looked for: its icons are the ones of the prompt of a terminal
pub fn nerd_font() -> Option<PathBuf> {
    None
}

/// No terminal has the focus
pub fn focused(_ctx: &egui::Context) -> bool {
    false
}

impl Terminals {
    pub fn new(_font_path: Option<&Path>) -> Self {
        Terminals::default()
    }

    pub fn spawn(&mut self, _profile: &Profile, _folder: &Path, _id: Option<u64>) -> Option<u64> {
        None
    }

    pub fn close(&mut self, _id: u64) {}

    pub fn retain(&mut self, _keep: impl Fn(u64) -> bool) {}

    pub fn apply_sheet(&mut self) {}

    pub fn follow(&mut self, _folder: &Path) {}

    pub fn ui(&mut self, _id: u64, _ui: &mut egui::Ui, _opacity: f32, _font_size: f32) {}

    pub fn get(&self, id: u64) -> Option<&Instance> {
        self.list.get(&id)
    }

    pub fn title(&self, _id: u64) -> String {
        "Terminal".into()
    }

    pub fn focus(&mut self, _id: u64) {}

    pub fn status(&self, _id: u64) -> String {
        String::new()
    }

    pub fn saved(&self) -> Vec<SavedTab> {
        Vec::new()
    }
}
