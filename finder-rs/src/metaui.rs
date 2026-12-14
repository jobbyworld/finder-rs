//! The meta properties on screen: the pane "Propriétés" (see and edit the values of the selected item) and
//! the window that manages the definitions (name, type, description, and the options of a list).

use std::collections::HashMap;
use std::path::PathBuf;

use chrono::DateTime;
use eframe::egui::{self, Color32, RichText};
use finder_widgets::columns::Value;
use finder_notes::meta::{NumberFormat, resolve_scoped, rule_value, RuleSet, eval_formula, file_var, decode_ids, encode_ids, apply_choice_delta, common_ids, resolved_column_value, resolved_text, ListMode, MetaDef, MetaType, Resolved};
use std::collections::BTreeMap;
use std::rc::Rc;

use finder_style::settings::{settings_window, SettingsEvent, SettingsItem, SettingsOptions, SettingsState};
use finder_notes::property_set::{Change, Kind, PropOption, Property, PropertySetOptions};

use crate::app::FinderApp;
use crate::glyphs;
use crate::tagsui::{parse_color, to_hex};

/// What the pane and the window keep between two frames
#[derive(Default)]
pub struct MetaUi {
    pub manager: Option<Manager>,
    /// the window of the rules of the indexation, with the text of the rule being added
    pub rules: Option<RulesUi>,
    /// the item whose values the pane shows, and the text being typed for each property
    path: Option<PathBuf>,
    /// the look of the property set: by group or by name, the groups folded, the filter
    set: finder_notes::property_set::PropertySetState,
    /// which properties the pane lists (kept between two runs, `Saved::properties_shown`)
    pub shown: Shown,
    /// the name or the extension being typed in the group *Système*: the item, the row (`sys.name`, `sys.extension`)
    /// and the text; Enter renames the item, Escape or a click elsewhere drops it
    rename: Option<(PathBuf, String, String)>,
    /// the properties and the rules shown in the pages of the settings window (apart from their windows)
    manager_page: Option<Manager>,
    rules_page: Option<RulesUi>,
}

/// Where the windows of the properties and of the rules are drawn: their own modal window, or a page of the
/// settings window
pub enum Host<'a> {
    Modal(&'a egui::Context),
    Page(&'a mut egui::Ui),
}

impl Host<'_> {
    fn ctx(&self) -> egui::Context {
        match self {
            Host::Modal(ctx) => (*ctx).clone(),
            Host::Page(ui) => ui.ctx().clone(),
        }
    }

    fn is_page(&self) -> bool {
        matches!(self, Host::Page(_))
    }
}

/// The list and the panel of a window of settings, in its modal window or in a page
fn show_settings(
    host: &mut Host,
    state: &mut SettingsState,
    options: &SettingsOptions,
    items: &[SettingsItem],
    selected: Option<&str>,
    detail: impl FnOnce(&mut egui::Ui),
    footer: impl FnOnce(&mut egui::Ui),
) -> Vec<SettingsEvent> {
    match host {
        Host::Modal(ctx) => crate::glyphs::with_modal_style(ctx, || settings_window(ctx, state, options, items, selected, detail, footer)),
        Host::Page(ui) => finder_style::settings::settings_embedded(ui, state, options, items, selected, detail, footer),
    }
}

impl MetaUi {
    /// The state at the start: the choice of the properties listed that was kept
    pub fn showing(shown: Shown) -> Self {
        MetaUi { shown, ..Default::default() }
    }
}

/// Which properties the pane lists
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Shown {
    /// every property of the base
    #[default]
    All,
    /// those written in the file (the front matter of a note)
    File,
    /// those that have a value: their own, inherited, a summary or a formula that gives something
    Filled,
}

/// The group of what the system knows of an item, listed first in the pane
const SYSTEM_GROUP: &str = "Système";

fn is_system(p: &Property) -> bool {
    p.id.starts_with("sys.")
}

/// The rows of the group *Système*, read only: the name, the extension, the dates of creation, of modification and
/// of last opening (the later of the one the app keeps in its base and, on macOS, the one of the system)
fn system_rows(app: &FinderApp, path: &std::path::Path, typed: Option<&(PathBuf, String, String)>) -> Vec<Property> {
    let meta = std::fs::metadata(path).ok();
    let format = finder_files::files::HUMAN_DATES;
    let date = |t: Option<std::time::SystemTime>| if t.is_some() { finder_files::files::date(t, format) } else { String::new() };
    let opened = [app.opened_at(path), system_last_used(path)].into_iter().flatten().max();
    // a folder: its whole name and no extension; a file: the name without the extension (the stem), and the extension
    let (name, extension) = name_parts(path);
    let rename_tip = "Entrée renomme le fichier, Échap annule";
    // the size of a file (a folder: the dash of the lists, its size would mean reading all it holds)
    let size = match &meta {
        Some(m) if m.is_file() => finder_files::files::human_size(m.len()),
        _ => finder_files::files::NO_VALUE.to_owned(),
    };
    [
        ("sys.name", "Nom", name, rename_tip),
        ("sys.extension", "Extension", extension, rename_tip),
        ("sys.size", "Taille", size, ""),
        ("sys.created", "Création", date(meta.as_ref().and_then(|m| m.created().ok())), "Date de création du fichier"),
        ("sys.modified", "Modification", date(meta.as_ref().and_then(|m| m.modified().ok())), "Date de la dernière modification du fichier"),
        ("sys.opened", "Ouverture", date(opened), "Date de la dernière ouverture : la plus récente des deux : celle que l'app garde dans sa base, et sur macOS celle du système (kMDItemLastUsedDate)"),
    ]
    .into_iter()
    .map(|(id, label, value, description)| {
        // the name and the extension are typed to rename the item (a folder has no extension)
        let editable = id == "sys.name" || (id == "sys.extension" && !path.is_dir());
        let mut p = Property::new(id, label, if editable { Kind::Text } else { Kind::Readonly });
        p.group = SYSTEM_GROUP.to_owned();
        // what is being typed stays in its field until Enter
        p.value = match typed {
            Some((at, row, text)) if at == path && row == id => text.clone(),
            _ => value,
        };
        p.description = description.to_owned();
        p
    })
    .collect()
}

/// The group of what the indexation read of a PDF, listed after *Système*
const PDF_GROUP: &str = "PDF";

/// What the indexation read of the PDF files drawn (`pdf_info`), by path. The indexation writes it on its own
/// connection, so the cache is dropped every few seconds rather than at a change of the store
#[derive(Default)]
pub struct PdfCache {
    since: Option<std::time::Instant>,
    rows: HashMap<PathBuf, Option<Rc<finder_store::tagstore::PdfRecord>>>,
}

/// How long what was read of `pdf_info` is kept
const PDF_CACHE_LIFE: std::time::Duration = std::time::Duration::from_secs(5);

fn is_pdf(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf"))
}

/// A date of a PDF (seconds since 1970) as the lists write it
fn pdf_date(t: Option<f64>, format: &str) -> String {
    t.filter(|t| *t > 0.0)
        .map(|t| finder_files::files::date(Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(t)), format))
        .unwrap_or_default()
}

impl FinderApp {
    /// What the indexation read of a PDF; `None` for another file or a PDF not read yet
    pub(crate) fn pdf_record(&self, path: &std::path::Path) -> Option<Rc<finder_store::tagstore::PdfRecord>> {
        if !is_pdf(path) {
            return None;
        }
        let mut cache = self.pdf_cache.borrow_mut();
        if cache.since.is_none_or(|t| t.elapsed() > PDF_CACHE_LIFE) {
            cache.rows.clear();
            cache.since = Some(std::time::Instant::now());
        }
        cache.rows.entry(path.to_path_buf()).or_insert_with(|| self.tags.as_ref().and_then(|s| s.pdf_info_of(path)).map(Rc::new)).clone()
    }
}

/// The section of the PDF columns among the columns of the views
const PDF_SECTION: &str = "PDF";

/// The names of the PDF columns of the views; they are in `RESERVED`, so a property of the same name is told apart
const PDF_COLUMNS: [&str; 10] =
    ["Pages", "Titre PDF", "Auteur PDF", "Sujet PDF", "Mots-clés PDF", "Créé avec (PDF)", "Producteur PDF", "Version PDF", "Création PDF", "Modification PDF"];

/// The columns of the views that give what the indexation read of the PDF (empty for another file)
pub fn pdf_extras(app: &FinderApp) -> Vec<finder_files::files::Extra<'_>> {
    use finder_store::tagstore::PdfRecord;
    use finder_widgets::columns::DataType;
    type Read = fn(&PdfRecord) -> Value;
    fn t(v: &Option<String>) -> Value {
        v.clone().map_or(Value::None, Value::Text)
    }
    let reads: [(Read, DataType, f32); 10] = [
        (|r| r.pages.map_or(Value::None, |n| Value::Num(n as f64)), DataType::Number, 70.0),
        (|r| t(&r.title), DataType::Text, 180.0),
        (|r| t(&r.author), DataType::Text, 140.0),
        (|r| t(&r.subject), DataType::Text, 160.0),
        (|r| t(&r.keywords), DataType::Text, 160.0),
        (|r| t(&r.creator), DataType::Text, 140.0),
        (|r| t(&r.producer), DataType::Text, 140.0),
        (|r| t(&r.pdf_version), DataType::Text, 80.0),
        (|r| r.created.filter(|t| *t > 0.0).map_or(Value::None, Value::Num), DataType::Date, 140.0),
        (|r| r.modified.filter(|t| *t > 0.0).map_or(Value::None, Value::Num), DataType::Date, 140.0),
    ];
    PDF_COLUMNS
        .iter()
        .zip(reads)
        .map(|(title, (read, ty, width))| {
            let value = move |path: &std::path::Path| app.pdf_record(path).map_or(Value::None, |r| read(&r));
            finder_files::files::Extra {
                title: (*title).to_owned(),
                icon: None,
                width,
                cell: Box::new(move |ui, path| {
                    let shown = match (value(path), ty) {
                        (Value::None, _) => return,
                        (Value::Num(n), DataType::Date) => pdf_date(Some(n), finder_files::files::HUMAN_DATES),
                        (Value::Num(n), _) => (n as i64).to_string(),
                        (Value::Text(s), _) => s,
                    };
                    ui.add(egui::Label::new(shown).truncate().selectable(false));
                }),
                ty,
                value: Some(Box::new(value)),
                sort: None,
                options: None,
                group: Some(PDF_SECTION.to_owned()),
            }
        })
        .collect()
}

/// The rows of the group *PDF*, read only, from `pdf_info`: what the indexation read of the file (nothing for
/// another file or a PDF not read yet); the rows without a value are left out
fn pdf_rows(app: &FinderApp, path: &std::path::Path) -> Vec<Property> {
    let Some(info) = app.pdf_record(path) else { return vec![] };
    let date = |t: Option<f64>| pdf_date(t, finder_files::files::HUMAN_DATES);
    let yes_no = |v: Option<bool>| v.map(|v| if v { "Oui" } else { "Non" }.to_owned()).unwrap_or_default();
    // the rights: "toutes" or the list of those the document refuses
    const RIGHTS: [&str; 6] = ["impression", "copie", "modification", "annotation", "formulaires", "assemblage"];
    let refused: Vec<&str> = info.rights.iter().zip(RIGHTS).filter(|(v, _)| **v == Some(false)).map(|(_, name)| name).collect();
    let rights = if info.rights.iter().all(Option::is_none) {
        String::new()
    } else if refused.is_empty() {
        "Toutes".to_owned()
    } else {
        format!("Interdit : {}", refused.join(", "))
    };
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    [
        ("sys.pdf.pages", "Pages", info.pages.map(|n| n.to_string()).unwrap_or_default(), "Nombre de pages, lu par l'indexation"),
        ("sys.pdf.title", "Titre", text(&info.title), "Le titre que le document se donne"),
        ("sys.pdf.author", "Auteur", text(&info.author), ""),
        ("sys.pdf.subject", "Sujet", text(&info.subject), ""),
        ("sys.pdf.keywords", "Mots-clés", text(&info.keywords), ""),
        ("sys.pdf.creator", "Créé avec", text(&info.creator), "Le logiciel qui a créé le document"),
        ("sys.pdf.producer", "Producteur", text(&info.producer), "Le logiciel qui a écrit le PDF"),
        ("sys.pdf.version", "Version PDF", text(&info.pdf_version), ""),
        ("sys.pdf.created", "Créé le", date(info.created), "La date de création que le document donne"),
        ("sys.pdf.modified", "Modifié le", date(info.modified), "La date de modification que le document donne"),
        ("sys.pdf.encrypted", "Chiffré", yes_no(info.encrypted), ""),
        ("sys.pdf.password", "Mot de passe", yes_no(info.needs_password.filter(|v| *v)), "Un mot de passe est demandé pour l'ouvrir"),
        ("sys.pdf.rights", "Droits", rights, "Ce que le document permet : impression, copie, modification, annotation, formulaires, assemblage"),
        ("sys.pdf.error", "Erreur", text(&info.error), "Le document n'a pas pu être lu"),
    ]
    .into_iter()
    .filter(|(_, _, value, _)| !value.is_empty())
    .map(|(id, label, value, description)| {
        let mut p = Property::new(id, label, Kind::Readonly);
        p.group = PDF_GROUP.to_owned();
        p.value = value;
        p.description = description.to_owned();
        p
    })
    .collect()
}

/// The name of an item as the group *Système* shows it: a folder's whole name and no extension; a file's name
/// without its extension, and the extension
fn name_parts(path: &std::path::Path) -> (String, String) {
    if path.is_dir() {
        return (path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), String::new());
    }
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let extension = path.extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
    (stem, extension)
}

/// The file name made of a name and an extension (an empty extension: none)
fn joined_name(stem: &str, extension: &str) -> String {
    let extension = extension.trim().trim_start_matches('.');
    if extension.is_empty() { stem.trim().to_owned() } else { format!("{}.{extension}", stem.trim()) }
}

/// The date of last use that the system keeps for a file (macOS: `kMDItemLastUsedDate` of Spotlight), read once per
/// path and kept: `mdls` takes a few milliseconds
#[cfg(target_os = "macos")]
fn system_last_used(path: &std::path::Path) -> Option<std::time::SystemTime> {
    use std::collections::HashMap;
    thread_local! {
        static SEEN: std::cell::RefCell<HashMap<std::path::PathBuf, Option<std::time::SystemTime>>> = Default::default();
    }
    if let Some(known) = SEEN.with(|s| s.borrow().get(path).copied()) {
        return known;
    }
    let read = || {
        let out = std::process::Command::new("mdls").args(["-raw", "-name", "kMDItemLastUsedDate"]).arg(path).output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let time = chrono::DateTime::parse_from_str(&text, "%Y-%m-%d %H:%M:%S %z").ok()?;
        Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(u64::try_from(time.timestamp()).ok()?))
    };
    let found = read();
    SEEN.with(|s| s.borrow_mut().insert(path.to_path_buf(), found));
    found
}

#[cfg(not(target_os = "macos"))]
fn system_last_used(_path: &std::path::Path) -> Option<std::time::SystemTime> {
    None
}

/// Whether a row is listed for the choice `shown`
fn listed(p: &Property, shown: Shown) -> bool {
    use finder_notes::property_set::Origin;
    if is_system(p) {
        // what the system knows of the file is listed with all the properties and with those that have a value
        return shown != Shown::File;
    }
    match shown {
        Shown::All => true,
        Shown::File => p.origin == Origin::File,
        Shown::Filled => p.origin != Origin::None && (p.origin != Origin::Formula || !p.value.trim().is_empty()) || !p.selected.is_empty(),
    }
}

#[derive(Default)]
pub struct Manager {
    selected: Option<i64>,
    /// the property being edited, as read when it was chosen
    draft: Option<MetaDef>,
    win: SettingsState,
    /// the panel shows a new property to create
    adding: bool,
    new_fresh: bool,
    new_group: String,
    new_description: String,
    new_name: String,
    new_type: usize,
    new_option: String,
    /// an option waiting for the answer to "delete it?" (with the number of items that hold it)
    confirm_option: Option<i64>,
    /// the trash was clicked this frame: the same click does not cancel
    confirm_fresh: bool,
    /// the option being moved by its grip
    drag_option: Option<i64>,
    confirm_property: bool,
    /// the name a list property is shared under
    share_name: String,
}

/// What the panel of a list property asks of its shared list
enum ListAct {
    Share(String),
    Use(i64),
    Leave,
}

/// The properties of the store, the own values of those that are shown, and what each row resolves to
/// (own, inherited or summary): read once per version of the store, then looked up while the rows are drawn
#[derive(Default)]
pub struct MetaCache {
    version: u64,
    defs: Rc<Vec<MetaDef>>,
    /// the enabled rules, the most precise first
    rules: Rc<RuleSet>,
    values: HashMap<i64, Rc<BTreeMap<String, String>>>,
    resolved: HashMap<(i64, PathBuf), Rc<Resolved>>,
    computed: HashMap<(i64, PathBuf), Rc<String>>,
}

/// A date as the property writes it: with its time of day when the property has one
pub fn date_text_of(def: &MetaDef) -> impl Fn(f64) -> String {
    let time = def.config.time;
    move |seconds| match DateTime::from_timestamp(seconds as i64, 0) {
        Some(t) if time => t.naive_utc().format("%d/%m/%Y %H:%M").to_string(),
        Some(t) => t.naive_utc().format("%d/%m/%Y").to_string(),
        None => String::new(),
    }
}

impl FinderApp {
    fn meta_refresh(&self) -> std::cell::RefMut<'_, MetaCache> {
        let mut cache = self.meta_cache.borrow_mut();
        let version = self.tags.as_ref().map_or(0, |s| s.version) + 1;
        if cache.version != version {
            *cache = MetaCache {
                version,
                defs: Rc::new(self.tags.as_ref().map(|s| s.meta_defs()).unwrap_or_default()),
                rules: Rc::new(self.tags.as_ref().map(|s| s.ordered_rules()).unwrap_or_default()),
                ..Default::default()
            };
        }
        cache
    }

    /// The properties, in their order
    pub fn meta_defs(&self) -> Rc<Vec<MetaDef>> {
        self.meta_refresh().defs.clone()
    }

    /// What a property is for a path: its own value, the one of a folder around it, or the summary of a folder
    pub fn meta_resolved(&self, def: &MetaDef, path: &std::path::Path) -> Rc<Resolved> {
        let mut cache = self.meta_refresh();
        if let Some(found) = cache.resolved.get(&(def.id, path.to_path_buf())) {
            return found.clone();
        }
        let Some(store) = &self.tags else { return Rc::new(Resolved::None) };
        let values = cache.values.entry(def.id).or_insert_with(|| Rc::new(store.meta_all(def.id))).clone();
        let key = finder_store::tagstore::key(path);
        let (rules, today) = (cache.rules.clone(), chrono::Local::now().date_naive());
        let virt = |folder: &str, is_self: bool| if is_self && !path.is_dir() { None } else { rule_value(&rules, def, folder, std::path::MAIN_SEPARATOR, today) };
        let resolved = Rc::new(resolve_scoped(&values, &key, std::path::MAIN_SEPARATOR, || path.is_dir(), &virt, def.config.scope()));
        cache.resolved.insert((def.id, path.to_path_buf()), resolved.clone());
        resolved
    }
}

impl FinderApp {
    /// The text of a formula property for a path: the template with the variables of the item and the
    /// values of the other properties (a formula may use another one, down to a few levels)
    pub fn meta_formula(&self, def: &MetaDef, path: &std::path::Path) -> Rc<String> {
        self.formula_at(def, path, 0)
    }

    fn formula_at(&self, def: &MetaDef, path: &std::path::Path, depth: u8) -> Rc<String> {
        if depth > 4 {
            return Rc::new(String::new());
        }
        if let Some(found) = self.meta_refresh().computed.get(&(def.id, path.to_path_buf())) {
            if depth == 0 {
                return found.clone();
            }
        }
        let text = eval_formula(&def.config.formula, &|name| self.formula_var(def, path, name, depth));
        let text = Rc::new(text);
        if depth == 0 {
            self.meta_refresh().computed.insert((def.id, path.to_path_buf()), text.clone());
        }
        text
    }
}

impl FinderApp {
    /// A name of a formula for a path: a variable of the file (`filename`, `modified`...), another property, or
    /// `parent.X` (`X` of the folder that holds the item, `parent.parent.X` higher)
    fn formula_var(&self, def: &MetaDef, path: &std::path::Path, name: &str, depth: u8) -> Option<String> {
        self.formula_var_at(def, path, name, depth, true)
    }

    fn formula_var_at(&self, def: &MetaDef, path: &std::path::Path, name: &str, depth: u8, path_is_item: bool) -> Option<String> {
        if let Some((head, rest)) = name.split_once('.') {
            if head.trim().eq_ignore_ascii_case("parent") {
                return self.formula_var_at(def, path.parent()?, rest.trim(), depth, false);
            }
        }
        if let Some(v) = file_var(path, name) {
            return Some(v);
        }
        let defs = self.meta_defs();
        let other = defs.iter().find(|d| d.name.to_lowercase() == name.to_lowercase())?;
        Some(if other.ty == MetaType::Formula {
            // a formula that names itself on the same item gives nothing; on its folder (`parent.X`) it goes up
            if other.id == def.id && path_is_item {
                return None;
            }
            (*self.formula_at(other, path, depth + 1)).clone()
        } else {
            resolved_text(other, &self.meta_resolved(other, path), &date_text_of(other))
        })
    }
}

/// The names the columns of the views already have
pub const RESERVED: &[&str] = &[
    "Nom", "Modifié", "Taille", "Type", "Étiquettes", "Dernière ouverture",
    // the PDF columns (`PDF_COLUMNS`)
    "Pages", "Titre PDF", "Auteur PDF", "Sujet PDF", "Mots-clés PDF", "Créé avec (PDF)", "Producteur PDF", "Version PDF", "Création PDF", "Modification PDF",
];

/// The key of the column of a property in the views: its name, told apart when a column has it already
pub fn column_key(def: &MetaDef) -> String {
    if RESERVED.contains(&def.name.as_str()) { format!("{} (propriété)", def.name) } else { def.name.clone() }
}

/// The columns of the properties: a title (the name of the property) and how a row fills it
pub fn extras<'a>(app: &'a FinderApp, reserved: &[&str]) -> Vec<finder_files::files::Extra<'a>> {
    let defs = app.meta_defs();
    defs.iter()
        .map(|d| {
            let title = if reserved.contains(&d.name.as_str()) { format!("{} (propriété)", d.name) } else { d.name.clone() };
            let (for_cell, for_value) = (d.clone(), d.clone());
            if d.ty == MetaType::Formula {
                return finder_files::files::Extra {
                    title,
                    icon: Some(crate::glyphs::column_icon(crate::glyphs::PROPERTY)),
                    width: 160.0,
                    cell: Box::new(move |ui, path| {
                        ui.add(egui::Label::new(&*app.meta_formula(&for_cell, path)).truncate().selectable(false));
                    }),
                    ty: d.ty.data_type(),
                    value: Some(Box::new(move |path| {
                        let text = app.meta_formula(&for_value, path);
                        if text.is_empty() { Value::None } else { Value::Text((*text).clone()) }
                    })),
                    sort: None,
                    options: None,
                    group: Some(section_of(&d)),
                };
            }
            finder_files::files::Extra {
                title,
                icon: Some(crate::glyphs::column_icon(crate::glyphs::PROPERTY)),
                width: 130.0,
                cell: Box::new(move |ui, path| edit_cell(ui, app, &for_cell, path)),
                ty: d.ty.data_type(),
                value: Some(Box::new(move |path| resolved_column_value(&for_value, &app.meta_resolved(&for_value, path)))),
                sort: None,
                // the options of a list, in their order: what the filters offer, as in the `.vues`
                options: (d.ty == MetaType::Choice).then(|| d.config.options.iter().map(|o| o.label.clone()).collect()),
                group: Some(section_of(&d)),
            }
        })
        .collect()
}

/// The section of a property among the columns: its group, *Divers* without one (as in the panel of the properties)
pub(crate) fn section_of(def: &MetaDef) -> String {
    let group = def.config.group.trim();
    if group.is_empty() { "Divers".to_owned() } else { group.to_owned() }
}

/// The cell of a row: the own value as it is, an inherited one or a summary in weak italics
fn cell(ui: &mut egui::Ui, app: &FinderApp, def: &MetaDef, path: &std::path::Path) {
    let resolved = app.meta_resolved(def, path);
    let text = resolved_text(def, &resolved, &date_text_of(def));
    if text.is_empty() {
        return;
    }
    let (rich, hint) = match &*resolved {
        Resolved::Own(_) => (RichText::new(text), None),
        Resolved::Inherited { from, .. } => (RichText::new(text).italics().weak(), Some(format!("Hérité de {from}"))),
        Resolved::Summary(s) => (RichText::new(format!("≈ {text}")).italics().weak(), Some(format!("Résumé de {} dans ce dossier", crate::model::count(s.items, "élément", "éléments")))),
        Resolved::None => return,
    };
    let label = ui.add(egui::Label::new(rich).truncate().selectable(false));
    if let Some(hint) = hint {
        label.on_hover_text(hint);
    }
}

/// A change made in a cell of a property column, applied once the view is drawn
pub enum MetaEdit {
    Set { path: PathBuf, def: i64, value: Option<String> },
    /// the ids a list property ends with, and the labels to add to an open list first
    Choice { path: PathBuf, def: i64, ids: Vec<i64>, new_labels: Vec<String> },
}

/// Writes what the cells of the property columns changed to the store
pub fn apply_edits(app: &mut FinderApp) {
    let edits = std::mem::take(&mut *app.meta_edits.borrow_mut());
    let Some(store) = app.tags.as_mut() else { return };
    for edit in edits {
        match edit {
            MetaEdit::Set { path, def, value } => store.set_meta_value(&path, def, value.as_deref()),
            MetaEdit::Choice { path, def, mut ids, new_labels } => {
                for label in new_labels {
                    if let Some(id) = store.add_choice_option(def, &label) {
                        ids.push(id);
                    }
                }
                let multiple = store.meta_def(def).is_some_and(|d| d.config.multiple);
                if !multiple {
                    ids.truncate(1);
                }
                let text = encode_ids(&ids, multiple);
                store.set_meta_value(&path, def, (!text.is_empty()).then_some(text).as_deref());
            }
        }
    }
}

/// The cell of a row with the editor of the type: a list as chips in the colors of its options, a checkbox, a field
/// for a text, a number or a date. A formula and a long text are only shown.
fn edit_cell(ui: &mut egui::Ui, app: &FinderApp, def: &MetaDef, path: &std::path::Path) {
    if app.tags.is_none() {
        return cell(ui, app, def, path);
    }
    let resolved = app.meta_resolved(def, path);
    match def.ty {
        MetaType::Choice => choice_cell(ui, app, def, path, &resolved),
        MetaType::Number if def.config.number_format == NumberFormat::Rating => {
            let (value, own) = match &*resolved {
                Resolved::Own(v) => (v.trim().parse::<f64>().unwrap_or(0.0), true),
                Resolved::Inherited { value: v, .. } => (v.trim().parse::<f64>().unwrap_or(0.0), false),
                _ => (0.0, false),
            };
            let max = def.config.max_stars();
            let n = value.round().clamp(0.0, max as f64) as u8;
            ui.scope(|ui| {
                if !own {
                    ui.multiply_opacity(0.5);
                }
                if let Some(n) = finder_notes::property_set::stars(ui, n, max, true) {
                    app.meta_edits.borrow_mut().push(MetaEdit::Set { path: path.to_path_buf(), def: def.id, value: (n > 0).then(|| n.to_string()) });
                }
            });
        }
        MetaType::Text if def.config.color => {
            let stored = match &*resolved {
                Resolved::Own(v) | Resolved::Inherited { value: v, .. } => v.clone(),
                _ => String::new(),
            };
            let mut color = finder_notes::property_set::parse_hex(&stored).unwrap_or(Color32::TRANSPARENT);
            ui.horizontal(|ui| {
                if egui::color_picker::color_edit_button_srgba(ui, &mut color, egui::color_picker::Alpha::Opaque).changed() {
                    app.meta_edits.borrow_mut().push(MetaEdit::Set { path: path.to_path_buf(), def: def.id, value: Some(to_hex(color)) });
                }
                if !stored.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&stored).small().weak()).selectable(false));
                    if matches!(&*resolved, Resolved::Own(_)) && ui.small_button("×").on_hover_text("Effacer la couleur").clicked() {
                        app.meta_edits.borrow_mut().push(MetaEdit::Set { path: path.to_path_buf(), def: def.id, value: None });
                    }
                }
            });
        }
        MetaType::Bool => {
            let on = matches!(&*resolved, Resolved::Own(v) | Resolved::Inherited { value: v, .. } if v.trim() == "1");
            let mut now = on;
            let muted = !matches!(&*resolved, Resolved::Own(_));
            let response = ui.add(egui::Checkbox::new(&mut now, ""));
            if muted {
                response.clone().on_hover_text("Valeur héritée ou absente : cliquer en met une sur cet élément");
            }
            if now != on {
                app.meta_edits.borrow_mut().push(MetaEdit::Set { path: path.to_path_buf(), def: def.id, value: Some(if now { "1" } else { "0" }.into()) });
            }
        }
        MetaType::Text | MetaType::Number | MetaType::Date => {
            let stored = match &*resolved {
                Resolved::Own(v) => editable(def, v),
                _ => String::new(),
            };
            let hint = match &*resolved {
                Resolved::Inherited { .. } | Resolved::Summary(_) => {
                    let text = resolved_text(def, &resolved, &date_text_of(def));
                    if matches!(&*resolved, Resolved::Summary(_)) { format!("≈ {text}") } else { text }
                }
                _ => String::new(),
            };
            let id = egui::Id::unique(("meta-cell", def.id, path));
            let mut buffer = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| stored.clone());
            // a text flagged as an address: a button after the field opens it (room kept for it only when there is one to open)
            let link = if def.ty == MetaType::Text { def.config.link } else { finder_notes::meta::LinkKind::None };
            let linked = link.href(&stored).is_some();
            let width = if linked { (ui.available_width() - 22.0).max(40.0) } else { f32::INFINITY };
            if linked {
                finder_notes::property_set::link_buttons(ui, link, std::slice::from_ref(&stored));
            }
            let response = ui.add(egui::TextEdit::singleline(&mut buffer).frame(egui::Frame::NONE).hint_text(RichText::new(hint).italics()).desired_width(width));
            if def.ty == MetaType::Date {
                // the calendar of the type under the cell, opened by a click in it: a day chosen is written at once
                use finder_widgets::date_pick::{date_picker_at, parse_label, DatePickOptions, DateTimeRange};
                let o = DatePickOptions { range: def.config.range, time: def.config.time };
                let state_id = id.with("calendar");
                let mut open: Option<DateTimeRange> = ui.data(|d| d.get_temp(state_id));
                if response.clicked() && open.is_none() {
                    open = Some(parse_label(&stored, &o, chrono::Local::now().date_naive()));
                }
                if let Some(mut value) = open {
                    let got = date_picker_at(ui.ctx(), &format!("meta-cell {} {}", def.id, path.display()), response.rect, &mut value, &o);
                    if got.changed {
                        let v = value.ordered();
                        let text = if v.is_empty() { None } else { Some(v.label(&o)) };
                        let stored_value = match text.as_deref().map(|t| parse_typed(def, t)) {
                            Some(Typed::Value(v)) => Some(Some(v)),
                            Some(_) => None,
                            None => Some(None),
                        };
                        if let Some(value) = stored_value {
                            app.meta_edits.borrow_mut().push(MetaEdit::Set { path: path.to_path_buf(), def: def.id, value });
                        }
                    }
                    ui.data_mut(|d| if got.closed { d.remove::<DateTimeRange>(state_id); } else { { d.insert_temp(state_id, value); } });
                }
            }
            if response.lost_focus() {
                if buffer != stored {
                    let value = match parse_typed(def, &buffer) {
                        Typed::Value(v) => Some(Some(v)),
                        Typed::Empty => Some(None),
                        Typed::Invalid => None,
                    };
                    if let Some(value) = value {
                        app.meta_edits.borrow_mut().push(MetaEdit::Set { path: path.to_path_buf(), def: def.id, value });
                    }
                }
                ui.data_mut(|d| d.remove_temp::<String>(id));
            } else if response.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, buffer));
            } else {
                ui.data_mut(|d| d.remove_temp::<String>(id));
            }
        }
        MetaType::LongText | MetaType::Formula => cell(ui, app, def, path),
    }
}

/// A list property in a cell: the editor of the properties pane, flat (a check box per option, a round for one choice)
fn choice_cell(ui: &mut egui::Ui, app: &FinderApp, def: &MetaDef, path: &std::path::Path, resolved: &Resolved) {
    let order = |id: &i64| def.config.options.iter().position(|o| o.id == *id);
    let shown: Vec<i64> = match resolved {
        Resolved::Own(v) | Resolved::Inherited { value: v, .. } => decode_ids(v),
        Resolved::Summary(s) => {
            let mut all: Vec<i64> = s.values.iter().flat_map(|(v, _)| decode_ids(v)).collect();
            all.sort_by_key(order);
            all.dedup();
            all
        }
        Resolved::None => vec![],
    };
    {
        // the editor of the properties pane: a combo box with a check box (or a round, for one choice) per option
        use finder_notes::property_set::{choice_combo, ChoiceChange, ChoiceSpec, PropOption};
        let options: Vec<PropOption> = def.config.options.iter().map(|o| PropOption { id: o.id.to_string(), label: o.label.clone(), color: (!o.color.is_empty()).then(|| parse_color(&o.color)) }).collect();
        let selected: Vec<String> = shown.iter().map(|i| i.to_string()).collect();
        let salt = egui::Id::unique(("meta-multi-cell", def.id, path));
        // the buttons of the addresses come before the values
        let labels: Vec<String> = if def.config.link == finder_notes::meta::LinkKind::None { vec![] } else { shown.iter().filter_map(|id| def.config.label_of(*id)).map(str::to_owned).collect() };
        let opened = labels.iter().filter(|l| def.config.link.href(l).is_some()).count();
        finder_notes::property_set::link_buttons(ui, def.config.link, &labels);
        let mut typed: String = ui.data(|d| d.get_temp(salt.with("new"))).unwrap_or_default();
        let spec = ChoiceSpec { salt, options: &options, selected: &selected, multiple: def.config.multiple, open: def.config.mode == ListMode::Open, editable: true, width: (ui.available_width() - 22.0 * opened as f32).max(40.0), add_hint: "Nouvelle valeur", note: None, flat: true, muted: !matches!(resolved, Resolved::Own(_)) };
        let change = choice_combo(ui, &spec, &mut typed);
        ui.data_mut(|d| d.insert_temp(salt.with("new"), typed));
        let edit = match change {
            Some(ChoiceChange::Choose(ids)) => Some((ids.iter().filter_map(|i| i.parse().ok()).collect::<Vec<i64>>(), vec![])),
            Some(ChoiceChange::Clear) => Some((vec![], vec![])),
            Some(ChoiceChange::AddOption(label)) => Some((if def.config.multiple { shown.clone() } else { vec![] }, vec![label])),
            None => None,
        };
        if let Some((ids, new_labels)) = edit {
            app.meta_edits.borrow_mut().push(MetaEdit::Choice { path: path.to_path_buf(), def: def.id, ids, new_labels });
        }
        return;
    }
}

/// The text a value is edited as
fn editable(def: &MetaDef, stored: &str) -> String {
    match def.ty {
        MetaType::Date => finder_notes::meta::date_label(def, stored),
        MetaType::Number if def.config.number_format == NumberFormat::Duration => {
            stored.trim().parse::<f64>().map(finder_notes::meta::duration_text).unwrap_or_else(|_| stored.to_owned())
        }
        _ => stored.to_owned(),
    }
}

/// The stored text of what was typed, None when it is empty or not a value of the type
enum Typed {
    Value(String),
    Empty,
    Invalid,
}

fn parse_typed(def: &MetaDef, text: &str) -> Typed {
    let t = text.trim();
    if t.is_empty() {
        return Typed::Empty;
    }
    match def.ty {
        // a number, a duration (`1h30`) or a note, by the format of the property
        MetaType::Number => match finder_notes::meta::parse_input(&mut def.clone(), t, chrono::Local::now().date_naive()) {
            Some(stored) => Typed::Value(stored),
            None => Typed::Invalid,
        },
        MetaType::Date => match finder_notes::meta::parse_input(&mut def.clone(), t, chrono::Local::now().date_naive()) {
            Some(stored) => Typed::Value(stored),
            None => Typed::Invalid,
        },
        _ => Typed::Value(text.to_owned()),
    }
}

enum Act {
    Set(i64, Option<String>),
    /// a list: the options the editor showed as chosen, and those it ends with
    Choose(i64, Vec<i64>, Vec<i64>),
    /// a new option of an open list, which is then put on the item
    AddAndPick(i64, String),
}

/// The item the pane is about: the one selected, or the folder shown
fn target(app: &FinderApp) -> (PathBuf, bool) {
    let chosen = app.vues_selection();
    let selected = if chosen.is_empty() { app.selected_paths() } else { chosen };
    match selected.as_slice() {
        [one] => (one.clone(), true),
        _ => (app.viewer_path().map(std::path::Path::to_path_buf).unwrap_or_else(|| app.folder().to_path_buf()), false),
    }
}

/// The row of the property set for a property: its editor, its value, and what the item has without a value of its own
fn property_of(app: &FinderApp, def: &MetaDef, resolved: &Resolved, stored: Option<&str>, from_file: bool, path: &std::path::Path) -> Property {
    let kind = match def.ty {
        MetaType::Text if def.config.color => Kind::Color { alpha: false },
        MetaType::Number if def.config.number_format == NumberFormat::Rating => Kind::Rating { max: def.config.max_stars() },
        MetaType::Text => Kind::Text,
        MetaType::LongText => Kind::LongText,
        MetaType::Number => Kind::Number,
        MetaType::Date => Kind::Date,
        MetaType::Bool => Kind::Bool,
        MetaType::Formula => Kind::Readonly,
        MetaType::Choice => Kind::Choice {
            options: def.config.options.iter().map(|o| PropOption { id: o.id.to_string(), label: o.label.clone(), color: (!o.color.is_empty()).then(|| parse_color(&o.color)) }).collect(),
            multiple: def.config.multiple,
            open: def.config.mode == ListMode::Open,
        },
    };
    let mut p = Property::new(&def.id.to_string(), &def.name, kind);
    p.group = def.config.group.clone();
    p.description = def.description.clone();
    p.link = if matches!(def.ty, MetaType::Text | MetaType::Choice) { def.config.link } else { Default::default() };
    p.date = finder_widgets::date_pick::DatePickOptions { range: def.config.range, time: def.config.time };
    p.hint = match def.ty {
        MetaType::Date => "jj/mm/aaaa, demain, 12 mars…".into(),
        MetaType::Number if def.config.number_format == NumberFormat::Duration => "1h30, 90 min, 1:30…".into(),
        MetaType::Number => "nombre".into(),
        _ => String::new(),
    };
    if def.ty == MetaType::Number && def.config.number_format == NumberFormat::Plain {
        p.unit = def.config.unit.clone();
    }
    match (def.ty, stored) {
        (MetaType::Formula, _) => p.value = app.meta_formula(def, path).to_string(),
        (MetaType::Choice, Some(v)) => p.selected = decode_ids(v).iter().map(|i| i.to_string()).collect(),
        (_, Some(v)) => p.value = editable(def, v),
        _ => {}
    }
    // where the value comes from: the front matter of a note (source `fm`), else the base
    use finder_notes::property_set::Origin;
    p.origin = match (def.ty, stored, resolved) {
        (MetaType::Formula, _, _) => Origin::Formula,
        (_, Some(_), _) if from_file => Origin::File,
        (_, Some(_), _) => Origin::Base,
        (_, None, Resolved::Inherited { .. }) => Origin::Inherited,
        (_, None, Resolved::Summary(_)) => Origin::Summary,
        _ => Origin::None,
    };
    if stored.is_none() && def.ty != MetaType::Formula {
        p.note = match resolved {
            Resolved::Inherited { from, .. } => {
                let name = std::path::Path::new(from).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| from.clone());
                format!("↳ {} · hérité de {name}", resolved_text(def, resolved, &date_text_of(def)))
            }
            Resolved::Summary(s) => format!("≈ {} · résumé de {}", resolved_text(def, resolved, &date_text_of(def)), crate::model::count(s.items, "élément", "éléments")),
            _ => String::new(),
        };
    }
    p
}

/// The pane of the properties: for the selected item (or the folder shown), one editor per property
pub fn pane(app: &mut FinderApp, ui: &mut egui::Ui) {
    if app.tags.is_none() {
        ui.weak("Base indisponible");
        return;
    }
    let chosen = app.vues_selection();
    let selection = if chosen.is_empty() { app.selected_paths() } else { chosen };
    let (path, selected) = target(app);
    // several items: one editor per property for all of them (their common value, or « mixte »)
    let paths: Vec<PathBuf> = if selection.len() > 1 { selection } else { vec![path.clone()] };
    let many = paths.len() > 1;
    let defs = app.tags.as_ref().map(|s| s.meta_defs()).unwrap_or_default();
    ui.horizontal(|ui| {
        if many {
            ui.label(RichText::new(format!("{} éléments", paths.len())).strong());
            return;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
        // the icon of the file (the one of the system, else a folder or a page), then its name
        let side = 18.0;
        match finder_widgets::icons::entry_icon_uri(ui.ctx(), &path, path.is_dir(), side) {
            Some(uri) => {
                ui.add(egui::Image::new(uri).fit_to_exact_size(egui::vec2(side, side)));
            }
            None => {
                let glyph = if path.is_dir() { finder_widgets::icons::Glyph::Folder } else { finder_widgets::icons::Glyph::Document };
                ui.add(glyph.image(ui.visuals().text_color(), side));
            }
        }
        ui.label(RichText::new(name).strong());
        if !selected {
            // the item the properties are of when nothing is selected: the file in the viewer, else the folder
            ui.weak(if path.is_dir() { "(dossier affiché)" } else if path.extension().is_some_and(|x| x == "md") { "(note ouverte)" } else { "(fichier ouvert)" });
        }
    });
    // the management of the properties and the rules of indexation are in the settings (Réglages › Propriétés)
    if defs.is_empty() {
        ui.weak("Aucune propriété dans la base.");
        if ui.button("Créer une propriété…").clicked() {
            app.meta.manager = Some(Manager::default());
        }
        return;
    }
    if app.meta.path.as_ref() != Some(&path) {
        app.meta.path = Some(path.clone());
    }
    let rows: Vec<Property> = if many {
        rows_of_many(app, &defs, &paths)
    } else {
        let values = app.tags.as_ref().map(|s| s.meta_values_of(&path)).unwrap_or_default();
        let from_file = app.tags.as_ref().map(|s| s.meta_from_file(&path)).unwrap_or_default();
        let resolved: Vec<Rc<Resolved>> = defs.iter().map(|d| if d.ty == MetaType::Formula { Rc::new(Resolved::None) } else { app.meta_resolved(d, &path) }).collect();
        let mut rows = system_rows(app, &path, app.meta.rename.as_ref());
        rows.extend(pdf_rows(app, &path));
        rows.extend(defs.iter().zip(&resolved).map(|(def, resolved)| property_of(app, def, resolved, values.get(&def.id).map(String::as_str), from_file.contains(&def.id), &path)));
        rows
    };
    // the second line: the filter, and at its end two menus of icons, the order (by group or by name) and the
    // properties listed (all, those that have a value, those of the markdown); the count is in the hint of the filter
    let total = rows.len();
    let listed_count = rows.iter().filter(|p| listed(p, app.meta.shown)).count();
    ui.horizontal(|ui| {
        use crate::glyphs;
        let menus = 2.0 * 34.0 + ui.spacing().item_spacing.x * 2.0;
        let hint = if app.meta.shown == Shown::All { format!("Filtrer ({total})") } else { format!("Filtrer ({listed_count} sur {total})") };
        ui.add(egui::TextEdit::singleline(&mut app.meta.set.filter).hint_text(hint).desired_width((ui.available_width() - menus).max(60.0)));
        let grouped = app.meta.set.grouped;
        let order = glyphs::segmented(ui, "properties-order", 14.0, &[glyphs::cell(if grouped { glyphs::TREE } else { glyphs::by_name("sort") }, false, "Ordre : par groupe ou de A à Z")]);
        egui::Popup::menu(&order.responses[0]).style(finder_style::style::menu_style()).show(|ui| {
            for (by_group, label, icon) in [(true, "Par groupe", glyphs::TREE), (false, "De A à Z", glyphs::by_name("sort"))] {
                let tint = ui.visuals().text_color();
                if ui.add(egui::Button::image_and_text(glyphs::image(icon, 14.0, tint), label).selected(grouped == by_group)).clicked() {
                    app.meta.set.grouped = by_group;
                    ui.close();
                }
            }
        });
        let icon_of = |shown: Shown| match shown {
            Shown::All => "list",
            Shown::Filled => "check",
            Shown::File => "markdown",
        };
        let show = glyphs::segmented(ui, "properties-shown", 14.0, &[glyphs::cell(glyphs::by_name(icon_of(app.meta.shown)), app.meta.shown != Shown::All, "Propriétés affichées : toutes, renseignées ou celles du markdown")]);
        egui::Popup::menu(&show.responses[0]).style(finder_style::style::menu_style()).show(|ui| {
            for (choice, label) in [(Shown::All, "Toutes"), (Shown::Filled, "Renseignées"), (Shown::File, "Du markdown")] {
                let count = rows.iter().filter(|p| listed(p, choice)).count();
                let tint = ui.visuals().text_color();
                let item = egui::Button::image_and_text(glyphs::image(glyphs::by_name(icon_of(choice)), 14.0, tint), label).selected(app.meta.shown == choice).shortcut_text(count.to_string());
                if ui.add(item).clicked() {
                    app.meta.shown = choice;
                    ui.close();
                }
            }
        });
    });
    let shown = app.meta.shown;
    let rows: Vec<Property> = rows.into_iter().filter(|p| listed(p, shown)).collect();
    if rows.is_empty() && total > 0 {
        ui.weak(match shown {
            Shown::File => "Aucune propriété écrite dans le markdown de ce fichier.",
            _ => "Aucune propriété renseignée.",
        });
        return;
    }
    let mut options = PropertySetOptions::new(egui::Id::unique("meta-set"));
    // the order and the filter are on the line above
    options.toolbar = false;
    // the state of the editors is the one of these items: another selection starts afresh
    options.key = if many { format!("{} éléments: {}", paths.len(), paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("|")) } else { path.to_string_lossy().into_owned() };
    options.default_group = "Divers".into();
    options.grouped_label = "Par groupe".into();
    options.alphabetical_label = "A–Z".into();
    options.filter_hint = "Filtrer".into();
    options.clear_tip = "Effacer la valeur".into();
    options.add_hint = "Ajouter une option".into();
    options.empty_text = "Aucune propriété".into();
    let mut changes = finder_notes::property_set::property_set(ui, &mut app.meta.set, &rows, &options);
    // the name and the extension: what is typed is kept, Enter renames, Escape or leaving the field drops it
    changes.retain(|change| match change {
        Change::Set { id, value } if id.starts_with("sys.") => {
            app.meta.rename = Some((path.clone(), id.clone(), value.clone()));
            false
        }
        Change::Clear { id } if id.starts_with("sys.") => {
            app.meta.rename = Some((path.clone(), id.clone(), String::new()));
            false
        }
        _ => true,
    });
    // a value typed in another row: the name being typed is left
    if !changes.is_empty() {
        app.meta.rename = None;
    }
    if let Some((at, row, text)) = app.meta.rename.clone() {
        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if at != path || escape {
            app.meta.rename = None;
        } else if enter {
            app.meta.rename = None;
            let (stem, extension) = name_parts(&at);
            let name = if row == "sys.name" {
                if at.is_dir() { text.trim().to_owned() } else { joined_name(&text, &extension) }
            } else {
                joined_name(&stem, &text)
            };
            if row == "sys.name" && text.trim().is_empty() {
                // an empty name would leave the extension alone, a hidden file
                app.notice = Some("Nom invalide".into());
            } else {
                app.rename_to(&at, &name);
            }
        } else if !ui.ctx().text_edit_focused() {
            app.meta.rename = None;
        }
    }
    let mut acts: Vec<Act> = vec![];
    for change in changes {
        let def_of = |id: &str| id.parse::<i64>().ok().and_then(|id| defs.iter().find(|d| d.id == id));
        match change {
            Change::Clear { id } => {
                if let Some(def) = def_of(&id) {
                    acts.push(Act::Set(def.id, None));
                }
            }
            Change::Set { id, value } => {
                let Some(def) = def_of(&id) else { continue };
                if def.ty == MetaType::Bool {
                    acts.push(Act::Set(def.id, Some(value)));
                } else {
                    match parse_typed(def, &value) {
                        Typed::Value(v) => acts.push(Act::Set(def.id, Some(v))),
                        Typed::Empty => acts.push(Act::Set(def.id, None)),
                        Typed::Invalid => {}
                    }
                }
            }
            Change::Choose { id, ids } => {
                let Some(def) = def_of(&id) else { continue };
                let ids: Vec<i64> = ids.iter().filter_map(|i| i.parse().ok()).collect();
                let shown: Vec<i64> = rows.iter().find(|r| r.id == id).map(|r| r.selected.iter().filter_map(|i| i.parse().ok()).collect()).unwrap_or_default();
                acts.push(Act::Choose(def.id, shown, ids));
            }
            Change::AddOption { id, label } => {
                if let Some(def) = def_of(&id) {
                    acts.push(Act::AddAndPick(def.id, label));
                }
            }
        }
    }
    if acts.is_empty() {
        return;
    }
    let Some(store) = app.tags.as_mut() else { return };
    for act in acts {
        match act {
            Act::Set(def, value) => {
                for path in &paths {
                    store.set_meta_value(path, def, value.as_deref());
                }
            }
            Act::Choose(def, shown, chosen) => {
                let multiple = store.meta_def(def).is_some_and(|d| d.config.multiple);
                for path in &paths {
                    let own = store.meta_value(path, def).map(|v| decode_ids(&v)).unwrap_or_default();
                    let ids = apply_choice_delta(&own, &shown, &chosen, multiple);
                    if ids != own {
                        let text = encode_ids(&ids, multiple);
                        store.set_meta_value(path, def, (!text.is_empty()).then_some(text.as_str()));
                    }
                }
            }
            Act::AddAndPick(def, label) => {
                let Some(option) = store.add_choice_option(def, &label) else { continue };
                let multiple = store.meta_def(def).is_some_and(|d| d.config.multiple);
                for path in &paths {
                    let mut ids = if multiple { store.meta_value(path, def).map(|v| decode_ids(&v)).unwrap_or_default() } else { vec![] };
                    if !ids.contains(&option) {
                        ids.push(option);
                    }
                    store.set_meta_value(path, def, Some(&encode_ids(&ids, multiple)));
                }
            }
        }
    }
}

/// The rows of the pane for several items: a value they all have is shown and edited as for one; values that differ
/// show « mixte » (a list ticks the options they all have), and what is set goes to all of them
fn rows_of_many(app: &FinderApp, defs: &[MetaDef], paths: &[PathBuf]) -> Vec<Property> {
    let Some(store) = app.tags.as_ref() else { return vec![] };
    let values: Vec<HashMap<i64, String>> = paths.iter().map(|p| store.meta_values_of(p)).collect();
    defs.iter()
        .map(|def| {
            if def.ty == MetaType::Formula {
                let texts: Vec<Rc<String>> = paths.iter().map(|p| app.meta_formula(def, p)).collect();
                let mut p = property_of(app, def, &Resolved::None, None, false, &paths[0]);
                if texts.windows(2).any(|w| w[0] != w[1]) {
                    p.value = String::new();
                    p.note = "mixte".into();
                }
                return p;
            }
            let own: Vec<Option<&str>> = values.iter().map(|m| m.get(&def.id).map(String::as_str)).collect();
            if own.windows(2).all(|w| w[0] == w[1]) {
                return property_of(app, def, &Resolved::None, own[0], false, &paths[0]);
            }
            let mut p = property_of(app, def, &Resolved::None, None, false, &paths[0]);
            let mut distinct: Vec<Option<&str>> = own.clone();
            distinct.sort();
            distinct.dedup();
            p.note = format!("mixte · {}", crate::model::count(distinct.len(), "valeur", "valeurs"));
            if def.ty == MetaType::Choice {
                let lists: Vec<Vec<i64>> = own.iter().map(|v| v.map(decode_ids).unwrap_or_default()).collect();
                p.selected = common_ids(&lists).iter().map(|i| i.to_string()).collect();
            }
            p
        })
        .collect()
}

/// The window that manages the definitions
pub fn modal(app: &mut FinderApp, ctx: &egui::Context) {
    manager_ui(app, Host::Modal(ctx));
}

/// The page *Propriétés* of the settings window: the list of the properties and the panel of the one chosen
pub fn manager_page(app: &mut FinderApp, ui: &mut egui::Ui) {
    manager_ui(app, Host::Page(ui));
}

fn manager_ui(app: &mut FinderApp, mut host: Host) {
    let page = host.is_page();
    let ctx = host.ctx();
    let Some(mut manager) = (if page { Some(app.meta.manager_page.take().unwrap_or_default()) } else { app.meta.manager.take() }) else { return };
    let Some(store) = app.tags.as_mut() else { return };
    let defs = store.meta_defs();
    // the draft follows the property chosen; a deleted one is forgotten
    if manager.selected.is_some_and(|id| !defs.iter().any(|d| d.id == id)) {
        manager.selected = None;
    }
    if manager.selected.is_none() {
        manager.selected = defs.first().map(|d| d.id);
    }
    if manager.draft.as_ref().map(|d| d.id) != manager.selected {
        manager.draft = manager.selected.and_then(|id| defs.iter().find(|d| d.id == id).cloned());
        manager.confirm_option = None;
        manager.confirm_property = false;
    }
    let mut close = false;
    let mut save = false;
    let mut created: Option<i64> = None;
    let items: Vec<SettingsItem> = defs.iter().map(|d| SettingsItem { id: d.id.to_string(), label: d.name.clone(), hint: d.ty.label().to_owned(), section: d.config.group.trim().to_owned() }).collect();
    let selected = manager.selected.map(|id| id.to_string());
    let adding = manager.adding;
    let mut options = SettingsOptions::new(egui::Id::unique("meta-manager"));
    options.title = "Propriétés".into();
    options.subtitle = "Un nom, un type et une description. Les valeurs se mettent sur les fichiers et dossiers depuis le panneau Propriétés.".into();
    options.list_title = "Propriétés".into();
    options.add_label = "Nouvelle propriété".into();
    options.empty_text = "Aucune propriété".into();
    options.search_hint = "Chercher ou créer une propriété…".into();
    options.create_from_search = true;
    options.width = 780.0;
    options.height = 430.0;
    options.adding = adding;
    options.frame = Some(crate::glyphs::popup_frame(&ctx));
    // the state of the list is taken out while the panel borrows the rest of the manager
    let mut win = std::mem::take(&mut manager.win);
    let events = show_settings(
        &mut host,
        &mut win,
        &options,
        &items,
        selected.as_deref(),
        |ui| {
            crate::glyphs::modal_visuals(ui);
            if adding {
                new_property_form(ui, &mut manager, store, &mut created);
                return;
            }
        let Some(draft) = manager.draft.as_mut() else {
            ui.weak("Choisis une propriété ou crées-en une.");
            return;
        };
        let usage = store.meta_usage(draft.id);
        let lists = if draft.ty == MetaType::Choice { store.meta_lists() } else { vec![] };
        let mut list_act: Option<ListAct> = None;
        let field_w = (ui.available_width() - 110.0).max(180.0);
        egui::Grid::new("meta-fields").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Nom");
            let name = ui.add(egui::TextEdit::singleline(&mut draft.name).desired_width(field_w));
            if name.lost_focus() {
                save = true;
            }
            ui.end_row();
            ui.label("Type");
            ui.label(draft.ty.label());
            ui.end_row();
            ui.label("Groupe");
            if ui.add(egui::TextEdit::singleline(&mut draft.config.group).hint_text("Divers").desired_width(field_w)).lost_focus() {
                save = true;
            }
            ui.end_row();
            ui.label("Description");
            let description = ui.add(egui::TextEdit::multiline(&mut draft.description).desired_rows(2).desired_width(field_w));
            if description.lost_focus() {
                save = true;
            }
            ui.end_row();
            if draft.ty != MetaType::Formula {
                // what a value does around its item: passed on to what the folder holds, summed up on a folder
                ui.label("Portée");
                ui.vertical(|ui| {
                    let mut inherit = !draft.config.no_inherit;
                    if ui.checkbox(&mut inherit, "Transmise aux éléments du dossier").on_hover_text("La valeur d'un dossier vaut pour ce qu'il contient (en italique, « hérité de … »), sauf une valeur propre").changed() {
                        draft.config.no_inherit = !inherit;
                        save = true;
                    }
                    let mut summary = !draft.config.no_summary;
                    if ui.checkbox(&mut summary, "Résumée sur le dossier").on_hover_text("Un dossier sans valeur montre le résumé des valeurs de son contenu (« ≈ … »)").changed() {
                        draft.config.no_summary = !summary;
                        save = true;
                    }
                });
                ui.end_row();
            }
            if draft.ty == MetaType::Number {
                ui.label("Affichage");
                ui.horizontal(|ui| {
                    for format in NumberFormat::ALL {
                        if ui.radio_value(&mut draft.config.number_format, format, format.label()).changed() {
                            save = true;
                        }
                    }
                })
                .response
                .on_hover_text("Une note se donne en cliquant sur les étoiles ; une durée se tape 1h30, 90 min ou 1:30 (un nombre seul compte en minutes)");
                ui.end_row();
                match draft.config.number_format {
                    NumberFormat::Plain => {
                        ui.label("Unité");
                        if ui.add(egui::TextEdit::singleline(&mut draft.config.unit).desired_width(80.0)).lost_focus() {
                            save = true;
                        }
                        ui.end_row();
                    }
                    NumberFormat::Rating => {
                        ui.label("Étoiles");
                        let mut max = draft.config.max_stars();
                        if ui.add(egui::DragValue::new(&mut max).range(2..=10)).changed() {
                            draft.config.stars = max;
                            save = true;
                        }
                        ui.end_row();
                    }
                    NumberFormat::Duration => {}
                }
            }
            if draft.ty == MetaType::Text {
                ui.label("Couleur");
                if ui.checkbox(&mut draft.config.color, "La valeur est une couleur (#rrggbb), choisie dans une palette").changed() {
                    save = true;
                }
                ui.end_row();
            }
            if draft.ty == MetaType::Formula {
                ui.label("Formule");
                ui.vertical(|ui| {
                    let edit = ui.add(egui::TextEdit::multiline(&mut draft.config.formula).desired_rows(2).desired_width(field_w).hint_text("{filename} {Statut}"));
                    if edit.lost_focus() {
                        save = true;
                    }
                    ui.weak("{nom} : filename, stem, ext, parent, path, size, modified, ou une autre propriété. {nom:upper}, :lower, :title, :.2f, :03d.");
                });
                ui.end_row();
            }
            if matches!(draft.ty, MetaType::Text | MetaType::Choice) {
                ui.label("Lien");
                ui.horizontal(|ui| {
                    for kind in finder_notes::meta::LinkKind::ALL {
                        if ui.radio_value(&mut draft.config.link, kind, kind.label()).changed() {
                            save = true;
                        }
                    }
                })
                .response
                .on_hover_text("Les valeurs de cette propriété sont des adresses e-mail, des URL ou des numéros de téléphone : un bouton à côté les ouvre");
                ui.end_row();
            }
            if draft.ty == MetaType::Date {
                ui.label("Date");
                ui.vertical(|ui| {
                    if ui.checkbox(&mut draft.config.time, "Avec l'heure").changed() {
                        save = true;
                    }
                    if ui.checkbox(&mut draft.config.range, "Plage : un début et une fin").changed() {
                        save = true;
                    }
                });
                ui.end_row();
            }
            if draft.ty == MetaType::Choice {
                ui.label("Liste");
                ui.vertical(|ui| {
                    if ui.radio_value(&mut draft.config.mode, ListMode::Closed, "Fermée : seules les options ci-dessous").changed() {
                        save = true;
                    }
                    if ui.radio_value(&mut draft.config.mode, ListMode::Open, "Ouverte : une nouvelle valeur s'ajoute à la liste").changed() {
                        save = true;
                    }
                    if ui.checkbox(&mut draft.config.multiple, "Plusieurs valeurs à la fois").changed() {
                        save = true;
                    }
                });
                ui.end_row();
                // one list of options for several properties (the people for « Responsable » and « Validé par »)
                ui.label("Partage");
                ui.vertical(|ui| match draft.config.list.and_then(|l| lists.iter().find(|x| x.0 == l)) {
                    Some((_, name, users)) => {
                        ui.label(format!("Liste partagée « {name} » : {}", users.join(", ")));
                        ui.weak("Ses options, leur ordre, leurs couleurs et le mode ouvert ou fermé sont communs.");
                        if ui.button("Ne plus partager (garder une copie des options)").clicked() {
                            list_act = Some(ListAct::Leave);
                        }
                    }
                    None => {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut manager.share_name).hint_text("Nom de la liste").desired_width(160.0));
                            let ok = !manager.share_name.trim().is_empty() && !lists.iter().any(|l| l.1.to_lowercase() == manager.share_name.trim().to_lowercase());
                            if ui.add_enabled(ok, egui::Button::new("Partager ces options")).clicked() {
                                list_act = Some(ListAct::Share(manager.share_name.trim().to_owned()));
                            }
                        });
                        for (id, name, users) in &lists {
                            let tip = format!("Les options de « {name} » remplacent celles-ci ; les valeurs gardent leurs libellés. Utilisée par : {}", users.join(", "));
                            if ui.button(format!("Utiliser la liste « {name} »")).on_hover_text(tip).clicked() {
                                list_act = Some(ListAct::Use(*id));
                            }
                        }
                    }
                });
                ui.end_row();
            }
        });
        if draft.ty == MetaType::Choice {
            ui.add_space(6.0);
            ui.label(RichText::new("Options").strong());
            let ids: Vec<i64> = draft.config.options.iter().map(|o| o.id).collect();
            let mut remove: Option<i64> = None;
            let mut merge: Option<(i64, i64)> = None;
            let mut rows: Vec<(i64, egui::Rect)> = vec![];
            ui.scope(|ui| {
                let labels: Vec<(i64, String)> = draft.config.options.iter().map(|o| (o.id, o.label.clone())).collect();
                for id in &ids {
                    let used = store.choice_usage(draft.id, *id);
                    let Some(at) = draft.config.options.iter().position(|o| o.id == *id) else { continue };
                    let row = ui.horizontal(|ui| {
                        // the grip: drag the option to another place
                        let (grip, grip_response) = ui.allocate_exact_size(egui::vec2(14.0, 22.0), egui::Sense::drag());
                        if grip_response.drag_started() {
                            manager.drag_option = Some(*id);
                        }
                        if grip_response.hovered() || manager.drag_option == Some(*id) {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        }
                        let dots = ui.visuals().text_color().gamma_multiply(0.5);
                        for dx in [-2.5f32, 2.5] {
                            for dy in [-4.0f32, 0.0, 4.0] {
                                ui.painter().circle_filled(grip.center() + egui::vec2(dx, dy), 1.2, dots);
                            }
                        }
                        let option = &mut draft.config.options[at];
                        let mut color = if option.color.is_empty() { Color32::from_gray(150) } else { parse_color(&option.color) };
                        if ui.color_edit_button_srgba(&mut color).changed() {
                            option.color = to_hex(color);
                            save = true;
                        }
                        let mut label = option.label.clone();
                        let edit = ui.add(egui::TextEdit::singleline(&mut label).desired_width(160.0));
                        if edit.changed() {
                            // refused when empty or taken: the text comes back
                            if draft.config.rename_option(*id, &label) {
                                save = true;
                            }
                        }
                        ui.weak(format!("{used}"));
                        // the trash: a first click asks, a second one deletes
                        let armed = manager.confirm_option == Some(*id);
                        // no text: it would move the icon, the tip says what a second click does
                        let tip = if armed { if used > 0 { format!("Cliquer encore pour retirer de {used} élément(s) et supprimer") } else { "Cliquer encore pour supprimer".to_owned() } } else { "Supprimer l'option".to_owned() };
                        let trash = glyphs::button(ui, glyphs::TRASH, 13.0, armed, &tip);
                        if trash.clicked() {
                            if armed { remove = Some(*id) } else { manager.confirm_option = Some(*id); manager.confirm_fresh = true; }
                        }
                        if !armed && labels.len() > 1 {
                            egui::containers::menu::MenuButton::new("Fusionner dans…")
                                .config(finder_style::style::menu_config())
                                .ui(ui, |ui| {
                                    for (other, name) in &labels {
                                        if other != id && ui.button(name).clicked() {
                                            merge = Some((*id, *other));
                                            ui.close();
                                        }
                                    }
                                });
                        }
                        if armed && !manager.confirm_fresh && !trash.hovered() && ui.input(|i| i.pointer.any_pressed() || i.key_pressed(egui::Key::Escape)) {
                            manager.confirm_option = None;
                        }
                    });
                    rows.push((*id, row.response.rect));
                }
                if ids.is_empty() {
                    ui.weak("Aucune option");
                }
            });
            // the drag: the option follows the row under the mouse
            if let Some(moving) = manager.drag_option {
                if ui.input(|i| i.pointer.any_down()) {
                    if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                        let to = if p.y < rows.first().map_or(0.0, |r| r.1.top()) {
                            rows.first().map(|r| r.0)
                        } else if p.y > rows.last().map_or(0.0, |r| r.1.bottom()) {
                            rows.last().map(|r| r.0)
                        } else {
                            rows.iter().find(|r| r.1.y_range().contains(p.y)).map(|r| r.0)
                        };
                        if let (Some(to), Some(from)) = (to.and_then(|t| ids.iter().position(|i| *i == t)), ids.iter().position(|i| *i == moving)) {
                            if to != from {
                                draft.config.move_option(moving, to as isize - from as isize);
                                save = true;
                            }
                        }
                    }
                    ui.ctx().request_repaint();
                } else {
                    manager.drag_option = None;
                }
            }
            manager.confirm_fresh = false;
            ui.horizontal(|ui| {
                let edit = ui.add(egui::TextEdit::singleline(&mut manager.new_option).hint_text("Ajouter une option").desired_width(200.0));
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button("Ajouter").clicked() || enter) && draft.config.add_option(&manager.new_option).is_some() {
                    manager.new_option.clear();
                    save = true;
                    edit.request_focus();
                }
            });
            // what changes the values goes to the base at once, then the draft is read again
            if let Some(id) = remove {
                store.update_meta(draft);
                store.remove_choice_option(draft.id, id);
                manager.confirm_option = None;
                manager.draft = None;
            } else if let Some((from, into)) = merge {
                store.update_meta(draft);
                store.merge_choice_option(draft.id, from, into);
                manager.draft = None;
            } else if let Some(act) = list_act {
                store.update_meta(draft);
                match act {
                    ListAct::Share(name) => {
                        if store.share_list(draft.id, &name).is_some() {
                            manager.share_name.clear();
                        }
                    }
                    ListAct::Use(list) => {
                        store.use_list(draft.id, list);
                    }
                    ListAct::Leave => store.leave_list(draft.id),
                }
                manager.draft = None;
            }
        }
        let Some((draft_id, draft_name)) = manager.draft.as_ref().map(|d| (d.id, d.name.clone())) else { return };
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if manager.confirm_property {
                ui.label(format!("Supprimer « {draft_name} » et ses {usage} valeur(s) ?"));
                if ui.button("Supprimer").clicked() {
                    store.delete_meta(draft_id);
                    manager.confirm_property = false;
                    manager.selected = None;
                    manager.draft = None;
                }
                if ui.button("Annuler").clicked() {
                    manager.confirm_property = false;
                }
            } else if ui.add(finder_widgets::button::button(finder_widgets::button::Role::Danger, "Supprimer la propriété")).clicked() {
                manager.confirm_property = true;
            }
        });
        },
        |ui| {
            crate::glyphs::modal_visuals(ui);
            ui.weak(crate::model::count(items.len(), "propriété", "propriétés"));
        },
    );
    manager.win = win;
    for event in events {
        match event {
            SettingsEvent::Select(id) => {
                manager.selected = id.parse().ok();
                manager.adding = false;
            }
            SettingsEvent::Move { from, to } => {
                if let Some(d) = defs.get(from) {
                    store.move_meta(d.id, to as isize - from as isize);
                }
            }
            SettingsEvent::Add => {
                manager.adding = true;
                manager.new_fresh = true;
            }
            // a property dropped in another section: it takes that group (the draft too, or saving it would put the
            // old one back)
            SettingsEvent::Regroup { id, section } => {
                if let Some(mut def) = id.parse::<i64>().ok().and_then(|id| defs.iter().find(|d| d.id == id).cloned()) {
                    def.config.group = section.clone();
                    store.update_meta(&def);
                    if let Some(draft) = manager.draft.as_mut().filter(|d| d.id == def.id) {
                        draft.config.group = section;
                    }
                }
            }
            // the search names no property: the form of a new one, with that name
            SettingsEvent::Create(name) => {
                manager.adding = true;
                manager.new_fresh = true;
                manager.new_name = name;
            }
            SettingsEvent::Close => close = true,
        }
    }
    if let Some(id) = created {
        manager.selected = Some(id);
        manager.adding = false;
        manager.draft = None;
    }
    if save {
        if let Some(draft) = manager.draft.as_ref() {
            if !store.update_meta(draft) {
                // the name was refused (empty, or another property has it): the stored one comes back
                manager.draft = store.meta_def(draft.id).map(|stored| MetaDef { config: draft.config.clone(), description: draft.description.clone(), ..stored });
                if let Some(d) = manager.draft.as_ref() {
                    store.update_meta(d);
                }
            }
        }
    }
    if page {
        app.meta.manager_page = Some(manager);
    } else if !close && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.meta.manager = Some(manager);
    }
}


/// The panel of a new property: its name, type, group and description, then "Créer"
fn new_property_form(ui: &mut egui::Ui, manager: &mut Manager, store: &mut finder_store::tagstore::TagStore, created: &mut Option<i64>) {
    ui.label(RichText::new("Nouvelle propriété").strong().size(finder_style::scale::text::L));
    ui.add_space(6.0);
    let field_w = (ui.available_width() - 110.0).max(180.0);
    egui::Grid::new("meta-new-fields").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        ui.label("Nom");
        let name = ui.add(egui::TextEdit::singleline(&mut manager.new_name).desired_width(field_w));
        if manager.new_fresh {
            name.request_focus();
            manager.new_fresh = false;
        }
        ui.end_row();
        ui.label("Type");
        egui::ComboBox::from_id_salt("meta-new-type")
            .selected_text(MetaType::ALL[manager.new_type].label())
            .width(field_w)
            .popup_style(finder_style::popup_style::modifier(
                finder_style::popup_style::Kind::Dropdown,
            ))
            .show_ui(ui, |ui| {
                for (i, ty) in MetaType::ALL.iter().enumerate() {
                    ui.selectable_value(&mut manager.new_type, i, ty.label());
                }
            });
        ui.end_row();
        ui.label("Groupe");
        ui.add(egui::TextEdit::singleline(&mut manager.new_group).hint_text("Divers").desired_width(field_w));
        ui.end_row();
        ui.label("Description");
        ui.add(egui::TextEdit::multiline(&mut manager.new_description).desired_rows(2).desired_width(field_w));
        ui.end_row();
    });
    ui.add_space(8.0);
    let taken = store.meta_defs().iter().any(|d| d.name.to_lowercase() == manager.new_name.trim().to_lowercase());
    if taken && !manager.new_name.trim().is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, "Une propriété porte déjà ce nom");
    }
    ui.horizontal(|ui| {
        let ok = !manager.new_name.trim().is_empty() && !taken;
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter)) && ok;
        if ui.add_enabled(ok, finder_widgets::button::button(finder_widgets::button::Role::Primary, "Créer").min_size(egui::vec2(88.0, 26.0))).clicked() || enter {
            if let Some(id) = store.create_meta(&manager.new_name, MetaType::ALL[manager.new_type]) {
                if let Some(mut def) = store.meta_def(id) {
                    def.config.group = manager.new_group.trim().to_owned();
                    def.description = manager.new_description.trim().to_owned();
                    store.update_meta(&def);
                }
                manager.new_name.clear();
                manager.new_group.clear();
                manager.new_description.clear();
                *created = Some(id);
            }
        }
        if ui.button("Annuler").clicked() {
            manager.adding = false;
        }
    });
}

/// What the window of the rules keeps between two frames
#[derive(Default)]
pub struct RulesUi {
    /// the folder and the pattern of the rule being added
    root: String,
    pattern: String,
    name: String,
    selected: Option<i64>,
    adding: bool,
    confirm_delete: bool,
    win: SettingsState,
    /// what the rule shown would write, for its folder, its pattern and the version of the base
    preview: Option<((String, String, u64), Preview)>,
}

type Preview = (usize, Vec<(String, Vec<(String, String, bool)>)>);

impl RulesUi {
    /// The preview of a rule, read again when its folder, its pattern or the base changes
    fn preview(&mut self, db: &rusqlite::Connection, version: u64, root: &str, pattern: &str) -> &Preview {
        let wanted = (root.trim().to_owned(), pattern.trim().to_owned(), version);
        if self.preview.as_ref().is_none_or(|(k, _)| *k != wanted) {
            let found = finder_store::metastore::preview_rule(db, root, pattern, 12);
            self.preview = Some((wanted, found));
        }
        &self.preview.as_ref().expect("just set").1
    }
}

/// What a rule would write: the number of folders, and a few of them with their values (red: refused)
fn rule_preview(ui: &mut egui::Ui, preview: &Preview) {
    let (count, shown) = preview;
    ui.add_space(4.0);
    if *count == 0 {
        ui.weak("Aperçu : aucun dossier connu de l'index ne reçoit de valeur (indexe le dossier, ou visite-le).");
        return;
    }
    ui.label(RichText::new(format!("Aperçu : {count} dossier(s) reçoivent des valeurs")).small().strong());
    egui::ScrollArea::vertical().id_salt("rule-preview").max_height(150.0).show(ui, |ui| {
        egui::Grid::new("rule-preview-grid").num_columns(2).spacing([12.0, 2.0]).striped(true).show(ui, |ui| {
            for (folder, values) in shown {
                ui.add(egui::Label::new(RichText::new(folder).small()).truncate());
                ui.horizontal(|ui| {
                    for (name, text, ok) in values {
                        let line = RichText::new(format!("{name} = {text}")).small();
                        if *ok {
                            ui.label(line);
                        } else {
                            ui.label(line.color(ui.visuals().error_fg_color)).on_hover_text("Refusée : propriété inconnue, ou valeur qui n'est pas de son type");
                        }
                    }
                });
                ui.end_row();
            }
        });
    });
    if *count > shown.len() {
        ui.weak(format!("… et {}", crate::model::count(count - shown.len(), "autre", "autres")));
    }
}

impl RulesUi {
    pub fn new(folder: String) -> Self {
        RulesUi { root: folder, ..Default::default() }
    }
}

const RULES_HELP: &str = "Sous un dossier, chaque niveau de sous-dossiers remplit une propriété : {project}/{entreprise}/{chapter}. Les valeurs se mettent sur les dossiers (leur contenu en hérite) quand un dossier est affiché, à la fin d'une indexation ou avec « Appliquer ». Une valeur tapée à la main n'est jamais remplacée. * ignore un niveau ; un nom de dossier fixe (00 - DOE Livrés) ne s'applique qu'à ce dossier ; P-{num} ne prend que les dossiers de cette forme et donne ce qui est entre ; un même nom sur plusieurs niveaux donne à chaque dossier le sien ; {nom!a|b} refuse les dossiers a et b ; [Statut=Terminé] après un niveau donne cette valeur à son dossier.";

fn rule_check(ui: &mut egui::Ui, pattern: &str, names: &[String]) {
    match finder_notes::meta::Pattern::parse(pattern) {
        None => {
            ui.colored_label(ui.visuals().error_fg_color, "Aucun {nom} dans le motif");
        }
        Some(p) => {
            let missing: Vec<&str> = p.names().into_iter().filter(|n| !names.contains(&n.to_lowercase())).collect();
            if !missing.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, format!("Propriété inconnue : {}", missing.join(", ")));
            }
        }
    }
}

/// The window of the rules of the indexation: a folder, and the pattern its sub-folders are read with
pub fn rules_modal(app: &mut FinderApp, ctx: &egui::Context) {
    rules_ui(app, Host::Modal(ctx));
}

/// The page *Règles d'indexation* of the settings window
pub fn rules_page(app: &mut FinderApp, ui: &mut egui::Ui) {
    rules_ui(app, Host::Page(ui));
}

fn rules_ui(app: &mut FinderApp, mut host: Host) {
    let page = host.is_page();
    let ctx = host.ctx();
    let folder = app.folder().to_string_lossy().into_owned();
    let Some(mut ui_state) = (if page { Some(app.meta.rules_page.take().unwrap_or_else(|| RulesUi::new(folder.clone()))) } else { app.meta.rules.take() }) else { return };
    let Some(store) = app.tags.as_mut() else { return };
    let rules = store.meta_rules();
    let names: Vec<String> = store.meta_defs().iter().map(|d| d.name.to_lowercase()).collect();
    let version = store.version;
    let db = &store.db;
    if ui_state.selected.is_some_and(|id| !rules.iter().any(|r| r.id == id)) {
        ui_state.selected = None;
    }
    if ui_state.selected.is_none() && !ui_state.adding {
        ui_state.selected = rules.first().map(|r| r.id);
    }
    let (mut close, mut apply) = (false, false);
    let mut change: Option<finder_store::metastore::Rule> = None;
    let mut delete: Option<i64> = None;
    let mut add = false;
    let items: Vec<SettingsItem> = rules
        .iter()
        .map(|r| SettingsItem {
            id: r.id.to_string(),
            label: r.title().to_owned(),
            hint: if r.enabled { String::new() } else { "désactivée".to_owned() },
            section: String::new(),
        })
        .collect();
    let selected = ui_state.selected.map(|id| id.to_string());
    let adding = ui_state.adding;
    let mut options = SettingsOptions::new(egui::Id::unique("meta-rules"));
    options.title = "Règles d'indexation".into();
    options.subtitle = "Les dossiers d'une arborescence remplissent des propriétés.".into();
    options.list_title = "Règles".into();
    options.add_label = "Nouvelle règle".into();
    options.empty_text = "Aucune règle".into();
    options.search_hint = "Chercher une règle…".into();
    options.width = 780.0;
    options.height = 430.0;
    options.reorderable = false;
    options.adding = adding;
    options.frame = Some(crate::glyphs::popup_frame(&ctx));
    let mut win = std::mem::take(&mut ui_state.win);
    let events = show_settings(
        &mut host,
        &mut win,
        &options,
        &items,
        selected.as_deref(),
        |ui| {
            crate::glyphs::modal_visuals(ui);
            if adding {
                ui.label(RichText::new("Nouvelle règle").strong().size(finder_style::scale::text::L));
                ui.add_space(6.0);
                let field_w = (ui.available_width() - 110.0).max(180.0);
                egui::Grid::new("rule-new").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                    ui.label("Nom");
                    ui.add(egui::TextEdit::singleline(&mut ui_state.name).hint_text("Facultatif").desired_width(field_w));
                    ui.end_row();
                    ui.label("Dossier");
                    ui.vertical(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut ui_state.root).desired_width(field_w));
                        if ui.small_button("Dossier affiché").clicked() {
                            ui_state.root = folder.clone();
                        }
                    });
                    ui.end_row();
                    ui.label("Motif");
                    ui.add(egui::TextEdit::singleline(&mut ui_state.pattern).hint_text("{project}/{entreprise}").desired_width(field_w));
                    ui.end_row();
                });
                if !ui_state.pattern.trim().is_empty() {
                    rule_check(ui, &ui_state.pattern, &names);
                    let (root, pattern) = (ui_state.root.clone(), ui_state.pattern.clone());
                    rule_preview(ui, ui_state.preview(db, version, &root, &pattern));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ok = !ui_state.root.trim().is_empty() && finder_notes::meta::Pattern::parse(&ui_state.pattern).is_some();
                    if ui.add_enabled(ok, egui::Button::new("Ajouter").min_size(egui::vec2(88.0, 26.0))).clicked() {
                        add = true;
                    }
                    if ui.button("Annuler").clicked() {
                        ui_state.adding = false;
                    }
                });
            } else if let Some(rule) = rules.iter().find(|r| Some(r.id) == ui_state.selected) {
                let mut r = rule.clone();
                ui.checkbox(&mut r.enabled, "Règle active");
                ui.add_space(4.0);
                let field_w = (ui.available_width() - 110.0).max(180.0);
                egui::Grid::new("rule-edit").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                    ui.label("Nom");
                    ui.add(egui::TextEdit::singleline(&mut r.name).hint_text(r.pattern.as_str()).desired_width(field_w));
                    ui.end_row();
                    ui.label("Dossier");
                    ui.add(egui::TextEdit::singleline(&mut r.root).desired_width(field_w));
                    ui.end_row();
                    ui.label("Motif");
                    ui.add(egui::TextEdit::singleline(&mut r.pattern).desired_width(field_w));
                    ui.end_row();
                });
                rule_check(ui, &r.pattern, &names);
                rule_preview(ui, ui_state.preview(db, version, &r.root, &r.pattern));
                if r != *rule {
                    change = Some(r);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui_state.confirm_delete {
                        ui.label("Supprimer la règle et les valeurs qu'elle a mises ?");
                        if ui.button("Supprimer").clicked() {
                            delete = Some(rule.id);
                            ui_state.confirm_delete = false;
                        }
                        if ui.button("Annuler").clicked() {
                            ui_state.confirm_delete = false;
                        }
                    } else if ui.add(finder_widgets::button::button(finder_widgets::button::Role::Danger, "Supprimer la règle")).clicked() {
                        ui_state.confirm_delete = true;
                    }
                });
            } else {
                ui.weak("Choisis une règle ou crées-en une.");
            }
            ui.add_space(10.0);
            egui::CollapsingHeader::new("Syntaxe des motifs").default_open(rules.is_empty()).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(RULES_HELP).weak().small()).wrap());
            });
        },
        |ui| {
            crate::glyphs::modal_visuals(ui);
            if ui.button("Appliquer").on_hover_text("Relit les dossiers déjà indexés").clicked() {
                apply = true;
            }
        },
    );
    ui_state.win = win;
    for event in events {
        match event {
            SettingsEvent::Select(id) => {
                ui_state.selected = id.parse().ok();
                ui_state.adding = false;
                ui_state.confirm_delete = false;
            }
            SettingsEvent::Move { .. } | SettingsEvent::Create(_) | SettingsEvent::Regroup { .. } => {}
            SettingsEvent::Add => ui_state.adding = true,
            SettingsEvent::Close => close = true,
        }
    }
    if let Some(r) = change {
        store.update_meta_rule(&r);
    }
    if let Some(id) = delete {
        store.delete_meta_rule(id);
    }
    if add {
        if let Some(id) = store.add_meta_rule(std::path::Path::new(ui_state.root.trim()), &ui_state.pattern) {
            if !ui_state.name.trim().is_empty() {
                if let Some(mut rule) = store.meta_rules().into_iter().find(|r| r.id == id) {
                    rule.name = ui_state.name.trim().to_owned();
                    store.update_meta_rule(&rule);
                }
            }
            ui_state.name.clear();
            ui_state.pattern.clear();
            ui_state.adding = false;
            ui_state.selected = Some(id);
        }
    }
    if apply {
        app.apply_meta_rules_notice();
    }
    if page {
        app.meta.rules_page = Some(ui_state);
    } else if !close {
        app.meta.rules = Some(ui_state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_and_an_extension_make_the_file_name() {
        assert_eq!(joined_name("rapport", "pdf"), "rapport.pdf");
        assert_eq!(joined_name(" rapport ", ".md"), "rapport.md");
        assert_eq!(joined_name("rapport", ""), "rapport");
        let dir = std::env::temp_dir();
        assert_eq!(name_parts(&dir).1, "");
        assert_eq!(name_parts(std::path::Path::new("/nulle/part/archive.tar.gz")), ("archive.tar".to_owned(), "gz".to_owned()));
    }
}
