//! Methods of `FinderApp`: docks (the state is in `mod.rs`).

use super::*;

impl FinderApp {
    #[allow(dead_code)]
    pub fn dock_tree(&mut self) -> &mut Option<egui_tiles::Tree<Pane>> {
        &mut self.dock
    }

    /// Opens the pane of the help (or brings it to the front) at a page (`""`: the one shown) and a chapter
    pub fn show_help(&mut self, page: &str, chapter: Option<&str>) {
        if !page.is_empty() || chapter.is_some() {
            self.help.open(page, chapter);
        }
        self.pending_pane = Some(Pane::Help);
    }

    pub fn toggle_sidebar(&mut self) {
        self.show_sidebar = !self.show_sidebar;
    }

    /// Terminal actions: the shell follows the folder shown (toggle)
    #[cfg(feature = "terminal")]
    pub fn toggle_follow_terminal(&mut self) {
        self.terminals.follow = !self.terminals.follow;
    }

    /// Terminal actions: `cd` to the folder shown
    #[cfg(feature = "terminal")]
    pub fn terminal_cd_here(&mut self) {
        let folder = self.folder().to_path_buf();
        self.terminals.cd_here(&folder);
    }

    #[cfg(feature = "terminal")]
    pub fn restart_shell(&mut self) {
        let folder = self.folder().to_path_buf();
        self.terminals.restart_shell(&folder);
    }

    #[cfg(feature = "python")]
    pub fn restart_python(&mut self) {
        self.terminals.python.restart(None);
    }

    #[cfg(feature = "terminal")]
    pub fn toggle_terminal(&mut self) {
        if let Some(tree) = self.dock.as_mut() {
            dock::toggle(tree, Pane::Shell);
        }
    }

    pub fn toggle_dock(&mut self) {
        self.show_dock = !self.show_dock;
    }

    pub fn terminals_shown(&self) -> bool {
        // a terminal has its tab in the dock
        cfg!(feature = "terminal") && self.dock.as_ref().is_some_and(|tree| dock::has(tree, Pane::Shell) || dock::has(tree, Pane::Python))
    }

    /// A terminal pane of the dock
    pub fn terminal_pane(&mut self, ui: &mut egui::Ui, shell: bool) {
        let opacity = self.terminal_opacity;
        self.terminals.shell.font_size = self.terminal_font_size;
        self.terminals.python.font_size = self.terminal_font_size;
        if shell {
            self.terminals.shell_ui(ui, opacity);
        } else {
            self.terminals.python_ui(ui, opacity);
        }
    }
}
