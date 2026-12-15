//! Methods of `FinderApp`: appearance (the state is in `mod.rs`).

use super::*;

impl FinderApp {
    pub fn accent_color(&self) -> egui::Color32 {
        // the primary color of the style sheet (`app.accent`) comes first
        if let Some(color) = crate::sheets::color("accent", self.applied_dark.unwrap_or(true)) {
            return egui::Color32::from_rgb(color.r(), color.g(), color.b());
        }
        self.accent_custom.map(|[r, g, b]| egui::Color32::from_rgb(r, g, b)).unwrap_or(ACCENTS[self.accent].1)
    }

    /// The theme shown: the one chosen, or the one of the system
    pub fn shown_dark(&self, ctx: &egui::Context) -> bool {
        match self.theme {
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
            ThemeChoice::System => ctx.system_theme().map_or_else(|| ctx.global_style().visuals.dark_mode, |t| t == egui::Theme::Dark),
        }
    }

    pub fn apply_theme(&mut self, ctx: &egui::Context) {
        ctx.set_theme(match self.theme {
            ThemeChoice::System => egui::ThemePreference::System,
            ThemeChoice::Light => egui::ThemePreference::Light,
            ThemeChoice::Dark => egui::ThemePreference::Dark,
        });
        let accent = self.accent_color();
        let shown = self.shown_dark(ctx);
        self.applied_dark = Some(shown);
        // the opacity of each glass is its own setting, whatever is behind
        let mode = Some(style::GlassMode::Full);
        // the glass levels of the style sheet (for the theme shown), else those of the framework
        let levels = style::GlassLevels {
            scale: crate::sheets::try_number("glass_opacity", shown).unwrap_or(style::GlassLevels::DEFAULT.scale),
            central: crate::sheets::try_number("glass_central", shown).or(style::GlassLevels::DEFAULT.central),
            dock: crate::sheets::try_number("glass_dock", shown).or(style::GlassLevels::DEFAULT.dock),
            sidebar: crate::sheets::try_number("glass_sidebar", shown).or(style::GlassLevels::DEFAULT.sidebar),
            bars: crate::sheets::try_number("glass_bars", shown).or(style::GlassLevels::DEFAULT.bars),
            ..style::GlassLevels::DEFAULT
        };
        // the least opacity of what holds text, whatever the glass levels say (0 lets any glass through)
        style::set_text_floor(crate::sheets::try_number("glass_floor", shown).unwrap_or(style::DEFAULT_TEXT_FLOOR));
        style::set_image_floor(crate::sheets::try_number("glass_floor_image", shown).unwrap_or(style::DEFAULT_IMAGE_FLOOR));
        if let Ok(mut state) = style::THEME.lock() {
            *state = style::ThemeState { accent: Some(accent), glass: mode, levels, tint: None };
        }
        // the base style: the accent and the glass
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let mut s = style::default_style(theme);
            match mode {
                Some(mode) => style::modern_glass_style(&mut s, None, accent, mode, levels),
                None => style::accent_style(&mut s, accent),
            }
            ctx.set_style_of(theme, s);
        }
        // the tokens of the style sheet, over the accent and the glass (it resets what a previous one gave)
        crate::sheets::apply(ctx);
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let mut s = (*ctx.style_of(theme)).clone();
            // the danger of the sheet ("danger" of the "app" section) is the color of the destructive buttons
            if let Some(danger) = crate::sheets::color("danger", theme == egui::Theme::Dark) {
                s.visuals.error_fg_color = danger;
            }
            // the accent the user chose wins over the selection color of the sheet (the active buttons of the bars read it)
            if self.accent_custom.is_some() || self.accent != 0 {
                style::accent_style(&mut s, accent);
            }
            // the size of the texts of the interface: every size of the style follows the body one (14)
            let scale = self.font_size / 14.0;
            if (scale - 1.0).abs() > 0.001 {
                for font in s.text_styles.values_mut() {
                    font.size *= scale;
                }
            }
            // the advanced settings: over the sheet
            {
                let dark = theme == egui::Theme::Dark;
                let adv = self.looks[dark as usize].regions.get("advanced");
                let color = |key: &str| adv.and_then(|m| m.get(key)).and_then(|v| v.as_str()).and_then(finder_notes::property_set::parse_hex_loose).map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a));
                let number = |key: &str| adv.and_then(|m| m.get(key)).and_then(|v| v.as_f64()).map(|v| v as f32);
                if let Some(c) = color("field_bg") {
                    s.visuals.extreme_bg_color = c;
                }
                if let Some(c) = color("hover") {
                    s.visuals.widgets.hovered.weak_bg_fill = c;
                    s.visuals.widgets.hovered.bg_fill = c;
                }
                if let Some(r) = number("widget_round") {
                    let r = egui::CornerRadius::same(r.round().clamp(0.0, 40.0) as u8);
                    for state in [&mut s.visuals.widgets.noninteractive, &mut s.visuals.widgets.inactive, &mut s.visuals.widgets.hovered, &mut s.visuals.widgets.active, &mut s.visuals.widgets.open] {
                        state.corner_radius = r;
                    }
                }
                if let Some(r) = number("popup_round") {
                    let r = egui::CornerRadius::same(r.round().clamp(0.0, 40.0) as u8);
                    s.visuals.window_corner_radius = r;
                    s.visuals.menu_corner_radius = r;
                }
                crate::sheets::set_user_select(dark, color("select"));
            }
            if let Some([r, g, b, _]) = self.looks[(theme == egui::Theme::Dark) as usize].text.as_deref().and_then(finder_notes::property_set::parse_hex_loose) {
                s.visuals.override_text_color = Some(Color32::from_rgb(r, g, b));
            }
            ctx.set_style_of(theme, s);
        }
        self.terminals.apply_sheet();
        dock::apply_dock_defaults();
        self.apply_user_look(shown);
        for dark in [false, true] {
            if let Some(size) = self.file_name_font_size {
                finder_files::files::update_name_size(dark, Some(size));
            }
            if let Some(size) = self.tab_title_font_size {
                finder_widgets::tabs::update_tokens(dark, false, |t| t.font_size = Some(size));
                finder_widgets::tabs::update_tokens(dark, true, |t| t.font_size = Some(size));
            }
            if let Some(size) = self.section_font_size {
                finder_widgets::section::update_tokens(dark, |t| t.font_size = Some(size));
            }
            if let Some(size) = self.breadcrumb_font_size {
                finder_files::path::update_breadcrumb_size(dark, Some(size));
            }
            if let Some(size) = self.list_icon_size {
                finder_files::files::update_list_icon_size(dark, Some(size));
            }
            if let Some(size) = self.tree_icon_size {
                finder_files::files::update_tree_icon_size(dark, Some(size));
            }
        }
    }

    /// What the user chose for the shell and for the boxes in this theme goes to the core (the style sheet gives the rest)
    pub(crate) fn apply_user_look(&self, dark: bool) {
        let look = &self.looks[dark as usize];
        finder_shell::shell::set_user(look.shell_tokens());
        finder_shell::layout::with_rules(|rules| {
            rules.active = true;
            rules.regions = look.regions.iter().filter(|(name, _)| name.as_str() != "colors" && name.as_str() != "advanced").map(|(name, values)| (name.clone(), Look::region_tokens(values))).collect();
            // the colors chosen for the disposition: the regions that share one take it
            let color = |key: &str| {
                look.regions
                    .get("colors")
                    .and_then(|m| m.get(key))
                    .and_then(|v| v.as_str())
                    .and_then(finder_notes::property_set::parse_hex_loose)
                    .map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
            };
            let by_region: &[(&str, &str)] = match finder_shell::layout::disposition() {
                finder_shell::layout::Disposition::Split => &[("sidebar", "split_side"), ("topbar", "split_body"), ("bottombar", "split_body"), ("dock", "split_body")],
                _ => &[("sidebar", "bars"), ("topbar", "bars"), ("bottombar", "bars"), ("dock", "docks")],
            };
            for (region, key) in by_region {
                if let Some(sheet) = color(key) {
                    rules.regions.entry((*region).to_owned()).or_default().sheet = Some(sheet);
                }
            }
        });
        // the fill of the segmented controls and of the popups
        let chosen = |key: &str| {
            look.regions.get("colors").and_then(|m| m.get(key)).and_then(|v| v.as_str()).and_then(finder_notes::property_set::parse_hex_loose).map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
        };
        finder_widgets::segmented::set_fill(dark, chosen("controls"));
        if let Some(fill) = chosen("popups") {
            finder_style::popup_style::update_tokens(dark, |t| {
                (t.dropdown_fill, t.menu_fill, t.tooltip_fill, t.window_fill) = (Some(fill), Some(fill), Some(fill), Some(fill));
            });
        }
        if let Some(dock) = look.regions.get("dock") {
            // the tabs have the rounding of the docks (the setting, else the one of the look, else the old radius of the tabs)
            let radius = finder_shell::layout::dock_round()
                .or_else(|| dock.get("rounding").and_then(|value| value.as_f64()).map(|value| value as f32))
                .or_else(|| dock.get("tab_radius").and_then(|value| value.as_f64()).map(|value| value as f32));
            let inactive_fill = dock.get("tab_inactive_fill").and_then(|v| v.as_str()).and_then(finder_notes::property_set::parse_hex_loose).map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a));
            let outline = dock.get("tab_outline").and_then(|value| value.as_str()).and_then(finder_widgets::tabs::TabOutline::parse);
            finder_widgets::tabs::update_tokens(dark, false, |tokens| {
                if let Some(radius) = radius {
                    tokens.radius = Some(radius);
                }
                if let Some(outline) = outline {
                    tokens.outline = Some(outline);
                }
                if let Some(fill) = inactive_fill {
                    tokens.inactive_fill = Some(fill);
                }
            });
        }
    }

    /// Light, dark or the system theme, and the gear that opens the settings window: the four cells of one segmented control
    pub(crate) fn theme_control(&mut self, ui: &mut egui::Ui) {
        // one button in the toolbar: its menu chooses the theme and opens the settings
        let icon = match self.theme {
            ThemeChoice::Light => glyphs::SUN,
            ThemeChoice::Dark => glyphs::MOON,
            ThemeChoice::System => glyphs::THEME_SYSTEM,
        };
        let button = glyphs::segmented(ui, "theme", 16.0, &[glyphs::cell(icon, false, "Thème, onglets du dock et réglages")]);
        let before = self.theme;
        egui::Popup::menu(&button.responses[0]).style(finder_style::style::menu_style()).show(|ui| {
            for (choice, label, glyph) in [
                (ThemeChoice::Light, "Clair\t⌘7", glyphs::SUN),
                (ThemeChoice::Dark, "Sombre\t⌘8", glyphs::MOON),
                (ThemeChoice::System, "Thème du système\t⌘9", glyphs::THEME_SYSTEM),
            ] {
                let (name, keys) = label.split_once('\t').unwrap_or((label, ""));
                let tint = ui.visuals().text_color();
                let item = egui::Button::image_and_text(glyphs::image(glyph, 14.0, tint), name).selected(self.theme == choice).shortcut_text(keys);
                if ui.add(item).clicked() {
                    self.theme = choice;
                    ui.close();
                }
            }
            ui.separator();
            // the tabs of the dock: an open eye for a tab shown, a closed one for a tab taken away; a click shows or
            // hides it and the menu stays open (several in a row)
            ui.label(RichText::new("Onglets du dock").small().weak());
            if let Some(tree) = self.dock.as_mut() {
                let weak = ui.visuals().weak_text_color();
                let strong = ui.visuals().text_color();
                for pane in crate::dock::tabs() {
                    let shown = crate::dock::has(tree, pane);
                    let eye = glyphs::image(glyphs::by_name(if shown { "eye" } else { "eye-off" }), 14.0, if shown { strong } else { weak });
                    let text = if shown { RichText::new(pane.title()) } else { RichText::new(pane.title()).color(weak) };
                    let item = ui.add(egui::Button::image_and_text(eye, text).frame_when_inactive(false));
                    if finder_widgets::a11y::toggle(item, &format!("{} : {}", pane.title(), if shown { "masquer" } else { "afficher" }), shown).clicked() {
                        crate::dock::toggle(tree, pane);
                    }
                }
            }
            ui.separator();
            let tint = ui.visuals().text_color();
            if ui.add(egui::Button::image_and_text(glyphs::image(glyphs::by_name("gear"), 14.0, tint), "Réglages…").shortcut_text("⌘,")).clicked() {
                super::settings::request_open(ui.ctx());
                ui.close();
            }
            if ui.add(egui::Button::image_and_text(glyphs::image(glyphs::by_name("help"), 14.0, tint), "Aide").shortcut_text("F1")).clicked() {
                self.show_help("", None);
                ui.close();
            }
        });
        if before != self.theme {
            self.apply_theme(ui.ctx());
        }
    }

    /// The rows of a page of the settings window (`page`), or the rows of every page that match `query` (a search
    /// over the name, the group and the description). One card for each group, under its title. A setting is
    /// added by adding a row to `appearance_rows` (and its change to `apply_appearance`): the page and the search
    /// find it by itself
    pub fn settings_rows(&mut self, ui: &mut egui::Ui, page: &str, query: &str) {
        let style = ui.style().clone();
        let dark = ui.visuals().dark_mode;
        let query = query.trim().to_lowercase();
        let found = |r: &finder_notes::property_set::Property| {
            let label = super::settings::page_label(settings_page_of(&r.id)).to_lowercase();
            [&r.name, &r.group, &r.description].iter().any(|t| t.to_lowercase().contains(&query)) || label.contains(&query)
        };
        let rows: Vec<_> = self
            .appearance_rows(dark, &style)
            .into_iter()
            .filter(|r| if query.is_empty() { settings_page_of(&r.id) == page } else { found(r) })
            .collect();
        if rows.is_empty() {
            ui.label(RichText::new("Aucun réglage trouvé.").weak());
            return;
        }
        // the sections: the group of a row, with the page in front of it in a search
        let section_of = |r: &finder_notes::property_set::Property| {
            let group = if r.group.trim().is_empty() { "Général" } else { r.group.trim() };
            if query.is_empty() { group.to_owned() } else { format!("{} › {group}", super::settings::page_label(settings_page_of(&r.id))) }
        };
        let mut sections: Vec<String> = Vec::new();
        for r in &rows {
            let name = section_of(r);
            if !sections.contains(&name) {
                sections.push(name);
            }
        }
        // a page of one group needs no title
        let titled = sections.len() > 1 || !query.is_empty();
        let mut changes = Vec::new();
        for section in &sections {
            let group: Vec<_> = rows.iter().filter(|r| &section_of(r) == section).cloned().collect();
            if titled {
                ui.add_space(10.0);
                ui.label(RichText::new(section.to_uppercase()).small().weak());
                ui.add_space(2.0);
            }
            changes.extend(self.settings_card(ui, &group, dark));
        }
        for change in changes {
            self.apply_appearance(ui, dark, change);
        }
    }

    /// The rows given, in one card (the changes are returned, not applied)
    pub(crate) fn settings_card(&mut self, ui: &mut egui::Ui, rows: &[finder_notes::property_set::Property], dark: bool) -> Vec<finder_notes::property_set::Change> {
        self.settings_card_with(ui, rows, dark, true)
    }

    /// The rows given in one card; `flat` false shows the groups of the rows under a header that folds
    pub(crate) fn settings_card_with(&mut self, ui: &mut egui::Ui, rows: &[finder_notes::property_set::Property], dark: bool, flat: bool) -> Vec<finder_notes::property_set::Change> {
        use finder_notes::property_set::{property_set, PropertySetOptions};
        let mut options = PropertySetOptions::new(egui::Id::unique("settings-set"));
        // one key for every card of the page: they share one state, and a key that changed from one card to the next would
        // clear at each frame what is being typed and the color pickers
        options.key = if dark { "dark" } else { "light" }.to_owned();
        options.toolbar = false;
        options.description = false;
        options.empty_text = "Aucun réglage".to_owned();
        options.row_height = 28.0;
        options.flat = flat;
        // the page scrolls as a whole: no scroll area in a card
        options.inline = true;
        let mut changes = Vec::new();
        egui::Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                changes = property_set(ui, &mut self.appearance_set, rows, &options);
            });
        changes
    }

    /// The rows of the groups given (a title and the ids of its rows), in one card: each group has its header, that folds
    pub(crate) fn settings_groups(&mut self, ui: &mut egui::Ui, groups: &[(&str, &[&str])]) {
        let style = ui.style().clone();
        let dark = ui.visuals().dark_mode;
        let all = self.appearance_rows(dark, &style);
        let mut rows = Vec::new();
        for (title, ids) in groups {
            for id in *ids {
                if let Some(row) = all.iter().find(|r| r.id == *id) {
                    let mut row = row.clone();
                    row.group = (*title).to_owned();
                    rows.push(row);
                }
            }
        }
        let changes = self.settings_card_with(ui, &rows, dark, false);
        for change in changes {
            self.apply_appearance(ui, dark, change);
        }
    }

    pub(crate) fn appearance_rows(&self, dark: bool, style: &egui::Style) -> Vec<finder_notes::property_set::Property> {
        use finder_notes::property_set::{to_hex, Kind, PropOption, Property};
        let look = &self.looks[dark as usize];
        let theme = if dark { "thème sombre" } else { "thème clair" };
        let mut rows: Vec<Property> = Vec::new();
        {
            use finder_shell::layout::Disposition;
            let options = [
                (Disposition::Unified, "Unifié : barre latérale et barres ensemble, contenu à part"),
                (Disposition::Split, "Découpé : barre latérale, puis le reste de l'application"),
                (Disposition::Disjoint, "Disjoint : barre latérale, barres et contenu séparés"),
            ]
            .into_iter()
            .map(|(d, label)| PropOption { id: d.name().into(), label: label.into(), color: None })
            .collect();
            let mut p = Property::new("layout.disposition", "Disposition", Kind::Choice { options, multiple: false, open: false });
            p.group = "Disposition".to_owned();
            p.selected = vec![finder_shell::layout::disposition().name().to_owned()];
            p.description = "Comment les boîtes de la fenêtre sont assemblées (les couleurs par zone suivent)".to_owned();
            rows.push(p);
        }
        let mut add = |id: &str, name: &str, group: &str, kind: Kind, value: String, description: &str| {
            let mut p = Property::new(id, name, kind);
            p.group = group.to_owned();
            p.value = value;
            p.description = description.to_owned();
            rows.push(p);
        };
        let range = |min: f64, max: f64| Kind::Range { min, max, integer: true };
        add("accent", "Accent", "Général", Kind::Color { alpha: false }, to_hex(self.accent_color(), false), "La couleur de la sélection, des liens et des onglets actifs");
        if cfg!(windows) {
            add("blue", "Dossiers bleus", "Général", Kind::Bool, if self.blue_folders { "1" } else { "0" }.to_owned(), "Les dossiers de Windows dans le bleu du Finder, pas dans le jaune de l'Explorateur");
        }
        // the notes (markdown): kept between two runs
        let on = |b: bool| if b { "1" } else { "0" }.to_owned();
        add("notes.numbers", "Numéroter les titres", "Notes", Kind::Bool, on(crate::notes::heading_numbers()), "Les numéros (1, 1.1, 1.2...) sont dans la marge, le texte de la note n'est pas modifié");
        add("notes.fold", "Sections repliables", "Notes", Kind::Bool, on(crate::notes::fold_sections()), "Un chevron dans la marge replie la section d'un titre");
        add("notes.block", "Bloc Propriétés dans la note", "Notes", Kind::Bool, on(crate::notes::properties_block()), "Les propriétés en tête de la note, en plus du volet Propriétés (elles y sont toujours quand les volets sont masqués)");
        add("notes.narrow", "Colonne 640 px", "Notes", Kind::Bool, on(crate::notes::narrow_column()), "Le texte des notes est dans une colonne de 640 points, centrée");
        add("notes.scroll", "Défiler si ça dépasse", "Notes", Kind::Bool, on(crate::notes::scroll_overflow()), "Un tableau ou un bloc plus large que la colonne défile sur le côté au lieu de se réduire");
        add("dock.tabs", "Barre d'onglets toujours visible", "Général", Kind::Bool, on(dock::always_show_tabs()), "Montre la barre d'onglets même pour un seul dossier ou fichier, pour le repérer et le glisser vers une division");
        add("notes.toc", "Sommaire flottant", "Notes", Kind::Bool, on(crate::notes::floating_toc()), "Une icône en haut à gauche d’une note ou d’un PDF, un trait par titre : au survol, sa table des matières jusqu’au niveau 3 (les signets d’un PDF)");
        // the daily note and the templates: the folders typed or chosen, empty for the default one
        {
            let files = &self.note_files;
            let journal = "Note journalière et modèles";
            let shown = |dir: PathBuf| format!("Vide : {}", dir.display());
            let daily_default = shown(NoteFiles::default().daily_dir());
            let templates_default = shown(NoteFiles::default().templates_dir());
            add("notes.daily_folder", "Dossier des notes journalières", journal, Kind::Text, files.daily_folder.clone(), &daily_default);
            add("notes.daily_pick", "", journal, Kind::Action { label: "Choisir le dossier…".into() }, String::new(), "Le dossier des notes journalières, dans le sélecteur du système");
            add("notes.daily_format", "Nom de la note journalière", journal, Kind::Text, files.daily_format.clone(), "Un format de date : YYYY-MM-DD (vide), dddd D MMMM YYYY ; un / fait des sous-dossiers (YYYY/MM/YYYY-MM-DD)");
            let mut options = vec![PropOption { id: String::new(), label: "Aucun".into(), color: None }];
            options.extend(self.note_templates().into_iter().map(|(name, _)| PropOption { id: name.clone(), label: name, color: None }));
            let mut p = Property::new("notes.daily_template", "Modèle de la note journalière", Kind::Choice { options, multiple: false, open: false });
            p.group = journal.to_owned();
            p.selected = vec![files.daily_template.clone()];
            p.description = "Un fichier du dossier des modèles ; sans modèle, la note commence par la date".to_owned();
            rows.push(p);
            let mut add = |id: &str, name: &str, kind: Kind, value: String, description: &str| {
                let mut p = Property::new(id, name, kind);
                p.group = journal.to_owned();
                p.value = value;
                p.description = description.to_owned();
                rows.push(p);
            };
            add("notes.templates_folder", "Dossier des modèles", Kind::Text, files.templates_folder.clone(), &templates_default);
            add("notes.templates_pick", "", Kind::Action { label: "Choisir le dossier…".into() }, String::new(), "Les modèles sont les fichiers .md de ce dossier : {{title}}, {{date}}, {{time}}, {{date:dddd D MMMM YYYY}} y sont remplacés");
        }
        // the style sheets (tokens of both themes and the look of the app, see assets/style_sheets)
        let sheets = crate::sheets::names();
        if !sheets.is_empty() {
            let mut options = vec![PropOption { id: "-".into(), label: "Aucune".into(), color: None }];
            options.extend(sheets.iter().map(|n| PropOption { id: n.clone(), label: n.clone(), color: None }));
            let mut p = Property::new("sheet", "Feuille de style", Kind::Choice { options, multiple: false, open: false });
            p.group = "Général".to_owned();
            p.selected = vec![if self.sheet.is_empty() { "-".to_owned() } else { self.sheet.clone() }];
            p.description = "Les jetons de style d'un fichier de assets/style_sheets: couleurs, coins, popups, marges des boutons".to_owned();
            rows.push(p);
        }
        // the fonts: one for the interface, one for the terminal
        let installed = installed_fonts();
        let mut options = vec![PropOption { id: "0".into(), label: "Par défaut".into(), color: None }];
        options.extend(installed.iter().enumerate().map(|(i, (name, _))| PropOption { id: (i + 1).to_string(), label: name.clone(), color: None }));
        let chosen = |font: &Option<PathBuf>| font.as_ref().and_then(|p| installed.iter().position(|(_, f)| f == p)).map_or(0, |i| i + 1);
        let mut font_row = |id: &str, name: &str, font: &Option<PathBuf>| {
            let mut p = Property::new(id, name, Kind::Choice { options: options.clone(), multiple: false, open: false });
            p.group = "Polices".to_owned();
            p.selected = vec![chosen(font).to_string()];
            rows.push(p);
        };
        font_row("font.ui", "Police", &self.font_ui);
        #[cfg(feature = "terminal")]
        font_row("font.terminal", "Terminal", &self.font_terminal);
        {
            let current = self.looks[dark as usize].text.clone().unwrap_or_else(|| finder_notes::property_set::to_hex(style.visuals.text_color(), false));
            let mut p = Property::new("font.text_color", &format!("Couleur du texte ({theme})"), Kind::Color { alpha: false });
            p.group = "Polices".to_owned();
            p.value = current;
            p.description = "La couleur de tous les textes de l'interface dans ce thème".to_owned();
            rows.push(p);
        }
        let mut size_row = |id: &str, name: &str, value: f32, min: f64, max: f64| {
            let mut p = Property::new(id, name, range(min, max));
            p.group = "Polices".to_owned();
            p.value = format!("{}", value.round() as i64);
            p.unit = " pt".to_owned();
            rows.push(p);
        };
        size_row("font.ui_size", "Taille générale", self.font_size, 9.0, 24.0);
        #[cfg(feature = "terminal")]
        size_row("font.terminal_size", "Taille du terminal", self.terminal_font_size, 8.0, 30.0);
        let body_size = egui::TextStyle::Body.resolve(style).size;
        let file_name_size = self.file_name_font_size.or(finder_files::files::name_size(dark)).unwrap_or(body_size);
        let tab_title_size = self
            .tab_title_font_size
            .or(finder_widgets::tabs::tokens(dark, false).font_size)
            .unwrap_or_else(|| egui::TextStyle::Small.resolve(style).size);
        let section_size = self
            .section_font_size
            .or(finder_widgets::section::tokens(dark).font_size)
            .unwrap_or_else(|| finder_widgets::section::look(style).font_size);
        let breadcrumb_size = self.breadcrumb_font_size.or(finder_files::path::breadcrumb_size(dark)).unwrap_or(body_size);
        let info_size = self.info_font_size.unwrap_or(body_size);
        size_row("font.files_size", "Noms de fichiers et dossiers", file_name_size, 8.0, 24.0);
        size_row("font.tabs_size", "Titres des onglets", tab_title_size, 8.0, 24.0);
        size_row("font.sections_size", "Sections de la barre latérale", section_size, 8.0, 24.0);
        size_row("font.breadcrumb_size", "Fil d’Ariane", breadcrumb_size, 8.0, 24.0);
        size_row("font.info_size", "Informations des barres inférieures", info_size, 8.0, 18.0);
        let mut icon_rows = |id: &str, name: &str, value: f32, min: f64, max: f64| {
            let mut p = Property::new(id, name, range(min, max));
            p.group = "Fichiers".to_owned();
            p.value = format!("{}", value.round() as i64);
            p.unit = " px".to_owned();
            rows.push(p);
        };
        icon_rows("files.tree_icon_size", "Icônes de l’arbre", self.tree_icon_size.unwrap_or_else(|| finder_files::files::tree_icon_size(dark)), 12.0, 64.0);
        icon_rows("files.list_icon_size", "Icônes de la liste", self.list_icon_size.unwrap_or_else(|| finder_files::files::list_icon_size(dark)), 12.0, 64.0);
        icon_rows("files.icon_view_size", "Icônes de la vue en icônes", self.icon_view_size.unwrap_or(crate::views::ICON_SIZE), 16.0, 256.0);
        let icon_view = "Vue en icônes";
        let mut p = Property::new("files.thumbnails", "Miniatures", Kind::Bool);
        p.group = icon_view.to_owned();
        p.value = on(self.icon_thumbnails);
        p.description = "Les miniatures des images, des SVG et des PDF à la place de l'icône du système (les .vues aussi)".to_owned();
        rows.push(p);
        let filter_options = finder_files::kinds::KINDS.iter().map(|(kind, _, label)| PropOption { id: kind.key().into(), label: (*label).into(), color: None }).collect();
        let mut p = Property::new("files.icon_filter", "Filtrer par type", Kind::Choice { options: filter_options, multiple: true, open: false });
        p.group = icon_view.to_owned();
        p.selected = self.icon_filter.iter().map(|k| k.key().to_owned()).collect();
        p.description = "N'affiche que ces types (aucun coché : tout)".to_owned();
        rows.push(p);
        let group_options = [("none", "Aucun"), ("kind", "Type"), ("modified", "Date de modification")]
            .into_iter()
            .map(|(id, label)| PropOption { id: id.into(), label: label.into(), color: None })
            .collect();
        let mut p = Property::new("files.icon_group", "Grouper par", Kind::Choice { options: group_options, multiple: false, open: false });
        p.group = icon_view.to_owned();
        p.selected = vec![match self.icon_group {
            finder_files::kinds::GroupBy::None => "none",
            finder_files::kinds::GroupBy::Kind => "kind",
            finder_files::kinds::GroupBy::Modified => "modified",
        }
        .to_owned()];
        rows.push(p);
        // the shell and the boxes of the theme shown, with the names of the tokens
        let shell = finder_shell::shell::effective(dark);
        let back = format!("Fond ({theme})");
        let (kind, current) = match &shell.background {
            finder_shell::shell::Background::Backdrop(name) => ("backdrop", name.clone()),
            finder_shell::shell::Background::Image(_) => ("image", "image".to_owned()),
            finder_shell::shell::Background::None => ("none", "none".to_owned()),
        };
        let current_material = current.clone();
        let (kind, current) = if look.image_wanted && kind != "image" { ("image", "image".to_owned()) } else { (kind, current) };
        let backdrop_modes = if cfg!(target_os = "macos") {
            MACOS_BACKDROP_MODES
        } else if cfg!(target_os = "windows") {
            WINDOWS_BACKDROP_MODES
        } else {
            &[]
        };
        let mut modes: Vec<PropOption> = backdrop_modes
            .iter()
            .map(|(id, label)| PropOption { id: (*id).into(), label: (*label).into(), color: None })
            .collect();
        modes.push(PropOption { id: "image".into(), label: "Image".into(), color: None });
        modes.push(PropOption { id: "none".into(), label: "Aucun".into(), color: None });
        let mut p = Property::new("shell.background", "Fond", Kind::Choice { options: modes, multiple: false, open: false });
        p.group = back.clone();
        p.selected = vec![current];
        p.description = "shell.background : la vitre du système, une image ou rien".to_owned();
        rows.push(p);
        // the source of the background: a material of the system, or a manual one (a picture and a base color)
        let system = kind == "backdrop";
        let source = |id: &str, label: &str| PropOption { id: id.into(), label: label.into(), color: None };
        let mut p = Property::new("bg.source", "Source", Kind::Choice { options: vec![source("system", "Système"), source("manual", "Manuel")], multiple: false, open: false });
        p.group = back.clone();
        p.selected = vec![if system { "system" } else { "manual" }.to_owned()];
        p.description = "Un matériau du système, ou une image et une couleur de base".to_owned();
        rows.push(p);
        if system && !backdrop_modes.is_empty() {
            let options = backdrop_modes.iter().map(|(id, label)| source(id, label)).collect();
            let mut p = Property::new("bg.material", "Matériau", Kind::Choice { options, multiple: false, open: false });
            p.group = back.clone();
            p.selected = vec![current_material.clone()];
            p.description = "Le matériau du système derrière la fenêtre (shell.background)".to_owned();
            rows.push(p);
        }
        let add = |rows: &mut Vec<Property>, id: &str, name: &str, group: &str, kind: Kind, value: String, description: &str| {
            let mut p = Property::new(id, name, kind);
            p.group = group.to_owned();
            p.value = value;
            p.description = description.to_owned();
            rows.push(p);
        };
        // the picture can be typed for an image, and when there is no background yet (Manual source)
        if kind == "image" || kind == "none" {
            let path = match &shell.background {
                finder_shell::shell::Background::Image(path) => path.clone(),
                _ => String::new(),
            };
            let label = Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Choisir une image…".to_owned());
            let note = if path.is_empty() { "Choisir l'image du fond dans un sélecteur de fichier".to_owned() } else { path };
            add(&mut rows, "shell.browse", "Image", &back, Kind::Action { label }, String::new(), &note);
            if let Some(chosen) = self.selected.iter().next().filter(|p| is_image(p)) {
                let name = chosen.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                add(&mut rows, "shell.pick", "Utiliser la sélection", &back, Kind::Action { label: name }, String::new(), "");
            }
        }
        let tint = shell.tint.unwrap_or(Color32::TRANSPARENT);
        add(&mut rows, "shell.effect.tint", "Teinte", &back, Kind::Color { alpha: true }, to_hex(tint, true), "shell.effect.tint : un voile sous le contenu, son opacité est sa force");
        let float = |min: f64, max: f64| Kind::Range { min, max, integer: false };
        for (key, name, min, max, value) in [
            ("opacity", "Opacité", 0.0, 1.0, shell.opacity),
            ("blur", "Flou", 0.0, 40.0, shell.blur),
            ("luminance", "Luminance", 0.0, 3.0, shell.luminance),
            ("contrast", "Contraste", 0.0, 2.0, shell.contrast),
            ("saturation", "Saturation", 0.0, 2.0, shell.saturation),
            ("transparency", "Transparence des boîtes", 0.0, 1.0, shell.transparency),
        ] {
            add(&mut rows, &format!("shell.effect.{key}"), name, &back, float(min, max), format!("{value:.2}"), &format!("shell.effect.{key}"));
        }
        add(&mut rows, "shell.window_shadow", "Ombre de la fenêtre", &back, Kind::Bool, if shell.window_shadow { "1" } else { "0" }.to_owned(), "shell.window_shadow");
        add(&mut rows, "shell.controls.offset.x", "Boutons de fenêtre : ajustement horizontal", &back, range(-20.0, 40.0), format!("{:.0}", shell.controls_offset.x), "Ajoute à la place calculée (l'espace autour des blocs) : shell.controls.offset");
        add(&mut rows, "shell.controls.offset.y", "Boutons de fenêtre : ajustement vertical", &back, range(-10.0, 20.0), format!("{:.0}", shell.controls_offset.y), "shell.controls.offset");
        // the blocks: one spacing, one rounding (the window and the tabs follow it), one outline, and the colors that
        // depend on the disposition (the sheet gives the ones nothing was chosen for)
        let blocks = format!("Blocs ({theme})");
        let dock_now = finder_shell::layout::resolve_for("dock", Some(dark));
        let gap_now = finder_shell::layout::block_gap().unwrap_or(dock_now.gap);
        add(&mut rows, "block.gap", "Espacement", &blocks, range(0.0, finder_shell::layout::MAX_GAP.into()), format!("{gap_now:.0}"), "Entre deux blocs, et entre les blocs et la fenêtre quand ils sont séparés ; dans le dock, entre les panes");
        let round_now = finder_shell::layout::block_round().or_else(|| finder_shell::sheet::layout_rounding("sidebar", dark)).unwrap_or(12.0);
        add(&mut rows, "block.round", "Arrondi des barres", &blocks, range(0.0, finder_shell::layout::MAX_ROUND.into()), format!("{round_now:.0}"), "La barre latérale, la barre d'outils et la barre d'état ; la fenêtre le suit (arrondi + espace autour). Carrées en Unifié, et en Découpé sauf dans les angles");
        let dock_round_now = finder_shell::layout::dock_round().or_else(|| finder_shell::sheet::layout_rounding("dock", dark)).unwrap_or(12.0);
        add(&mut rows, "dock.round", "Arrondi des docks", &blocks, range(0.0, finder_shell::layout::MAX_ROUND.into()), format!("{dock_round_now:.0}"), "Le dock central, le dock de droite et leurs onglets (layout.dock.rounding, tabs.radius). Gardent leur arrondi en Découpé");
        let (inactive_width, inactive_color) = self.outline(&visuals_of(dark), false);
        let (active_width, active_color) = self.outline(&visuals_of(dark), true);
        let bar_now = finder_shell::layout::resolve_for("sidebar", Some(dark)).outline;
        add(&mut rows, "bars.line.width", "Épaisseur du contour des barres", &blocks, float(0.0, 6.0), format!("{:.1}", bar_now.width), "Barre latérale, barre d'outils et barre d'état : layout.<région>.outline_width. Visible en Séparé seulement (pas de contour en Unifié et en Découpé)");
        add(&mut rows, "bars.line.color", "Couleur du contour des barres", &blocks, Kind::Color { alpha: true }, to_hex(bar_now.color, true), "layout.<région>.outline_color");
        add(&mut rows, "line.width", "Épaisseur du contour des docks", &blocks, float(0.0, 6.0), format!("{inactive_width:.1}"), "Les docks qui n'ont pas le focus : layout.dock.outline_width et tabs.inactive_stroke");
        add(&mut rows, "line.color", "Couleur du contour des docks", &blocks, Kind::Color { alpha: true }, to_hex(inactive_color, true), "layout.dock.outline_color et tabs.inactive_stroke");
        add(&mut rows, "focus.width", "Épaisseur du contour du panneau qui a le focus", &blocks, float(0.0, 6.0), format!("{active_width:.1}"), "Le panneau du dock qui a le focus et son onglet (tabs.active_stroke)");
        add(&mut rows, "focus.color", "Couleur du contour du panneau qui a le focus", &blocks, Kind::Color { alpha: true }, to_hex(active_color, true), "tabs.active_stroke");
        let inactive_fill = finder_widgets::tabs::tokens(dark, false).inactive_fill.unwrap_or_else(|| {
            look.regions.get("dock").and_then(|r| r.get("tab_inactive_fill")).and_then(|v| v.as_str()).and_then(finder_notes::property_set::parse_hex_loose).map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)).unwrap_or_else(|| crate::dock::sheet(&visuals_of(dark)).gamma_multiply(crate::dock::INACTIVE_SHEET))
        });
        add(&mut rows, "dock.tab_inactive_fill", "Couleur des onglets inactifs", &blocks, Kind::Color { alpha: true }, to_hex(inactive_fill, true), "tabs.inactive_fill : le fond des onglets des docks qui ne sont pas actifs");
        let hex = |c: Color32| to_hex(c, true);
        let sheet_of = |region: &str| finder_shell::layout::resolve_for(region, Some(dark)).sheet_set(dark).unwrap_or(Color32::TRANSPARENT);
        let colors = look.regions.get("colors");
        let chosen = |key: &str, region: &str| {
            colors
                .and_then(|m| m.get(key))
                .and_then(|v| v.as_str())
                .and_then(finder_notes::property_set::parse_hex_loose)
                .map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
                .unwrap_or_else(|| sheet_of(region))
        };
        let zones = format!("Couleurs ({theme})");
        add(&mut rows, "color.window", "Fond", &zones, Kind::Color { alpha: true }, hex(shell.tint.unwrap_or(Color32::TRANSPARENT)), "Derrière tous les blocs, visible entre eux (shell.effect.tint) ; en Unifié, le cadre le recouvre");
        add(&mut rows, "color.bars", "Barres", &zones, Kind::Color { alpha: true }, hex(chosen("bars", "sidebar")), "Barre latérale, barre d'outils et barre d'état (le cadre en Unifié)");
        add(&mut rows, "color.docks", "Docks", &zones, Kind::Color { alpha: true }, hex(chosen("docks", "dock")), "Dock central et dock de droite");
        let own = |key: &str, default: Color32| colors.and_then(|m| m.get(key)).and_then(|v| v.as_str()).and_then(finder_notes::property_set::parse_hex_loose).map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)).unwrap_or(default);
        let visuals_now = visuals_of(dark);
        add(&mut rows, "color.controls", "Contrôles segmentés", &zones, Kind::Color { alpha: true }, hex(own("controls", finder_widgets::segmented::fill(&visuals_now))), "Le fond des contrôles à cellules de la barre d'outils et de la barre d'état");
        add(&mut rows, "color.popups", "Popups", &zones, Kind::Color { alpha: true }, hex(own("popups", visuals_now.window_fill)), "Le fond des menus, des listes, des bulles et des fenêtres (popups.*_fill)");
        let adv = look.regions.get("advanced");
        let adv_color = |key: &str, default: Color32| adv.and_then(|m| m.get(key)).and_then(|v| v.as_str()).and_then(finder_notes::property_set::parse_hex_loose).map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)).unwrap_or(default);
        let adv_number = |key: &str, default: f32| adv.and_then(|m| m.get(key)).and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(default);
        let advanced = "Avancé";
        add(&mut rows, "adv.field_bg", "Fond des champs de saisie", advanced, Kind::Color { alpha: true }, hex(adv_color("field_bg", visuals_now.extreme_bg_color)), "Les champs de recherche et de chemin, les zones de texte (colors.text_edit_bg)");
        add(&mut rows, "adv.hover", "Couleur de survol", advanced, Kind::Color { alpha: true }, hex(adv_color("hover", visuals_now.widgets.hovered.weak_bg_fill)), "Le fond d'un bouton ou d'une cellule sous la souris");
        add(&mut rows, "adv.select", "Fond des lignes sélectionnées", advanced, Kind::Color { alpha: true }, hex(adv_color("select", crate::sheets::select_fill(self.accent_color(), dark))), "Les lignes choisies des listes et de la barre latérale (select_fill)");
        add(&mut rows, "adv.widget_round", "Arrondi des boutons et des champs", advanced, range(0.0, 20.0), format!("{:.0}", adv_number("widget_round", f32::from(visuals_now.widgets.inactive.corner_radius.nw))), "Les boutons, les champs et les cases du thème");
        add(&mut rows, "adv.popup_round", "Arrondi des popups", advanced, range(0.0, 24.0), format!("{:.0}", adv_number("popup_round", f32::from(visuals_now.window_corner_radius.nw))), "Les menus, les listes et les fenêtres");
        add(&mut rows, "color.split_side", "Barre latérale", &zones, Kind::Color { alpha: true }, hex(chosen("split_side", "sidebar")), "Disposition Découpé : la barre latérale");
        add(&mut rows, "color.split_body", "Le reste", &zones, Kind::Color { alpha: true }, hex(chosen("split_body", "dock")), "Disposition Découpé : barre d'outils, docks et barre d'état");
        let dock_group = format!("Dock ({theme})");
        let dock_look = look.regions.get("dock");
        let tab_tokens = finder_widgets::tabs::tokens(dark, false);
        let tab_outline = dock_look
            .and_then(|values| values.get("tab_outline"))
            .and_then(|value| value.as_str())
            .and_then(finder_widgets::tabs::TabOutline::parse)
            .or(tab_tokens.outline)
            .unwrap_or(finder_widgets::tabs::TabOutline::Joined);
        let options = [
            ("separate", "Bord droit (séparé)"),
            ("joined", "Bord arrondi (joint au pane)"),
        ]
        .into_iter()
        .map(|(id, label)| PropOption { id: id.into(), label: label.into(), color: None })
        .collect();
        let mut p = Property::new("dock.tab_outline", "Contour des onglets", Kind::Choice { options, multiple: false, open: false });
        p.group = dock_group.clone();
        p.selected = vec![tab_outline.name().to_owned()];
        p.description = "tabs.outline : contour droit séparé ou contour arrondi joint au pane".to_owned();
        rows.push(p);
        let tab_outline = |kind: &str| {
            let active = kind == "active";
            let (w, c) = self.outline(&visuals_of(dark), active);
            (format!("{w:.1}"), to_hex(c, true))
        };
        for kind in ["active", "inactive"] {
            let (w, c) = tab_outline(kind);
            let label = if kind == "active" { "actif" } else { "inactif" };
            add(&mut rows, &format!("dock.tab_{kind}_color"), &format!("Contour de l'onglet {label}"), &dock_group, Kind::Color { alpha: true }, c, &format!("tabs.{kind}_stroke : couleur"));
            add(&mut rows, &format!("dock.tab_{kind}_width"), &format!("Épaisseur de l'onglet {label}"), &dock_group, float(0.0, 6.0), w, &format!("tabs.{kind}_stroke : épaisseur"));
        }
        let saving = "Feuille de style";
        let name = if self.save_name.is_empty() { self.sheet.clone() } else { self.save_name.clone() };
        add(&mut rows, "sheet.watch", "Recharger si la feuille change", saving, Kind::Bool, if self.watch_sheet { "1" } else { "0" }.to_owned(), "Relit la feuille de style quand son fichier est modifié (pour l'écrire à la main)");
        add(&mut rows, "save.name", "Nom de la feuille", saving, Kind::Text, name, "Le fichier de assets/style_sheets (thème actuel seulement)");
        add(&mut rows, "save.go", "Enregistrer", saving, Kind::Action { label: "Enregistrer dans la feuille".into() }, String::new(), "Écrit les valeurs montrées comme jetons de la feuille");
        if !self.save_status.is_empty() {
            let mut p = Property::new("save.status", "", Kind::Text);
            p.group = saving.to_owned();
            p.value = self.save_status.clone();
            p.readonly = true;
            rows.push(p);
        }
        add(&mut rows, "terminal.opacity", "Opacité du terminal", "Terminal", range(0.0, 100.0), format!("{}", (self.terminal_opacity * 100.0).round() as i64), "");
        rows
    }

    /// Writes the values shown now (shell and boxes of the theme) as tokens of the style sheet named in the panel,
    /// keeps every other key of the file, then makes the sheet the current one: it gives the values from now on
    /// (`save_to_sheet`)
    /// With the option on, the style sheet is read again when its file changes (looked at twice a second)
    pub(crate) fn reload_sheet_if_changed(&mut self, ctx: &egui::Context) {
        if !self.watch_sheet || self.sheet.is_empty() || self.secondary {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        let now = ctx.input(|i| i.time);
        if now - self.sheet_checked < 0.5 {
            return;
        }
        self.sheet_checked = now;
        let modified = crate::sheets::modified(&self.sheet);
        if self.sheet_modified.is_none() {
            self.sheet_modified = modified;
        } else if modified != self.sheet_modified {
            self.sheet_modified = modified;
            crate::sheets::forget(&self.sheet);
            crate::sheets::set_current(&self.sheet);
            self.apply_theme(ctx);
            self.save_status = format!("Feuille rechargée: {}", self.sheet);
        }
    }

    pub(crate) fn save_to_sheet(&mut self, ctx: &egui::Context, dark: bool) {
        use serde_json::{json, Map, Value};
        let mut name = self.save_name.trim().trim_end_matches(".json").to_owned();
        if name.is_empty() {
            name = self.sheet.clone();
        }
        if name.is_empty() || name.contains('/') || name.contains('\\') || name.starts_with('.') {
            self.save_status = "Nom de feuille invalide".to_owned();
            return;
        }
        let Some(folder) = crate::sheets::folder() else {
            self.save_status = "Dossier des feuilles introuvable".to_owned();
            return;
        };
        let path = folder.join(format!("{name}.json"));
        let side = if dark { "dark" } else { "light" };
        let other_side = if dark { "light" } else { "dark" };
        let mut data: Map<String, Value> = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(Value::Object(map)) => map,
                _ => {
                    self.save_status = "La feuille n'est pas un objet JSON".to_owned();
                    return;
                }
            },
            Err(_) => Map::from_iter([("name".to_owned(), json!(name))]),
        };
        let shell = finder_shell::shell::effective(dark);
        let hex = |c: Color32| finder_notes::property_set::to_hex(c, true);
        let mut tokens = Map::new();
        tokens.insert(
            "shell.background".into(),
            json!(match &shell.background {
                finder_shell::shell::Background::Backdrop(n) => n.clone(),
                finder_shell::shell::Background::Image(path) => path.clone(),
                finder_shell::shell::Background::None => "none".to_owned(),
            }),
        );
        tokens.insert("shell.window_shadow".into(), json!(shell.window_shadow));
        tokens.insert("shell.effect.tint".into(), json!(hex(shell.tint.unwrap_or(Color32::TRANSPARENT))));
        for (key, value) in [
            ("opacity", shell.opacity),
            ("blur", shell.blur),
            ("luminance", shell.luminance),
            ("contrast", shell.contrast),
            ("saturation", shell.saturation),
            ("transparency", shell.transparency),
        ] {
            tokens.insert(format!("shell.effect.{key}"), json!(value));
        }
        tokens.insert("shell.controls.offset".into(), json!([shell.controls_offset.x, shell.controls_offset.y]));
        for region in ["sidebar", "topbar", "bottombar", "dock"] {
            let r = finder_shell::layout::resolve_for(region, Some(dark));
            let margin = r.margin.map_or(r.gap, |m| f32::from(m.left.max(m.right).max(m.top).max(m.bottom)));
            tokens.insert(format!("layout.{region}.margin"), json!(margin));
            tokens.insert(format!("layout.{region}.rounding"), json!(r.rounding));
            if region == "dock" {
                tokens.insert("layout.dock.gap".into(), json!(r.gap));
                tokens.insert("layout.dock.inner_margin".into(), json!(r.inner_margin));
            } else {
                tokens.insert(format!("layout.{region}.outline_width"), json!(r.outline.width));
                tokens.insert(format!("layout.{region}.outline_color"), json!(hex(r.outline.color)));
                tokens.insert(format!("layout.{region}.outline_shown"), json!(r.outline_parts.shown != Some(false)));
            }
            if let Some(sheet) = r.sheet_set(dark) {
                tokens.insert(format!("layout.{region}.sheet"), json!(hex(sheet)));
            }
        }
        for kind in ["active", "inactive"] {
            let (w, c) = self.outline(&visuals_of(dark), kind == "active");
            tokens.insert(format!("tabs.{kind}_stroke"), json!([w, hex(c)]));
        }
        let tab_tokens = finder_widgets::tabs::tokens(dark, false);
        let tab_outline = self.looks[dark as usize]
            .regions
            .get("dock")
            .and_then(|dock| dock.get("tab_outline"))
            .and_then(|value| value.as_str())
            .and_then(finder_widgets::tabs::TabOutline::parse)
            .or(tab_tokens.outline)
            .unwrap_or(finder_widgets::tabs::TabOutline::Joined);
        let tab_look = finder_widgets::tab_style::TabStyle::resolve(
            &finder_widgets::tab_style::TabArgs::new(&visuals_of(dark)).given(finder_widgets::tabs::TabSet { outline: Some(tab_outline), ..Default::default() }),
        );
        tokens.insert("tabs.radius".into(), json!(tab_tokens.radius.unwrap_or(tab_look.radius)));
        tokens.insert("tabs.outline".into(), json!(tab_outline.name()));
        // the shape of the boxes is the same in both themes
        let shared: Vec<(String, Value)> = tokens
            .iter()
            .filter(|(k, _)| {
                k.as_str() == "shell.controls.offset"
                    || k.ends_with(".margin")
                    || k.ends_with(".outline_width")
                    || k.ends_with(".outline_shown")
                    || k.ends_with(".rounding")
                    || k.as_str() == "layout.dock.gap"
                    || k.as_str() == "layout.dock.inner_margin"
                    || k.as_str() == "tabs.radius"
                    || k.as_str() == "tabs.outline"
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut mine = match data.remove(side) {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        };
        for (key, value) in tokens {
            mine.insert(key, value);
        }
        data.insert(side.to_owned(), Value::Object(mine));
        let mut other = match data.remove(other_side) {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        };
        for (key, value) in shared {
            other.insert(key, value);
        }
        data.insert(other_side.to_owned(), Value::Object(other));
        let written = serde_json::to_string_pretty(&Value::Object(data))
            .map_err(|e| e.to_string())
            .and_then(|text| {
                let tmp = path.with_extension("json.tmp");
                std::fs::write(&tmp, text + "\n").map_err(|e| e.to_string())?;
                std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
            });
        if let Err(e) = written {
            self.save_status = format!("Enregistrement impossible: {e}");
            return;
        }
        crate::sheets::forget(&name);
        self.sheet = name.clone();
        crate::sheets::set_current(&self.sheet);
        for look in &mut self.looks {
            *look = Look::default();
        }
        self.apply_theme(ctx);
        self.save_status = format!("Feuille enregistrée: {name}");
    }

    pub(crate) fn apply_appearance(&mut self, ui: &egui::Ui, dark: bool, change: finder_notes::property_set::Change) {
        use finder_notes::property_set::{parse_hex_loose, Change};
        let d = dark as usize;
        // the settings of the blocks: spacing, rounding, outline, colors
        if let Change::Set { id, value } = &change {
            // a number that does not parse (a field being emptied to type another) changes nothing
            let parsed = value.trim().parse::<f32>().ok().filter(|v| v.is_finite());
            let hex = |v: &str| if v.len() == 9 { v.to_owned() } else { format!("{v}ff") };
            // a width is a shape, the same in both themes; a color belongs to the theme shown
            let width = id.ends_with(".width");
            let themes: &[usize] = if width { &[0, 1] } else if d == 0 { &[0] } else { &[1] };
            let value_of = |max: f32| if width { parsed.map(|n| serde_json::json!(n.clamp(0.0, max))) } else { Some(serde_json::json!(hex(value))) };
            match id.as_str() {
                "block.gap" | "block.round" | "dock.round" => {
                    let Some(number) = parsed else { return };
                    match id.as_str() {
                        "block.gap" => finder_shell::layout::set_block_gap(Some(number)),
                        "block.round" => finder_shell::layout::set_block_round(Some(number)),
                        _ => finder_shell::layout::set_dock_round(Some(number)),
                    }
                    if id != "block.gap" {
                        self.apply_theme(ui.ctx());
                    }
                    return;
                }
                "bars.line.width" | "bars.line.color" => {
                    let Some(json) = value_of(6.0) else { return };
                    let key = if width { "outline_width" } else { "outline_color" };
                    for &t in themes {
                        for region in ["sidebar", "topbar", "bottombar"] {
                            self.looks[t].regions.entry(region.to_owned()).or_default().insert(key.to_owned(), json.clone());
                        }
                    }
                    self.apply_theme(ui.ctx());
                    return;
                }
                "line.width" | "line.color" => {
                    let Some(json) = value_of(6.0) else { return };
                    // the panes of the docks that have not the focus are drawn with the inactive stroke of the tabs
                    let keys = if width { ["outline_width", "tab_inactive_width"] } else { ["outline_color", "tab_inactive_color"] };
                    for &t in themes {
                        let dock = self.looks[t].regions.entry("dock".to_owned()).or_default();
                        for key in keys {
                            dock.insert(key.to_owned(), json.clone());
                        }
                    }
                    self.apply_theme(ui.ctx());
                    return;
                }
                "dock.tab_inactive_fill" => {
                    self.looks[d].regions.entry("dock".to_owned()).or_default().insert("tab_inactive_fill".to_owned(), serde_json::json!(hex(value)));
                    self.apply_theme(ui.ctx());
                    return;
                }
                "focus.width" | "focus.color" => {
                    let Some(json) = value_of(6.0) else { return };
                    let key = if width { "tab_active_width" } else { "tab_active_color" };
                    for &t in themes {
                        self.looks[t].regions.entry("dock".to_owned()).or_default().insert(key.to_owned(), json.clone());
                    }
                    self.apply_theme(ui.ctx());
                    return;
                }
                "color.window" => {
                    self.apply_appearance(ui, dark, Change::Set { id: "shell.effect.tint".into(), value: value.clone() });
                    return;
                }
                _ if id.starts_with("adv.") => {
                    let json = if id.ends_with("_round") {
                        let Some(number) = parsed else { return };
                        serde_json::json!(number.clamp(0.0, finder_shell::layout::MAX_ROUND))
                    } else {
                        serde_json::json!(hex(value))
                    };
                    self.looks[d].regions.entry("advanced".to_owned()).or_default().insert(id["adv.".len()..].to_owned(), json);
                    self.apply_theme(ui.ctx());
                    return;
                }
                _ if id.starts_with("color.") => {
                    self.looks[d].regions.entry("colors".to_owned()).or_default().insert(id["color.".len()..].to_owned(), serde_json::json!(hex(value)));
                    self.apply_theme(ui.ctx());
                    return;
                }
                _ => {}
            }
        }
        // the kinds of the icon view: all the options chosen
        if let Change::Choose { id, ids } = &change {
            // the source and the material of the background go through the choice of the background
            match (id.as_str(), ids.first().map(String::as_str)) {
                ("bg.material", Some(name)) => {
                    return self.apply_appearance(ui, dark, Change::Choose { id: "shell.background".into(), ids: vec![name.to_owned()] });
                }
                ("bg.source", Some("system")) => {
                    let first = if cfg!(target_os = "windows") { WINDOWS_BACKDROP_MODES.first() } else if cfg!(target_os = "macos") { MACOS_BACKDROP_MODES.first() } else { None };
                    if let Some((name, _)) = first {
                        return self.apply_appearance(ui, dark, Change::Choose { id: "shell.background".into(), ids: vec![(*name).to_owned()] });
                    }
                    return;
                }
                ("bg.source", Some("manual")) => {
                    self.apply_appearance(ui, dark, Change::Choose { id: "shell.background".into(), ids: vec!["image".to_owned()] });
                    // without a picture or a color the window would show the desktop: a base color to start from
                    if finder_shell::shell::effective(dark).tint.is_none_or(|c| c.a() == 0) {
                        let base = if dark { "#202124ff" } else { "#f2f2f4ff" };
                        self.apply_appearance(ui, dark, Change::Set { id: "shell.effect.tint".into(), value: base.into() });
                    }
                    return;
                }
                _ => {}
            }
            if id == "files.icon_filter" {
                self.icon_filter = ids.iter().filter_map(|k| finder_files::kinds::Kind::from_key(k)).collect();
                return;
            }
        }
        let (id, value) = match &change {
            Change::Set { id, value } => (id.as_str(), value.clone()),
            Change::Choose { id, ids } => (id.as_str(), ids.first().cloned().unwrap_or_default()),
            _ => return,
        };
        let ctx = ui.ctx().clone();
        let mut look = self.looks[d].clone();
        let color = |v: &str| parse_hex_loose(v).unwrap_or([128, 128, 128, 255]);
        let number = || value.trim().parse::<f64>().unwrap_or(0.0);
        match id {
            "accent" => {
                let c = color(&value);
                self.accent_custom = Some([c[0], c[1], c[2]]);
                self.apply_theme(&ctx);
            }
            "sheet" => {
                self.sheet = if value == "-" { String::new() } else { value.clone() };
                crate::sheets::set_current(&self.sheet);
                self.apply_theme(&ctx);
            }
            "layout.disposition" => {
                finder_shell::layout::set_disposition(finder_shell::layout::Disposition::parse(&value));
                self.apply_theme(&ctx);
                return;
            }
            "files.thumbnails" => self.icon_thumbnails = value == "1",
            "files.icon_group" => {
                self.icon_group = match value.as_str() {
                    "kind" => finder_files::kinds::GroupBy::Kind,
                    "modified" => finder_files::kinds::GroupBy::Modified,
                    _ => finder_files::kinds::GroupBy::None,
                }
            }
            "blue" => {
                self.blue_folders = value == "1";
                finder_widgets::icons::set_blue(self.blue_folders);
            }
            "sheet.watch" => {
                self.watch_sheet = value == "1";
                self.sheet_modified = crate::sheets::modified(&self.sheet);
            }
            "save.name" => self.save_name = value.clone(),
            "save.go" => self.save_to_sheet(&ctx, dark),
            "notes.numbers" => crate::notes::set_heading_numbers(value == "1"),
            "notes.fold" => crate::notes::set_fold_sections(value == "1"),
            "notes.narrow" => crate::notes::set_narrow_column(value == "1"),
            "notes.block" => crate::notes::set_properties_block(value == "1"),
            "notes.scroll" => crate::notes::set_scroll_overflow(value == "1"),
            "dock.tabs" => dock::set_always_show_tabs(value == "1"),
            "notes.toc" => crate::notes::set_floating_toc(value == "1"),
            "notes.daily_folder" => self.note_files.daily_folder = value.trim().to_owned(),
            "notes.daily_format" => self.note_files.daily_format = value.trim().to_owned(),
            "notes.daily_template" => self.note_files.daily_template = value.clone(),
            "notes.templates_folder" => self.note_files.templates_folder = value.trim().to_owned(),
            "notes.daily_pick" | "notes.templates_pick" => {
                let daily = id == "notes.daily_pick";
                let start = if daily { self.note_files.daily_dir() } else { self.note_files.templates_dir() };
                let title = if daily { "Dossier des notes journalières" } else { "Dossier des modèles" };
                let mut dialog = rfd::FileDialog::new().set_title(title);
                if let Some(dir) = start.ancestors().find(|d| d.is_dir()) {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(chosen) = dialog.pick_folder() {
                    let chosen = chosen.display().to_string();
                    if daily { self.note_files.daily_folder = chosen } else { self.note_files.templates_folder = chosen }
                }
            }
            "terminal.opacity" => self.terminal_opacity = (number() / 100.0).clamp(0.0, 1.0) as f32,
            "font.ui" | "font.terminal" => {
                let installed = installed_fonts();
                let font = value.parse::<usize>().ok().filter(|i| *i > 0).and_then(|i| installed.get(i - 1)).map(|(_, p)| p.clone());
                if id == "font.ui" { self.font_ui = font } else { self.font_terminal = font }
                ctx.set_fonts(fonts(terminals::nerd_font().as_deref(), self.font_ui.as_deref(), self.font_terminal.as_deref()));
            }
            "font.ui_size" => {
                self.font_size = number() as f32;
                self.apply_theme(&ctx);
            }
            "font.files_size" => {
                self.file_name_font_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "font.tabs_size" => {
                self.tab_title_font_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "font.sections_size" => {
                self.section_font_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "font.breadcrumb_size" => {
                self.breadcrumb_font_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "font.text_color" => {
                look.text = Some(value.chars().take(7).collect());
            }
            "font.info_size" => self.info_font_size = Some(number() as f32),
            "files.tree_icon_size" => {
                self.tree_icon_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "files.icon_view_size" => self.icon_view_size = Some(number() as f32),
            "files.list_icon_size" => {
                self.list_icon_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "font.terminal_size" => self.terminal_font_size = number() as f32,
            "shell.background" => {
                look.image_wanted = value == "image";
                if value == "image" {
                    let current = look.shell.get("background").and_then(|v| v.as_str()).unwrap_or("").to_owned();
                    let is_backdrop = finder_shell::shell::BACKDROPS.contains(&current.as_str());
                    let path = if is_backdrop || current == "none" || current.is_empty() {
                        self.selected.iter().next().filter(|p| is_image(p)).map(|p| p.display().to_string()).unwrap_or_default()
                    } else {
                        current
                    };
                    look.shell.insert("background".into(), serde_json::json!(if path.is_empty() { "none".to_owned() } else { path }));
                } else {
                    look.shell.insert("background".into(), serde_json::json!(value));
                }
            }
            "shell.browse" => {
                let current = match &finder_shell::shell::effective(dark).background {
                    finder_shell::shell::Background::Image(path) => Some(PathBuf::from(path)),
                    _ => None,
                };
                let start = current.as_deref().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf());
                if let Some(path) = pick_image(&start) {
                    look.image_wanted = false;
                    look.shell.insert("background".into(), serde_json::json!(path.display().to_string()));
                }
            }
            "shell.pick" => {
                let path = self.selected.iter().next().filter(|p| is_image(p)).map(|p| p.display().to_string()).unwrap_or_default();
                if !path.is_empty() {
                    look.image_wanted = false;
                    look.shell.insert("background".into(), serde_json::json!(path));
                }
            }
            "shell.effect.tint" => {
                look.shell.insert("tint".into(), serde_json::json!(if value.len() == 9 { value.clone() } else { format!("{value}ff") }));
            }
            "shell.window_shadow" => {
                look.shell.insert("window_shadow".into(), serde_json::json!(value == "1"));
            }
            "shell.controls.offset.x" | "shell.controls.offset.y" => {
                let current = finder_shell::shell::effective(dark).controls_offset;
                let (x, y) = if id.ends_with(".x") { (number() as f32, current.y) } else { (current.x, number() as f32) };
                look.shell.insert("controls_offset".into(), serde_json::json!([x, y]));
            }
            _ if id.starts_with("shell.effect.") => {
                look.shell.insert(id["shell.effect.".len()..].to_owned(), serde_json::json!(number()));
            }
            _ if id.starts_with("box.") => {
                let key = &id[4..];
                let json = match key {
                    "outline_shown" => serde_json::json!(value == "1"),
                    "outline_color" => serde_json::json!(value),
                    _ => serde_json::json!(number()),
                };
                for region in ["sidebar", "topbar", "bottombar"] {
                    look.regions.entry(region.to_owned()).or_default().insert(key.to_owned(), json.clone());
                }
            }
            _ if id.starts_with("sheet.") => {
                let regions: &[&str] = match &id[6..] {
                    "sidebar" => &["sidebar"],
                    "toolbar" => &["topbar"],
                    "status" => &["bottombar"],
                    _ => &["dock"],
                };
                for region in regions {
                    let rules = look.regions.entry((*region).to_owned()).or_default();
                    if value == "#00000000" {
                        rules.remove("sheet");
                    } else {
                        rules.insert("sheet".into(), serde_json::json!(if value.len() == 9 { value.clone() } else { format!("{value}ff") }));
                    }
                }
            }
            "dock.tab_radius" => {
                for theme_look in &mut self.looks {
                    theme_look.regions.entry("dock".to_owned()).or_default().insert("tab_radius".to_owned(), serde_json::json!(number()));
                }
                self.apply_theme(&ctx);
                return;
            }
            "dock.tab_outline" => {
                for theme_look in &mut self.looks {
                    theme_look.regions.entry("dock".to_owned()).or_default().insert("tab_outline".to_owned(), serde_json::json!(value));
                }
                self.apply_theme(&ctx);
                return;
            }
            _ if id.starts_with("dock.tab_") => {
                let json = if id.ends_with("_color") { serde_json::json!(if value.len() == 9 { value.clone() } else { format!("{value}ff") }) } else { serde_json::json!(number()) };
                look.regions.entry("dock".to_owned()).or_default().insert(id[5..].to_owned(), json);
            }
            "dock.rounding" => {
                for theme_look in &mut self.looks {
                    theme_look.regions.entry("dock".to_owned()).or_default().insert("rounding".to_owned(), serde_json::json!(number()));
                }
                self.apply_theme(&ctx);
                return;
            }
            _ if id.starts_with("dock.") => {
                look.regions.entry("dock".to_owned()).or_default().insert(id[5..].to_owned(), serde_json::json!(number()));
            }
            _ => {}
        }
        if look != self.looks[d] {
            self.looks[d] = look;
            self.apply_theme(&ctx);
        }
    }

    /// The picture `path` becomes the background of the app, in both themes (the action "Définir comme arrière-plan")
    pub(crate) fn set_background_image(&mut self, ctx: &egui::Context, path: &Path) {
        for look in &mut self.looks {
            look.image_wanted = false;
            look.shell.insert("background".into(), serde_json::json!(path.display().to_string()));
        }
        self.apply_theme(ctx);
    }

    /// The native glass of a second window: found among the windows of the app (its viewport gives no handle), given
    /// the backdrop of the shell and the filter of what is behind it like the first window (`shell::apply_effects`):
    /// the blur, contrast and saturation apply with a backdrop and without one, not under a picture
    #[cfg(target_os = "macos")]
    pub(crate) fn native_backdrop(&mut self, ctx: &egui::Context, shell: &finder_shell::shell::Shell) {
        use finder_shell::shell::Background;
        if self.native.is_none() && self.native_tries >= NATIVE_TRIES {
            return;
        }
        if self.native.is_none() {
            self.native = finder_shell::window::claim_new_window(NEW_WINDOW_TITLE);
            self.native_tries = self.native_tries.saturating_add(1);
            ctx.request_repaint(); // the window of the system appears a few frames after the viewport
        }
        let Some(native) = &self.native else { return };
        let material = match &shell.background {
            Background::Backdrop(name) => name.clone(),
            _ => "none".to_owned(),
        };
        if self.native_material.as_deref() != Some(material.as_str()) {
            let _ = finder_shell::window::apply_backdrop(native, &material);
            self.native_material = Some(material);
        }
        let filter = match shell.background {
            Background::Image(_) => (0, 1.0, 1.0),
            _ => (shell.blur.round() as u32, shell.contrast, shell.saturation),
        };
        if self.native_filter != Some(filter) {
            self.native_filter = Some(filter);
            let _ = finder_shell::window::set_window_filter(native, filter.0, filter.1, filter.2);
        }
    }
}

/// The page of the settings window that holds a row of `appearance_rows`
fn settings_page_of(id: &str) -> &'static str {
    match id {
        "blue" | "dock.tabs" => "general",
        "sheet" | "sheet.watch" => "sheet",
        _ if id.starts_with("save.") => "sheet",
        _ if id.starts_with("font.") => "fonts",
        _ if id.starts_with("files.") => "files",
        _ if id.starts_with("notes.") => "notes",
        _ if id.starts_with("terminal.") => "terminal",
        _ => "appearance",
    }
}

/// The extensions of the pictures a background can be (`is_image`)
pub(crate) const IMAGE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// A picture chosen in the native dialog of the system, None if it was cancelled
fn pick_image(start: &Path) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title("Image du fond").add_filter("Images", &IMAGE_EXTENSIONS).set_directory(start).pick_file()
}
