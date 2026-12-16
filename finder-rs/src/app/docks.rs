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

    pub fn toggle_dock(&mut self) {
        self.show_dock = !self.show_dock;
    }
}
