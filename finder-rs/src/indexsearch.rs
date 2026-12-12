//! The "Index" pane: a search in the SQLite index of the Finder. The criteria and the query are in
//! `finder_store::indexquery`; this file keeps the state of the pane, the drawing and the results.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::{self, RichText};

use crate::app::FinderApp;
use crate::model;
use crate::search::Kind;
use finder_notes::meta::MetaType;
use finder_store::indexquery::{open, read_stats, run, IndexFilters, LIMIT, MetaCriterion, MetaOp, Row, Sort, Stats, Tri};

#[derive(Default)]
pub struct IndexSearch {
    pub filters: IndexFilters,
    results: Vec<Row>,
    more: bool,
    ran: bool,
    error: String,
    sql: String,
    ms: f64,
    stats: Option<Stats>,
    /// the folder of the last search, `None` for the whole index
    scope: Option<PathBuf>,
}

impl IndexSearch {
    /// Reads the index and runs the search for the criteria
    fn search(&mut self, folder: &Path) {
        let started = Instant::now();
        self.ran = true;
        self.error.clear();
        self.results.clear();
        self.more = false;
        let scope = (!self.filters.whole_index).then(|| folder.to_path_buf());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        let outcome = open().and_then(|db| {
            self.stats = read_stats(&db).ok();
            run(&db, &self.filters, scope.as_deref(), now)
        });
        match outcome {
            Ok((rows, more, sql)) => {
                self.results = rows;
                self.more = more;
                self.sql = sql;
            }
            Err(e) => {
                self.error = format!("{e} (l'index est absent, vide ou ancien : indexez un dossier)");
            }
        }
        self.scope = scope;
        self.ms = started.elapsed().as_secs_f64() * 1000.0;
    }
}

/// The line under a result: what the index knows of the item
fn details(row: &Row) -> String {
    let mut parts: Vec<String> = Vec::new();
    if row.is_dir {
        parts.push("Dossier".into());
    } else if let Some(size) = row.size {
        parts.push(model::human_size(size.max(0) as u64));
    }
    if let Some(pages) = row.pages {
        parts.push(format!("{pages} page{}", if pages > 1 { "s" } else { "" }));
    }
    let who = [row.author.as_deref(), row.title.as_deref()].iter().flatten().filter(|t| !t.is_empty()).map(|t| t.to_string()).collect::<Vec<_>>().join(" — ");
    if !who.is_empty() {
        parts.push(who);
    }
    if row.encrypted {
        parts.push("chiffré".into());
    }
    if let Some(error) = &row.error {
        parts.push(format!("illisible : {error}"));
    }
    parts.join("  ·  ")
}

fn tri_combo(ui: &mut egui::Ui, id: &str, value: &mut Tri) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.label())
        .popup_style(finder_style::popup_style::modifier(
            finder_style::popup_style::Kind::Dropdown,
        ))
        .show_ui(ui, |ui| {
            for t in [Tri::Any, Tri::Yes, Tri::No] {
                ui.selectable_value(value, t, t.label());
            }
        });
}

pub fn pane(app: &mut FinderApp, ui: &mut egui::Ui) {
    let folder = app.folder().to_path_buf();
    let folder_name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| folder.to_string_lossy().into_owned());
    let mut go = false;
    // the name, the scope and the buttons stay at the top: the result is under them, whatever the criteria open
    {
        let f = &mut app.index_search.filters;
        let edit = ui.add(egui::TextEdit::singleline(&mut f.query).hint_text("Nom contient…").desired_width(f32::INFINITY));
        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            go = true;
        }
        ui.checkbox(&mut f.whole_index, "Tout l'index (sinon le dossier affiché et ses sous-dossiers)");
    }
    ui.horizontal_wrapped(|ui| {
        let label = if app.index_search.filters.whole_index { "Chercher dans l'index".to_string() } else { format!("Chercher dans « {folder_name} »") };
        if ui.button(label).clicked() {
            go = true;
        }
        if ui.button("Effacer les critères").clicked() {
            let (whole, sort) = (app.index_search.filters.whole_index, app.index_search.filters.sort);
            app.index_search.filters = IndexFilters { whole_index: whole, sort, ..Default::default() };
        }
        if ui.add_enabled(!app.is_indexing(), egui::Button::new(format!("Indexer « {folder_name} »"))).on_hover_text("Enregistre le dossier et ses PDF (pages, métadonnées) dans l'index").clicked() {
            app.index_folder(folder.clone());
        }
    });
    {
        let f = &mut app.index_search.filters;
        egui::CollapsingHeader::new("Critères").id_salt("index-general").default_open(false).show(ui, |ui| {
            egui::Grid::new("index-grid").num_columns(2).show(ui, |ui| {
                ui.label("Type");
                egui::ComboBox::from_id_salt("index-kind")
                    .selected_text(f.kind.label())
                    .popup_style(finder_style::popup_style::modifier(
                        finder_style::popup_style::Kind::Dropdown,
                    ))
                    .show_ui(ui, |ui| {
                        for k in [Kind::All, Kind::Files, Kind::Folders, Kind::Pdf, Kind::Image] {
                            ui.selectable_value(&mut f.kind, k, k.label());
                        }
                    });
                ui.end_row();
                ui.label("Taille min (Mo)");
                ui.add(egui::DragValue::new(&mut f.min_mb).range(0.0..=100_000.0).speed(0.1));
                ui.end_row();
                ui.label("Taille max (Mo)");
                ui.add(egui::DragValue::new(&mut f.max_mb).range(0.0..=100_000.0).speed(0.1));
                ui.end_row();
                ui.label("Modifié depuis (jours)");
                ui.add(egui::DragValue::new(&mut f.days).range(0..=36_500));
                ui.end_row();
                ui.label("Trier par");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("index-sort")
                        .selected_text(f.sort.label())
                        .popup_style(finder_style::popup_style::modifier(
                            finder_style::popup_style::Kind::Dropdown,
                        ))
                        .show_ui(ui, |ui| {
                            for s in [Sort::Name, Sort::Size, Sort::Modified, Sort::Pages] {
                                ui.selectable_value(&mut f.sort, s, s.label());
                            }
                        });
                    ui.checkbox(&mut f.descending, "décroissant");
                });
                ui.end_row();
            });
        });
        // a dot in the title tells that a PDF criterion is set while the header is closed
        let title = if f.pdf_criteria() { "Critères PDF  ●" } else { "Critères PDF" };
        egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt("index-pdf").default_open(false).show(ui, |ui| {
            ui.weak("Un critère ci-dessous ne garde que les PDF lus par l'indexation.");
            egui::Grid::new("index-pdf-grid").num_columns(2).show(ui, |ui| {
                ui.label("Pages min");
                ui.add(egui::DragValue::new(&mut f.min_pages).range(0..=100_000));
                ui.end_row();
                ui.label("Pages max");
                ui.add(egui::DragValue::new(&mut f.max_pages).range(0..=100_000));
                ui.end_row();
                ui.label("Chiffré");
                tri_combo(ui, "index-encrypted", &mut f.encrypted);
                ui.end_row();
                ui.label("Mot de passe requis");
                tri_combo(ui, "index-password", &mut f.needs_password);
                ui.end_row();
                ui.label("Illisible");
                tri_combo(ui, "index-unreadable", &mut f.unreadable);
                ui.end_row();
                ui.label("Créé depuis (jours)");
                ui.add(egui::DragValue::new(&mut f.created_days).range(0..=36_500));
                ui.end_row();
                ui.label("Version PDF");
                ui.add(egui::TextEdit::singleline(&mut f.version).hint_text("1.7").desired_width(120.0));
                ui.end_row();
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut f.no_copy, "Copie interdite");
                ui.checkbox(&mut f.no_print, "Impression interdite");
                ui.checkbox(&mut f.no_modify, "Modification interdite");
            });
            for (text, hint) in [(&mut f.title, "Titre contient…"), (&mut f.author, "Auteur contient…"), (&mut f.keywords, "Mots-clés ou sujet contient…"), (&mut f.producer, "Créé avec (créateur ou producteur) contient…")] {
                let edit = ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY));
                if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    go = true;
                }
            }
        });
    }
    // the meta properties: one row per criterion, all of them must hold
    {
        let defs = app.tags.as_ref().map(|s| s.meta_defs()).unwrap_or_default();
        let f = &mut app.index_search.filters;
        let title = if f.meta.is_empty() { "Propriétés".to_string() } else { format!("Propriétés  ● {}", f.meta.len()) };
        egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt("index-meta").default_open(false).show(ui, |ui| {
            let searchable: Vec<_> = defs.iter().filter(|d| d.ty != MetaType::Formula).collect();
            if searchable.is_empty() {
                ui.weak("Aucune propriété définie (voir le gestionnaire des propriétés).");
                return;
            }
            ui.weak("La valeur est celle de l'élément ou, à défaut, celle de son dossier le plus proche.");
            let mut remove = None;
            for (i, c) in f.meta.iter_mut().enumerate() {
                let Some(def) = defs.iter().find(|d| d.id == c.def) else {
                    remove = Some(i);
                    continue;
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&def.name).strong());
                    egui::ComboBox::from_id_salt(("index-meta-op", i))
                        .selected_text(c.op.label(c.ty))
                        .popup_style(finder_style::popup_style::modifier(
                            finder_style::popup_style::Kind::Dropdown,
                        ))
                        .show_ui(ui, |ui| {
                            for op in MetaOp::for_type(c.ty) {
                                ui.selectable_value(&mut c.op, *op, op.label(c.ty));
                            }
                        });
                    if c.op.needs_value() {
                        if c.ty == MetaType::Choice {
                            let shown = c.text.parse::<i64>().ok().and_then(|id| def.config.label_of(id)).unwrap_or("…").to_owned();
                            egui::ComboBox::from_id_salt(("index-meta-option", i))
                                .selected_text(shown)
                                .popup_style(finder_style::popup_style::modifier(
                                    finder_style::popup_style::Kind::Dropdown,
                                ))
                                .show_ui(ui, |ui| {
                                    for o in &def.config.options {
                                        ui.selectable_value(&mut c.text, o.id.to_string(), &o.label);
                                    }
                                });
                        } else {
                            let hint = if c.ty == MetaType::Date { "15/03/2025, 3 derniers mois…" } else { "" };
                            let edit = ui.add(egui::TextEdit::singleline(&mut c.text).hint_text(hint).desired_width(140.0));
                            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                go = true;
                            }
                        }
                    }
                    if finder_widgets::icons::close_button(ui).on_hover_text("Retirer ce critère").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                f.meta.remove(i);
            }
            egui::containers::menu::MenuButton::new("+ Ajouter un critère")
                .config(finder_style::style::menu_config())
                .ui(ui, |ui| {
                    // the properties under their groups, with a search, as in the settings of the columns
                    let q = finder_widgets::menu_list::search_box(ui, "index-meta-add", "Chercher une propriété…");
                    let keys: Vec<(String, String)> = searchable.iter().map(|d| (d.id.to_string(), crate::metaui::section_of(d))).collect();
                    let items: Vec<finder_widgets::menu_list::PickItem> = searchable
                        .iter()
                        .zip(&keys)
                        .map(|(d, (key, section))| finder_widgets::menu_list::PickItem { key, title: &d.name, section })
                        .collect();
                    let picked = egui::ScrollArea::vertical()
                        .max_height(finder_widgets::menu_list::list_height(ui))
                        .auto_shrink([false, true])
                        .show(ui, |ui| finder_widgets::menu_list::sectioned_list(ui, &q, &items, "Divers", None))
                        .inner;
                    if let Some(d) = picked.and_then(|key| searchable.iter().find(|d| d.id.to_string() == key)) {
                        let op = MetaOp::for_type(d.ty)[0];
                        f.meta.push(MetaCriterion { def: d.id, ty: d.ty, op, text: String::new() });
                        ui.close();
                    }
                });
        });
    }
    if go {
        app.index_search.search(&folder);
    }
    let state = &app.index_search;
    if let Some(s) = state.stats {
        let missing = s.pdfs - s.pdfs_read;
        ui.weak(format!("Index : {} éléments, {} PDF dont {} lus{}", s.entries, s.pdfs, s.pdfs_read, if missing > 0 { format!(" ({missing} à lire : indexez leur dossier)") } else { String::new() }));
    }
    if !state.error.is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, &state.error);
    } else if state.ran {
        let scope = state.scope.as_ref().map_or("tout l'index".to_string(), |s| format!("« {} »", s.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
        ui.label(format!("{}{} résultat(s) dans {scope}, {:.0} ms", state.results.len(), if state.more { "+" } else { "" }, state.ms));
        if state.more {
            ui.weak(format!("Seuls les {LIMIT} premiers sont montrés : précisez les critères."));
        }
        egui::CollapsingHeader::new("SQL de la recherche").id_salt("index-sql").show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(&state.sql).monospace().small()).wrap());
            if ui.small_button("Copier").clicked() {
                ui.ctx().copy_text(state.sql.clone());
            }
        });
    }
    ui.separator();
    let results = &app.index_search.results;
    let mut reveal: Option<PathBuf> = None;
    let mut open: Option<PathBuf> = None;
    // The pane is already in a scroll area of the dock: only the cards in view are drawn, the others are spaces
    const ROW: f32 = 74.0;
    let step = ROW + ui.spacing().item_spacing.y;
    let top = ui.cursor().top();
    let clip = ui.clip_rect();
    let first = (((clip.top() - top) / step).floor().max(0.0) as usize).min(results.len());
    let last = ((((clip.bottom() - top) / step).ceil().max(0.0) as usize) + 1).min(results.len());
    ui.add_space(first as f32 * step);
    let now = crate::cards::now();
    for row in &results[first..last] {
        let card = crate::cards::Card {
            path: &row.path,
            is_dir: row.is_dir,
            name: &row.name,
            date: row.modified.map(|m| crate::cards::human_date(m, now)).unwrap_or_default(),
            lines: vec![row.parent.clone(), details(row)],
        };
        let response = crate::cards::show(ui, &card, false, Some(ROW));
        if response.clicked() {
            reveal = Some(row.path.clone());
        }
        if response.double_clicked() {
            open = Some(row.path.clone());
        }
    }
    ui.add_space((results.len() - last) as f32 * step);
    if let Some(path) = reveal {
        app.reveal_path(&path);
    }
    if let Some(path) = open {
        app.open(&path);
    }
}
