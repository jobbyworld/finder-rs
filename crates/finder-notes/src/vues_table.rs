//! The table view of a `.vues` (see `docs/vues-format.md`, § 6.1): the rows of [`crate::vues_query`] drawn with the
//! data grid of [`finder_widgets::grid`], one column per field of `order`, the widths of `columnSize`, the columns pinned at
//! the left, a line of `summaries` under the grid.
//!
//! [`table_view`] **writes nothing**. It returns what the person did ([`TableOutput`]):
//!
//! - the cells edited ([`CellEdit`]: the path, the meta property, its new value in the stored form of `meta_values`,
//!   or None to remove the own value), for the app to write in `tags.db`. Only the `meta.*` fields can be edited: a
//!   text or a number in the cell, a bool by its box, a date by its picker, a choice by the list of its options. An
//!   edit gives a change only when the value differs from the one shown: never at the first frame, never from a
//!   redraw. A text that is not a value of the type is [`Rejected`] with the reason, in French;
//! - the changes of the configuration ([`VuesEdit`]): a width changed, a column moved or pinned, a click on a title
//!   that sorts, for the app to apply to the text of the file with [`crate::vues::apply`]. They are given when the
//!   mouse is released, once;
//! - the paths opened (double click, Enter) and the selection.
//!
//! The rows come from [`crate::vues_query::Query::finish`], already filtered, sorted and cut: the grid keeps their
//! order. The texts of the cells are computed again only when [`TableInput::version`] changes.

use std::collections::HashMap;

use chrono::{NaiveDate, NaiveDateTime};
use egui::{Align2, Sense, TextStyle, Ui};

use crate::base::SortKey;
use crate::base_expr::V;
use finder_widgets::columns::{DataType, HeaderOptions};
use finder_widgets::date_pick::{date_picker_at, DatePickOptions, DateTimeRange};
use finder_widgets::grid::{self, GridColumn, GridOptions, GridRow, GridState};
use crate::meta::{self, MetaDef, MetaType};
use crate::vues::{field, Field, Layout, Vues, VuesEdit};
use crate::vues_group::{groups_of, Group, GROUP_PREFIX};

/// the room given to the rows under a group header: the chevron of the header and its gap
const GROUP_INDENT: f32 = 20.0;
use crate::vues_query::{Evaluator, RowData, TagNode};

/// The texts of the view, in French by default
#[derive(Clone, Debug)]
pub struct VuesTexts {
    pub empty: String,
    pub yes: String,
    pub no: String,
    pub none: String,
    pub not_a_number: String,
    pub not_a_date: String,
    pub not_an_option: String,
    pub not_editable: String,
    pub unknown_property: String,
    /// the column of the cards without a value (kanban)
    pub no_value: String,
    /// a kanban without `column`
    pub no_column: String,
    /// `{name}`: a multiple choice cannot make the columns of a kanban
    pub multiple_columns: String,
    /// `{name}`: the field of the columns is not a choice
    pub not_a_choice: String,
    /// `{name}`: the parent tag of `tags.children` does not exist
    pub unknown_tag: String,
    /// the group of the rows with no value (`groupBy`)
    pub no_group: String,
    /// a calendar without `date`
    pub no_date: String,
    /// `{count}`: the rows without a date (calendar)
    pub undated: String,
    pub calendar: finder_widgets::calendar::CalendarTexts,
    /// the toolbar shared with the bases (sort, filters, formulas, view)
    pub toolbar: crate::toolbar_texts::BaseTexts,
    /// the types of the views, as (type, label)
    pub kinds: Vec<(String, String)>,
    /// the titles of the fields of the index and of the PDF, when the file gives no `displayName`
    pub field_titles: Vec<(String, String)>,
    pub target: String,
    pub roots: String,
    pub add_root_hint: String,
    pub whole_base: String,
    pub kind_files: String,
    pub kind_folders: String,
    pub kind_all: String,
    pub recursive: String,
    pub target_limit: String,
    pub settings: String,
    pub date: String,
    pub end: String,
    pub title: String,
    pub color: String,
    pub mode: String,
    pub week_start: String,
    pub monday: String,
    pub sunday: String,
    pub fields: String,
    pub columns_by: String,
    /// `{name}`: the columns made by the children of a tag
    pub tag_children: String,
    pub shown_columns: String,
    pub all_columns: String,
    pub show_empty: String,
    pub hide_empty_columns: String,
    pub cover: String,
    pub wip: String,
    pub summaries_title: String,
    /// `{n}`: the rows of the view
    pub count: String,
    /// the file is of a newer version
    pub read_only: String,
    /// `{count}` and `{total}`: what the limit of the view left out
    pub more: String,
    /// the hint of the field of a cell of the tags
    pub tags_hint: String,
    /// the names of the summaries
    pub summaries: Vec<(String, String)>,
}

impl Default for VuesTexts {
    fn default() -> Self {
        let s = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        VuesTexts {
            empty: "Aucun élément".into(),
            yes: "Oui".into(),
            no: "Non".into(),
            none: "(aucune)".into(),
            not_a_number: "« {text} » n’est pas un nombre".into(),
            not_a_date: "« {text} » n’est pas une date".into(),
            not_an_option: "« {text} » n’est pas une option de {name}".into(),
            not_editable: "cette cellule ne se modifie pas".into(),
            unknown_property: "propriété inconnue".into(),
            no_value: "Sans valeur".into(),
            no_column: "Choisissez la propriété des colonnes (column)".into(),
            multiple_columns: "« {name} » est un choix multiple : il ne fait pas de colonnes".into(),
            not_a_choice: "« {name} » n’est pas une liste de choix".into(),
            unknown_tag: "le tag « {name} » n’existe pas".into(),
            no_group: "(vide)".into(),
            no_date: "Choisissez le champ de la date (date)".into(),
            undated: "{count} sans date".into(),
            calendar: Default::default(),
            toolbar: crate::toolbar_texts::BaseTexts::french(),
            kinds: vec![s("table", "Tableau"), s("calendar", "Calendrier"), s("kanban", "Kanban"), s("gantt", "Gantt")],
            field_titles: vec![
                s("file.name", "Nom"),
                s("file.basename", "Nom sans extension"),
                s("file.ext", "Extension"),
                s("file.icon", "Icône"),
                s("file.folder", "Dossier"),
                s("file.path", "Chemin"),
                s("file.isDir", "Dossier ?"),
                s("file.size", "Taille"),
                s("file.mtime", "Modifié"),
                s("file.lastOpened", "Ouvert le"),
                s("file.openCount", "Ouvertures"),
                s("file.tags", "Tags"),
                s("file.ownTags", "Tags propres"),
                s("pdf.pages", "Pages"),
                s("pdf.title", "Titre (PDF)"),
                s("pdf.author", "Auteur"),
                s("pdf.subject", "Sujet"),
                s("pdf.keywords", "Mots-clés"),
                s("pdf.creator", "Créateur"),
                s("pdf.producer", "Producteur"),
                s("pdf.version", "Version PDF"),
                s("pdf.created", "Créé le (PDF)"),
                s("pdf.modified", "Modifié le (PDF)"),
                s("pdf.encrypted", "Chiffré"),
                s("pdf.error", "Erreur PDF"),
            ],
            target: "Cible".into(),
            roots: "Dossiers".into(),
            add_root_hint: "Ajouter un dossier (chemin)".into(),
            whole_base: "Toute la base".into(),
            kind_files: "Fichiers".into(),
            kind_folders: "Dossiers".into(),
            kind_all: "Tout".into(),
            recursive: "Avec les sous-dossiers".into(),
            target_limit: "Au plus".into(),
            settings: "Réglages".into(),
            date: "Date".into(),
            end: "Fin".into(),
            title: "Titre".into(),
            color: "Couleur".into(),
            mode: "Affichage".into(),
            week_start: "La semaine commence le".into(),
            monday: "lundi".into(),
            sunday: "dimanche".into(),
            fields: "Champs".into(),
            columns_by: "Colonnes".into(),
            tag_children: "Tags enfants de {name}".into(),
            shown_columns: "Colonnes affichées".into(),
            all_columns: "Toutes".into(),
            show_empty: "Colonne « Sans valeur »".into(),
            hide_empty_columns: "Masquer les colonnes vides".into(),
            cover: "Vignette des images".into(),
            wip: "Limite".into(),
            summaries_title: "Résumés".into(),
            count: "{n} éléments".into(),
            read_only: "Fichier d’une version plus récente : lecture seule".into(),
            more: "{count} sur {total} affichés".into(),
            tags_hint: "Chercher ou créer un tag".into(),
            summaries: vec![
                s("count", "Nombre"),
                s("sum", "Somme"),
                s("average", "Moyenne"),
                s("min", "Min"),
                s("max", "Max"),
                s("range", "Étendue"),
                s("empty", "Vides"),
                s("filled", "Remplis"),
            ],
        }
    }
}

/// A meta property of a row that the person edited
#[derive(Clone, PartialEq, Debug)]
pub struct CellEdit {
    /// the stored path of the row
    pub path: String,
    pub def_id: i64,
    pub name: String,
    /// the stored form (`meta_values.value`); None removes the own value
    pub value: Option<String>,
    /// the definition with an option added (a new label typed in an open list): the app saves it first
    pub new_def: Option<MetaDef>,
}

/// A text typed in a cell that is not a value of its type
#[derive(Clone, PartialEq, Debug)]
pub struct Rejected {
    pub path: String,
    pub field: String,
    pub text: String,
    pub reason: String,
}

/// The own tags of a file changed in a cell of the tags: the paths of the tags put on and taken off
#[derive(Clone, PartialEq, Debug)]
pub struct TagEdit {
    pub path: String,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

#[derive(Default, Debug)]
pub struct TableOutput {
    pub edits: Vec<CellEdit>,
    /// the own tags changed (the columns `file.tags` and `file.ownTags`)
    pub tag_edits: Vec<TagEdit>,
    pub rejected: Vec<Rejected>,
    pub config: Vec<VuesEdit>,
    /// the paths double clicked or opened with Enter
    pub opened: Vec<String>,
    /// the selection, when it changed
    pub selection: Option<Vec<String>>,
}

/// What the table draws
pub struct TableInput<'a> {
    pub vues: &'a Vues,
    pub view: usize,
    /// the rows of `Query::finish`
    pub rows: &'a [RowData],
    /// how many rows before the limit of the view (`Finished::total`)
    pub total: usize,
    pub ev: &'a Evaluator,
    pub defs: &'a [MetaDef],
    /// the tags of the database, to offer them in the cells of the tags
    pub tags: &'a [TagNode],
    /// changes when the rows or the definitions change: the texts of the cells are computed again
    pub version: u64,
    pub now: NaiveDateTime,
    /// the cells of the meta properties can be edited (false for a file of a newer version)
    pub editable: bool,
    /// the columns can be resized, moved, pinned and the sort changed (what is written in the file); false: read mode
    pub configurable: bool,
    /// tells the views of a ui apart
    pub id: &'a str,
    pub max_height: Option<f32>,
    pub texts: &'a VuesTexts,
    /// the colors of the color rules of the view, by path (`crate::vues_rules`)
    pub row_colors: Option<&'a std::collections::HashMap<String, egui::Color32>>,
}

/// How a cell is edited
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum EditKind {
    None,
    /// typed in the cell (a text, a number)
    Text,
    Bool,
    Date,
    Choice { multiple: bool },
    /// the tags of the file: `own` for the column of the own tags only (`file.ownTags`), else with the inherited ones
    Tags { own: bool },
}

/// What the table knows of a column
#[derive(Clone, Debug)]
pub struct ColumnSpec {
    pub id: String,
    pub title: String,
    pub ty: DataType,
    pub edit: EditKind,
    /// the index of the meta property in the definitions
    pub def: Option<usize>,
    /// a `meta.*` that is not in the definitions
    pub unknown: bool,
    pub format: Option<String>,
}

fn def_index(defs: &[MetaDef], name: &str) -> Option<usize> {
    defs.iter().position(|d| d.name == name).or_else(|| defs.iter().position(|d| d.name.to_lowercase() == name.to_lowercase()))
}

/// The width of the column of the icons
const ICON_WIDTH: f32 = 56.0;

/// The buttons (SVG marks) at the right edge of a cell, one for each value that is an address of the kind: a click opens it
/// (above the cell: the click does not select the row nor start an edit)
fn link_strip(ui: &mut egui::Ui, rect: egui::Rect, kind: meta::LinkKind, values: &[String], salt: (&str, &str, usize)) {
    let hrefs: Vec<(&String, String)> = values.iter().filter_map(|v| kind.href(v).map(|h| (v, h))).collect();
    let mut right = rect.right() - 4.0;
    for (n, (value, href)) in hrefs.iter().enumerate().rev() {
        let spot = egui::Rect::from_min_max(egui::pos2(right - 18.0, rect.top() + 1.0), egui::pos2(right, rect.bottom() - 1.0));
        right -= 18.0;
        let response = ui.interact(spot.intersect(ui.clip_rect()), egui::Id::unique(("vues-link", salt.0, salt.1, salt.2, n)), Sense::click());
        let color = if response.hovered() { ui.visuals().hyperlink_color } else { ui.visuals().weak_text_color() };
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if let Some(glyph) = kind.glyph() {
            if spot.intersects(ui.clip_rect()) {
                glyph.image(color, 14.0).paint_at(ui, egui::Rect::from_center_size(spot.center(), egui::vec2(14.0, 14.0)));
            }
        }
        if response.on_hover_text(format!("Ouvrir {value}")).clicked() {
            finder_style::links::open_link(ui.ctx(), href);
        }
    }
}

/// The column of a field id
pub fn column_spec(vues: &Vues, id: &str, defs: &[MetaDef]) -> ColumnSpec {
    let mut spec = ColumnSpec { id: id.to_owned(), title: vues.title_of(id), ty: DataType::Text, edit: EditKind::None, def: None, unknown: false, format: vues.format_of(id).map(str::to_owned) };
    match field(id) {
        Field::Meta(name) => match def_index(defs, &name) {
            Some(i) => {
                spec.def = Some(i);
                let d = &defs[i];
                spec.ty = match d.ty {
                    MetaType::Number => DataType::Number,
                    MetaType::Date => DataType::Date,
                    _ => DataType::Text,
                };
                spec.edit = match d.ty {
                    MetaType::Text | MetaType::LongText | MetaType::Number => EditKind::Text,
                    MetaType::Bool => EditKind::Bool,
                    MetaType::Date => EditKind::Date,
                    MetaType::Choice => EditKind::Choice { multiple: d.is_multiple() },
                    MetaType::Formula => EditKind::None,
                };
            }
            None => spec.unknown = true,
        },
        Field::File(n) if n == "tags" => spec.edit = EditKind::Tags { own: false },
        Field::File(n) if n == "ownTags" => spec.edit = EditKind::Tags { own: true },
        Field::File(n) if matches!(n.as_str(), "size" | "openCount") => spec.ty = DataType::Number,
        Field::File(n) if matches!(n.as_str(), "mtime" | "lastOpened") => spec.ty = DataType::Date,
        Field::Pdf(n) if n == "pages" => spec.ty = DataType::Number,
        Field::Pdf(n) if matches!(n.as_str(), "created" | "modified") => spec.ty = DataType::Date,
        _ => {}
    }
    spec
}

fn number_text(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{n:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// The text of a value in a cell. `format`: `size`, `date`, `datetime`, `relative`, `raw` (see the specification)
pub fn cell_text(v: &V, format: Option<&str>, now: NaiveDateTime, texts: &VuesTexts) -> String {
    match (v, format) {
        (V::Null, _) => String::new(),
        (V::Num(n), Some("size")) => finder_files::files::human_size(n.max(0.0) as u64),
        (V::Num(n), _) => number_text(*n),
        (V::Bool(b), _) => if *b { texts.yes.clone() } else { texts.no.clone() },
        (V::Date(d, _), Some("relative")) => finder_widgets::human_date::human_ago(*d, now),
        (V::Date(d, _), Some("date")) => d.format("%d/%m/%Y").to_string(),
        (V::Date(d, _), Some("datetime")) => d.format("%d/%m/%Y %H:%M").to_string(),
        // by default as people say it: "Aujourd'hui", "lundi dernier", "12 mars", "il y a 5 min", "Hier à 09:10"
        (V::Date(d, true), _) => finder_widgets::human_date::human_datetime(*d, now),
        (V::Date(d, false), _) => finder_widgets::human_date::human_day(d.date(), now.date()),
        // a range of dates
        (V::List(items), _) if items.len() == 2 && items.iter().all(|i| matches!(i, V::Date(..))) => items.iter().map(|i| cell_text(i, format, now, texts)).collect::<Vec<_>>().join(" → "),
        (V::List(items), _) => items.iter().map(|i| cell_text(i, format, now, texts)).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", "),
        (other, _) => other.show(),
    }
}

pub(crate) fn fill(template: &str, pairs: &[(&str, &str)]) -> String {
    let mut s = template.to_owned();
    for (k, v) in pairs {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// The stored value of a text typed in a cell of a meta property: Ok(None) removes the own value (an empty text),
/// Err says why the text is not a value of the type. A new label of an open list is added to `def`.
pub fn stored_from_text(def: &mut MetaDef, text: &str, today: NaiveDate, texts: &VuesTexts) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let name = def.name.clone();
    match meta::parse_input(def, text, today) {
        Some(v) => Ok(Some(v)),
        None => Err(fill(
            match def.ty {
                MetaType::Number => &texts.not_a_number,
                MetaType::Date => &texts.not_a_date,
                MetaType::Choice => &texts.not_an_option,
                _ => &texts.not_editable,
            },
            &[("text", text.trim()), ("name", &name)],
        )),
    }
}

/// The text of a summary over the values of a column (None for a name that is not known)
pub fn summary(name: &str, values: &[V], format: Option<&str>, now: NaiveDateTime, texts: &VuesTexts) -> Option<String> {
    let filled: Vec<&V> = values.iter().filter(|v| base_is_filled(v)).collect();
    let nums: Vec<f64> = filled
        .iter()
        .filter_map(|v| match v {
            V::Num(n) => Some(*n),
            _ => None,
        })
        .collect();
    let dates: Vec<&V> = filled.iter().copied().filter(|v| matches!(v, V::Date(..))).collect();
    let show_num = |n: f64| cell_text(&V::Num(n), format, now, texts);
    let min_max = |max: bool| -> Option<String> {
        if !nums.is_empty() {
            let n = nums.iter().copied().fold(if max { f64::MIN } else { f64::MAX }, if max { f64::max } else { f64::min });
            return Some(show_num(n));
        }
        let mut d = dates.clone();
        d.sort_by(|a, b| crate::base_expr::sort_order(a, b));
        (if max { d.last() } else { d.first() }).map(|v| cell_text(v, format, now, texts))
    };
    Some(match name {
        "count" => values.len().to_string(),
        "empty" => (values.len() - filled.len()).to_string(),
        "filled" => filled.len().to_string(),
        "sum" => show_num(nums.iter().sum()),
        "average" => {
            if nums.is_empty() {
                String::new()
            } else {
                show_num(nums.iter().sum::<f64>() / nums.len() as f64)
            }
        }
        "min" => min_max(false).unwrap_or_default(),
        "max" => min_max(true).unwrap_or_default(),
        "range" => match (min_max(false), min_max(true)) {
            (Some(a), Some(b)) if a == b => a,
            (Some(a), Some(b)) => format!("{a} – {b}"),
            _ => String::new(),
        },
        _ => return None,
    })
}

fn base_is_filled(v: &V) -> bool {
    match v {
        V::Null => false,
        V::Str(s) => !s.is_empty(),
        V::List(l) => !l.is_empty(),
        _ => true,
    }
}

// ---- the state

/// The calendar open under a date cell, with the value it is changing
#[derive(Clone, Debug)]
struct DateEditor {
    row: String,
    column: usize,
    anchor: egui::Rect,
    value: DateTimeRange,
}

/// What the configuration of the grid was when it was last told
#[derive(Clone, PartialEq, Debug, Default)]
struct Snapshot {
    widths: Vec<(String, f32)>,
    sort: Option<(String, bool)>,
    order: Vec<String>,
    pinned: Vec<String>,
}

/// The state of a table: the grid (selection, widths...), the cells computed, the list open
#[derive(Default)]
pub struct TableState {
    grid: GridState,
    /// (version, view) of the cells computed
    computed: Option<(u64, usize)>,
    /// the values and the texts of the cells, by row then column
    values: Vec<Vec<Result<V, String>>>,
    texts: Vec<Vec<String>>,
    specs: Vec<ColumnSpec>,
    date_editor: Option<DateEditor>,
    /// the paths of all the tags, in the order of the tree
    tag_paths: Vec<String>,
    /// the color of each tag, by its path (the chips of the tags, as in the views of the files)
    tag_colors: HashMap<String, egui::Color32>,
    /// the own tags of the files that were changed, until the next version of the rows
    shown_tags: HashMap<String, Vec<String>>,
    told: Option<(usize, Snapshot)>,
    /// the cells the person changed, shown at once until the next version of the rows
    shown: HashMap<(String, usize), (V, String)>,
    /// the groups of the rows (`groupBy`), and the labels of the ones folded
    groups: Vec<Group>,
    collapsed: std::collections::HashSet<String>,
}

impl TableState {
    pub fn new() -> Self {
        Self::default()
    }

    /// The ids of the rows selected
    pub fn selected(&self) -> &[String] {
        &self.grid.selected
    }
}

fn snapshot(grid: &GridState, keys: &[String]) -> Snapshot {
    let mut widths: Vec<(String, f32)> = grid.columns.widths.iter().map(|(k, w)| (k.clone(), w.round())).collect();
    widths.sort_by(|a, b| a.0.cmp(&b.0));
    Snapshot {
        widths,
        sort: (!grid.columns.sort_key.is_empty()).then(|| (grid.columns.sort_key.clone(), grid.columns.ascending)),
        order: grid.columns.ordered(keys),
        pinned: grid.columns.pinned_left.clone(),
    }
}

/// The edits of the configuration between two snapshots of the grid
fn config_edits(view: usize, before: &Snapshot, after: &Snapshot) -> Vec<VuesEdit> {
    let mut out = vec![];
    for (k, w) in &after.widths {
        if !before.widths.iter().any(|(k2, w2)| k2 == k && w2 == w) {
            out.push(VuesEdit::SetColumnSize { view, id: k.clone(), width: Some(*w) });
        }
    }
    if after.sort != before.sort {
        let sort = after.sort.as_ref().map(|(k, asc)| vec![SortKey { property: k.clone(), descending: !asc }]).unwrap_or_default();
        out.push(VuesEdit::SetSort { view, sort });
    }
    if after.pinned != before.pinned || after.order != before.order {
        let mut order = after.pinned.clone();
        order.extend(after.order.iter().filter(|k| !after.pinned.contains(k)).cloned());
        if order != before.order {
            out.push(VuesEdit::SetOrder { view, order });
        }
        if after.pinned.len() != before.pinned.len() {
            out.push(VuesEdit::SetPinned { view, pinned: after.pinned.len() });
        }
    }
    out
}

fn compute(state: &mut TableState, input: &TableInput, order: &[String]) {
    state.specs = order.iter().map(|id| column_spec(input.vues, id, input.defs)).collect();
    state.values = vec![];
    state.texts = vec![];
    for row in input.rows {
        let note = input.ev.note(row);
        let mut values = vec![];
        let mut texts = vec![];
        for spec in &state.specs {
            let v = if spec.unknown { Ok(V::Null) } else { input.ev.value(&note, &spec.id) };
            texts.push(match &v {
                Ok(v) => cell_text(v, spec.format.as_deref(), input.now, input.texts),
                Err(e) => e.to_string(),
            });
            values.push(v);
        }
        state.values.push(values);
        state.texts.push(texts);
    }
    state.groups = match input.vues.views.get(input.view).and_then(|v| v.group_by.as_ref()) {
        Some(key) => groups_of(input.rows, input.ev, key, input.vues, input.defs, input.now, input.texts),
        None => vec![],
    };
    state.shown.clear();
    state.shown_tags.clear();
    state.tag_paths = input.tags.iter().filter_map(|t| crate::vues_kanban::tag_path(input.tags, t.id)).collect();
    state.tag_colors = tag_colors(input.tags);
    state.computed = Some((input.version, input.view));
}

/// The chips of a value, as the cells of the views of the files draw them: the tags (their last level, in their
/// color) of `file.tags` and `file.ownTags`, the options of a list (in the color of the option); empty for the rest
pub fn value_chips(id: &str, v: &V, defs: &[MetaDef], tag_colors: &HashMap<String, egui::Color32>) -> Vec<(String, egui::Color32, bool)> {
    let items: Vec<String> = match v {
        V::List(l) => l.iter().map(|x| x.show()).collect(),
        V::Str(s) if !s.is_empty() => vec![s.clone()],
        _ => return vec![],
    };
    if matches!(id, "file.tags" | "file.ownTags") {
        return items.iter().map(|p| (crate::tags::last_level(p).to_owned(), tag_colors.get(p).copied().unwrap_or(egui::Color32::GRAY), true)).collect();
    }
    let Some(def) = id.strip_prefix("meta.").and_then(|name| defs.iter().find(|d| d.name == name)).filter(|d| d.ty == MetaType::Choice) else { return vec![] };
    // an option without a color has the gray of the properties pane
    let neutral = egui::Color32::from_rgb(100, 116, 139);
    items.into_iter().map(|l| {
        let color = def.config.options.iter().find(|o| o.label == l).and_then(|o| egui::Color32::from_hex(&o.color).ok()).unwrap_or(neutral);
        (l, color, false)
    }).collect()
}

/// The color of each tag by its path ("Client/Actif"), as the chips of the tags draw it
pub fn tag_colors(tags: &[crate::vues_query::TagNode]) -> HashMap<String, egui::Color32> {
    tags.iter().filter_map(|t| Some((crate::vues_kanban::tag_path(tags, t.id)?, egui::Color32::from_hex(&t.color).unwrap_or(egui::Color32::GRAY)))).collect()
}

/// Draws the table view. See the module
pub fn table_view(ui: &mut Ui, state: &mut TableState, input: &TableInput) -> TableOutput {
    let mut out = TableOutput::default();
    let Some(view) = input.vues.views.get(input.view) else { return out };
    let layout = match &view.layout {
        Layout::Table(t) => t.clone(),
        _ => Default::default(),
    };
    let order: Vec<String> = if layout.order.is_empty() { vec!["file.name".into()] } else { layout.order.clone() };
    if state.computed != Some((input.version, input.view)) || state.specs.len() != order.len() || state.specs.iter().zip(&order).any(|(s, k)| s.id != *k) {
        compute(state, input, &order);
    }
    // the grid starts from the file: widths, sort, pinned columns (once per view)
    if state.told.as_ref().map(|t| t.0) != Some(input.view) {
        state.grid = GridState::new("");
        state.grid.columns.widths.clear();
        if let Some(k) = view.sort.first() {
            state.grid.columns.sort_key = k.property.clone();
            state.grid.columns.ascending = !k.descending;
        }
        state.grid.columns.order = order.clone();
        state.grid.columns.pinned_left = order.iter().take(layout.pinned).cloned().collect();
        for (k, w) in &layout.column_size {
            state.grid.columns.widths.insert(k.clone(), *w);
        }
        let snap = snapshot(&state.grid, &order);
        state.told = Some((input.view, snap));
    }

    let columns: Vec<GridColumn> = state
        .specs
        .iter()
        .map(|s| {
            let mut g = GridColumn::new(&s.id, &s.title);
            g.ty = s.ty;
            g.editable = input.editable && s.edit == EditKind::Text;
            g.custom = true;
            if s.id == "file.icon" {
                g.width = ICON_WIDTH;
            }
            g
        })
        .collect();
    let grid_row = |r: usize, indent: f32| {
        let row = &input.rows[r];
        let cells = (0..order.len()).map(|c| state.shown.get(&(row.path.clone(), c)).map_or_else(|| state.texts[r][c].clone(), |s| s.1.clone())).collect();
        GridRow { id: row.path.clone(), cells, indent, ..Default::default() }
    };
    // with a `groupBy`: a header row per group (its label and its count), then its rows unless it is folded
    let rows: Vec<GridRow> = if state.groups.is_empty() {
        (0..input.rows.len()).map(|r| grid_row(r, 0.0)).collect()
    } else {
        let mut v = vec![];
        for g in &state.groups {
            let mut cells = vec![String::new(); order.len()];
            cells[0] = format!("{} ({})", g.label, g.rows.len());
            v.push(GridRow { id: format!("{GROUP_PREFIX}{}", g.label), cells, readonly: true, ..Default::default() });
            if !state.collapsed.contains(&g.label) {
                v.extend(g.rows.iter().map(|&r| grid_row(r, GROUP_INDENT)));
            }
        }
        v
    };
    let options = GridOptions {
        header: HeaderOptions { resizable: input.configurable, pinnable: input.configurable, reorderable: input.configurable, filterable: false, drag_out: false, grow_left: false, tinted: false, settings: false, groups: &[] },
        multi_select: true,
        sortable: input.configurable,
        keep_order: true,
        id: format!("{}-{}", input.id, input.view),
        max_height: input.max_height,
        row_height: Some(finder_style::grid_style::row_height()),
        // the line of the summaries: chosen there when the view can be configured, shown when one is set
        footer: !input.rows.is_empty() && (input.configurable || !layout.summaries.is_empty()),
        ..Default::default()
    };

    if input.rows.is_empty() {
        ui.weak(&input.texts.empty);
    }
    let index: HashMap<&str, usize> = input.rows.iter().enumerate().map(|(i, r)| (r.path.as_str(), i)).collect();
    let mut pending: Vec<(String, usize, Option<String>, V)> = vec![];
    let mut open_date: Option<(String, usize, egui::Rect, DateTimeRange)> = None;
    let specs = state.specs.clone();
    let values = &state.values;
    let shown = &state.shown;
    let shown_tags = &state.shown_tags;
    let tag_paths = &state.tag_paths;
    let tag_colors = &state.tag_colors;
    let mut tag_edits: Vec<TagEdit> = vec![];
    let texts = input.texts;
    let error_color = ui.visuals().error_fg_color;
    let look = finder_style::grid_style::look(ui.visuals());
    let collapsed = state.collapsed.clone();
    let first_key = state.specs.first().map(|s| s.id.clone()).unwrap_or_default();
    let mut cell = |ui: &mut Ui, row: &GridRow, column: &GridColumn, rect: egui::Rect| -> bool {
        // the header of a group: a chevron and "label (count)" in the first column, nothing in the others
        if let Some(label) = row.id.strip_prefix(GROUP_PREFIX) {
            if column.key == first_key {
                let painter = ui.painter().with_clip_rect(rect);
                let hovered = ui.ctx().pointer_hover_pos().is_some_and(|p| rect.contains(p));
                grid::draw_chevron(&painter, egui::pos2(rect.left() + 14.0, rect.center().y), !collapsed.contains(label), &look, hovered);
                painter.text(egui::pos2(rect.left() + 28.0, rect.center().y), Align2::LEFT_CENTER, row.cells.first().map_or("", |s| s.as_str()), TextStyle::Body.resolve(ui.style()), ui.visuals().strong_text_color());
            }
            return true;
        }
        let Some(c) = specs.iter().position(|s| s.id == column.key) else { return false };
        let Some(&r) = index.get(row.id.as_str()) else { return false };
        let spec = &specs[c];
        // a color rule: the row is tinted, with a band on its left
        if let Some(color) = input.row_colors.and_then(|m| m.get(&row.id)) {
            let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            p.rect_filled(rect, 0.0, color.gamma_multiply(if ui.visuals().dark_mode { 0.22 } else { 0.14 }));
            if c == 0 {
                p.rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())), 0.0, *color);
            }
        }
        // the icon of the system, drawn from the path
        if spec.id == "file.icon" {
            let item = &input.rows[r];
            let spot = egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0));
            // the thumbnail of a picture, an SVG or a PDF when the views are set to show them
            if !item.is_dir && finder_widgets::thumbnails::paint(ui, std::path::Path::new(&item.path), spot) {
                return true;
            }
            if let Some(uri) = finder_widgets::icons::entry_icon_uri(ui.ctx(), std::path::Path::new(&item.path), item.is_dir, 16.0) {
                if spot.intersects(ui.clip_rect()) {
                    egui::Image::new(uri.as_str()).fit_to_exact_size(egui::vec2(16.0, 16.0)).paint_at(ui, spot);
                }
            }
            return true;
        }
        let current = shown.get(&(row.id.clone(), c)).map(|s| s.0.clone()).or_else(|| values[r][c].as_ref().ok().cloned());
        let text = row.cells.get(c).map_or("", |s| s.as_str());
        let painter = ui.painter().with_clip_rect(rect);
        let at = egui::pos2(rect.left() + 8.0, rect.center().y);
        if values[r][c].is_err() || spec.unknown {
            let t = if spec.unknown { texts.unknown_property.as_str() } else { text };
            painter.text(at, Align2::LEFT_CENTER, t, TextStyle::Body.resolve(ui.style()), if spec.unknown { ui.visuals().weak_text_color() } else { error_color });
            return true;
        }
        if let EditKind::Tags { own } = spec.edit {
            // the tags as chips, a click opens the tree of the tags; the ones of a folder are desaturated
            let item = &input.rows[r];
            let inherited: Vec<String> = if own { vec![] } else { item.tags.iter().filter(|t| !item.own_tags.contains(t)).cloned().collect() };
            let own_now: Vec<String> = shown_tags.get(&item.path).cloned().unwrap_or_else(|| item.own_tags.clone());
            let all: Vec<String> = own_now.iter().chain(inherited.iter()).cloned().collect();
            let mut tags = crate::tags::Tags::new(all, tag_colors.clone());
            let before = tags.tags.clone();
            let mut o = crate::tags::TagsOptions::new(egui::Id::unique(("vues-tags", &row.id, c)));
            o.small = false;
            o.fill_height = true;
            o.icon = true;
            o.tree = true;
            o.fit = true;
            o.field_width = 64.0;
            o.hint_text = texts.tags_hint.clone();
            o.list_height = 360.0;
            o.on_hover = true;
            o.dropdown = true;
            o.suggestions = tag_paths.clone();
            o.muted = inherited.iter().cloned().collect();
            o.editable = input.editable;
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
            child.set_clip_rect(rect.intersect(ui.clip_rect()));
            if crate::tags::tags_edit(&mut child, &mut tags, &o) {
                let added: Vec<String> = tags.tags.iter().filter(|t| !before.contains(t)).cloned().collect();
                let removed: Vec<String> = before.iter().filter(|t| !tags.tags.contains(t) && !inherited.contains(t)).cloned().collect();
                tag_edits.push(TagEdit { path: item.path.clone(), added, removed });
            }
            return true;
        }
        let Some(def) = spec.def.map(|i| &input.defs[i]) else { return false };
        if let EditKind::Choice { multiple } = spec.edit {
            // the editor of the lists of the views of the files and of the properties pane: chips, a list under the cell
            use crate::property_set::{choice_combo, ChoiceChange, ChoiceSpec, PropOption};
            let options: Vec<PropOption> = def.config.options.iter().map(|o| PropOption { id: o.id.to_string(), label: o.label.clone(), color: egui::Color32::from_hex(&o.color).ok() }).collect();
            let selected: Vec<String> = match &current {
                Some(V::Str(l)) => def.config.find(l).into_iter().map(|i| i.to_string()).collect(),
                Some(V::List(l)) => l.iter().filter_map(|x| def.config.find(&x.show())).map(|i| i.to_string()).collect(),
                _ => vec![],
            };
            let salt = egui::Id::unique(("vues-choice-cell", input.id, &row.id, c));
            let mut typed = String::new();
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
            child.set_clip_rect(rect.intersect(ui.clip_rect()));
            let choice = ChoiceSpec { salt, options: &options, selected: &selected, multiple, open: false, editable: input.editable, width: rect.width(), add_hint: "", note: None, flat: true, muted: false };
            let ids: Option<Vec<i64>> = match choice_combo(&mut child, &choice, &mut typed) {
                Some(ChoiceChange::Choose(ids)) => Some(ids.iter().filter_map(|i| i.parse().ok()).collect()),
                Some(ChoiceChange::Clear) => Some(vec![]),
                _ => None,
            };
            if def.config.link != meta::LinkKind::None {
                let labels: Vec<String> = selected.iter().filter_map(|i| i.parse::<i64>().ok()).filter_map(|i| def.config.label_of(i)).map(str::to_owned).collect();
                link_strip(ui, rect, def.config.link, &labels, (input.id, &row.id, c));
            }
            if let Some(ids) = ids {
                let stored = (!ids.is_empty()).then(|| meta::encode_ids(&ids, multiple));
                let v = stored.as_deref().map_or(V::Null, |s| crate::vues_query::meta_value(def, s));
                pending.push((row.id.clone(), c, stored, v));
            }
            return true;
        }
        if def.ty == MetaType::Text && def.config.link != meta::LinkKind::None {
            if let Some(V::Str(value)) = &current {
                link_strip(ui, rect, def.config.link, std::slice::from_ref(value), (input.id, &row.id, c));
            }
        }
        if !input.editable {
            return false;
        }
        match spec.edit {
            EditKind::Bool => {
                let mut checked = matches!(current, Some(V::Bool(true)));
                let h = ui.spacing().interact_size.y.min(rect.height());
                let spot = egui::Rect::from_min_size(egui::pos2(rect.left() + 8.0, rect.center().y - h / 2.0), egui::vec2(h, h));
                if ui.put(spot, egui::Checkbox::without_text(&mut checked)).changed() {
                    pending.push((row.id.clone(), c, Some(if checked { "1" } else { "0" }.into()), V::Bool(checked)));
                }
                true
            }
            EditKind::Date => {
                // the date as text; a click opens the calendar under the cell
                let resp = ui.interact(rect, egui::Id::unique(("vues-date-cell", &row.id, c)), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    open_date = Some((row.id.clone(), c, rect, range_of(current.as_ref())));
                }
                painter.text(at, Align2::LEFT_CENTER, text, TextStyle::Body.resolve(ui.style()), ui.visuals().text_color());
                true
            }
            _ => false,
        }
    };
    let before = state.told.as_ref().map(|t| t.1.clone()).unwrap_or_default();
    let grid_out = grid::show(ui, &mut state.grid, &columns, &rows, &options, &mut cell, &mut |_, _| {});
    drop(cell);

    for (row, c, stored, v) in pending {
        push(state, input, &row, c, stored, v, None, &mut out);
    }
    for e in tag_edits {
        if let Some(r) = input.rows.iter().find(|x| x.path == e.path) {
            let mut own: Vec<String> = state.shown_tags.get(&e.path).cloned().unwrap_or_else(|| r.own_tags.clone());
            own.retain(|t| !e.removed.contains(t));
            for t in &e.added {
                if !own.contains(t) {
                    own.push(t.clone());
                }
            }
            state.shown_tags.insert(e.path.clone(), own);
            out.tag_edits.push(e);
        }
    }
    if let Some((row, column, anchor, value)) = open_date {
        state.date_editor = Some(DateEditor { row, column, anchor, value });
    }
    date_editor(ui, state, input, &mut out);

    if let Some((row, key, text)) = grid_out.edited {
        if let Some(c) = state.specs.iter().position(|s| s.id == key) {
            match state.specs[c].def {
                Some(i) if input.editable => {
                    let mut def = input.defs[i].clone();
                    match stored_from_text(&mut def, &text, input.now.date(), input.texts) {
                        Ok(stored) => {
                            let v = stored.as_deref().map_or(V::Null, |s| crate::vues_query::meta_value(&def, s));
                            let new_def = (def.config != input.defs[i].config).then_some(def);
                            push(state, input, &row, c, stored, v, new_def, &mut out);
                        }
                        Err(reason) => out.rejected.push(Rejected { path: row, field: key, text, reason }),
                    }
                }
                _ => out.rejected.push(Rejected { path: row, field: key, text, reason: input.texts.not_editable.clone() }),
            }
        }
    }
    // a click on a header folds or opens its group
    if let Some(label) = grid_out.clicked.as_deref().and_then(|id| id.strip_prefix(GROUP_PREFIX)) {
        if !state.collapsed.remove(label) {
            state.collapsed.insert(label.to_owned());
        }
        ui.ctx().request_repaint();
    }
    out.opened = grid_out.activated.iter().filter(|id| !id.starts_with(GROUP_PREFIX)).cloned().collect();
    if grid_out.selection_changed {
        out.selection = Some(state.grid.selected.iter().filter(|id| !id.starts_with(GROUP_PREFIX)).cloned().collect());
    }

    // the configuration: told when the mouse is released
    let now = snapshot(&state.grid, &order);
    if now != before && !ui.input(|i| i.pointer.any_down()) {
        out.config = config_edits(input.view, &before, &now);
        state.told = Some((input.view, now));
    }

    footer(ui, state, input, &layout.summaries, &grid_out.footer, &mut out);
    // the rows are cut at the limit: said under the table
    if input.total > input.rows.len() {
        ui.weak(fill(&input.texts.more, &[("count", &input.rows.len().to_string()), ("total", &input.total.to_string())]));
    }
    out
}

/// The names of the summaries a column can show, in the order of the list
pub(crate) const SUMMARIES: &[&str] = &["count", "sum", "average", "min", "max", "range", "empty", "filled"];

/// The line of the summaries under the grid: in each column the summary chosen for it, and a click opens the list of
/// the summaries (with « Aucun ») when the view can be configured
fn footer(ui: &mut Ui, state: &TableState, input: &TableInput, summaries: &[(String, String)], cells: &[(String, egui::Rect)], out: &mut TableOutput) {
    let texts = input.texts;
    let label = |s: &str| texts.summaries.iter().find(|(k, _)| k == s).map_or(s.to_owned(), |(_, l)| l.clone());
    let font = TextStyle::Small.resolve(ui.style());
    let body = TextStyle::Body.resolve(ui.style());
    let (weak, strong) = (ui.visuals().weak_text_color(), ui.visuals().text_color());
    for (key, rect) in cells {
        let Some(c) = state.specs.iter().position(|s| s.id == *key) else { continue };
        let current = summaries.iter().find(|(k, _)| k == key).map(|(_, s)| s.as_str());
        let id = ui.make_persistent_id(("vues-footer", input.id, input.view, key.as_str()));
        let response = ui.interact(*rect, id, if input.configurable { Sense::click() } else { Sense::hover() });
        let painter = ui.painter().with_clip_rect(*rect);
        let inner = rect.shrink2(egui::vec2(6.0, 0.0));
        if let Some(name) = current {
            let values: Vec<V> = (0..input.rows.len()).map(|r| state.shown.get(&(input.rows[r].path.clone(), c)).map(|s| s.0.clone()).unwrap_or_else(|| state.values[r][c].clone().unwrap_or(V::Null))).collect();
            let text = summary(name, &values, state.specs[c].format.as_deref(), input.now, texts).unwrap_or_default();
            painter.text(inner.left_center(), Align2::LEFT_CENTER, label(name), font.clone(), weak);
            painter.text(inner.right_center(), Align2::RIGHT_CENTER, text, body.clone(), strong);
        } else if input.configurable && response.hovered() {
            painter.text(inner.left_center(), Align2::LEFT_CENTER, format!("{} ▾", texts.summaries_title), font.clone(), weak);
        }
        if input.configurable {
            if response.hovered() {
                ui.painter().rect_filled(*rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(0.4));
            }
            egui::Popup::menu(&response).show(|ui| {
                ui.set_min_width(140.0);
                if ui.selectable_label(current.is_none(), &texts.toolbar.none).clicked() && current.is_some() {
                    out.config.push(VuesEdit::SetSummary { view: input.view, id: key.clone(), summary: None });
                }
                for s in SUMMARIES {
                    if ui.selectable_label(current == Some(*s), label(s)).clicked() && current != Some(*s) {
                        out.config.push(VuesEdit::SetSummary { view: input.view, id: key.clone(), summary: Some((*s).to_owned()) });
                    }
                }
            });
        }
    }
}

/// A new value of a cell: a change if it is not the value shown
#[allow(clippy::too_many_arguments)]
fn push(state: &mut TableState, input: &TableInput, row: &str, c: usize, stored: Option<String>, v: V, new_def: Option<MetaDef>, out: &mut TableOutput) {
    let Some(i) = state.specs.get(c).and_then(|s| s.def) else { return };
    let Some(r) = input.rows.iter().position(|x| x.path == row) else { return };
    let current = state.shown.get(&(row.to_owned(), c)).map(|s| s.0.clone()).or_else(|| state.values[r][c].as_ref().ok().cloned()).unwrap_or(V::Null);
    let def = &input.defs[i];
    let current_stored = stored_of(def, &current);
    if current_stored == stored && new_def.is_none() {
        return;
    }
    let text = cell_text(&v, state.specs[c].format.as_deref(), input.now, input.texts);
    state.shown.insert((row.to_owned(), c), (v, text));
    out.edits.push(CellEdit { path: row.to_owned(), def_id: def.id, name: def.name.clone(), value: stored, new_def });
}

/// The stored form of a value shown (to tell whether an edit changes it)
fn stored_of(def: &MetaDef, v: &V) -> Option<String> {
    match (def.ty, v) {
        (_, V::Null) => None,
        (MetaType::Number, V::Num(n)) => Some(n.to_string()),
        (MetaType::Bool, V::Bool(b)) => Some(if *b { "1" } else { "0" }.into()),
        (MetaType::Date, V::Date(d, _)) => Some(d.and_utc().timestamp().to_string()),
        (MetaType::Date, V::List(l)) => match l.as_slice() {
            [V::Date(a, _), V::Date(b, _)] => Some(meta::encode_date(a.and_utc().timestamp(), Some(b.and_utc().timestamp()))),
            _ => None,
        },
        (MetaType::Choice, V::Str(l)) => def.config.find(l).map(|id| meta::encode_ids(&[id], def.is_multiple())),
        (MetaType::Choice, V::List(l)) => {
            let ids: Vec<i64> = l.iter().filter_map(|x| def.config.find(&x.show())).collect();
            (!ids.is_empty()).then(|| meta::encode_ids(&ids, true))
        }
        (_, V::Str(s)) => Some(s.clone()),
        (_, other) => Some(other.show()),
    }
}

/// The value of a date cell for the picker: one date, or a range
fn range_of(v: Option<&V>) -> DateTimeRange {
    match v {
        Some(V::Date(d, _)) => DateTimeRange::single(Some(*d)),
        Some(V::List(l)) => match l.as_slice() {
            [V::Date(a, _), V::Date(b, _)] => DateTimeRange { start: Some(*a), end: Some(*b) },
            _ => DateTimeRange::default(),
        },
        _ => DateTimeRange::default(),
    }
}

/// The stored form and the value of what the picker holds
fn value_of_range(r: &DateTimeRange, o: &DatePickOptions) -> (Option<String>, V) {
    let r = r.ordered();
    match (r.start, if o.range { r.end } else { None }) {
        (Some(a), Some(b)) if a != b => (Some(meta::encode_date(a.and_utc().timestamp(), Some(b.and_utc().timestamp()))), V::List(vec![V::Date(a, o.time), V::Date(b, o.time)])),
        (Some(a), _) => (Some(a.and_utc().timestamp().to_string()), V::Date(a, o.time)),
        (None, _) => (None, V::Null),
    }
}

/// The calendar of the date cell that was clicked, under it: the value is written as it is changed
fn date_editor(ui: &mut Ui, state: &mut TableState, input: &TableInput, out: &mut TableOutput) {
    let Some(mut ed) = state.date_editor.clone() else { return };
    if !input.rows.iter().any(|x| x.path == ed.row) || state.specs.get(ed.column).and_then(|s| s.def).is_none() {
        state.date_editor = None;
        return;
    }
    let id = format!("vues-date {} {} {}", input.id, input.view, ed.row);
    let config = state.specs.get(ed.column).and_then(|s| s.def).map(|i| &input.defs[i].config);
    let opts = DatePickOptions { range: config.is_some_and(|c| c.range), time: config.is_some_and(|c| c.time) };
    let got = date_picker_at(ui.ctx(), &format!("{id} {}", ed.column), ed.anchor, &mut ed.value, &opts);
    if got.changed {
        let (stored, v) = value_of_range(&ed.value, &opts);
        push(state, input, &ed.row.clone(), ed.column, stored, v, None, out);
    }
    state.date_editor = (!got.closed).then_some(ed);
}
// ---- tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::{ChoiceOption, Config, ListMode};
    use crate::vues_query::{Ctx, TagNode};
    use std::path::Path;

    fn defs() -> Vec<MetaDef> {
        let d = |id, name: &str, ty, config| MetaDef { id, name: name.into(), ty, description: String::new(), config };
        let opt = |id, label: &str| ChoiceOption { id, label: label.into(), color: "#3366cc".into() };
        vec![
            d(1, "Statut", MetaType::Choice, Config { options: vec![opt(1, "À faire"), opt(2, "Fini")], next_id: 3, ..Default::default() }),
            d(2, "Montant", MetaType::Number, Config::default()),
            d(3, "Payée", MetaType::Bool, Config::default()),
            d(4, "Échéance", MetaType::Date, Config::default()),
            d(5, "Thèmes", MetaType::Choice, Config { multiple: true, mode: ListMode::Open, options: vec![opt(1, "Rouge")], next_id: 2, ..Default::default() }),
        ]
    }

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap()
    }

    #[test]
    fn the_columns_of_the_tags_are_edited_with_the_tags_widget() {
        let v = Vues::parse("version: 1\nviews:\n  - type: table\n    order: [file.name, file.tags, file.ownTags]\n").unwrap();
        let d = defs();
        assert_eq!(column_spec(&v, "file.tags", &d).edit, EditKind::Tags { own: false });
        assert_eq!(column_spec(&v, "file.ownTags", &d).edit, EditKind::Tags { own: true });
        assert_eq!(column_spec(&v, "file.name", &d).edit, EditKind::None);
    }

    #[test]
    fn columns_texts_and_stored_values() {
        let v = Vues::parse("version: 1\nproperties:\n  file.size: {displayName: Taille, format: size}\nviews:\n  - type: table\n    order: [file.name, file.size, meta.Statut, Montant, pdf.pages, meta.X]\n").unwrap();
        let d = defs();
        let specs: Vec<ColumnSpec> = ["file.name", "file.size", "meta.Statut", "Montant", "pdf.pages", "meta.X", "Thèmes"].iter().map(|id| column_spec(&v, id, &d)).collect();
        assert_eq!(specs[1].title, "Taille");
        assert_eq!(specs[1].ty, DataType::Number);
        assert_eq!(specs[0].edit, EditKind::None);
        assert_eq!(specs[2].edit, EditKind::Choice { multiple: false });
        assert_eq!(specs[3].edit, EditKind::Text);
        assert!(specs[5].unknown);
        assert_eq!(specs[6].edit, EditKind::Choice { multiple: true });
        let t = VuesTexts::default();
        assert_eq!(cell_text(&V::Num(12000.0), Some("size"), now(), &t), "12 Ko");
        assert_eq!(cell_text(&V::Num(2.50), None, now(), &t), "2.5");
        assert_eq!(cell_text(&V::Num(3.0), None, now(), &t), "3");
        assert_eq!(cell_text(&V::Bool(true), None, now(), &t), "Oui");
        let day = NaiveDate::from_ymd_opt(2025, 12, 15).unwrap().and_hms_opt(0, 0, 0).unwrap();
        assert_eq!(cell_text(&V::Date(day, false), None, now(), &t), "15 décembre");
        assert_eq!(cell_text(&V::Date(day, false), Some("date"), now(), &t), "15/12/2025");
        let yesterday = NaiveDate::from_ymd_opt(2025, 11, 30).unwrap();
        assert_eq!(cell_text(&V::Date(yesterday.and_hms_opt(0, 0, 0).unwrap(), false), None, now(), &t), "Hier");
        assert_eq!(cell_text(&V::Date(yesterday.and_hms_opt(9, 10, 0).unwrap(), true), None, now(), &t), "Hier à 09:10");
        let old = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap().and_hms_opt(0, 0, 0).unwrap();
        assert_eq!(cell_text(&V::List(vec![V::Date(old, false), V::Date(yesterday.and_hms_opt(0, 0, 0).unwrap(), false)]), None, now(), &t), "1er mars 2024 → Hier");
        assert_eq!(cell_text(&V::List(vec![V::Str("a".into()), V::Null, V::Str("b".into())]), None, now(), &t), "a, b");
        let mut num = d[1].clone();
        assert_eq!(stored_from_text(&mut num, "12,5", now().date(), &t), Ok(Some("12.5".into())));
        assert_eq!(stored_from_text(&mut num, " ", now().date(), &t), Ok(None));
        assert_eq!(stored_from_text(&mut num, "abc", now().date(), &t), Err("« abc » n’est pas un nombre".into()));
        let mut choice = d[0].clone();
        assert_eq!(stored_from_text(&mut choice, "fini", now().date(), &t), Ok(Some("2".into())));
        assert!(stored_from_text(&mut choice, "Autre", now().date(), &t).unwrap_err().contains("Statut"));
        let mut open = d[4].clone();
        assert_eq!(stored_from_text(&mut open, "Vert", now().date(), &t), Ok(Some("[2]".into())));
        assert_eq!(open.config.options.len(), 2);
        assert_eq!(stored_of(&d[0], &V::Str("Fini".into())), Some("2".into()));
        assert_eq!(stored_of(&d[4], &V::List(vec![V::Str("Rouge".into())])), Some("[1]".into()));
        assert_eq!(stored_of(&d[2], &V::Bool(false)), Some("0".into()));
        assert_eq!(stored_of(&d[3], &V::Date(day, false)), Some(day.and_utc().timestamp().to_string()));
    }

    #[test]
    fn summaries() {
        let t = VuesTexts::default();
        let vals = vec![V::Num(10.0), V::Null, V::Num(30.0), V::Str(String::new())];
        assert_eq!(summary("count", &vals, None, now(), &t).unwrap(), "4");
        assert_eq!(summary("empty", &vals, None, now(), &t).unwrap(), "2");
        assert_eq!(summary("filled", &vals, None, now(), &t).unwrap(), "2");
        assert_eq!(summary("sum", &vals, None, now(), &t).unwrap(), "40");
        assert_eq!(summary("average", &vals, None, now(), &t).unwrap(), "20");
        assert_eq!(summary("range", &vals, None, now(), &t).unwrap(), "10 – 30");
        assert_eq!(summary("sum", &[V::Num(1500.0), V::Num(500.0)], Some("size"), now(), &t).unwrap(), "2 Ko");
        let d = |y, m, dd| V::Date(NaiveDate::from_ymd_opt(y, m, dd).unwrap().and_hms_opt(0, 0, 0).unwrap(), false);
        assert_eq!(summary("min", &[d(2025, 3, 1), d(2024, 1, 2)], None, now(), &t).unwrap(), "2 janvier 2024");
        assert_eq!(summary("nope", &vals, None, now(), &t), None);
    }

    #[test]
    fn config_edits_between_snapshots() {
        let s = |widths: Vec<(&str, f32)>, sort: Option<(&str, bool)>, order: Vec<&str>, pinned: Vec<&str>| Snapshot {
            widths: widths.into_iter().map(|(k, w)| (k.to_owned(), w)).collect(),
            sort: sort.map(|(k, a)| (k.to_owned(), a)),
            order: order.into_iter().map(str::to_owned).collect(),
            pinned: pinned.into_iter().map(str::to_owned).collect(),
        };
        let a = s(vec![("file.name", 280.0)], None, vec!["file.name", "meta.A", "meta.B"], vec![]);
        assert!(config_edits(0, &a, &a).is_empty());
        let b = s(vec![("file.name", 280.0), ("meta.A", 90.0)], Some(("meta.A", false)), vec!["file.name", "meta.A", "meta.B"], vec![]);
        assert_eq!(
            config_edits(2, &a, &b),
            [VuesEdit::SetColumnSize { view: 2, id: "meta.A".into(), width: Some(90.0) }, VuesEdit::SetSort { view: 2, sort: vec![SortKey { property: "meta.A".into(), descending: true }] }]
        );
        let c = s(vec![("file.name", 280.0)], None, vec!["file.name", "meta.A", "meta.B"], vec!["meta.B"]);
        assert_eq!(config_edits(0, &a, &c), [VuesEdit::SetOrder { view: 0, order: vec!["meta.B".into(), "file.name".into(), "meta.A".into()] }, VuesEdit::SetPinned { view: 0, pinned: 1 }]);
    }

    fn row(path: &str, metas: Vec<(&str, V)>) -> RowData {
        RowData { path: path.into(), name: path.rsplit('/').next().unwrap().into(), parent: "/r".into(), size: Some(100), metas: metas.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(), ..Default::default() }
    }

    fn frame(ctx: &egui::Context, state: &mut TableState, input: &TableInput, time: f64, events: Vec<egui::Event>) -> TableOutput {
        let mut out = TableOutput::default();
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0))), events, time: Some(time), ..Default::default() };
        let mut output = ctx.run_ui(raw, |ui| {
            out = table_view(ui, state, input);
        });
        output.textures_delta.clear();
        out
    }

    #[test]
    fn a_group_by_makes_header_rows_that_fold_and_changes_nothing() {
        let v = Vues::parse("version: 1
views:
  - type: table
    order: [file.name, Montant, Statut]
    groupBy:
      property: Statut
      direction: asc
").unwrap();
        let d = defs();
        let tags: Vec<TagNode> = vec![];
        let ctx_q = Ctx { file: Path::new("/r/t.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now: now(), force_residual: false };
        let ev = Evaluator::new(&v, &ctx_q);
        let rows = vec![
            row("/r/a.pdf", vec![("Statut", V::Str("Fini".into())), ("Montant", V::Num(1.0))]),
            row("/r/b.pdf", vec![("Statut", V::Str("À faire".into()))]),
            row("/r/c.pdf", vec![("Statut", V::Str("Fini".into()))]),
            row("/r/d.pdf", vec![]),
        ];
        let texts = VuesTexts::default();
        let input = TableInput { vues: &v, view: 0, rows: &rows, total: 4, ev: &ev, defs: &d, tags: &[], version: 1, now: now(), editable: true, configurable: true, id: "g", max_height: None, texts: &texts, row_colors: None };
        let ctx = egui::Context::default();
        let mut state = TableState::new();
        for n in 0..3 {
            let out = frame(&ctx, &mut state, &input, n as f64 * 0.1, vec![]);
            assert!(out.edits.is_empty() && out.config.is_empty() && out.opened.is_empty() && out.selection.is_none(), "{out:?}");
        }
        // the choice sorts by the place of its option; the empty group is last
        assert_eq!(state.groups.iter().map(|g| (g.label.as_str(), g.rows.len())).collect::<Vec<_>>(), [("À faire", 1), ("Fini", 2), ("(vide)", 1)]);
        // a group folded: still draws, still changes nothing
        state.collapsed.insert("Fini".into());
        for n in 3..6 {
            let out = frame(&ctx, &mut state, &input, n as f64 * 0.1, vec![]);
            assert!(out.edits.is_empty() && out.opened.is_empty());
        }
    }

    #[test]
    fn draws_without_changes_and_edits_a_number() {
        let v = Vues::parse("version: 1\nviews:\n  - type: table\n    order: [file.name, Montant, Statut, Payée, Échéance, Thèmes]\n    summaries: {Montant: sum}\n    columnSize: {file.name: 200}\n    pinned: 1\n").unwrap();
        let d = defs();
        let tags: Vec<TagNode> = vec![];
        let ctx_q = Ctx { file: Path::new("/r/t.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now: now(), force_residual: false };
        let ev = Evaluator::new(&v, &ctx_q);
        let rows = vec![row("/r/a.pdf", vec![("Montant", V::Num(12.0)), ("Statut", V::Str("Fini".into())), ("Payée", V::Bool(true))]), row("/r/b.pdf", vec![("Montant", V::Null)])];
        let texts = VuesTexts::default();
        let input = TableInput { vues: &v, view: 0, rows: &rows, total: 2, ev: &ev, defs: &d, tags: &[], version: 1, now: now(), editable: true, configurable: true, id: "t", max_height: None, texts: &texts, row_colors: None };
        let ctx = egui::Context::default();
        let mut state = TableState::new();
        for n in 0..4 {
            let out = frame(&ctx, &mut state, &input, n as f64 * 0.1, vec![]);
            assert!(out.edits.is_empty() && out.config.is_empty() && out.rejected.is_empty() && out.opened.is_empty(), "{out:?}");
        }
        assert_eq!(state.texts[0], ["a.pdf", "12", "Fini", "Oui", "", ""]);
        assert_eq!(state.grid.columns.pinned_left, ["file.name"]);
        assert_eq!(state.grid.columns.widths.get("file.name"), Some(&200.0));
        // a text typed in the cell of a number: as if the grid gave it
        let mut out = TableOutput::default();
        push(&mut state, &input, "/r/b.pdf", 1, Some("7".into()), V::Num(7.0), None, &mut out);
        assert_eq!(out.edits, [CellEdit { path: "/r/b.pdf".into(), def_id: 2, name: "Montant".into(), value: Some("7".into()), new_def: None }]);
        // the same value again: nothing
        let mut out = TableOutput::default();
        push(&mut state, &input, "/r/b.pdf", 1, Some("7".into()), V::Num(7.0), None, &mut out);
        assert!(out.edits.is_empty());
        let mut out = TableOutput::default();
        push(&mut state, &input, "/r/a.pdf", 2, Some("2".into()), V::Str("Fini".into()), None, &mut out);
        assert!(out.edits.is_empty(), "Fini is already the value");
        let out = frame(&ctx, &mut state, &input, 1.0, vec![]);
        assert!(out.edits.is_empty() && out.config.is_empty());
        // a new version of the rows forgets what was shown
        let input2 = TableInput { version: 2, ..input };
        frame(&ctx, &mut state, &input2, 1.1, vec![]);
        assert!(state.shown.is_empty());
    }
}
