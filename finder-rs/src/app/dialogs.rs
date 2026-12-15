//! Methods of `FinderApp`: dialogs (the state is in `mod.rs`).

use super::*;

impl FinderApp {
    /// Renames an item to `name` (its whole file name) in its folder: the tags, the properties and the history follow
    /// it (`paths_moved`) and it is selected. Refused, with a notice, when the name is empty, holds a separator or is
    /// the one of another item (a rename would replace it). True when it was renamed
    pub(crate) fn rename_to(&mut self, path: &Path, name: &str) -> bool {
        let name = name.trim();
        let target = path.with_file_name(name);
        if name.is_empty() || name.contains(['/', '\\']) {
            self.notice = Some("Nom invalide".into());
            return false;
        }
        if target == path {
            return false;
        }
        // another item of that name (a change of case only is the same item on macOS and Windows)
        let same_item = target.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase();
        if target.exists() && !same_item {
            self.notice = Some(format!("« {name} » existe déjà dans ce dossier"));
            return false;
        }
        match std::fs::rename(path, &target) {
            Ok(()) => {
                self.paths_moved(&[(path.to_path_buf(), target.clone())]);
                self.select_after = vec![target];
                true
            }
            Err(e) => {
                self.notice = Some(format!("Impossible de renommer: {e}"));
                false
            }
        }
    }

    pub(crate) fn modals(&mut self, ctx: &egui::Context) {
        crate::metaui::modal(self, ctx);
        self.create_modal(ctx);
        crate::metaui::rules_modal(self, ctx);
        self.index_ignore_modal(ctx);
        if let Some((path, mut name)) = self.rename.take() {
            let mut keep = true;
            let mut apply = false;
            crate::glyphs::modal(ctx, "rename").show(ctx, |ui| {
                ui.set_width(320.0);
                if glyphs::modal_title(ui, "Renommer") {
                    keep = false;
                }
                let edit = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
                if !edit.has_focus() && !edit.lost_focus() {
                    edit.request_focus();
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Annuler").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        keep = false;
                    }
                    if ui.add(finder_widgets::button::button(finder_widgets::button::Role::Primary, "Renommer")).clicked() || (edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                        apply = true;
                    }
                });
            });
            if apply {
                self.rename_to(&path, &name);
            } else if keep {
                self.rename = Some((path, name));
            }
        }
        if let Some(paths) = self.confirm_forget.take() {
            let mut keep = true;
            let mut yes = false;
            crate::glyphs::modal(ctx, "forget-gone").show(ctx, |ui| {
                ui.set_width(460.0);
                if glyphs::modal_title(ui, "Éléments disparus") {
                    keep = false;
                }
                ui.label(format!(
                    "{} élément(s) n'existent plus et n'ont été retrouvés nulle part dans l'index. Leurs étiquettes et leurs propriétés sont gardées tant que tu ne les oublies pas (un fichier qui revient les retrouve).",
                    paths.len()
                ));
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for path in &paths {
                        ui.add(egui::Label::new(RichText::new(path).small().weak()).truncate()).on_hover_text(path);
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Garder").clicked() {
                        keep = false;
                    }
                    let forget = ui.add(finder_widgets::button::button(finder_widgets::button::Role::Danger, "Oublier leurs étiquettes et propriétés"));
                    if forget.clicked() {
                        yes = true;
                    }
                });
            });
            if yes {
                if let Some(store) = self.tags.as_mut() {
                    store.forget_paths(&paths);
                }
            } else if keep {
                self.confirm_forget = Some(paths);
            }
        }
        if let Some((id, name)) = self.confirm_tag_delete.take() {
            let mut keep = true;
            let mut yes = false;
            crate::glyphs::modal(ctx, "delete-tag").show(ctx, |ui| {
                ui.set_width(360.0);
                if glyphs::modal_title(ui, "Supprimer l'étiquette ?") {
                    keep = false;
                }
                ui.label(format!("« {name} » est retirée de tous les éléments. Les fichiers et les sous-étiquettes sont conservés."));
                ui.horizontal(|ui| {
                    if ui.button("Annuler").clicked() {
                        keep = false;
                    }
                    let delete = ui.add(finder_widgets::button::button(finder_widgets::button::Role::Danger, "Supprimer"));
                    // the button that confirms has the focus when the window opens: Enter validates, Tab goes to Annuler
                    let id = egui::Id::unique("delete-focus");
                    if !ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
                        delete.request_focus();
                        ctx.data_mut(|d| d.insert_temp(id, true));
                    }
                    if delete.clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                        yes = true;
                    }
                });
            });
            if yes {
                if let Some(store) = self.tags.as_mut() {
                    store.delete(id);
                }
                self.set_tag_filter(None);
            } else if keep {
                self.confirm_tag_delete = Some((id, name));
            }
        }
        if let Some(paths) = self.confirm_delete.take() {
            let mut keep = true;
            let mut yes = false;
            let modal = crate::glyphs::modal(ctx, "delete").show(ctx, |ui| {
                ui.set_width(340.0);
                if glyphs::modal_title(ui, "Supprimer définitivement ?") {
                    keep = false;
                }
                ui.label(format!("{} élément(s) seront supprimés, sans corbeille.", paths.len()));
                ui.horizontal(|ui| {
                    if ui.button("Annuler").clicked() {
                        keep = false;
                    }
                    let delete = ui.add(finder_widgets::button::button(finder_widgets::button::Role::Danger, "Supprimer"));
                    // the button that confirms has the focus when the window opens: Enter validates, Tab goes to Annuler
                    let id = egui::Id::unique("delete-focus");
                    if !ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
                        delete.request_focus();
                        ctx.data_mut(|d| d.insert_temp(id, true));
                    }
                    if delete.clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                        yes = true;
                    }
                });
            });
            if modal.should_close() || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                keep = false;
            }
            if yes || !keep {
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("delete-focus"), false));
            }
            if yes {
                self.delete_for_good(paths);
            } else if keep {
                self.confirm_delete = Some(paths);
            }
        }
        self.palette_modal(ctx);
        self.poll_indexing(ctx);
        if let Some(text) = self.notice.clone() {
            let mut close = false;
            glyphs::modal(ctx, "notice").show(ctx, |ui| {
                glyphs::modal_visuals(ui);
                ui.set_width(340.0);
                ui.label(text);
                if ui.add(finder_widgets::button::button(finder_widgets::button::Role::Primary, "OK")).clicked() {
                    close = true;
                }
            });
            if close {
                self.notice = None;
            }
        }
    }

    pub(crate) fn keyboard(&mut self, ctx: &egui::Context) {
        // for the checks of the look: FINDER_OPEN=/path/note.md opens a file in the viewer
        if let Some(file) = std::env::var_os("FINDER_OPEN") {
            if ctx.cumulative_frame_nr() == 20 {
                self.open(Path::new(&file));
            }
        }
        // for the checks of the notes: the mode (FINDER_NOTE_MODE=edit|source), a text typed in the body
        // (FINDER_TYPE), a link followed (FINDER_FOLLOW=path), a missing note asked (FINDER_CREATE=name), back and
        // forward (FINDER_BACK, FINDER_FORWARD)
        let frame = ctx.cumulative_frame_nr();
        if frame == 25 {
            if let (Some(mode), Some(v)) = (std::env::var("FINDER_NOTE_MODE").ok().or(Some(String::new())), self.viewer.as_mut()) {
                let mut view = v.view_state();
                view.mode = if mode == "edit" { crate::model::NoteMode::Edit } else if mode == "source" { crate::model::NoteMode::Source } else { view.mode };
                if let Some(y) = std::env::var("FINDER_SCROLL").ok().and_then(|y| y.parse().ok()) {
                    view.scroll = y;
                }
                v.restore(&view);
            }
        }
        if frame == 30 {
            if let Some(path) = std::env::var_os("FINDER_SELECT") {
                self.selected = [PathBuf::from(path)].into_iter().collect();
            }
        }
        if frame == 40 {
            if let (Some(text), Some(v)) = (std::env::var("FINDER_TYPE").ok(), self.viewer.as_mut()) {
                v.type_for_checks(&text);
            }
        }
        if frame == 45 {
            if let Some(path) = std::env::var_os("FINDER_FOLLOW") {
                self.follow(Path::new(&path));
            }
            if let Ok(name) = std::env::var("FINDER_CREATE") {
                self.ask_create(&name);
            }
        }
        if frame == 60 && std::env::var_os("FINDER_BACK").is_some() {
            self.back();
        }
        if frame == 70 && std::env::var_os("FINDER_FORWARD").is_some() {
            self.forward();
        }
        // for the checks of the look (FINDER_SHOT): the first tag shown
        if std::env::var_os("FINDER_TAGHEADER").is_some() && ctx.cumulative_frame_nr() == 20 {
            if let Some(tag) = self.tag_list().first() {
                self.set_tag_filter(Some(tag.id));
            }
        }
        // for the checks of the look: the window of the properties or of the rules opened by itself
        if let Some(window) = std::env::var_os("FINDER_META") {
            static OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            ctx.request_repaint();
            if ctx.cumulative_frame_nr() >= 20 && !OPENED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                if window == "rules" {
                    self.meta.rules = Some(crate::metaui::RulesUi::new(self.folder().to_string_lossy().into_owned()));
                } else {
                    self.meta.manager = Some(crate::metaui::Manager::default());
                }
            }
        }
        // for the checks of the look (FINDER_SHOT): the palette opened by itself
        if let Some(page) = std::env::var_os("FINDER_PALETTE") {
            if ctx.cumulative_frame_nr() == 20 {
                let page = match page.to_string_lossy().as_ref() {
                    "tags" => Some(palette::SubPage::Tags),
                    "templates" => Some(palette::SubPage::Templates),
                    _ => None,
                };
                let mut state = PaletteState { sub: page.is_some(), page: page.unwrap_or_default(), ..Default::default() };
                if let Some(q) = std::env::var_os("FINDER_TAGQUERY") {
                    state.tag_query = q.to_string_lossy().into_owned();
                }
                self.palette = Some(state);
            }
        }
        if self.palette.is_none() && self.rename.is_none() && self.confirm_delete.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::P)) {
            self.palette = Some(PaletteState::default());
            return;
        }
        if ctx.text_edit_focused() || terminals::focused(ctx) || self.rename.is_some() || self.confirm_delete.is_some() || self.palette.is_some() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
            self.palette = Some(PaletteState::default());
            return;
        }
        actions::run_shortcuts(self, ctx);
        // a file open in the viewer: Backspace closes it, like Escape (it does not go up a folder)
        if self.viewer.is_some() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace) | i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.viewer = None;
            }
            return;
        }
        // Delete puts the selection in the trash
        // on Windows egui-winit turns Shift+Delete into a Cut event (the old cut key of the system) and the key
        // itself is not seen: a cut with Shift and no Ctrl is Shift+Delete
        let shift_delete = ctx.input_mut(|i| {
            let key = i.consume_key(Modifiers::SHIFT, Key::Delete);
            let cut = i.modifiers.shift && !i.modifiers.command && i.events.iter().any(|e| matches!(e, egui::Event::Cut));
            if cut {
                i.events.retain(|e| !matches!(e, egui::Event::Cut));
            }
            key || cut
        });
        if !self.selected.is_empty() && shift_delete {
            self.ask_delete_for_good();
            return;
        }
        if !self.selected.is_empty() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete)) {
            self.ask_delete();
            return;
        }
        // the arrows, Enter and the letters are read by the views
        let (parent, clear) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Backspace), i.consume_key(Modifiers::NONE, Key::Escape)));
        if parent {
            self.parent();
        }
        if clear {
            self.selected.clear();
            self.search.clear();
        }
    }
}
