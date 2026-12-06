//! Methods of `FinderApp`: dialogs (the state is in `mod.rs`).

use super::*;

impl FinderApp {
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
                    if ui.button("Renommer").clicked() || (edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                        apply = true;
                    }
                });
            });
            if apply {
                let target = path.with_file_name(name.trim());
                if name.trim().is_empty() || name.contains(['/', '\\']) {
                    self.notice = Some("Nom invalide".into());
                } else if target != path {
                    match std::fs::rename(&path, &target) {
                        Ok(()) => self.select_after = vec![target],
                        Err(e) => self.notice = Some(format!("Impossible de renommer: {e}")),
                    }
                }
            } else if keep {
                self.rename = Some((path, name));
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
                    let delete = ui.button(RichText::new("Supprimer").color(crate::sheets::color("danger", ui.visuals().dark_mode).unwrap_or(Color32::RED)));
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
                    let delete = ui.button(RichText::new("Supprimer").color(crate::sheets::color("danger", ui.visuals().dark_mode).unwrap_or(Color32::RED)));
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
                if ui.button("OK").clicked() {
                    close = true;
                }
            });
            if close {
                self.notice = None;
            }
        }
    }

    /// The palette: a search field over the enabled actions (case and accents ignored), the arrows
    /// choose, Enter runs on the current selection, Escape closes
    /// Opens the palette (a right click does too: it replaces the context menu)
    pub fn open_palette(&mut self) {
        if self.palette.is_none() {
            self.palette = Some((String::new(), 0));
            self.palette_tags = false;
            self.palette_cursor = 0;
            self.palette_tag_query.clear();
        }
    }

    /// The palette: the actions to search and run, and the entry "Étiquettes", a page that slides in with the
    /// tree of the tags, each with a box to check for the selected items. Up and Down move, Enter or Space
    /// checks, Left or Backspace goes back, Esc closes the whole popup
    pub(crate) fn palette_modal(&mut self, ctx: &egui::Context) {
        let page_id = egui::Id::unique("palette-page");
        let Some((mut query, mut index)) = self.palette.take() else {
            // closed: everything is reset, so that the next opening (a key, a right click) starts on the main
            // page, with empty fields, and does not slide
            self.palette_tags = false;
            self.palette_cursor = 0;
            self.palette_tag_query.clear();
            ctx.animate_bool_with_time(page_id, false, 0.0);
            return;
        };
        let slide = ctx.animate_bool_with_time_and_easing(page_id, self.palette_tags, 0.22, egui::emath::easing::cubic_out);
        let on_tags = self.palette_tags;
        let needle = crate::search::fold(query.trim());
        let mut rows: Vec<Option<usize>> = Vec::new(); // None: the entry of the tags
        if crate::search::fold("Étiquettes").contains(&needle) || "tags".contains(&needle) {
            rows.push(None);
        }
        rows.extend(actions::ACTIONS.iter().enumerate().filter(|(_, a)| (a.enabled)(self) && crate::search::fold(a.label).contains(&needle)).map(|(i, _)| i).map(Some));
        // the rows of the page of the tags: the tags (the tree, or what the field finds), and the
        // creation of what the field holds when it does not exist yet
        enum TagItem {
            Tag(usize),
            Create(Vec<String>),
        }
        let parts = tagsui_split(&self.palette_tag_query);
        let (tags, can_create): (Vec<(finder_store::tagstore::Tag, Vec<String>)>, bool) = match &self.tags {
            Some(store) if slide > 0.0 || on_tags => {
                if parts.is_empty() {
                    (self.tag_list().into_iter().map(|t| (t, Vec::new())).collect(), false)
                } else {
                    (store.matching(&parts).into_iter().map(|t| { let path = store.tag_path(t.id); (t, path) }).collect(), store.can_create(&parts))
                }
            }
            _ => (Vec::new(), false),
        };
        let mut items: Vec<TagItem> = Vec::new();
        items.extend((0..tags.len()).map(TagItem::Tag));
        if can_create {
            items.push(TagItem::Create(parts.clone()));
        }
        let selection = self.selected_paths();
        let owned: Vec<_> = match &self.tags {
            Some(store) if slide > 0.0 || on_tags => selection.iter().map(|p| store.own(p)).collect(),
            _ => Vec::new(),
        };
        let state_of = |id: i64| -> u8 {
            let have = owned.iter().filter(|o| o.contains(&id)).count();
            if owned.is_empty() || have == 0 { 0 } else if have == owned.len() { 2 } else { 1 }
        };
        self.palette_cursor = self.palette_cursor.min(items.len().saturating_sub(1));
        let typing = !self.palette_tag_query.is_empty();
        let (down, up, enter, escape, left, right, space, backspace) = ctx.input_mut(|i| {
            let n = Modifiers::NONE;
            let both = on_tags;
            (
                i.consume_key(n, Key::ArrowDown),
                i.consume_key(n, Key::ArrowUp),
                i.consume_key(n, Key::Enter),
                i.consume_key(n, Key::Escape),
                both && !typing && i.consume_key(n, Key::ArrowLeft),
                !on_tags && query.is_empty() && i.consume_key(n, Key::ArrowRight),
                both && !typing && i.consume_key(n, Key::Space),
                both && !typing && i.consume_key(n, Key::Backspace),
            )
        });
        let mut close = escape;
        let mut chosen: Option<usize> = None;
        let mut open_tags = false;
        let mut toggled: Option<(i64, bool)> = None;
        let mut create: Option<Vec<String>> = None;
        if on_tags {
            if down {
                self.palette_cursor = (self.palette_cursor + 1).min(items.len().saturating_sub(1));
            }
            if up {
                self.palette_cursor = self.palette_cursor.saturating_sub(1);
            }
            if left || backspace {
                self.palette_tags = false;
            }
            if enter || (space && !typing) {
                match items.get(self.palette_cursor) {
                    Some(TagItem::Tag(k)) => {
                        let tag = &tags[*k].0;
                        if !selection.is_empty() {
                            toggled = Some((tag.id, state_of(tag.id) != 2));
                        }
                    }
                    Some(TagItem::Create(parts)) => create = Some(parts.clone()),
                    None => {}
                }
            }
        } else {
            index = index.min(rows.len().saturating_sub(1));
            if down {
                index = (index + 1).min(rows.len().saturating_sub(1));
            }
            if up {
                index = index.saturating_sub(1);
            }
            if enter || right {
                match rows.get(index) {
                    Some(None) => open_tags = true,
                    Some(Some(i)) if enter => chosen = Some(*i),
                    _ => {}
                }
            }
        }
        let shortcuts: Vec<String> = rows.iter().map(|r| r.and_then(|i| actions::ACTIONS[i].shortcut.as_ref().map(|s| ctx.format_shortcut(s))).unwrap_or_default()).collect();
        let accent = self.accent_color();
        let page_size = egui::vec2(460.0, 360.0);
        let mut cursor = self.palette_cursor;
        let mut tag_query = self.palette_tag_query.clone();
        let mut go_back = false;
        // the palette has the rounding of the dialogs and the fill of the popups
        let dark = ctx.global_style().visuals.dark_mode;
        let (hover_fill, item_round) = (crate::sheets::color("hover_fill", dark).unwrap_or_default(), crate::sheets::number("item_rounding", dark));
        let select_fill = crate::sheets::select_fill(accent, dark);
        let palette_frame = {
            let mut style = (*ctx.global_style()).clone();
            finder_style::popup_style::apply(&mut style, finder_style::popup_style::Kind::Window);
            let frame = egui::Frame::popup(&style);
            crate::sheets::try_number("dialog_rounding", dark).map_or(frame, |r| frame.corner_radius(r))
        };
        let response = egui::Modal::new(egui::Id::unique("palette")).frame(palette_frame).show(ctx, |ui| {
            ui.set_width(page_size.x);
            let (area, _) = ui.allocate_exact_size(page_size, egui::Sense::hover());
            // the main page leaves to the left while the tags come in from the right, and back
            if slide < 1.0 {
                let mut page = ui.new_child(egui::UiBuilder::new().max_rect(area.translate(egui::vec2(-slide * area.width(), 0.0))));
                page.set_clip_rect(area);
                let edit = page.add(egui::TextEdit::singleline(&mut query).hint_text("Rechercher une action…").desired_width(f32::INFINITY));
                if !on_tags && !edit.has_focus() {
                    edit.request_focus();
                }
                if edit.changed() {
                    index = 0;
                }
                page.add_space(4.0);
                if rows.is_empty() {
                    page.weak("Aucune action");
                }
                egui::ScrollArea::vertical().max_height(page_size.y - 40.0).show(&mut page, |ui| {
                    for (row, entry) in rows.iter().enumerate() {
                        let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
                        if row == index && !on_tags {
                            ui.painter().rect_filled(rect, item_round, select_fill);
                            if down || up {
                                ui.scroll_to_rect(rect, None);
                            }
                        } else if r.hovered() {
                            ui.painter().rect_filled(rect, item_round, hover_fill);
                        }
                        let color = ui.visuals().text_color();
                        let (icon, label) = match entry {
                            None => ("tag", "Étiquettes"),
                            Some(i) => (actions::ACTIONS[*i].icon, actions::ACTIONS[*i].label),
                        };
                        glyphs::image(glyphs::by_name(icon), 16.0, color).paint_at(ui, egui::Rect::from_center_size(rect.left_center() + egui::vec2(18.0, 0.0), egui::vec2(16.0, 16.0)));
                        ui.painter().text(rect.left_center() + egui::vec2(34.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), color);
                        let right_text = if entry.is_none() { "›" } else { shortcuts[row].as_str() };
                        ui.painter().text(rect.right_center() - egui::vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, right_text, egui::FontId::proportional(12.0), ui.visuals().weak_text_color());
                        if r.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                            index = row;
                        }
                        if r.clicked() {
                            match entry {
                                None => open_tags = true,
                                Some(i) => chosen = Some(*i),
                            }
                        }
                    }
                });
            }
            if slide > 0.0 {
                let mut page = ui.new_child(egui::UiBuilder::new().max_rect(area.translate(egui::vec2((1.0 - slide) * area.width(), 0.0))));
                page.set_clip_rect(area);
                page.horizontal(|ui| {
                    ui.set_min_width(area.width() - 8.0);
                    if glyphs::button(ui, glyphs::CHEVRON_LEFT, 14.0, false, "Retour (←)").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        go_back = true;
                    }
                    ui.label(RichText::new("Étiquettes").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(RichText::new("↑↓  Espace : cocher  ←  Échap").small());
                    });
                });
                let edit = page.add(egui::TextEdit::singleline(&mut tag_query).hint_text("Chercher ou créer une étiquette (a/b/c)").desired_width(f32::INFINITY));
                if on_tags && !edit.has_focus() {
                    edit.request_focus();
                }
                if edit.changed() {
                    cursor = 0;
                }
                if selection.is_empty() {
                    page.weak("Aucun élément sélectionné : les cases sont inactives");
                }
                egui::ScrollArea::vertical().max_height(page_size.y - 84.0).show(&mut page, |ui| {
                    let highlighted = cursor;
                    let row = |ui: &mut egui::Ui, n: usize, depth: usize, glyph: glyphs::Glyph, tint: Color32, label: &str, state: Option<u8>| {
                        let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
                        if n == highlighted {
                            ui.painter().rect_filled(rect, item_round, select_fill);
                            if down || up {
                                ui.scroll_to_rect(rect, None);
                            }
                        } else if r.hovered() {
                            ui.painter().rect_filled(rect, item_round, hover_fill);
                        }
                        let x = rect.left() + 10.0 + depth as f32 * 18.0;
                        let text_x;
                        if let Some(state) = state {
                            let name = ["checkbox-off", "checkbox-mixed", "checkbox-on"][state as usize];
                            let box_tint = if state > 0 { accent } else { ui.visuals().weak_text_color() };
                            glyphs::image(glyphs::by_name(name), 16.0, box_tint).paint_at(ui, egui::Rect::from_center_size(egui::pos2(x + 8.0, rect.center().y), egui::vec2(16.0, 16.0)));
                            ui.painter().circle_filled(egui::pos2(x + 30.0, rect.center().y), 5.0, tint);
                            text_x = x + 42.0;
                        } else {
                            glyphs::image(glyph, 16.0, tint).paint_at(ui, egui::Rect::from_center_size(egui::pos2(x + 8.0, rect.center().y), egui::vec2(16.0, 16.0)));
                            text_x = x + 26.0;
                        }
                        let color = if state.is_some() && selection.is_empty() { ui.visuals().weak_text_color() } else { ui.visuals().text_color() };
                        ui.painter().text(egui::pos2(text_x, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), color);
                        r
                    };
                    for (n, item) in items.iter().enumerate() {
                        match item {
                            TagItem::Tag(k) => {
                                let (tag, path) = &tags[*k];
                                let state = state_of(tag.id);
                                // the tree when nothing is typed, else the full path of what is found
                                let (depth, label) = if parts.is_empty() { (tag.depth, tag.name.clone()) } else { (0, path.join(" / ")) };
                                if row(ui, n, depth, glyphs::by_name("dot"), tagsui::parse_color(&tag.color), &label, Some(state)).clicked() {
                                    cursor = n;
                                    if !selection.is_empty() {
                                        toggled = Some((tag.id, state != 2));
                                    }
                                }
                            }
                            TagItem::Create(new_parts) => {
                                let label = format!("Créer « {} »  ↵", new_parts.join(" / "));
                                if row(ui, n, 0, glyphs::FOLDER_ENTER, accent, &label, None).clicked() {
                                    cursor = n;
                                    create = Some(new_parts.clone());
                                }
                            }
                        }
                    }
                    if items.is_empty() {
                        ui.weak("Aucune étiquette");
                    }
                });
            }
        });
        self.palette_cursor = cursor;
        self.palette_tag_query = tag_query;
        if open_tags {
            self.palette_tags = true;
            self.palette_cursor = 0;
            self.palette_tag_query.clear();
        }
        if let Some(parts) = create {
            // the new tag is put on the selection, and the field is emptied for the next one
            if let Some(store) = self.tags.as_mut() {
                if let Some(leaf) = store.create_path(&parts) {
                    for path in &selection {
                        store.tag(path, leaf);
                    }
                }
            }
            self.palette_tag_query.clear();
            self.palette_cursor = 0;
        }
        if go_back {
            self.palette_tags = false;
        }
        if let Some((tag, on)) = toggled {
            if let Some(store) = self.tags.as_mut() {
                for path in &selection {
                    if on {
                        store.tag(path, tag)
                    } else {
                        store.untag(path, tag)
                    }
                }
            }
        }
        if response.should_close() {
            close = true;
        }
        if let Some(i) = chosen {
            (actions::ACTIONS[i].run)(self, ctx);
        } else if !close {
            self.palette = Some((query, index));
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
                self.palette = Some((String::new(), 0));
                self.palette_tags = page == "tags";
                if let Some(q) = std::env::var_os("FINDER_TAGQUERY") {
                    self.palette_tag_query = q.to_string_lossy().into_owned();
                }
            }
        }
        if self.palette.is_none() && self.rename.is_none() && self.confirm_delete.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::P)) {
            self.palette = Some((String::new(), 0));
            return;
        }
        if ctx.text_edit_focused() || terminals::focused(ctx) || self.rename.is_some() || self.confirm_delete.is_some() || self.palette.is_some() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
            self.palette = Some((String::new(), 0));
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
