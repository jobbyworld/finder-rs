//! Methods of `FinderApp`: indexing (the state is in `mod.rs`).

use super::*;

impl FinderApp {
    /// Records the folder and everything it contains in the database, in a thread (one walk at a time);
    /// the result goes to the Activités pane
    pub fn index_folder(&mut self, folder: PathBuf) {
        if self.indexing.is_some() {
            self.activity.push_back("Indexation déjà en cours".into());
            return;
        }
        let progress = Arc::new(finder_store::tagstore::IndexProgress::default());
        let result = Arc::new(Mutex::new(None));
        self.activity.push_back(format!("Indexation de {}…", folder.display()));
        let (p, r, f, rules) = (progress.clone(), result.clone(), folder.clone(), self.index_ignore.clone());
        std::thread::spawn(move || {
            let n = finder_store::tagstore::index_tree(None, &f, &rules, &p);
            *r.lock().unwrap() = Some(n);
        });
        self.indexing = Some((folder, progress, result));
    }

    /// Called at each frame: reports the end of the walk
    pub fn is_indexing(&self) -> bool {
        self.indexing.is_some()
    }

    /// The folder being indexed and how far the walk is, for the Activités pane
    pub fn index_progress(&self) -> Option<(&Path, &finder_store::tagstore::IndexProgress)> {
        self.indexing.as_ref().map(|(folder, progress, _)| (folder.as_path(), progress.as_ref()))
    }

    /// Stops the walk at the next folder
    pub fn cancel_indexing(&self) {
        if let Some((_, progress, _)) = &self.indexing {
            progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub(crate) fn poll_indexing(&mut self, ctx: &egui::Context) {
        let Some((folder, progress, result)) = &self.indexing else { return };
        let cancelled = progress.cancel.load(std::sync::atomic::Ordering::Relaxed);
        let done = *result.lock().unwrap();
        match done {
            Some(n) => {
                let text = match n {
                    Some(n) => format!("Indexation terminée : nombre de fichiers indexés : {n} (dans {})", folder.display()),
                    None if cancelled => format!("Indexation de {} annulée", folder.display()),
                    None => format!("Indexation de {} impossible", folder.display()),
                };
                self.activity.push_back(text);
                self.indexing = None;
                // the folders are known now: the rules read their names
                if n.is_some() {
                    self.apply_meta_rules_notice();
                }
            }
            None => ctx.request_repaint_after(std::time::Duration::from_millis(250)),
        }
    }

    /// Applies the rules of the properties and says in the activity what they wrote
    pub fn apply_meta_rules_notice(&mut self) {
        let Some(store) = self.tags.as_mut() else { return };
        if store.meta_rules().is_empty() {
            return;
        }
        let (written, unknown) = store.apply_meta_rules();
        self.activity.push_back(format!("Règles des propriétés : {}", crate::model::count(written, "valeur écrite", "valeurs écrites")));
        if !unknown.is_empty() {
            self.activity.push_back(format!("Règles des propriétés : propriété inconnue : {}", unknown.join(", ")));
        }
    }

    /// The folders watched now, with their pinned state
    pub fn watched_folders(&self) -> Vec<(PathBuf, bool)> {
        lock(&self.core).watched_list()
    }

    /// Pins a watched folder (kept even when no view shows it) or unpins it
    pub fn set_pinned_folder(&self, path: &std::path::Path, pinned: bool) {
        lock(&self.core).pin(path, pinned);
    }

    /// Stops watching a folder (a view that still shows it watches it again)
    pub fn unwatch_folder(&self, path: &std::path::Path) {
        lock(&self.core).unwatch(path);
    }

    pub(crate) fn poll_activity(&mut self) {
        for e in lock(&self.core).take_events() {
            if e.kind.starts_with("Access") {
                continue;
            }
            let names = e.paths.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect::<Vec<_>>().join(", ");
            self.activity.push_back(format!("{}  {}  {}", chrono::Local::now().format("%H:%M:%S"), e.kind, names));
            if self.activity.len() > 300 {
                self.activity.pop_front();
            }
        }
    }

    /// The window of what the indexation leaves out: the hidden entries, then the list of names and paths
    pub(crate) fn index_ignore_modal(&mut self, ctx: &egui::Context) {
        let Some(mut typed) = self.index_ignore_edit.take() else { return };
        let mut close = false;
        let mut remove: Option<usize> = None;
        let mut add = false;
        crate::glyphs::modal(ctx, "index-ignore").show(ctx, |ui| {
            ui.set_width(420.0);
            if glyphs::modal_title(ui, "Dossiers ignorés par l'indexation") {
                close = true;
            }
            ui.weak("Un nom (sans la casse, avec * au début ou à la fin : *.app, cache*) ou un chemin complet (tout ce qu'il contient).");
            ui.add_space(6.0);
            ui.checkbox(&mut self.index_ignore.hidden, "Ignorer les éléments cachés (dont le nom commence par un point)");
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                for (i, name) in self.index_ignore.names.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if glyphs::button(ui, glyphs::CLOSE, 12.0, false, "Retirer").clicked() {
                            remove = Some(i);
                        }
                        ui.label(name);
                    });
                }
                if self.index_ignore.names.is_empty() {
                    ui.weak("Aucun dossier dans la liste");
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let edit = ui.add(egui::TextEdit::singleline(&mut typed).hint_text("Ajouter un nom ou un chemin").desired_width(280.0));
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button("Ajouter").clicked() || enter) && !typed.trim().is_empty() {
                    add = true;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Valeurs par défaut").clicked() {
                    self.index_ignore = Default::default();
                }
                if ui.button("Fermer").clicked() {
                    close = true;
                }
            });
        });
        if let Some(i) = remove {
            self.index_ignore.names.remove(i);
        }
        if add {
            self.index_ignore.add(&typed);
            typed.clear();
        }
        if let Some(store) = self.tags.as_mut() {
            store.set_index_ignore(&self.index_ignore);
        }
        if !close && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.index_ignore_edit = Some(typed);
        }
    }
}
