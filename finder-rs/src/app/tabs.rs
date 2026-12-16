//! Methods of `FinderApp`: tabs (the state is in `mod.rs`).

use super::*;

impl FinderApp {
    /// The state of a new tab on a folder
    pub(crate) fn new_tab_state(&self, folder: PathBuf) -> TabState {
        TabState {
            views: Views::new(&self.core, &folder, self.show_hidden),
            history: History::new(folder),
            view: self.view,
            sort_key: self.sort_key.clone(),
            ascending: self.ascending,
            search: String::new(),
            items: Vec::new(),
            open_folders: Default::default(),
            selected: HashSet::new(),
            tag_filter: None,
            viewer: None,
        }
    }

    /// Asks for a folder in a new tab, next to the one shown: it opens at the start of the next frame
    pub fn open_in_new_tab(&mut self, folder: PathBuf) {
        self.new_tab = Some(folder);
    }

    /// What a new tab or window opens: the item selected when it can be shown (a folder, or a file the
    /// viewer reads: markdown, PDF, image, text), else the folder that holds it; nothing selected, the item
    /// shown now (the file of the viewer, else the folder)
    pub fn new_target(&self) -> PathBuf {
        match self.selected_paths().into_iter().next() {
            Some(path) if path.is_dir() => path,
            Some(path) if viewer::can_view(&path) => path,
            Some(path) => path.parent().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf()),
            None => self.viewer_path().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf()),
        }
    }

    pub(crate) fn make_new_tab(&mut self, target: PathBuf) {
        let id = self.park_new_tab(target);
        let after = self.current_tab;
        if let Some(tree) = self.dock.as_mut() {
            dock::add_central(tree, id, after);
        }
        self.show_dock = true;
    }

    /// The state of a new tab on `target` (a folder, or a file shown in the viewer of the tab), parked: its number
    pub(crate) fn park_new_tab(&mut self, target: PathBuf) -> u64 {
        // a file opens in the viewer of the new tab, in the folder that holds it
        let (folder, file) = if target.is_file() {
            (target.parent().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf()), Some(target))
        } else {
            (target, None)
        };
        let id = self.next_tab;
        self.next_tab += 1;
        let mut state = self.new_tab_state(folder);
        if let Some(file) = file {
            state.viewer = Viewer::open(&file, &self.core);
        }
        self.parked_tabs.insert(id, state);
        id
    }

    /// Puts the state of the tab `id` in the fields of the app, the state that was there is parked
    pub fn swap_tab(&mut self, id: u64) {
        if id == self.current_tab {
            return;
        }
        let Some(mut state) = self.parked_tabs.remove(&id) else { return };
        std::mem::swap(&mut self.history, &mut state.history);
        std::mem::swap(&mut self.view, &mut state.view);
        std::mem::swap(&mut self.sort_key, &mut state.sort_key);
        std::mem::swap(&mut self.ascending, &mut state.ascending);
        std::mem::swap(&mut self.search, &mut state.search);
        std::mem::swap(&mut self.items, &mut state.items);
        std::mem::swap(&mut self.views, &mut state.views);
        std::mem::swap(&mut self.open_folders, &mut state.open_folders);
        std::mem::swap(&mut self.selected, &mut state.selected);
        std::mem::swap(&mut self.tag_filter, &mut state.tag_filter);
        std::mem::swap(&mut self.viewer, &mut state.viewer);
        // the state of a tab closed (the last one was) is dropped, not parked
        if self.orphan_tab.take().is_none() {
            self.parked_tabs.insert(self.current_tab, state);
        }
        self.current_tab = id;
    }

    /// A tab is closed: its state is dropped (the one shown is replaced by another tab first). The last one keeps its
    /// state in the fields of the app, shown by no tab, until a new tab takes their place.
    pub fn close_tab(&mut self, id: u64) {
        if id == self.current_tab {
            match self.parked_tabs.keys().min() {
                Some(&other) => self.swap_tab(other),
                None => {
                    self.orphan_tab = Some((self.folder().to_path_buf(), self.viewer_path().map(Path::to_path_buf)));
                    return;
                }
            }
        }
        self.parked_tabs.remove(&id);
    }

    /// Every tab of folder is closed and the state left in the app moved (a click in the sidebar went somewhere): a tab
    /// shows it again, with the other folders, in front
    pub(crate) fn adopt_orphan_tab(&mut self, tree: &mut egui_tiles::Tree<Pane>) {
        let Some((folder, file)) = &self.orphan_tab else { return };
        if folder.as_path() == self.folder() && file.as_deref() == self.viewer_path() {
            return;
        }
        self.orphan_tab = None;
        let id = self.current_tab;
        self.focus_tile = Some(dock::place(tree, Pane::Central(id), dock::Spot::Central));
        self.focus_tab(id);
    }

    /// The tab `n` has the focus (a click on its tab or in its content)
    pub fn focus_tab(&mut self, n: u64) {
        if self.focus_tab != Some(n) {
            self.focus_tab = Some(n);
            self.active_tab = n;
        }
    }

    /// The number of the active tab
    pub fn active_tab_number(&self) -> u64 {
        self.active_tab
    }

    /// The state of the window is the one of the active tab again (a central pane put its own in the fields of the app)
    pub fn restore_active_tab(&mut self) {
        self.swap_tab(self.active_tab);
    }

    /// What the tab `n` does with the keyboard focus while its content is drawn by `draw`: the widget that had it is given
    /// back when the tab comes back (a tab hidden draws nothing, so egui forgets its focus), and what takes it is kept
    pub fn with_tab_focus(&mut self, ctx: &egui::Context, n: u64, rect: egui::Rect, draw: impl FnOnce(&mut Self)) {
        let was_drawn = self.tabs_drawn.0.contains(&n);
        self.tabs_drawn.1.insert(n);
        let before = ctx.memory(|m| m.focused());
        if !was_drawn && self.focus_tab == Some(n) && before.is_none() {
            if let Some(id) = self.tab_focus.get(&n).copied() {
                ctx.memory_mut(|m| m.request_focus(id));
            }
        }
        let before = ctx.memory(|m| m.focused());
        draw(self);
        // a press inside the pane makes it the tab that has the focus, even on an empty place
        let pressed = ctx.input(|i| i.pointer.any_pressed()) && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| rect.contains(p));
        if pressed {
            self.focus_tab(n);
            ctx.request_repaint();
        }
        let after = ctx.memory(|m| m.focused());
        if after.is_some() && after != before {
            self.tab_focus.insert(n, after.unwrap());
            self.focus_tab(n);
        }
    }

    /// The frame starts: the tabs drawn in the last one are known
    pub fn begin_tabs_frame(&mut self) {
        self.tabs_drawn.0 = std::mem::take(&mut self.tabs_drawn.1);
    }

    /// The tab shows a file (in the viewer) and not its folder
    pub fn tab_has_file(&self, id: u64) -> bool {
        if id == self.current_tab {
            self.viewer.is_some()
        } else {
            self.parked_tabs.get(&id).is_some_and(|t| t.viewer.is_some())
        }
    }

    /// The title of a tab: its folder, or its file
    pub fn tab_title(&self, id: u64) -> String {
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Finder".into());
        if id == self.current_tab {
            return self.viewer_path().map(name).unwrap_or_else(|| name(self.folder()));
        }
        match self.parked_tabs.get(&id) {
            Some(t) => t.viewer.as_ref().map(|v| name(&v.path)).unwrap_or_else(|| name(t.history.current())),
            None => String::new(),
        }
    }
}
