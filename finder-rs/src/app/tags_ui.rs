//! Methods of `FinderApp`: tags ui (the state is in `mod.rs`).

use super::*;

impl FinderApp {
    /// Another program (`finder-ctl`, its MCP server, another window) wrote the base: `PRAGMA data_version` moved, so
    /// the store counts a change and every view kept by `store.version` is read again. Asked once a second
    pub(crate) fn follow_external_writes(&mut self, ctx: &egui::Context) {
        let Some(store) = &mut self.tags else { return };
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        let now = ctx.input(|i| i.time);
        if now - self.db_watch.0 < 1.0 {
            return;
        }
        self.db_watch.0 = now;
        let version = finder_store::vuesquery::data_version(Some(store));
        if version != self.db_watch.1 {
            if self.db_watch.1 != 0 {
                finder_style::dlog!("sqlite", "the base was written by another program: views read again");
                store.changed();
                // the rules of the indexation may have changed too (finder-ctl index ignore)
                self.index_ignore = store.index_ignore();
                ctx.request_repaint();
            }
            self.db_watch.1 = version;
        }
    }

    /// Puts the selected items among the favorites, or the item shown (the file of the viewer, else the
    /// folder) when nothing is selected
    pub fn add_favorites(&mut self) {
        let mut paths = self.selected_paths();
        if paths.is_empty() {
            paths.push(self.viewer_path().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf()));
        }
        if let Some(store) = &mut self.tags {
            for path in paths {
                store.add_favorite(&path);
            }
        }
    }

    pub fn set_tag_filter(&mut self, tag: Option<i64>) {
        self.tag_filter = tag;
        self.selected.clear();
    }

    /// The tags of an item to draw: the color, the name, where the tag comes from and its rank in the tree. Kept until
    /// the store changes
    pub fn row_tags(&self, path: &Path) -> std::rc::Rc<Vec<(Color32, String, How, usize)>> {
        let Some(store) = &self.tags else { return Default::default() };
        let mut cache = self.tag_cache.borrow_mut();
        if cache.0 != store.version {
            *cache = (store.version, Default::default());
        }
        if let Some(found) = cache.1.get(path) {
            return found.clone();
        }
        let effective = store.effective(path);
        let mut known = self.all_tags.borrow_mut();
        // the version is kept plus one: the first value is 0, "never read"
        if known.0 != store.version + 1 {
            *known = (store.version + 1, store.all());
        }
        let all = &known.1;
        // the last number is the rank of the tag in the tree (`all` is in its order), for the sort of the views
        let mut tags: Vec<(Color32, String, How, usize)> = all
            .iter()
            .enumerate()
            .filter_map(|(rank, t)| effective.get(&t.id).map(|how| (tagsui::parse_color(&t.color), t.name.clone(), *how, rank)))
            .collect();
        tags.sort_by_key(|(_, _, how, _)| match how { How::Own => 0, How::Folder => 1, How::Parent => 2 });
        let value = std::rc::Rc::new(tags);
        cache.1.insert(path.to_path_buf(), value.clone());
        value
    }

    /// Every tag of the store as a path, with the colors of its levels (read once per version of the store)
    pub fn library(&self) -> std::rc::Rc<tagsui::Library> {
        let Some(store) = &self.tags else { return Default::default() };
        let mut cache = self.library_cache.borrow_mut();
        // the version is kept plus one: the first value is 0, "never read"
        if cache.0 != store.version + 1 {
            *cache = (store.version + 1, std::rc::Rc::new(tagsui::Library::read(&store.all())));
        }
        cache.1.clone()
    }

    /// The tags of an item as paths, its own then those of its folders (the parents of tags are left out)
    pub fn row_tag_paths(&self, path: &Path) -> std::rc::Rc<tagsui::RowTags> {
        let Some(store) = &self.tags else { return Default::default() };
        {
            let mut cache = self.tag_paths_cache.borrow_mut();
            if cache.0 != store.version {
                *cache = (store.version, Default::default());
            }
            if let Some(found) = cache.1.get(path) {
                return found.clone();
            }
        }
        let library = self.library();
        let effective = store.effective(path);
        let mut found: Vec<(&i64, &How)> = effective.iter().filter(|(_, how)| **how != How::Parent).collect();
        found.sort_by_key(|(id, how)| (**how != How::Own, library.order(**id)));
        let row = tagsui::RowTags {
            paths: found.iter().filter_map(|(id, _)| library.path(**id)).collect(),
            inherited: found.iter().filter(|(_, how)| **how == How::Folder).filter_map(|(id, _)| library.path(**id)).collect(),
        };
        let value = std::rc::Rc::new(row);
        self.tag_paths_cache.borrow_mut().1.insert(path.to_path_buf(), value.clone());
        value
    }

    /// A property that was never seen before is hidden in the views (the old `meta_columns` keep the ones that
    /// were shown): the settings of the header show it
    pub(crate) fn hide_new_properties(&mut self) {
        let defs = self.meta_defs();
        let new: Vec<_> = defs.iter().filter(|d| !self.meta_seen.contains(&d.id)).cloned().collect();
        if new.is_empty() {
            return;
        }
        let keys: Vec<String> = new.iter().filter(|d| !self.meta_columns.contains(&d.id)).map(|d| crate::metaui::column_key(d)).collect();
        self.views.hide_columns(&keys);
        self.meta_seen.extend(new.iter().map(|d| d.id));
    }

    pub fn opened_at(&self, path: &Path) -> Option<std::time::SystemTime> {
        let store = self.tags.as_ref()?;
        let mut cache = self.opened_cache.borrow_mut();
        // reloaded when the store changed (not when it is empty: an empty one would be read at every row of every frame)
        if cache.0 != store.version || !self.opened_loaded.get() {
            *cache = (store.version, store.opened_dates());
            self.opened_loaded.set(true);
        }
        cache.1.get(&finder_store::tagstore::key(path)).map(|t| std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(*t))
    }

    /// Above a tag view: which tag it is, how many items it holds, and the way back to the folder
    pub(crate) fn tag_header(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.tag_filter else { return };
        let Some(tag) = self.tag_list().into_iter().find(|t| t.id == id) else {
            // the tag was deleted
            self.set_tag_filter(None);
            return;
        };
        let count = self.items.len();
        let mut close = false;
        let mut ask_delete = false;
        let mut new_color: Option<String> = None;
        let mut new_name: Option<String> = None;
        if self.tag_title.as_ref().is_some_and(|(i, _)| *i != id) {
            self.tag_title = None;
        }
        let mut title = self.tag_title.take();
        // a band as high as the toolbar, across the pane: the sheet of the pane is left clear behind it (see
        // `pane_ui`), so it has the tint of the toolbar
        let size = egui::vec2(ui.available_width(), TOP_H);
        let band = ui
            .allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                // the color of the tag: a picker in place of the dot
                let mut color = tagsui::parse_color(&tag.color);
                if egui::color_picker::color_edit_button_srgba(ui, &mut color, egui::color_picker::Alpha::Opaque).on_hover_text("Couleur de l'étiquette").changed() {
                    new_color = Some(tagsui::to_hex(color));
                }
                match title.take() {
                    Some((_, mut text)) => {
                        // the name is a field: Enter keeps it, Escape or a click elsewhere gives it up
                        let field = egui::Id::unique("tag-title-field");
                        let fresh = !ui.memory(|m| m.has_focus(field));
                        let mut output = egui::TextEdit::singleline(&mut text).id(field).desired_width(180.0).show(ui);
                        if fresh {
                            output.response.request_focus();
                            output.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
                            output.state.store(ui.ctx(), field);
                        }
                        let enter = ui.input(|i| i.key_pressed(Key::Enter));
                        if enter && (output.response.has_focus() || output.response.lost_focus()) {
                            new_name = Some(text);
                        } else if ui.input(|i| i.key_pressed(Key::Escape)) || (output.response.lost_focus() && !fresh) {
                            // given up
                        } else {
                            title = Some((id, text));
                        }
                    }
                    None => {
                        let label = finder_notes::tags::tag_badge(ui, &tag.name, tagsui::parse_color(&tag.color), true, false);
                        if label.on_hover_text("Cliquer pour renommer").on_hover_cursor(egui::CursorIcon::Text).clicked() {
                            title = Some((id, tag.name.clone()));
                        }
                    }
                }
                ui.weak(format!("{} avec cette étiquette ou ses sous-étiquettes", crate::model::count(count, "élément", "éléments")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if finder_widgets::a11y::tip(ui.add(egui::Button::image(glyphs::image(glyphs::CLOSE, 12.0, ui.visuals().text_color())).frame(false).min_size(egui::vec2(28.0, 22.0))), "Revenir au dossier").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        close = true;
                    }
                    if finder_widgets::a11y::tip(ui.add(egui::Button::image(glyphs::image(glyphs::by_name("trash"), 14.0, ui.visuals().text_color())).frame(false).min_size(egui::vec2(28.0, 22.0))), "Supprimer l'étiquette").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        ask_delete = true;
                    }
                });
            })
            .response
            .rect;
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(TAG_BAND), band));
        if ask_delete {
            self.confirm_tag_delete = Some((tag.id, tag.name.clone()));
        }
        if let (Some(hex), Some(store)) = (new_color, self.tags.as_mut()) {
            store.recolor(tag.id, &hex);
        }
        // a name with a slash would make a path of tags
        if let (Some(name), Some(store)) = (new_name.map(|n| n.trim().replace('/', "-")), self.tags.as_mut()) {
            if !name.is_empty() && name != tag.name {
                store.rename(tag.id, &name);
            }
        }
        self.tag_title = title;
        if close {
            self.set_tag_filter(None);
        }
    }

    /// The tags of the store, read once per version of the store
    /// The number of items tagged with each tag (or a tag under it), kept until the store changes
    pub(crate) fn tag_count(&self, id: i64) -> usize {
        let Some(store) = &self.tags else { return 0 };
        let mut known = self.tag_counts.borrow_mut();
        if known.0 != store.version + 1 {
            let counts = store.all().iter().map(|t| (t.id, store.tagged_with(t.id).len())).collect();
            *known = (store.version + 1, counts);
        }
        known.1.get(&id).copied().unwrap_or(0)
    }

    pub fn tag_list(&self) -> Vec<finder_store::tagstore::Tag> {
        let Some(store) = &self.tags else { return Vec::new() };
        let mut known = self.all_tags.borrow_mut();
        if known.0 != store.version + 1 {
            *known = (store.version + 1, store.all());
        }
        known.1.clone()
    }

    /// The tree of the tags, the same in the sidebar and in the pane of the tags: a tag per row with its icon in its color,
    /// an arrow to fold what is under it, the trash at the right (a second click deletes), and a drag to move it
    /// (under another one, or before or after it). In the sidebar (`Filter`) a click shows the items of the tag; in
    /// the pane (`Pick`) a check box puts the tag on the selected items, or takes it off.
    pub fn tag_tree(&mut self, ui: &mut egui::Ui, mode: TagTreeMode, tags: &[finder_store::tagstore::Tag]) {
        use finder_notes::tag_tree::{CheckState, TagRow, TagTreeEvent, TagTreeOptions};
        let pick = matches!(mode, TagTreeMode::Pick);
        let selection = if pick { self.selected_paths() } else { Vec::new() };
        let own: Vec<std::collections::HashSet<i64>> = self.tags.as_ref().map(|s| selection.iter().map(|p| s.own(p)).collect()).unwrap_or_default();
        let rows: Vec<TagRow<i64>> = tags
            .iter()
            .enumerate()
            .map(|(index, tag)| {
                // in a pick, the tag is on, off or mixed for the selected items
                let have = own.iter().filter(|set| set.contains(&tag.id)).count();
                let check = if selection.is_empty() || have == 0 { CheckState::Off } else if have == own.len() { CheckState::On } else { CheckState::Mixed };
                TagRow::new(tag.id, tag.name.clone(), tag.depth, tagsui::parse_color(&tag.color))
                    .children(tags.get(index + 1).is_some_and(|next| next.depth > tag.depth))
                    .count(Some(self.tag_count(tag.id) as i64))
                    .check(check)
            })
            .collect();
        let dark = ui.visuals().dark_mode;
        let accent = self.accent_color();
        let options = TagTreeOptions {
            id: ui.scope_id().with(if pick { "tag-tree-pick" } else { "tag-tree-filter" }),
            deletable: true,
            movable: true,
            checks: pick,
            rounding: crate::sheets::try_number("item_rounding", dark),
            selected_fill: Some(crate::sheets::select_fill(accent, dark)),
            hover_fill: crate::sheets::color("hover_fill", dark),
            accent: Some(accent),
            danger: crate::sheets::color("danger", dark),
            ..Default::default()
        };
        let selected = if pick { None } else { self.tag_filter };
        let output = finder_notes::tag_tree::show(ui, &rows, selected.as_ref(), &mut self.tag_state, &options);
        for event in output.events {
            match event {
                TagTreeEvent::Select(id) if pick => {
                    let all_have = !selection.is_empty() && own.iter().all(|set| set.contains(&id));
                    if let Some(store) = self.tags.as_mut() {
                        for path in &selection {
                            if all_have { store.untag(path, id) } else { store.tag(path, id) }
                        }
                    }
                }
                TagTreeEvent::Select(id) => {
                    let next = if self.tag_filter == Some(id) { None } else { Some(id) };
                    self.set_tag_filter(next);
                }
                TagTreeEvent::Toggle(_) => {}
                TagTreeEvent::Delete(id) => {
                    if let Some(store) = self.tags.as_mut() {
                        store.delete(id);
                    }
                    if self.tag_filter == Some(id) {
                        self.set_tag_filter(None);
                    }
                }
                TagTreeEvent::Move { key, parent, before } => {
                    if let Some(store) = self.tags.as_mut() {
                        store.move_tag_at(key, parent, before);
                    }
                }
            }
        }
    }
}
