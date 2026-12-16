//! Methods of `FinderApp`: file ops (the state is in `mod.rs`).

use super::*;

impl FinderApp {
    /// The items the views show: made from their paths, kept while they and the listings stay the
    /// same. What was asked to select (a new folder, a pasted file) is selected once it is shown
    pub fn set_items(&mut self, ctx: &egui::Context, shown: Vec<PathBuf>) {
        let core = self.core.clone();
        let Some(items) = self.views.items(ctx, &core, shown) else { return };
        self.items = items;
        if !self.select_after.is_empty() {
            let wanted: HashSet<PathBuf> = self.select_after.iter().cloned().collect();
            let found: Vec<PathBuf> = self.items.iter().filter(|e| wanted.contains(&e.path)).map(|e| e.path.clone()).collect();
            if let Some(first) = found.first().cloned() {
                self.select_after.clear();
                self.selected = found.into_iter().collect();
                self.views.scroll_to(&first);
            }
        }
    }

    /// The items selected in the `.vues` shown in the viewer, the ones that still exist (empty when another file is shown)
    pub fn vues_selection(&self) -> Vec<PathBuf> {
        self.viewer.as_ref().map(|v| v.vues_selection()).unwrap_or_default().into_iter().filter(|p| p.exists()).collect()
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.items.iter().filter(|e| self.selected.contains(&e.path)).map(|e| e.path.clone()).collect()
    }

    pub fn select_all(&mut self) {
        self.selected = self.items.iter().map(|e| e.path.clone()).collect();
    }

    pub fn new_folder(&mut self) {
        let path = actions::unique_folder(self.folder());
        match std::fs::create_dir(&path) {
            Ok(()) => {
                self.select_after = vec![path.clone()];
                self.start_rename(path);
            }
            Err(e) => self.notice = Some(format!("Impossible de créer le dossier: {e}")),
        }
    }

    /// A new empty markdown note in the current folder (never over a file), selected, its renaming starts
    pub fn new_note(&mut self) {
        let folder = self.folder().to_path_buf();
        // `create_new` never writes over a file made since the name was chosen: the next name is tried
        for _ in 0..1000 {
            let path = actions::unique_note(&folder);
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => {
                    self.select_after = vec![path.clone()];
                    self.start_rename(path);
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    self.notice = Some(format!("Impossible de créer la note: {e}"));
                    return;
                }
            }
        }
    }

    /// Makes `folder` an Obsidian vault: an empty `.obsidian` folder, the only thing the notes and the bases look for
    /// (links, embeds and bases then see the whole tree instead of the files of the folder only)
    pub fn make_vault(&mut self, folder: &Path) {
        if let Err(e) = std::fs::create_dir(folder.join(".obsidian")) {
            self.notice = Some(format!("Impossible de créer le coffre: {e}"));
            return;
        }
        // an index of this folder made before was not a vault (its direct files only): walk it again now
        crate::notelinks::refresh(&folder.join("x"), &self.core);
    }

    /// A new `.vues` in `folder` (Vues.vues, Vues 2.vues... never over a file), opened in the viewer
    pub fn make_vues(&mut self, folder: &Path) {
        for n in 1..1000 {
            let name = if n == 1 { "Vues.vues".to_owned() } else { format!("Vues {n}.vues") };
            let file = folder.join(name);
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&file).and_then(|mut f| std::io::Write::write_all(&mut f, NEW_VUES.as_bytes())) {
                Ok(()) => {
                    self.follow(&file);
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    self.notice = Some(format!("Impossible de créer la vue: {e}"));
                    return;
                }
            }
        }
    }

    /// *Enregistrer comme vue…*: the list or the tree as it is shown (columns, sort, groups, filters, colors) written
    /// as a `.vues` of the current folder, then its renaming starts
    pub fn save_view_as_vues(&mut self) {
        let mode = self.view;
        let folder = self.folder().to_path_buf();
        let defs = self.meta_defs();
        let library = self.library();
        let field = |key: &str| -> Option<String> {
            match key {
                "Étiquettes" => Some("file.tags".to_owned()),
                "Dernière ouverture" => Some("file.lastOpened".to_owned()),
                _ => defs.iter().find(|d| crate::metaui::column_key(d) == key).map(|d| format!("meta.{}", d.name)),
            }
        };
        // a tag is shown by its name and named in a `.vues` by its path from the top of the tree
        let value = |field: &str, value: &str| -> String {
            if field != "file.tags" {
                return value.to_owned();
            }
            let wanted = value.trim().to_lowercase();
            library.paths.iter().find(|p| p.rsplit('/').next().is_some_and(|leaf| leaf.to_lowercase() == wanted)).cloned().unwrap_or_else(|| value.trim().to_owned())
        };
        let name = if mode == ViewMode::Tree { "Arbre" } else { "Liste" };
        let written = self.views.with_columns(mode, |state| {
            let mut columns: Vec<String> = state.catalog.iter().map(|(k, _)| k.clone()).collect();
            if !columns.iter().any(|k| k == "name") {
                columns.insert(0, "name".to_owned());
            }
            finder_notes::vues_from_bar::vues_from_bar(&finder_notes::vues_from_bar::BarView {
                state,
                name,
                columns: &columns,
                recursive: mode == ViewMode::Tree,
                field: &field,
                value: &value,
                defs: &defs,
            })
        });
        let Some(written) = written else {
            self.notice = Some("Enregistrer comme vue : seules la liste et l'arbre ont une barre de vue".to_owned());
            return;
        };
        // Vue liste.vues, Vue liste 2.vues... never over a file
        let stem = format!("Vue {}", name.to_lowercase());
        for n in 1..1000 {
            let file = folder.join(if n == 1 { format!("{stem}.vues") } else { format!("{stem} {n}.vues") });
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&file).and_then(|mut f| std::io::Write::write_all(&mut f, written.text.as_bytes())) {
                Ok(()) => {
                    if !written.left_out.is_empty() {
                        self.notice = Some(format!("Vue enregistrée sans : {}", written.left_out.join(" ; ")));
                    }
                    self.select_after = vec![file.clone()];
                    self.start_rename(file);
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    self.notice = Some(format!("Impossible d'enregistrer la vue: {e}"));
                    return;
                }
            }
        }
    }

    /// A new folder in the current folder holding the selected items, then its renaming starts
    pub fn group_selection(&mut self) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let folder = actions::unique_named(self.folder(), "dossier avec éléments");
        if let Err(e) = std::fs::create_dir(&folder) {
            self.notice = Some(format!("Impossible de créer le dossier: {e}"));
            return;
        }
        let mut failed = Vec::new();
        for path in &paths {
            let Some(name) = path.file_name() else { continue };
            match std::fs::rename(path, folder.join(name)) {
                Ok(()) => self.paths_moved(&[(path.clone(), folder.join(name))]),
                Err(e) => failed.push(format!("{}: {e}", name.to_string_lossy())),
            }
        }
        if !failed.is_empty() {
            self.notice = Some(format!("Déplacement impossible: {}", failed.join(", ")));
        }
        self.select_after = vec![folder.clone()];
        self.start_rename(folder);
    }

    /// Items the app moved or renamed: their tags, properties and index rows follow them
    pub(crate) fn paths_moved(&mut self, moved: &[(PathBuf, PathBuf)]) {
        let Some(store) = self.tags.as_mut() else { return };
        for (from, to) in moved {
            store.path_moved(from, to);
        }
    }

    /// The check of the base: the tags and values of the paths that no longer exist follow their file when the index
    /// knows where it went; the others are offered to be forgotten
    pub fn check_base(&mut self) {
        let Some(store) = self.tags.as_mut() else { return };
        let found = store.check_paths();
        self.notice = Some(match (found.moved.len(), found.gone.len()) {
            (0, 0) => "Base vérifiée : rien à corriger.".to_owned(),
            (moved, gone) => format!("Base vérifiée : {moved} élément(s) retrouvé(s) ailleurs, {gone} disparu(s)."),
        });
        if !found.gone.is_empty() {
            self.confirm_forget = Some(found.gone);
        }
    }

    pub fn start_rename(&mut self, path: PathBuf) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.rename = Some((path, name));
    }

    pub fn ask_delete(&mut self) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        // the trash keeps the files: no question
        self.delete(paths);
    }

    /// Shift+Delete: asks, then removes for good (no trash)
    pub fn ask_delete_for_good(&mut self) {
        let paths = self.selected_paths();
        if !paths.is_empty() {
            self.confirm_delete = Some(paths);
        }
    }

    /// The item that gets the selection once `paths` are gone: the one after the last of them in the list, else
    /// the one before the first
    pub(crate) fn select_next_after(&mut self, paths: &[PathBuf]) {
        let shown: Vec<PathBuf> = self.items.iter().map(|e| e.path.clone()).collect();
        let next = crate::model::next_after(&shown, paths);
        self.selected.clear();
        if let Some(next) = next {
            self.selected.insert(next);
        }
    }

    pub(crate) fn delete_for_good(&mut self, paths: Vec<PathBuf>) {
        self.select_next_after(&paths);
        for path in paths {
            let removed = match std::fs::symlink_metadata(&path) {
                Ok(m) if m.is_dir() => std::fs::remove_dir_all(&path),
                Ok(_) => std::fs::remove_file(&path),
                Err(e) => Err(e),
            };
            if let Err(e) = removed {
                self.notice = Some(format!("{}: {e}", path.display()));
            }
        }
    }

    pub(crate) fn delete(&mut self, paths: Vec<PathBuf>) {
        self.select_next_after(&paths);
        for path in paths {
            if let Err(e) = actions::trash(&path) {
                self.notice = Some(format!("{}: {e}", path.display()));
            }
        }
    }

    /// Copy or cut of the selection: in the clipboard of the system (the files can be pasted in the
    /// Finder or the Explorer), and kept here too, for the systems that have none for files
    pub fn copy_files(&mut self, cut: bool) {
        let paths = self.selected_paths();
        finder_widgets::clipboard::write_files(&paths, cut);
        self.clipboard = Some((paths, cut));
    }

    /// Paste: the files of the clipboard of the system (copied here or by another program), else the
    /// list kept here. A cut moves them
    pub fn paste(&mut self) {
        let (system, system_cut) = finder_widgets::clipboard::read_files();
        let (paths, cut) = if system.is_empty() {
            let Some(held) = self.clipboard.clone() else { return };
            held
        } else {
            (system, system_cut)
        };
        let folder = self.folder().to_path_buf();
        self.transfer.start(paths, folder, cut);
        if cut {
            self.pasted_cut = true;
        }
    }

    /// The end of the transfers: the new items are selected, the failures shown
    pub(crate) fn poll_transfer(&mut self) {
        let moved = self.transfer.moved();
        self.paths_moved(&moved);
        let done = self.transfer.finished();
        if !done.is_empty() {
            if self.pasted_cut && self.transfer.running() == 0 {
                // the moved files are now at their new place: the clipboard keeps them as a copy
                let moved: Vec<PathBuf> = done.iter().map(|(_, target)| target.clone()).collect();
                finder_widgets::clipboard::write_files(&moved, false);
            }
            self.select_after = done.into_iter().filter(|(folder, _)| folder == self.folder()).map(|(_, target)| target).collect();
            if self.pasted_cut && self.transfer.running() == 0 {
                self.clipboard = None;
                self.pasted_cut = false;
            }
        }
        if let Some(error) = self.transfer.errors().into_iter().next() {
            self.notice = Some(error);
        }
    }

    /// Files dropped on the window are copied or moved into the folder shown, by the rules of the file
    /// managers (same disk: move, Option/Ctrl copies; two disks: copy, Cmd/Shift moves)
    pub(crate) fn drops(&mut self, ctx: &egui::Context) {
        let hovered = finder_shell::native_dnd::hovered_files(ctx);
        let dropped = finder_shell::native_dnd::dropped_files(ctx);
        // the keys held now, from the system: the window gets no key event while files are dragged
        let held = finder_shell::native_dnd::held_modifiers().unwrap_or_else(|| {
            let m = ctx.input(|i| i.modifiers);
            (m.shift, m.ctrl, m.alt, m.command)
        });
        // over the note edited: the note takes them (`notes::attach`), as links and pictures
        if crate::notes::files_over_note(ctx) {
            return;
        }
        // over the favorites of the sidebar: the folders are added there
        if self.favorites_drop(ctx, &hovered, &dropped) {
            return;
        }
        // a folder of the view under the pointer takes the files, else the folder shown
        let folder = self.views.drop_target(self.view).unwrap_or_else(|| self.folder().to_path_buf());
        if !hovered.is_empty() {
            let operation = finder_files::transfer::drop_operation_for(held, &hovered, &folder);
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop-hint")));
            let screen = ctx.content_rect();
            painter.rect_filled(screen, 0.0, Color32::from_black_alpha(110));
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                format!("Déposer pour {} dans « {} »", if operation == "move" { "déplacer" } else { "copier" }, folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                egui::FontId::proportional(finder_style::scale::text::XL),
                Color32::WHITE,
            );
        }
        if !dropped.is_empty() {
            let operation = finder_files::transfer::drop_operation_for(held, &dropped, &folder);
            // an item already in this folder is not moved onto itself
            let sources: Vec<PathBuf> = dropped.into_iter().filter(|p| !(operation == "move" && p.parent() == Some(folder.as_path()))).collect();
            self.transfer.start(sources, folder, operation == "move");
        }
    }
}
