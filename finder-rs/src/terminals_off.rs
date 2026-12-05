//! The build without the feature `terminal`: no shell, no Python prompt, no `alacritty_terminal`. The same names
//! as `terminals.rs`, doing nothing, so that the app does not change; the panes, the actions and the settings of
//! the terminals are left out where they are declared (`#[cfg(feature = "terminal")]`).

use std::path::{Path, PathBuf};

use eframe::egui;

/// What the app reads of a terminal
pub struct Idle {
    pub font_size: f32,
}

pub struct Terminals {
    pub shell: Idle,
    pub python: Idle,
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
    pub fn new(_start: &Path, _font_path: Option<&Path>) -> Self {
        Terminals { shell: Idle { font_size: 13.0 }, python: Idle { font_size: 13.0 } }
    }

    pub fn apply_sheet(&mut self) {}

    pub fn follow(&mut self, _folder: &Path) {}

    pub fn shell_ui(&mut self, _ui: &mut egui::Ui, _opacity: f32) {}

    pub fn python_ui(&mut self, _ui: &mut egui::Ui, _opacity: f32) {}
}
