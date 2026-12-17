//! The palette of the actions as a component: a search field over the enabled actions, the entry "Étiquettes"
//! (a page that slides in with the tree of the tags, each with a box to check for the selected items) and the action
//! "Nouvelle note" (a page that slides in with a field for the name of the note, an empty note and the templates) and
//! the action "Ouvrir un terminal" (a page with the terminals of *Réglages › Terminal*).
//! `FinderApp::palette_view` draws it in any ui: the popup (`palette_modal`, Ctrl/Cmd+P or a right click) and the
//! Actions section of the panel on the right use the same code, each with its own `PaletteState`.

use super::*;

/// The page that slides in over the actions
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SubPage {
    /// the tree of the tags, with their boxes
    #[default]
    Tags,
    /// a new note: an empty note or a template
    Templates,
    /// a terminal to open: the profiles, then the settings of the terminals
    Terminals,
}

/// What the user has typed and chosen in a palette
#[derive(Clone, Default)]
pub(crate) struct PaletteState {
    /// the search field of the actions
    pub query: String,
    /// the highlighted action
    pub index: usize,
    /// a page is shown over the actions (the page that slides in), which one (kept while it slides out) and its
    /// highlighted row
    pub sub: bool,
    pub page: SubPage,
    pub cursor: usize,
    /// what is typed in the field of the page of the tags (a name or a path a/b/c)
    pub tag_query: String,
    /// the name of the new note typed in the page of the templates
    pub note_name: String,
    /// a field of the palette had the focus at the last frame (in a section, the keys are for the palette only then)
    pub focused: bool,
    /// the field of the page that is now shown takes the focus (after a change of page)
    pub refocus: bool,
}

/// How a palette is drawn
pub(crate) struct PaletteOptions {
    pub id: egui::Id,
    pub size: egui::Vec2,
    /// the palette reads the keys (arrows, Enter, Escape) whatever has the focus: the popup. A section reads them
    /// only while one of its fields has the focus.
    pub grab_keys: bool,
    /// the field takes the focus at each frame (the popup)
    pub autofocus: bool,
}

#[derive(Default)]
pub(crate) struct PaletteOut {
    /// the action chosen (an index of `actions::ACTIONS`)
    pub chosen: Option<usize>,
    /// Escape was pressed on the main page
    pub escape: bool,
    /// something was done in a page (a note made): the popup closes
    pub done: bool,
}

impl FinderApp {
    /// Opens the palette (a right click does too: it replaces the context menu)
    pub fn open_palette(&mut self) {
        if self.palette.is_none() {
            self.palette = Some(PaletteState::default());
        }
    }

    /// The popup: the palette in a modal; Escape on the main page closes it
    pub(crate) fn palette_modal(&mut self, ctx: &egui::Context) {
        let page_id = egui::Id::unique("palette-page");
        let Some(mut state) = self.palette.take() else {
            // closed: the state is dropped, so that the next opening (a key, a right click) starts on the main
            // page, with empty fields, and does not slide
            ctx.animate_bool_with_time(page_id, false, 0.0);
            return;
        };
        let dark = ctx.global_style().visuals.dark_mode;
        // the popup has the rounding of the dialogs and the fill of the popups
        let frame = {
            let mut style = (*ctx.global_style()).clone();
            finder_style::popup_style::apply(&mut style, finder_style::popup_style::Kind::Window);
            let frame = egui::Frame::popup(&style);
            crate::sheets::try_number("dialog_rounding", dark).map_or(frame, |r| frame.corner_radius(r))
        };
        let options = PaletteOptions { id: page_id, size: egui::vec2(460.0, 360.0), grab_keys: true, autofocus: true };
        let mut out = PaletteOut::default();
        let response = egui::Modal::new(egui::Id::unique("palette")).frame(frame).show(ctx, |ui| {
            out = self.palette_view(ui, &mut state, &options);
        });
        if let Some(i) = out.chosen {
            (actions::ACTIONS[i].run)(self, ctx);
        } else if !(out.escape || out.done || response.should_close()) {
            self.palette = Some(state);
        }
    }

    /// The palette in a ui: the actions to search and run, and the entry "Étiquettes". Up and Down move, Enter runs
    /// (or checks a tag), Right opens the tags, Space checks, Left or Backspace goes back, Escape leaves
    pub(crate) fn palette_view(&mut self, ui: &mut egui::Ui, st: &mut PaletteState, o: &PaletteOptions) -> PaletteOut {
        let ctx = ui.ctx().clone();
        let slide = ctx.animate_bool_with_time_and_easing(o.id, st.sub, 0.22, egui::emath::easing::cubic_out);
        let on_sub = st.sub;
        let on_tags = st.sub && st.page == SubPage::Tags;
        let on_templates = st.sub && st.page == SubPage::Templates;
        let on_terminals = st.sub && st.page == SubPage::Terminals;
        let mut query = st.query.clone();
        let mut index = st.index;
        let needle = crate::search::fold(query.trim());
        /// a row of the main page: an action, or the entry of a page
        #[derive(Clone, Copy)]
        enum Row {
            Action(usize),
            Page(SubPage),
        }
        let mut rows: Vec<Row> = Vec::new();
        if crate::search::fold("Étiquettes").contains(&needle) || "tags".contains(&needle) {
            rows.push(Row::Page(SubPage::Tags));
        }
        rows.extend(
            actions::ACTIONS
                .iter()
                .enumerate()
                .filter(|(_, a)| (a.enabled)(self) && crate::search::fold(a.label).contains(&needle))
                .map(|(i, a)| match a.label {
                    actions::NEW_NOTE => Row::Page(SubPage::Templates),
                    actions::OPEN_TERMINAL => Row::Page(SubPage::Terminals),
                    _ => Row::Action(i),
                }),
        );
        // the rows of the page of the templates: an empty note, then the templates of the folder of the user
        let templates: Vec<(String, PathBuf)> = if (slide > 0.0 || on_sub) && st.page == SubPage::Templates { self.note_templates() } else { Vec::new() };
        let template_rows = 1 + templates.len();
        let mut make_note: Option<Option<PathBuf>> = None;
        // the rows of the page of the terminals: the profiles, then "Configurer les terminaux…"
        let profiles: Vec<(u64, String, String)> = self.terminal_profiles.iter().map(|p| {
            let command = if p.command.trim().is_empty() { "shell de l'utilisateur".to_owned() } else { format!("{} {}", p.command.trim(), p.args.trim()).trim().to_owned() };
            (p.id, p.name.clone(), format!("{command} — {}", p.place.label().to_lowercase()))
        }).collect();
        let terminal_rows = profiles.len() + 1;
        // a profile chosen (Some(id)), or the settings (None)
        let mut open_terminal: Option<Option<u64>> = None;
        // the rows of the page of the tags: the tags (the tree, or what the field finds), and the
        // creation of what the field holds when it does not exist yet
        enum TagItem {
            Tag(usize),
            Create(Vec<String>),
        }
        let parts = tagsui_split(&st.tag_query);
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
        if on_tags {
            st.cursor = st.cursor.min(items.len().saturating_sub(1));
        }
        let typing = if on_templates { !st.note_name.is_empty() } else { !st.tag_query.is_empty() };
        let keys = o.grab_keys || st.focused;
        let (down, up, enter, escape, left, right, space, backspace) = if keys {
            ctx.input_mut(|i| {
                let n = Modifiers::NONE;
                (
                    i.consume_key(n, Key::ArrowDown),
                    i.consume_key(n, Key::ArrowUp),
                    i.consume_key(n, Key::Enter),
                    i.consume_key(n, Key::Escape),
                    on_sub && !typing && i.consume_key(n, Key::ArrowLeft),
                    !on_sub && query.is_empty() && i.consume_key(n, Key::ArrowRight),
                    on_tags && !typing && i.consume_key(n, Key::Space),
                    on_sub && !typing && i.consume_key(n, Key::Backspace),
                )
            })
        } else {
            (false, false, false, false, false, false, false, false)
        };
        let mut out = PaletteOut::default();
        let mut chosen: Option<usize> = None;
        let mut open_page: Option<SubPage> = None;
        let mut toggled: Option<(i64, bool)> = None;
        let mut create: Option<Vec<String>> = None;
        if on_terminals {
            if escape || left || backspace {
                st.sub = false;
                st.refocus = true;
            }
            if down {
                st.cursor = (st.cursor + 1).min(terminal_rows - 1);
            }
            if up {
                st.cursor = st.cursor.saturating_sub(1);
            }
            if enter {
                open_terminal = Some(profiles.get(st.cursor).map(|p| p.0));
            }
        } else if on_templates {
            if escape || left || backspace {
                st.sub = false;
                st.refocus = true;
            }
            if down {
                st.cursor = (st.cursor + 1).min(template_rows - 1);
            }
            if up {
                st.cursor = st.cursor.saturating_sub(1);
            }
            if enter {
                make_note = Some(st.cursor.checked_sub(1).and_then(|k| templates.get(k)).map(|(_, p)| p.clone()));
            }
        } else if on_tags {
            if escape {
                // Escape goes back to the actions
                st.sub = false;
                st.refocus = true;
            }
            if down {
                st.cursor = (st.cursor + 1).min(items.len().saturating_sub(1));
            }
            if up {
                st.cursor = st.cursor.saturating_sub(1);
            }
            if left || backspace {
                st.sub = false;
                st.refocus = true;
            }
            if enter || (space && !typing) {
                match items.get(st.cursor) {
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
            out.escape = escape;
            index = index.min(rows.len().saturating_sub(1));
            if down {
                index = (index + 1).min(rows.len().saturating_sub(1));
            }
            if up {
                index = index.saturating_sub(1);
            }
            if enter || right {
                match rows.get(index) {
                    Some(Row::Page(page)) => open_page = Some(*page),
                    Some(Row::Action(i)) if enter => chosen = Some(*i),
                    _ => {}
                }
            }
        }
        let shortcuts: Vec<String> = rows
            .iter()
            .map(|r| match r {
                Row::Action(i) => actions::ACTIONS[*i].shortcut.as_ref().map(|s| ctx.format_shortcut(s)).unwrap_or_default(),
                Row::Page(_) => "›".to_owned(),
            })
            .collect();
        let accent = self.accent_color();
        let page_size = o.size;
        let mut cursor = st.cursor;
        let mut tag_query = st.tag_query.clone();
        let mut go_back = false;
        let mut focused = false;
        let refocus = std::mem::take(&mut st.refocus);
        let highlight_main = o.grab_keys || st.focused;
        let dark = ctx.global_style().visuals.dark_mode;
        let (hover_fill, item_round) = (crate::sheets::color("hover_fill", dark).unwrap_or_default(), crate::sheets::number("item_rounding", dark));
        let select_fill = crate::sheets::select_fill(accent, dark);
        ui.set_width(page_size.x);
        let (area, _) = ui.allocate_exact_size(page_size, egui::Sense::hover());
        // the main page leaves to the left while the tags come in from the right, and back
        if slide < 1.0 {
            let mut page = ui.new_child(egui::UiBuilder::new().max_rect(area.translate(egui::vec2(-slide * area.width(), 0.0))));
            page.set_clip_rect(area);
            // a margin above and below the field: its focus ring is not cut by the edge of the page
            page.add_space(finder_style::scale::space(1));
            let edit = page.add(egui::TextEdit::singleline(&mut query).id(o.id.with("query")).hint_text("Rechercher une action…").desired_width(f32::INFINITY));
            if !on_sub && (o.autofocus || refocus) && !edit.has_focus() {
                edit.request_focus();
            }
            focused |= edit.has_focus();
            if edit.changed() {
                index = 0;
            }
            page.add_space(finder_style::scale::space(2));
            if rows.is_empty() {
                page.weak("Aucune action");
            }
            egui::ScrollArea::vertical().id_salt(o.id.with("actions")).max_height(page_size.y - 52.0).show(&mut page, |ui| {
                for (row, entry) in rows.iter().enumerate() {
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
                    if row == index && !on_sub && highlight_main {
                        ui.painter().rect_filled(rect, item_round, select_fill);
                        if down || up {
                            ui.scroll_to_rect(rect, None);
                        }
                    } else if r.hovered() {
                        ui.painter().rect_filled(rect, item_round, hover_fill);
                    }
                    let color = ui.visuals().text_color();
                    let (icon, label) = match entry {
                        Row::Page(SubPage::Tags) => ("tag", "Étiquettes"),
                        Row::Page(SubPage::Templates) => ("document", actions::NEW_NOTE),
                        Row::Page(SubPage::Terminals) => ("terminal", actions::OPEN_TERMINAL),
                        Row::Action(i) => (actions::ACTIONS[*i].icon, actions::ACTIONS[*i].label),
                    };
                    glyphs::image(glyphs::by_name(icon), 16.0, color).paint_at(ui, egui::Rect::from_center_size(rect.left_center() + egui::vec2(18.0, 0.0), egui::vec2(16.0, 16.0)));
                    ui.painter().text(rect.left_center() + egui::vec2(34.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(finder_style::scale::text::BODY), color);
                    let right_text = shortcuts[row].as_str();
                    ui.painter().text(rect.right_center() - egui::vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, right_text, egui::FontId::proportional(finder_style::scale::text::S), ui.visuals().weak_text_color());
                    if r.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        index = row;
                    }
                    if r.clicked() {
                        match entry {
                            Row::Page(page) => open_page = Some(*page),
                            Row::Action(i) => chosen = Some(*i),
                        }
                    }
                }
            });
        }
        let mut note_name = st.note_name.clone();
        if slide > 0.0 && st.page == SubPage::Templates {
            let mut page = ui.new_child(egui::UiBuilder::new().max_rect(area.translate(egui::vec2((1.0 - slide) * area.width(), 0.0))));
            page.set_clip_rect(area);
            page.horizontal(|ui| {
                ui.set_min_width(area.width() - 8.0);
                if glyphs::button(ui, glyphs::CHEVRON_LEFT, 14.0, false, "Retour (←)").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    go_back = true;
                }
                ui.label(RichText::new(actions::NEW_NOTE).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(RichText::new("↑↓  ↵ : créer  ←  Échap").small());
                });
            });
            page.add_space(finder_style::scale::space(1));
            let edit = page.add(egui::TextEdit::singleline(&mut note_name).id(o.id.with("note-name")).hint_text("Nom de la note (facultatif)").desired_width(f32::INFINITY));
            if on_templates && (o.autofocus || refocus) && !edit.has_focus() {
                edit.request_focus();
            }
            focused |= edit.has_focus();
            page.add_space(finder_style::scale::space(1));
            let folder = self.note_files.templates_dir();
            egui::ScrollArea::vertical().id_salt(o.id.with("templates")).max_height(page_size.y - 92.0).show(&mut page, |ui| {
                for n in 0..template_rows {
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
                    if n == cursor {
                        ui.painter().rect_filled(rect, item_round, select_fill);
                        if down || up {
                            ui.scroll_to_rect(rect, None);
                        }
                    } else if r.hovered() {
                        ui.painter().rect_filled(rect, item_round, hover_fill);
                    }
                    let (glyph, label) = match n.checked_sub(1).and_then(|k| templates.get(k)) {
                        None => ("document", "Note vide"),
                        Some((name, _)) => ("note", name.as_str()),
                    };
                    let color = ui.visuals().text_color();
                    glyphs::image(glyphs::by_name(glyph), 16.0, color).paint_at(ui, egui::Rect::from_center_size(egui::pos2(rect.left() + 18.0, rect.center().y), egui::vec2(16.0, 16.0)));
                    ui.painter().text(egui::pos2(rect.left() + 34.0, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(finder_style::scale::text::BODY), color);
                    if r.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        cursor = n;
                    }
                    if r.clicked() {
                        make_note = Some(n.checked_sub(1).and_then(|k| templates.get(k)).map(|(_, p)| p.clone()));
                    }
                }
                if templates.is_empty() {
                    ui.add_space(finder_style::scale::space(1));
                    ui.weak(format!("Aucun modèle dans {}", folder.display()));
                    ui.weak(RichText::new("Le dossier se règle dans Réglages › Notes").small());
                }
            });
        }
        if slide > 0.0 && st.page == SubPage::Terminals {
            let mut page = ui.new_child(egui::UiBuilder::new().max_rect(area.translate(egui::vec2((1.0 - slide) * area.width(), 0.0))));
            page.set_clip_rect(area);
            page.horizontal(|ui| {
                ui.set_min_width(area.width() - 8.0);
                if glyphs::button(ui, glyphs::CHEVRON_LEFT, 14.0, false, "Retour (←)").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    go_back = true;
                }
                ui.label(RichText::new(actions::OPEN_TERMINAL).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(RichText::new("↑↓  ↵ : ouvrir  ←  Échap").small());
                });
            });
            page.add_space(finder_style::scale::space(1));
            // no field on this page: the keys are read while the palette has them (`focused` is kept)
            focused |= st.focused && on_terminals;
            egui::ScrollArea::vertical().id_salt(o.id.with("terminals")).max_height(page_size.y - 40.0).show(&mut page, |ui| {
                for n in 0..terminal_rows {
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
                    if n == cursor {
                        ui.painter().rect_filled(rect, item_round, select_fill);
                        if down || up {
                            ui.scroll_to_rect(rect, None);
                        }
                    } else if r.hovered() {
                        ui.painter().rect_filled(rect, item_round, hover_fill);
                    }
                    let (glyph, label, detail) = match profiles.get(n) {
                        Some((_, name, detail)) => ("terminal", name.as_str(), detail.as_str()),
                        None => ("gear", "Configurer les terminaux…", "Réglages › Terminal : commande, arguments, dossier, position"),
                    };
                    let color = ui.visuals().text_color();
                    glyphs::image(glyphs::by_name(glyph), 16.0, color).paint_at(ui, egui::Rect::from_center_size(egui::pos2(rect.left() + 18.0, rect.center().y), egui::vec2(16.0, 16.0)));
                    ui.painter().text(egui::pos2(rect.left() + 34.0, rect.center().y - 7.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(finder_style::scale::text::BODY), color);
                    ui.painter().text(egui::pos2(rect.left() + 34.0, rect.center().y + 8.0), egui::Align2::LEFT_CENTER, detail, egui::FontId::proportional(finder_style::scale::text::S), ui.visuals().weak_text_color());
                    if r.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        cursor = n;
                    }
                    if r.clicked() {
                        open_terminal = Some(profiles.get(n).map(|p| p.0));
                    }
                }
                if profiles.is_empty() {
                    ui.add_space(finder_style::scale::space(1));
                    ui.weak("Aucun terminal : ajoutez-en un dans Réglages › Terminal");
                }
            });
        }
        if slide > 0.0 && st.page == SubPage::Tags {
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
            page.add_space(finder_style::scale::space(1));
            let edit = page.add(egui::TextEdit::singleline(&mut tag_query).id(o.id.with("tag-query")).hint_text("Chercher ou créer une étiquette (a/b/c)").desired_width(f32::INFINITY));
            if on_tags && (o.autofocus || refocus) && !edit.has_focus() {
                edit.request_focus();
            }
            focused |= edit.has_focus();
            if edit.changed() {
                cursor = 0;
            }
            page.add_space(finder_style::scale::space(1));
            if selection.is_empty() {
                page.weak("Aucun élément sélectionné : les cases sont inactives");
            }
            egui::ScrollArea::vertical().id_salt(o.id.with("tags")).max_height(page_size.y - 92.0).show(&mut page, |ui| {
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
                    ui.painter().text(egui::pos2(text_x, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(finder_style::scale::text::BODY), color);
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
        st.query = query;
        st.index = index;
        st.cursor = cursor;
        st.tag_query = tag_query;
        st.note_name = note_name;
        st.focused = focused;
        if let Some(page) = open_page {
            st.sub = true;
            st.page = page;
            st.cursor = 0;
            st.tag_query.clear();
            st.note_name.clear();
            st.refocus = true;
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
            st.tag_query.clear();
            st.cursor = 0;
        }
        if go_back {
            st.sub = false;
            st.refocus = true;
        }
        if let Some(template) = make_note {
            // the note is made and opened: the palette closes as when an action runs
            let name = std::mem::take(&mut st.note_name);
            if template.is_none() && name.trim().is_empty() {
                self.new_note();
            } else {
                self.new_note_from(template.as_deref(), &name);
            }
            st.sub = false;
            out.done = true;
        }
        if let Some(choice) = open_terminal {
            // the terminal opens (or the settings): the palette closes as when an action runs
            match choice {
                Some(profile) => self.open_terminal(profile, None),
                None => super::settings::request_page(&ctx, "terminal"),
            }
            st.sub = false;
            out.done = true;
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
        out.chosen = chosen;
        out
    }
}
