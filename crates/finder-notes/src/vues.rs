//! The `.vues` files (see `docs/vues-format.md`): views over the Finder database (`tags.db`). This module holds the
//! model of the file ([`Vues`]), its reading ([`Vues::parse`]), the edit of its text that touches only the lines of
//! what changes ([`apply`], with the line machinery of [`crate::base_edit`]) and the check of a text ([`validate`]).
//!
//! A `.vues` is YAML: `version`, a `target` (the roots, the kind of paths, a filter tree), `formulas`, `properties`
//! and `views` (`table`, `calendar`, `kanban`). The key names and the expressions are the ones of the Bases
//! ([`crate::base`], [`crate::base_expr`]). A key that is not known is kept and ignored; only a YAML that does not
//! parse, or that is not a mapping, is an error. What is missing or odd (no `version`, a calendar without `date`...)
//! is a warning of the model ([`Vues::warnings`]), never an error.
//!
//! Nothing here reads the database or writes a file: the query is built by `vues_query` (phase 2), the apps write.

use std::path::{Path, PathBuf};

use yaml_rust2::{Yaml, YamlLoader};

use crate::base::{get, parse_filter, parse_sort, string_pairs, text_of, Filter, SortKey};
use crate::base_edit::{self, children_col, find_key, gen_filters, gen_list, item_key, q, set_item_key, set_top_child, sp, top, view_items, BaseEdit, Doc, EditError};
use crate::base_expr;
use crate::vues_rules::{gen_rules, parse_rules, Rule};

/// The version of the format this module writes and reads fully
pub const VERSION: u32 = 1;

// ---- the model

/// Which paths are rows
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TargetKind {
    Files,
    Folders,
    #[default]
    All,
}

impl TargetKind {
    pub fn name(self) -> &'static str {
        match self {
            TargetKind::Files => "files",
            TargetKind::Folders => "folders",
            TargetKind::All => "all",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "files" => Some(TargetKind::Files),
            "folders" => Some(TargetKind::Folders),
            "all" => Some(TargetKind::All),
            _ => None,
        }
    }
}

/// The `target` of the file: which paths of the database are rows
#[derive(Clone, PartialEq, Debug)]
pub struct Target {
    /// as written: relative to the folder of the file, absolute, or starting with `~`. Empty: the whole database
    pub roots: Vec<String>,
    pub kind: TargetKind,
    pub recursive: bool,
    pub filters: Option<Filter>,
    pub limit: Option<usize>,
    /// the quick filters of every view (`quickFilters`, see `crate::vues_rules`)
    pub quick: Vec<Rule>,
}

impl Default for Target {
    fn default() -> Self {
        Target { roots: vec![".".into()], kind: TargetKind::All, recursive: true, filters: None, limit: None, quick: vec![] }
    }
}

/// The display options of a field (`properties.<id>`)
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PropDisplay {
    pub display_name: Option<String>,
    /// `size`, `date`, `datetime`, `relative`, `raw`
    pub format: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct TableLayout {
    /// the columns, by field id
    pub order: Vec<String>,
    /// field id to a width in points
    pub column_size: Vec<(String, f32)>,
    pub pinned: usize,
    /// field id to the name of its summary
    pub summaries: Vec<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CalendarMode {
    #[default]
    Month,
    Week,
    Agenda,
}

impl CalendarMode {
    pub fn name(self) -> &'static str {
        match self {
            CalendarMode::Month => "month",
            CalendarMode::Week => "week",
            CalendarMode::Agenda => "agenda",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "month" => Some(CalendarMode::Month),
            "week" => Some(CalendarMode::Week),
            "agenda" => Some(CalendarMode::Agenda),
            _ => None,
        }
    }
}

/// The unit of the columns of a gantt
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GanttScale {
    Day,
    #[default]
    Week,
    Month,
}

impl GanttScale {
    pub fn name(self) -> &'static str {
        match self {
            GanttScale::Day => "day",
            GanttScale::Week => "week",
            GanttScale::Month => "month",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "day" => Some(GanttScale::Day),
            "week" => Some(GanttScale::Week),
            "month" => Some(GanttScale::Month),
            _ => None,
        }
    }
}

/// The keys of a calendar, and of a gantt (which adds `scale`)
#[derive(Clone, PartialEq, Debug)]
pub struct CalendarLayout {
    /// the field of the day of the event; None: the view asks for it
    pub date: Option<String>,
    pub end: Option<String>,
    pub mode: CalendarMode,
    /// the week starts on Sunday (else Monday)
    pub sunday_first: bool,
    pub title: String,
    pub color: Option<String>,
    pub fields: Vec<String>,
    /// a gantt: the width of a column
    pub scale: GanttScale,
}

impl Default for CalendarLayout {
    fn default() -> Self {
        CalendarLayout { date: None, end: None, mode: CalendarMode::Month, sunday_first: false, title: "file.basename".into(), color: None, fields: vec![], scale: GanttScale::Week }
    }
}

/// What makes the columns of a kanban
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ColumnSource {
    /// a `choice` field: one column per option
    Field(String),
    /// `tags.children("Parent")`: one column per child tag of `Parent`
    TagChildren(String),
}

impl ColumnSource {
    /// Reads `meta.Statut`, `Statut`, `tags.children("Parent")` (or with single quotes)
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        if let Some(inner) = s.strip_prefix("tags.children(").and_then(|r| r.strip_suffix(')')) {
            let inner = inner.trim();
            let unq = match inner.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
                Some(d) => d.replace("\\\"", "\"").replace("\\\\", "\\"),
                None => inner.strip_prefix('\'').and_then(|r| r.strip_suffix('\''))?.to_owned(),
            };
            return if unq.is_empty() { None } else { Some(ColumnSource::TagChildren(unq)) };
        }
        Some(ColumnSource::Field(s.to_owned()))
    }

    /// The text written in the file
    pub fn to_text(&self) -> String {
        match self {
            ColumnSource::Field(f) => f.clone(),
            ColumnSource::TagChildren(p) => format!("tags.children({})", double_quoted(p)),
        }
    }
}

fn double_quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

#[derive(Clone, PartialEq, Debug)]
pub struct Card {
    pub title: String,
    pub fields: Vec<String>,
    /// `thumbnail`
    pub cover: Option<String>,
}

impl Default for Card {
    fn default() -> Self {
        Card { title: "file.basename".into(), fields: vec![], cover: None }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct KanbanLayout {
    /// None: the view asks for it
    pub column: Option<ColumnSource>,
    /// the columns shown and their order, by label; None: all the options in their order
    pub columns: Option<Vec<String>>,
    pub show_empty: bool,
    /// the columns without a card are not drawn (all of them show while a card is dragged, so that it can be dropped on one)
    pub hide_empty_columns: bool,
    pub card: Card,
    /// column label to the most cards before the header turns to the error color
    pub wip_limit: Vec<(String, u32)>,
}

impl Default for KanbanLayout {
    fn default() -> Self {
        KanbanLayout { column: None, columns: None, show_empty: true, hide_empty_columns: false, card: Card::default(), wip_limit: vec![] }
    }
}

/// How a view is drawn, with the keys of its type
#[derive(Clone, PartialEq, Debug)]
pub enum Layout {
    Table(TableLayout),
    Calendar(CalendarLayout),
    Kanban(KanbanLayout),
    /// a bar per row from `date` to `end` on a time line (the keys of a calendar and `scale`)
    Gantt(CalendarLayout),
}

/// A view of the file
#[derive(Clone, PartialEq, Debug)]
pub struct View {
    /// the `type` as written; a type that is not known is drawn as a table
    pub kind: String,
    pub name: String,
    pub filters: Option<Filter>,
    pub sort: Vec<SortKey>,
    /// the rows split by the value of a field (see `crate::vues_group`)
    pub group_by: Option<SortKey>,
    pub limit: Option<usize>,
    pub layout: Layout,
    /// the quick filters of the view (`quickFilters`): added to its filters when they are active
    pub quick: Vec<Rule>,
    /// the color rules of the view (`colorRules`): the first one that matches gives its color to the row
    pub colors: Vec<Rule>,
}

impl View {
    /// The type is not one of `table`, `calendar`, `kanban` (it is drawn as a table, its name shown)
    pub fn is_foreign(&self) -> bool {
        !matches!(self.kind.as_str(), "table" | "calendar" | "kanban" | "gantt")
    }

    pub fn new_table(name: &str) -> View {
        View { kind: "table".into(), name: name.into(), filters: None, sort: vec![], group_by: None, limit: None, layout: Layout::Table(TableLayout { order: vec!["file.name".into()], ..Default::default() }), quick: vec![], colors: vec![] }
    }
}

/// A `.vues` file
#[derive(Clone, PartialEq, Debug)]
pub struct Vues {
    /// as written; 1 when the key is missing
    pub version: u32,
    pub target: Target,
    /// name to expression, in the order of the file
    pub formulas: Vec<(String, String)>,
    /// field id to its display options
    pub properties: Vec<(String, PropDisplay)>,
    pub views: Vec<View>,
    /// the smart folders (`folders`): a tree of virtual folders over the rows, see [`crate::vues_smart`]
    pub folders: Option<crate::vues_smart::SmartFolders>,
    /// what is missing or odd, in French, for the toolbar (never an error)
    pub warnings: Vec<String>,
}

impl Default for Vues {
    fn default() -> Self {
        Vues { version: VERSION, target: Target::default(), formulas: vec![], properties: vec![], views: vec![], folders: None, warnings: vec![] }
    }
}

// ---- reading

pub(crate) fn list_of_text(y: Option<&Yaml>) -> Option<Vec<String>> {
    match y {
        Some(Yaml::Array(items)) => Some(items.iter().filter_map(text_of).collect()),
        Some(Yaml::Null) | None => None,
        Some(other) => text_of(other).map(|s| vec![s]),
    }
}

pub(crate) fn bool_of(y: Option<&Yaml>) -> Option<bool> {
    match y? {
        Yaml::Boolean(b) => Some(*b),
        other => match text_of(other)?.to_ascii_lowercase().as_str() {
            "true" | "yes" => Some(true),
            "false" | "no" => Some(false),
            _ => None,
        },
    }
}

pub(crate) fn usize_of(y: Option<&Yaml>) -> Option<usize> {
    match y? {
        Yaml::Integer(n) if *n >= 0 => Some(*n as usize),
        _ => None,
    }
}

fn number_of(y: &Yaml) -> Option<f64> {
    match y {
        Yaml::Integer(i) => Some(*i as f64),
        Yaml::Real(s) => s.parse().ok(),
        _ => None,
    }
}

pub(crate) fn parse_target(y: Option<&Yaml>, warnings: &mut Vec<String>) -> Target {
    let mut t = Target::default();
    let Some(Yaml::Hash(h)) = y else {
        warnings.push("pas de « target » : la cible est le dossier du fichier".into());
        return t;
    };
    if let Some(roots) = list_of_text(get(h, "roots")) {
        t.roots = roots;
    }
    if let Some(k) = get(h, "kind").and_then(text_of) {
        match TargetKind::parse(&k) {
            Some(kind) => t.kind = kind,
            None => warnings.push(format!("target.kind « {k} » inconnu : files, folders ou all")),
        }
    }
    if let Some(r) = bool_of(get(h, "recursive")) {
        t.recursive = r;
    }
    t.filters = get(h, "filters").and_then(parse_filter);
    t.limit = usize_of(get(h, "limit"));
    t.quick = parse_rules(get(h, "quickFilters"), "target.quickFilters", warnings);
    t
}

fn parse_properties(y: Option<&Yaml>) -> Vec<(String, PropDisplay)> {
    let Some(Yaml::Hash(h)) = y else { return vec![] };
    h.iter()
        .filter_map(|(k, v)| {
            let id = text_of(k)?;
            let Yaml::Hash(p) = v else { return None };
            Some((id, PropDisplay { display_name: get(p, "displayName").and_then(text_of), format: get(p, "format").and_then(text_of) }))
        })
        .collect()
}

fn parse_table(h: &yaml_rust2::yaml::Hash) -> TableLayout {
    let column_size = match get(h, "columnSize") {
        Some(Yaml::Hash(m)) => m.iter().filter_map(|(k, v)| Some((text_of(k)?, number_of(v)? as f32))).collect(),
        _ => vec![],
    };
    TableLayout { order: list_of_text(get(h, "order")).unwrap_or_else(|| vec!["file.name".into()]), column_size, pinned: usize_of(get(h, "pinned")).unwrap_or(0), summaries: string_pairs(get(h, "summaries")) }
}

fn parse_calendar(h: &yaml_rust2::yaml::Hash, name: &str, warnings: &mut Vec<String>) -> CalendarLayout {
    let mut c = CalendarLayout { date: get(h, "date").and_then(text_of).filter(|s| !s.trim().is_empty()), end: get(h, "end").and_then(text_of).filter(|s| !s.trim().is_empty()), ..Default::default() };
    if c.date.is_none() {
        warnings.push(format!("vue « {name} » : le champ date n’est pas choisi"));
    }
    if let Some(m) = get(h, "mode").and_then(text_of) {
        match CalendarMode::parse(&m) {
            Some(mode) => c.mode = mode,
            None => warnings.push(format!("vue « {name} » : mode « {m} » inconnu (month, week ou agenda)")),
        }
    }
    c.sunday_first = get(h, "weekStart").and_then(text_of).is_some_and(|w| w.eq_ignore_ascii_case("sunday"));
    if let Some(t) = get(h, "title").and_then(text_of) {
        c.title = t;
    }
    c.color = get(h, "color").and_then(text_of);
    c.fields = list_of_text(get(h, "fields")).unwrap_or_default();
    c
}

fn parse_kanban(h: &yaml_rust2::yaml::Hash, name: &str, warnings: &mut Vec<String>) -> KanbanLayout {
    let mut k = KanbanLayout { column: get(h, "column").and_then(text_of).and_then(|s| ColumnSource::parse(&s)), columns: list_of_text(get(h, "columns")), ..Default::default() };
    if k.column.is_none() {
        warnings.push(format!("vue « {name} » : la propriété des colonnes n’est pas choisie"));
    }
    if let Some(b) = bool_of(get(h, "showEmpty")) {
        k.show_empty = b;
    }
    if let Some(b) = bool_of(get(h, "hideEmptyColumns")) {
        k.hide_empty_columns = b;
    }
    if let Some(Yaml::Hash(c)) = get(h, "card") {
        if let Some(t) = get(c, "title").and_then(text_of) {
            k.card.title = t;
        }
        k.card.fields = list_of_text(get(c, "fields")).unwrap_or_default();
        k.card.cover = get(c, "cover").and_then(text_of);
    }
    if let Some(Yaml::Hash(m)) = get(h, "wipLimit") {
        k.wip_limit = m.iter().filter_map(|(l, v)| Some((text_of(l)?, u32::try_from(usize_of(Some(v))?).ok()?))).collect();
    }
    k
}

fn parse_gantt(h: &yaml_rust2::yaml::Hash, name: &str, warnings: &mut Vec<String>) -> CalendarLayout {
    let mut c = parse_calendar(h, name, warnings);
    if let Some(s) = get(h, "scale").and_then(text_of) {
        match GanttScale::parse(&s) {
            Some(scale) => c.scale = scale,
            None => warnings.push(format!("vue « {name} » : échelle « {s} » inconnue (day, week ou month)")),
        }
    }
    c
}

fn parse_view(y: &Yaml, n: usize, warnings: &mut Vec<String>) -> Option<View> {
    let Yaml::Hash(h) = y else { return None };
    let kind = get(h, "type").and_then(text_of).unwrap_or_else(|| "table".to_owned());
    let name = get(h, "name").and_then(text_of).unwrap_or_else(|| format!("Vue {}", n + 1));
    let layout = match kind.as_str() {
        "calendar" => Layout::Calendar(parse_calendar(h, &name, warnings)),
        "kanban" => Layout::Kanban(parse_kanban(h, &name, warnings)),
        "gantt" => Layout::Gantt(parse_gantt(h, &name, warnings)),
        "table" => Layout::Table(parse_table(h)),
        other => {
            warnings.push(format!("vue « {name} » : type « {other} » inconnu, affichée en table"));
            Layout::Table(parse_table(h))
        }
    };
    let sort = match get(h, "sort") {
        Some(Yaml::Array(items)) => items.iter().filter_map(parse_sort).collect(),
        _ => vec![],
    };
    let quick = parse_rules(get(h, "quickFilters"), &format!("vue « {name} » : quickFilters"), warnings);
    let colors = parse_rules(get(h, "colorRules"), &format!("vue « {name} » : colorRules"), warnings);
    Some(View { kind, name, filters: get(h, "filters").and_then(parse_filter), sort, group_by: get(h, "groupBy").and_then(parse_sort), limit: usize_of(get(h, "limit")), layout, quick, colors })
}

impl Vues {
    /// Reads the text of a `.vues`. Only a YAML that does not parse (the message tells where) or that is not a
    /// mapping is an error. A file without views has one table showing the names.
    pub fn parse(text: &str) -> Result<Vues, String> {
        let docs = YamlLoader::load_from_str(text).map_err(|e| format!("le fichier .vues n’est pas un YAML valide : {e}"))?;
        let mut v = Vues::default();
        let mut warnings = vec![];
        match docs.first() {
            None | Some(Yaml::Null) => {
                warnings.push("pas de « version » : lu comme la version 1".into());
                v.target = parse_target(None, &mut warnings);
            }
            Some(Yaml::Hash(h)) => {
                match get(h, "version") {
                    None => warnings.push("pas de « version » : lu comme la version 1".into()),
                    Some(Yaml::Integer(n)) if *n >= 1 => v.version = *n as u32,
                    Some(other) => warnings.push(format!("version « {} » illisible : lu comme la version 1", text_of(other).unwrap_or_default())),
                }
                if v.version > VERSION {
                    warnings.push(format!("version {} : ouvert en lecture seule (cette application lit la version {VERSION})", v.version));
                }
                v.target = parse_target(get(h, "target"), &mut warnings);
                v.formulas = string_pairs(get(h, "formulas"));
                v.properties = parse_properties(get(h, "properties"));
                if let Some(Yaml::Array(views)) = get(h, "views") {
                    v.views = views.iter().enumerate().filter_map(|(i, y)| parse_view(y, i, &mut warnings)).collect();
                }
                v.folders = crate::vues_smart::parse(get(h, "folders"), &mut warnings);
            }
            Some(_) => return Err("le fichier .vues n’est pas un dictionnaire YAML".to_owned()),
        }
        if v.views.is_empty() {
            v.views.push(View::new_table("Table"));
        }
        v.warnings = warnings;
        Ok(v)
    }

    /// The version is newer than the one this module writes: nothing must be written into the file
    pub fn read_only(&self) -> bool {
        self.version > VERSION
    }

    /// The title of a field: its `displayName`, else the field without its prefix
    pub fn title_of(&self, id: &str) -> String {
        if let Some(n) = self.properties.iter().find(|(k, _)| k == id).and_then(|(_, p)| p.display_name.clone()) {
            return n;
        }
        match field(id) {
            Field::File(n) | Field::Meta(n) | Field::Pdf(n) | Field::Formula(n) | Field::This(n) => n,
        }
    }

    /// The `format` of a field, if the file gives one
    pub fn format_of(&self, id: &str) -> Option<&str> {
        self.properties.iter().find(|(k, _)| k == id).and_then(|(_, p)| p.format.as_deref())
    }

    /// The roots as paths: `.` and a relative root from `dir` (the folder of the `.vues`), `~` from `home`. A root
    /// starting with `~` is dropped when `home` is None. The `.` and `..` components are folded. Paths are not
    /// put in the stored form of the database (lower case on Windows): that is the job of the app.
    pub fn resolve_roots(&self, dir: &Path, home: Option<&Path>) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = vec![];
        for r in &self.target.roots {
            let r = r.trim();
            let p = if r == "~" {
                match home {
                    Some(h) => h.to_path_buf(),
                    None => continue,
                }
            } else if let Some(rest) = r.strip_prefix("~/").or_else(|| r.strip_prefix("~\\")) {
                match home {
                    Some(h) => h.join(rest),
                    None => continue,
                }
            } else {
                let p = Path::new(r);
                if p.is_absolute() { p.to_path_buf() } else { dir.join(p) }
            };
            let p = fold(&p);
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }
}

fn fold(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

// ---- fields

/// A field id read: where its value comes from and its name there
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Field {
    /// `file.<name>`: the index (`files`) and the tags
    File(String),
    /// `meta.<Name>`, `meta["<Name>"]`, `note.<Name>` or a bare name: a meta property
    Meta(String),
    /// `pdf.<name>`: `pdf_info`
    Pdf(String),
    /// `formula.<name>`
    Formula(String),
    /// `this.<rest>`: the `.vues` file itself
    This(String),
}

/// Reads a field id. Anything that has no known prefix is the name of a meta property
pub fn field(id: &str) -> Field {
    let id = id.trim();
    if let Some(rest) = id.strip_prefix("meta[").and_then(|r| r.strip_suffix(']')) {
        let rest = rest.trim();
        let name = rest.strip_prefix('"').and_then(|r| r.strip_suffix('"')).or_else(|| rest.strip_prefix('\'').and_then(|r| r.strip_suffix('\''))).unwrap_or(rest);
        return Field::Meta(name.to_owned());
    }
    for (prefix, make) in [("file.", Field::File as fn(String) -> Field), ("meta.", Field::Meta), ("note.", Field::Meta), ("pdf.", Field::Pdf), ("formula.", Field::Formula), ("this.", Field::This)] {
        if let Some(rest) = id.strip_prefix(prefix) {
            if !rest.is_empty() {
                return make(rest.to_owned());
            }
        }
    }
    Field::Meta(id.to_owned())
}

/// The fields of the index and of the PDF (`file.*`, `pdf.*`) the format knows, with whether they can be edited.
/// `meta.*` are given by `meta_defs`, `formula.*` by the file.
pub const KNOWN_FIELDS: &[(&str, bool)] = &[
    ("file.path", false),
    ("file.name", false),
    ("file.basename", false),
    ("file.ext", false),
    ("file.icon", false),
    ("file.folder", false),
    ("file.isDir", false),
    ("file.size", false),
    ("file.mtime", false),
    ("file.lastOpened", false),
    ("file.openCount", false),
    ("file.tags", true),
    ("file.ownTags", true),
    ("pdf.pages", false),
    ("pdf.title", false),
    ("pdf.author", false),
    ("pdf.subject", false),
    ("pdf.keywords", false),
    ("pdf.creator", false),
    ("pdf.producer", false),
    ("pdf.version", false),
    ("pdf.created", false),
    ("pdf.modified", false),
    ("pdf.encrypted", false),
    ("pdf.needsPassword", false),
    ("pdf.canPrint", false),
    ("pdf.canCopy", false),
    ("pdf.canModify", false),
    ("pdf.canAnnotate", false),
    ("pdf.canFillForms", false),
    ("pdf.canAssemble", false),
    ("pdf.error", false),
];

/// A value of this field can be written by a view: an own meta value, or the own tags
pub fn is_editable(id: &str) -> bool {
    match field(id) {
        Field::Meta(_) => true,
        Field::File(n) => n == "tags" || n == "ownTags",
        _ => false,
    }
}

// ---- editing the text

/// A key of a calendar that holds one field id
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CalendarKey {
    Date,
    End,
    Title,
    Color,
}

impl CalendarKey {
    fn key(self) -> &'static str {
        match self {
            CalendarKey::Date => "date",
            CalendarKey::End => "end",
            CalendarKey::Title => "title",
            CalendarKey::Color => "color",
        }
    }
}

/// A change of a `.vues`. `view` is the index in the list of views.
#[derive(Clone, PartialEq, Debug)]
pub enum VuesEdit {
    // the target
    SetRoots { roots: Vec<String> },
    SetTargetKind { kind: TargetKind },
    SetRecursive { recursive: bool },
    /// the filters of the target (None removes them)
    SetTargetFilters { filters: Option<Filter> },
    SetTargetLimit { limit: Option<usize> },
    // every view
    SetSort { view: usize, sort: Vec<SortKey> },
    SetGroup { view: usize, group: Option<SortKey> },
    SetViewFilters { view: usize, filters: Option<Filter> },
    SetLimit { view: usize, limit: Option<usize> },
    RenameView { view: usize, name: String },
    /// a new view at the end: a table shows the names, a calendar and a kanban ask for their field
    AddView { kind: String, name: String },
    DuplicateView { view: usize, name: String },
    DeleteView { view: usize },
    /// the view goes to the place `to` (its index once moved): the tabs are dragged
    MoveView { view: usize, to: usize },
    SetViewType { view: usize, kind: String },
    SetDisplayName { id: String, name: Option<String> },
    /// adds or changes a formula; None deletes it
    SetFormula { name: String, expr: Option<String> },
    /// renames a formula and every `formula.<from>` of the file (views, target, other formulas, properties)
    RenameFormula { from: String, to: String },
    // table
    /// the columns (an empty list forgets `order`: the names are shown)
    SetOrder { view: usize, order: Vec<String> },
    SetColumnSize { view: usize, id: String, width: Option<f32> },
    SetPinned { view: usize, pinned: usize },
    SetSummary { view: usize, id: String, summary: Option<String> },
    // calendar
    SetCalendarField { view: usize, key: CalendarKey, field: Option<String> },
    SetCalendarMode { view: usize, mode: CalendarMode },
    SetWeekStart { view: usize, sunday: bool },
    /// the fields under the title of a calendar event
    SetCalendarFields { view: usize, fields: Vec<String> },
    // kanban
    SetColumnSource { view: usize, source: Option<ColumnSource> },
    /// the columns shown, by label (None: all the options)
    SetColumns { view: usize, columns: Option<Vec<String>> },
    SetShowEmpty { view: usize, show: bool },
    /// `hideEmptyColumns` (the key leaves the file when it is off)
    SetHideEmptyColumns { view: usize, hide: bool },
    SetCardTitle { view: usize, title: Option<String> },
    SetCardFields { view: usize, fields: Vec<String> },
    SetCardCover { view: usize, cover: Option<String> },
    SetWipLimit { view: usize, column: String, limit: Option<u32> },
    // gantt
    SetGanttScale { view: usize, scale: GanttScale },
    // the rules of the toolbar (`crate::vues_rules`)
    /// the quick filters of a view, or of the target (`view` None)
    SetQuickFilters { view: Option<usize>, rules: Vec<Rule> },
    SetColorRules { view: usize, rules: Vec<Rule> },
}

const TOP_ORDER: &[&str] = &["formulas", "properties", "views"];

/// What writes a key at the indentation it is given (None removes the key)
type Gen<'a> = Option<&'a dyn Fn(&str) -> Vec<String>>;

fn width_text(w: f32) -> String {
    if w.fract() == 0.0 { format!("{}", w as i64) } else { format!("{w}") }
}

fn gen_map(ind: &str, key: &str, pairs: &[(String, String)]) -> Vec<String> {
    let mut v = vec![format!("{ind}{key}:")];
    v.extend(pairs.iter().map(|(k, val)| format!("{ind}  {}: {val}", q(k))));
    v
}

/// Replaces (or adds, or removes) one entry of a map of a view, written again whole in block style
fn set_map_entry(doc: &mut Doc, view: usize, key: &str, mut pairs: Vec<(String, String)>, id: &str, value: Option<String>) -> Result<(), EditError> {
    match (pairs.iter().position(|(k, _)| k == id), value) {
        (Some(i), Some(v)) => pairs[i].1 = v,
        (Some(i), None) => {
            pairs.remove(i);
        }
        (None, Some(v)) => pairs.push((id.to_owned(), v)),
        (None, None) => return Ok(()),
    }
    let ind = view_indent(doc, view)?;
    set_item_key(doc, view, key, if pairs.is_empty() { None } else { Some(gen_map(&ind, key, &pairs)) })
}

fn view_indent(doc: &Doc, view: usize) -> Result<String, EditError> {
    let (_, items) = view_items(doc)?.ok_or(EditError::NoView(view))?;
    Ok(sp(items.get(view).ok_or(EditError::NoView(view))?.key_col))
}

/// A key of a child map of a view (`card.title`): `gen` writes it at the indentation it is given; None removes it,
/// and the parent too when nothing is left in it
fn set_view_child(doc: &mut Doc, view: usize, parent: &str, child: &str, gen: Gen) -> Result<(), EditError> {
    let (_, items) = view_items(doc)?.ok_or(EditError::NoView(view))?;
    let item = *items.get(view).ok_or(EditError::NoView(view))?;
    let ind = sp(item.key_col);
    let Some(span) = item_key(doc, &item, parent) else {
        if let Some(g) = gen {
            let mut lines = vec![format!("{ind}{parent}:")];
            lines.extend(g(&format!("{ind}  ")));
            set_item_key(doc, view, parent, Some(lines))?;
        }
        return Ok(());
    };
    let inline = base_edit::inline_value(doc, &span);
    if !inline.is_empty() && !matches!(inline.as_str(), "{}" | "null" | "~") {
        return Err(EditError::Unsupported(format!("{parent} written in flow style")));
    }
    let col = children_col(doc, &span, item.key_col + 2);
    match (find_key(doc, span.start + 1, span.end, col, child), gen) {
        (Some(c), Some(g)) => doc.splice(c.start, c.end, g(&sp(col))),
        (Some(c), None) => {
            doc.splice(c.start, c.end, vec![]);
            let (_, items) = view_items(doc)?.ok_or(EditError::NoView(view))?;
            let item = *items.get(view).ok_or(EditError::NoView(view))?;
            let span = item_key(doc, &item, parent).ok_or_else(|| EditError::Missing(parent.into()))?;
            if (span.start + 1..span.end).all(|i| base_edit::is_skip(doc.t(i))) && span.start != item.start {
                doc.splice(span.start, span.end, vec![]);
            }
        }
        (None, Some(g)) => {
            let mut lines = g(&sp(col));
            if !inline.is_empty() {
                // `card: {}` becomes a block
                let head = doc.t(span.start)[..doc.t(span.start).find(parent).unwrap_or(0)].to_owned();
                lines.insert(0, format!("{head}{parent}:"));
                doc.splice(span.start, span.start + 1, lines);
            } else {
                doc.splice(span.end, span.end, lines);
            }
        }
        (None, None) => {}
    }
    Ok(())
}

fn one_line(key: &'static str, value: Option<String>) -> impl Fn(&str) -> Vec<String> {
    move |ind: &str| value.iter().map(|v| format!("{ind}{key}: {v}")).collect()
}

fn set_view_line(doc: &mut Doc, view: usize, key: &'static str, value: Option<String>) -> Result<(), EditError> {
    let ind = view_indent(doc, view)?;
    set_item_key(doc, view, key, value.map(|v| vec![format!("{ind}{key}: {v}")]))
}

fn layout_of(model: &Vues, view: usize) -> Result<&View, EditError> {
    model.views.get(view).ok_or(EditError::NoView(view))
}

fn apply_one(doc: &mut Doc, edit: &VuesEdit) -> Result<(), EditError> {
    use VuesEdit as E;
    let target_child = |doc: &mut Doc, child: &str, gen: Gen| set_top_child(doc, "target", child, gen, TOP_ORDER);
    match edit {
        E::SetRoots { roots } => {
            let roots = roots.clone();
            target_child(doc, "roots", Some(&move |ind: &str| if roots.is_empty() { vec![format!("{ind}roots: []")] } else { gen_list(ind, "roots", &roots) }))
        }
        E::SetTargetKind { kind } => target_child(doc, "kind", Some(&one_line("kind", Some(kind.name().into())))),
        E::SetRecursive { recursive } => target_child(doc, "recursive", Some(&one_line("recursive", Some(recursive.to_string())))),
        E::SetTargetFilters { filters } => match filters {
            Some(f) => {
                let f = f.clone();
                target_child(doc, "filters", Some(&move |ind: &str| gen_filters(ind, &f)))
            }
            None => target_child(doc, "filters", None),
        },
        E::SetTargetLimit { limit } => match limit {
            Some(n) => target_child(doc, "limit", Some(&one_line("limit", Some(n.to_string())))),
            None => target_child(doc, "limit", None),
        },
        E::SetSort { view, sort } => base_edit::apply_one(doc, &BaseEdit::SetSort { view: *view, sort: sort.clone() }),
        E::SetGroup { view, group } => base_edit::apply_one(doc, &BaseEdit::SetGroup { view: *view, group: group.clone() }),
        E::SetViewFilters { view, filters } => base_edit::apply_one(doc, &BaseEdit::SetViewFilters { view: *view, filters: filters.clone() }),
        E::SetLimit { view, limit } => base_edit::apply_one(doc, &BaseEdit::SetLimit { view: *view, limit: *limit }),
        E::RenameView { view, name } => base_edit::apply_one(doc, &BaseEdit::RenameView { view: *view, name: name.clone() }),
        E::AddView { kind, name } => {
            base_edit::apply_one(doc, &BaseEdit::AddView { kind: kind.clone(), name: name.clone() })?;
            if kind != "table" {
                let n = view_items(doc)?.map_or(0, |(_, items)| items.len());
                set_item_key(doc, n.saturating_sub(1), "order", None)?;
            }
            Ok(())
        }
        E::DuplicateView { view, name } => base_edit::apply_one(doc, &BaseEdit::DuplicateView { view: *view, name: name.clone() }),
        E::DeleteView { view } => base_edit::apply_one(doc, &BaseEdit::DeleteView { view: *view }),
        E::MoveView { view, to } => base_edit::apply_one(doc, &BaseEdit::MoveView { view: *view, to: *to }),
        E::SetViewType { view, kind } => base_edit::apply_one(doc, &BaseEdit::SetViewType { view: *view, kind: kind.clone() }),
        E::SetDisplayName { id, name } => base_edit::set_display_name(doc, id, name.as_deref()),
        E::SetFormula { name, expr } => base_edit::apply_one(doc, &BaseEdit::SetFormula { name: name.clone(), expr: expr.clone() }),
        E::RenameFormula { from, to } => {
            if !base_edit::valid_formula_name(to) {
                return Err(EditError::InvalidName(to.clone()));
            }
            base_edit::rename_formula_text(doc, from, to)?;
            // the places that name it, read from the model (the expressions are often between quotes in the YAML)
            let model = Vues::parse(&doc.text()).map_err(EditError::Invalid)?;
            for e in rename_refs(&model, from, to) {
                apply_one(doc, &e)?;
            }
            Ok(())
        }
        E::SetOrder { view, order } => base_edit::apply_one(doc, &BaseEdit::SetOrder { view: *view, order: order.clone() }),
        E::SetColumnSize { view, id, width } => {
            let model = Vues::parse(&doc.text()).map_err(EditError::Invalid)?;
            let pairs = match &layout_of(&model, *view)?.layout {
                Layout::Table(t) => t.column_size.iter().map(|(k, w)| (k.clone(), width_text(*w))).collect(),
                _ => vec![],
            };
            set_map_entry(doc, *view, "columnSize", pairs, id, width.map(width_text))
        }
        E::SetPinned { view, pinned } => set_view_line(doc, *view, "pinned", (*pinned > 0).then(|| pinned.to_string())),
        E::SetSummary { view, id, summary } => {
            let model = Vues::parse(&doc.text()).map_err(EditError::Invalid)?;
            let pairs = match &layout_of(&model, *view)?.layout {
                Layout::Table(t) => t.summaries.iter().map(|(k, s)| (k.clone(), q(s))).collect(),
                _ => vec![],
            };
            set_map_entry(doc, *view, "summaries", pairs, id, summary.as_deref().map(q))
        }
        E::SetCalendarField { view, key, field } => set_view_line(doc, *view, key.key(), field.as_deref().map(q)),
        E::SetCalendarMode { view, mode } => set_view_line(doc, *view, "mode", Some(mode.name().into())),
        E::SetWeekStart { view, sunday } => set_view_line(doc, *view, "weekStart", Some(if *sunday { "sunday" } else { "monday" }.into())),
        E::SetCalendarFields { view, fields } => {
            let ind = view_indent(doc, *view)?;
            set_item_key(doc, *view, "fields", (!fields.is_empty()).then(|| gen_list(&ind, "fields", fields)))
        }
        E::SetColumnSource { view, source } => set_view_line(doc, *view, "column", source.as_ref().map(|s| q(&s.to_text()))),
        E::SetColumns { view, columns } => {
            let ind = view_indent(doc, *view)?;
            set_item_key(doc, *view, "columns", columns.as_ref().map(|c| gen_list(&ind, "columns", c)))
        }
        E::SetShowEmpty { view, show } => set_view_line(doc, *view, "showEmpty", Some(show.to_string())),
        E::SetHideEmptyColumns { view, hide } => set_view_line(doc, *view, "hideEmptyColumns", hide.then(|| "true".to_owned())),
        E::SetCardTitle { view, title } => match title {
            Some(t) => set_view_child(doc, *view, "card", "title", Some(&one_line("title", Some(q(t))))),
            None => set_view_child(doc, *view, "card", "title", None),
        },
        E::SetCardFields { view, fields } => {
            if fields.is_empty() {
                set_view_child(doc, *view, "card", "fields", None)
            } else {
                let fields = fields.clone();
                set_view_child(doc, *view, "card", "fields", Some(&move |ind: &str| gen_list(ind, "fields", &fields)))
            }
        }
        E::SetCardCover { view, cover } => match cover {
            Some(c) => set_view_child(doc, *view, "card", "cover", Some(&one_line("cover", Some(q(c))))),
            None => set_view_child(doc, *view, "card", "cover", None),
        },
        E::SetWipLimit { view, column, limit } => {
            let model = Vues::parse(&doc.text()).map_err(EditError::Invalid)?;
            let pairs = match &layout_of(&model, *view)?.layout {
                Layout::Kanban(k) => k.wip_limit.iter().map(|(l, n)| (l.clone(), n.to_string())).collect(),
                _ => vec![],
            };
            set_map_entry(doc, *view, "wipLimit", pairs, column, limit.map(|n| n.to_string()))
        }
        E::SetGanttScale { view, scale } => set_view_line(doc, *view, "scale", Some(scale.name().into())),
        E::SetQuickFilters { view: None, rules } => {
            let rules = rules.clone();
            if rules.is_empty() {
                target_child(doc, "quickFilters", None)
            } else {
                target_child(doc, "quickFilters", Some(&move |ind: &str| gen_rules(ind, "quickFilters", &rules, &q)))
            }
        }
        E::SetQuickFilters { view: Some(view), rules } => {
            let ind = view_indent(doc, *view)?;
            set_item_key(doc, *view, "quickFilters", (!rules.is_empty()).then(|| gen_rules(&ind, "quickFilters", rules, &q)))
        }
        E::SetColorRules { view, rules } => {
            let ind = view_indent(doc, *view)?;
            set_item_key(doc, *view, "colorRules", (!rules.is_empty()).then(|| gen_rules(&ind, "colorRules", rules, &q)))
        }
    }
}

/// The edits that make every `formula.<from>` of the model name `formula.<to>` (the formula itself is renamed already)
fn rename_refs(m: &Vues, from: &str, to: &str) -> Vec<VuesEdit> {
    let (old, new) = (format!("formula.{from}"), format!("formula.{to}"));
    let fix = |s: &str| base_edit::replace_word(s, &old, &new);
    let fix_id = |s: &str| if s == old { new.clone() } else { s.to_owned() };
    let fix_ids = |v: &[String]| v.iter().map(|s| fix_id(s)).collect::<Vec<_>>();
    let fix_key = |k: &SortKey| SortKey { property: fix_id(&k.property), descending: k.descending };
    let mut out = vec![];
    for (name, expr) in &m.formulas {
        if fix(expr) != *expr {
            out.push(VuesEdit::SetFormula { name: name.clone(), expr: Some(fix(expr)) });
        }
    }
    if let Some(f) = &m.target.filters {
        let g = base_edit::map_filter(f, &fix);
        if g != *f {
            out.push(VuesEdit::SetTargetFilters { filters: Some(g) });
        }
    }
    for (view, v) in m.views.iter().enumerate() {
        if let Some(f) = &v.filters {
            let g = base_edit::map_filter(f, &fix);
            if g != *f {
                out.push(VuesEdit::SetViewFilters { view, filters: Some(g) });
            }
        }
        let sort: Vec<SortKey> = v.sort.iter().map(fix_key).collect();
        if sort != v.sort {
            out.push(VuesEdit::SetSort { view, sort });
        }
        if let Some(g) = &v.group_by {
            if g.property == old {
                out.push(VuesEdit::SetGroup { view, group: Some(fix_key(g)) });
            }
        }
        match &v.layout {
            Layout::Table(t) => {
                if t.order.contains(&old) {
                    out.push(VuesEdit::SetOrder { view, order: fix_ids(&t.order) });
                }
            }
            Layout::Calendar(c) | Layout::Gantt(c) => {
                for (key, value) in [(CalendarKey::Date, &c.date), (CalendarKey::End, &c.end), (CalendarKey::Color, &c.color), (CalendarKey::Title, &Some(c.title.clone()))] {
                    if value.as_deref() == Some(old.as_str()) {
                        out.push(VuesEdit::SetCalendarField { view, key, field: Some(new.clone()) });
                    }
                }
                if c.fields.contains(&old) {
                    out.push(VuesEdit::SetCalendarFields { view, fields: fix_ids(&c.fields) });
                }
            }
            Layout::Kanban(k) => {
                if k.column == Some(ColumnSource::Field(old.clone())) {
                    out.push(VuesEdit::SetColumnSource { view, source: Some(ColumnSource::Field(new.clone())) });
                }
                if k.card.title == old {
                    out.push(VuesEdit::SetCardTitle { view, title: Some(new.clone()) });
                }
                if k.card.fields.contains(&old) {
                    out.push(VuesEdit::SetCardFields { view, fields: fix_ids(&k.card.fields) });
                }
            }
        }
    }
    out
}

/// Applies the edits to the text of a `.vues`, one after the other, and gives the new text. Only the lines of what
/// changes are written again (a map of a view, `columnSize`, `summaries`, `wipLimit`, is written again whole, in
/// block style). An error leaves the text as it was (nothing is returned). A file of a newer version is refused.
pub fn apply(text: &str, edits: &[VuesEdit]) -> Result<String, EditError> {
    if Vues::parse(text).map_err(EditError::Invalid)?.read_only() {
        return Err(EditError::Unsupported("a file of a newer version".into()));
    }
    let mut doc = Doc::parse(text);
    for e in edits {
        apply_one(&mut doc, e)?;
        Vues::parse(&doc.text()).map_err(EditError::Invalid)?;
    }
    Ok(doc.text())
}

// ---- validation

/// What is wrong in a text, where
#[derive(Clone, PartialEq, Debug)]
pub struct VuesError {
    /// from 1
    pub line: usize,
    /// from 1
    pub col: usize,
    pub message: String,
}

fn exprs(f: &Filter, out: &mut Vec<String>) {
    match f {
        Filter::Expr(s) => out.push(s.clone()),
        Filter::And(v) | Filter::Or(v) | Filter::Not(v) => v.iter().for_each(|c| exprs(c, out)),
    }
}

/// Reads a text as a `.vues` and lists its errors: the YAML that does not parse (with the line and column of the
/// parser), a formula or a filter that is not an expression. An empty list is a file that reads; the warnings of
/// the model ([`Vues::warnings`]) are not errors.
pub fn validate(text: &str) -> Vec<VuesError> {
    if let Err(e) = YamlLoader::load_from_str(text) {
        let m = e.marker();
        return vec![VuesError { line: m.line().max(1), col: m.col() + 1, message: e.info().to_owned() }];
    }
    let model = match Vues::parse(text) {
        Ok(v) => v,
        Err(m) => return vec![VuesError { line: 1, col: 1, message: m }],
    };
    let doc = Doc::parse(text);
    let mut errors = vec![];
    let formulas = top(&doc, "formulas");
    for (name, src) in &model.formulas {
        if let Err(m) = base_expr::parse(src) {
            let line = formulas.and_then(|s| find_key(&doc, s.start + 1, s.end, children_col(&doc, &s, 2), name)).map_or(1, |c| c.start + 1);
            errors.push(VuesError { line, col: 1, message: format!("formule {name} : {m}") });
        }
    }
    let mut conditions = vec![];
    model.target.filters.iter().for_each(|f| exprs(f, &mut conditions));
    for v in &model.views {
        v.filters.iter().for_each(|f| exprs(f, &mut conditions));
    }
    for src in conditions {
        if let Err(m) = base_expr::parse(&src) {
            let line = (0..doc.lines.len()).find(|&i| doc.t(i).contains(src.trim())).map_or(1, |i| i + 1);
            errors.push(VuesError { line, col: 1, message: format!("filtre {src} : {m}") });
        }
    }
    errors
}

// ---- tests

#[cfg(test)]
mod tests {
    use super::*;

    const PROJETS: &str = include_str!("../../../assets/vues/projets.vues");
    const FACTURES: &str = include_str!("../../../assets/vues/factures.vues");

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_owned).collect()
    }

    /// (removed, added) lines, as multisets
    fn diff(a: &str, b: &str) -> (Vec<String>, Vec<String>) {
        let (la, mut lb) = (lines(a), lines(b));
        let mut removed = vec![];
        for l in la {
            match lb.iter().position(|x| *x == l) {
                Some(i) => {
                    lb.remove(i);
                }
                None => removed.push(l),
            }
        }
        (removed, lb)
    }

    fn edit(text: &str, e: VuesEdit) -> (String, Vues) {
        let out = apply(text, std::slice::from_ref(&e)).unwrap_or_else(|err| panic!("{e:?}: {err}"));
        let model = Vues::parse(&out).unwrap();
        (out, model)
    }

    fn table(v: &View) -> &TableLayout {
        match &v.layout {
            Layout::Table(t) => t,
            other => panic!("not a table: {other:?}"),
        }
    }

    fn calendar(v: &View) -> &CalendarLayout {
        match &v.layout {
            Layout::Calendar(c) => c,
            other => panic!("not a calendar: {other:?}"),
        }
    }

    fn kanban(v: &View) -> &KanbanLayout {
        match &v.layout {
            Layout::Kanban(k) => k,
            other => panic!("not a kanban: {other:?}"),
        }
    }

    #[test]
    fn the_examples_read_without_warnings_or_errors() {
        for text in [PROJETS, FACTURES] {
            let v = Vues::parse(text).unwrap();
            assert!(v.warnings.is_empty(), "{:?}", v.warnings);
            assert!(validate(text).is_empty(), "{:?}", validate(text));
            assert_eq!(v.views.len(), 3);
        }
        let p = Vues::parse(PROJETS).unwrap();
        assert_eq!(p.version, 1);
        assert_eq!(p.target.roots, ["~/Documents/Clients"]);
        assert_eq!(p.target.kind, TargetKind::All);
        assert!(p.target.recursive);
        let Some(Filter::And(parts)) = &p.target.filters else { panic!("{:?}", p.target.filters) };
        assert_eq!(parts.len(), 3);
        assert!(matches!(&parts[2], Filter::Not(v) if v.len() == 1));
        assert_eq!(p.title_of("meta.Échéance"), "Échéance");
        assert_eq!(p.title_of("meta.Client"), "Client");
        assert_eq!(p.format_of("file.size"), Some("size"));
        let t = table(&p.views[0]);
        assert_eq!(t.order[0], "file.name");
        assert_eq!(t.column_size, [("file.name".to_owned(), 280.0)]);
        assert_eq!(t.pinned, 1);
        assert_eq!(t.summaries, [("file.size".to_owned(), "sum".to_owned())]);
        let c = calendar(&p.views[1]);
        assert_eq!(c.date.as_deref(), Some("meta.Échéance"));
        assert_eq!(c.end.as_deref(), Some("meta.Fin"));
        assert_eq!((c.mode, c.sunday_first), (CalendarMode::Month, false));
        assert_eq!(c.color.as_deref(), Some("meta.Statut"));
        let k = kanban(&p.views[2]);
        assert_eq!(k.column, Some(ColumnSource::Field("meta.Statut".into())));
        assert_eq!(k.columns.as_deref().map(<[String]>::len), Some(4));
        assert_eq!(k.card.fields, ["meta.Client", "meta.Échéance"]);
        assert_eq!(k.wip_limit, [("En cours".to_owned(), 5)]);
        assert!(p.views[2].group_by.is_none(), "the groupBy of the example is a comment");
        let f = Vues::parse(FACTURES).unwrap();
        assert_eq!(f.target.kind, TargetKind::Files);
        assert_eq!(kanban(&f.views[2]).column, Some(ColumnSource::TagChildren("Paiement".into())));
        assert_eq!(kanban(&f.views[2]).card.cover.as_deref(), Some("thumbnail"));
        assert_eq!(calendar(&f.views[1]).mode, CalendarMode::Agenda);
    }

    #[test]
    fn defaults_warnings_and_errors() {
        let v = Vues::parse("").unwrap();
        assert_eq!(v.target, Target::default());
        assert_eq!(v.views.len(), 1);
        assert_eq!(table(&v.views[0]).order, ["file.name"]);
        assert_eq!(v.warnings.len(), 2);
        let v = Vues::parse("version: 1\ntarget: {kind: dossiers}\nviews:\n  - type: calendar\n  - type: kanban\n  - type: frise\n    name: G\n").unwrap();
        assert_eq!(v.warnings.len(), 4, "{:?}", v.warnings);
        assert_eq!(v.views[0].name, "Vue 1");
        assert!(v.views[2].is_foreign() && matches!(v.views[2].layout, Layout::Table(_)));
        assert!(kanban(&v.views[1]).show_empty);
        let v = Vues::parse("version: 2\ntarget: {}\n").unwrap();
        assert!(v.read_only());
        assert!(apply("version: 2\ntarget: {}\n", &[VuesEdit::SetRecursive { recursive: false }]).is_err());
        assert!(Vues::parse("- a\n- b\n").is_err());
        assert!(Vues::parse("a: [\n").is_err());
        let bad = "version: 1\ntarget:\n  filters:\n    and:\n      - 'file.ext == '\nformulas:\n  x: '(1'\n";
        let errs = validate(bad);
        assert_eq!(errs.len(), 2, "{errs:?}");
        assert_eq!(errs[0].line, 7);
        assert_eq!(errs[1].line, 5);
        assert_eq!(validate("a: [\n").len(), 1);
    }

    #[test]
    fn fields_and_column_sources() {
        assert_eq!(field("file.name"), Field::File("name".into()));
        assert_eq!(field("Statut"), Field::Meta("Statut".into()));
        assert_eq!(field("meta.Statut"), Field::Meta("Statut".into()));
        assert_eq!(field("note.Statut"), Field::Meta("Statut".into()));
        assert_eq!(field("meta[\"Date de fin\"]"), Field::Meta("Date de fin".into()));
        assert_eq!(field("meta['x']"), Field::Meta("x".into()));
        assert_eq!(field("pdf.pages"), Field::Pdf("pages".into()));
        assert_eq!(field("formula.retard"), Field::Formula("retard".into()));
        assert_eq!(field("this.file.folder"), Field::This("file.folder".into()));
        assert!(is_editable("meta.Statut") && is_editable("file.tags") && !is_editable("file.name") && !is_editable("pdf.pages") && !is_editable("formula.x"));
        assert_eq!(ColumnSource::parse("tags.children('A/B')"), Some(ColumnSource::TagChildren("A/B".into())));
        assert_eq!(ColumnSource::parse("tags.children(\"\")"), None);
        assert_eq!(ColumnSource::parse(" Statut "), Some(ColumnSource::Field("Statut".into())));
        let s = ColumnSource::TagChildren("Pai\"ement".into());
        assert_eq!(ColumnSource::parse(&s.to_text()), Some(s));
    }

    #[test]
    fn roots_resolve_from_the_file_and_home() {
        let v = Vues::parse("version: 1\ntarget:\n  roots: ['.', 'sub/../x', '~/Docs', '~', '/abs', '.']\n").unwrap();
        let dir = Path::new("/data/vues");
        let home = Path::new("/home/me");
        let r = v.resolve_roots(dir, Some(home));
        assert_eq!(r, [PathBuf::from("/data/vues"), PathBuf::from("/data/vues/x"), PathBuf::from("/home/me/Docs"), PathBuf::from("/home/me"), PathBuf::from("/abs")]);
        assert_eq!(v.resolve_roots(dir, None).len(), 3);
    }

    #[test]
    fn target_edits_touch_only_their_lines() {
        let (o, m) = edit(PROJETS, VuesEdit::SetRecursive { recursive: false });
        assert_eq!(diff(PROJETS, &o), (vec!["  recursive: true".to_owned()], vec!["  recursive: false".to_owned()]));
        assert!(!m.target.recursive);
        let (o, m) = edit(PROJETS, VuesEdit::SetRoots { roots: vec![".".into(), "Archives 2024".into()] });
        let (r, a) = diff(PROJETS, &o);
        assert_eq!(r, ["  roots: [\"~/Documents/Clients\"]"]);
        assert_eq!(a.len(), 3);
        assert_eq!(m.target.roots, [".", "Archives 2024"]);
        let (o, m) = edit(PROJETS, VuesEdit::SetTargetKind { kind: TargetKind::Folders });
        assert_eq!(diff(PROJETS, &o).0, ["  kind: all"]);
        assert_eq!(m.target.kind, TargetKind::Folders);
        let (o, m) = edit(PROJETS, VuesEdit::SetTargetFilters { filters: Some(Filter::Expr("file.ext == \"md\"".into())) });
        assert!(o.starts_with("# Les dossiers") && o.contains("formulas:"));
        assert_eq!(m.target.filters, Some(Filter::Expr("file.ext == \"md\"".into())));
        assert_eq!(m.views, Vues::parse(PROJETS).unwrap().views);
        let (o, m) = edit(&o, VuesEdit::SetTargetLimit { limit: Some(500) });
        assert_eq!(m.target.limit, Some(500));
        let (_, m) = edit(&o, VuesEdit::SetTargetLimit { limit: None });
        assert_eq!(m.target.limit, None);
        // a file without target gets one, before the views
        let (o, m) = edit("version: 1\nviews:\n  - type: table\n    name: T\n", VuesEdit::SetTargetKind { kind: TargetKind::Files });
        assert!(o.find("target:").unwrap() < o.find("views:").unwrap(), "{o}");
        assert_eq!(m.target.kind, TargetKind::Files);
    }

    #[test]
    fn view_edits_keep_comments_and_unknown_keys() {
        let text = format!("{PROJETS}    futureKey: 1\nfuture: 2\n");
        let check = |o: &str| assert!(o.contains("# décommenter pour un couloir par client") && o.contains("futureKey: 1") && o.contains("future: 2") && o.contains("# Les dossiers"), "{o}");
        let (o, m) = edit(&text, VuesEdit::SetCalendarMode { view: 1, mode: CalendarMode::Week });
        check(&o);
        assert_eq!(diff(&text, &o), (vec!["    mode: month".to_owned()], vec!["    mode: week".to_owned()]));
        assert_eq!(calendar(&m.views[1]).mode, CalendarMode::Week);
        let (o, m) = edit(&text, VuesEdit::SetCalendarField { view: 1, key: CalendarKey::End, field: None });
        check(&o);
        assert_eq!(calendar(&m.views[1]).end, None);
        let (o, m) = edit(&text, VuesEdit::SetCalendarField { view: 1, key: CalendarKey::Color, field: Some("meta.Client".into()) });
        check(&o);
        assert_eq!(calendar(&m.views[1]).color.as_deref(), Some("meta.Client"));
        let (o, m) = edit(&text, VuesEdit::SetColumnSource { view: 2, source: Some(ColumnSource::TagChildren("Étape".into())) });
        check(&o);
        assert_eq!(kanban(&m.views[2]).column, Some(ColumnSource::TagChildren("Étape".into())));
        let (o, m) = edit(&text, VuesEdit::SetColumns { view: 2, columns: None });
        check(&o);
        assert_eq!(kanban(&m.views[2]).columns, None);
        let (o, m) = edit(&text, VuesEdit::SetShowEmpty { view: 2, show: false });
        check(&o);
        assert!(!kanban(&m.views[2]).show_empty);
        assert!(!kanban(&m.views[2]).hide_empty_columns, "off by default");
        let (o, m) = edit(&text, VuesEdit::SetHideEmptyColumns { view: 2, hide: true });
        check(&o);
        assert!(kanban(&m.views[2]).hide_empty_columns);
        assert!(o.contains("hideEmptyColumns: true"));
        let (o2, m2) = edit(&o, VuesEdit::SetHideEmptyColumns { view: 2, hide: false });
        check(&o2);
        assert!(!kanban(&m2.views[2]).hide_empty_columns && !o2.contains("hideEmptyColumns"), "off: the key goes away");
        let (o, m) = edit(&text, VuesEdit::SetCardTitle { view: 2, title: Some("file.name".into()) });
        check(&o);
        assert_eq!(diff(&text, &o), (vec!["      title: file.basename".to_owned()], vec!["      title: file.name".to_owned()]));
        assert_eq!(kanban(&m.views[2]).card.title, "file.name");
        let (o, m) = edit(&text, VuesEdit::SetCardCover { view: 2, cover: Some("thumbnail".into()) });
        check(&o);
        assert_eq!(kanban(&m.views[2]).card.cover.as_deref(), Some("thumbnail"));
        assert_eq!(kanban(&m.views[2]).card.fields, ["meta.Client", "meta.Échéance"]);
        let (o, m) = edit(&text, VuesEdit::SetWipLimit { view: 2, column: "Validé".into(), limit: Some(10) });
        check(&o);
        assert_eq!(kanban(&m.views[2]).wip_limit, [("En cours".to_owned(), 5), ("Validé".to_owned(), 10)]);
        let (o, m) = edit(&o, VuesEdit::SetWipLimit { view: 2, column: "En cours".into(), limit: None });
        let (o, m2) = edit(&o, VuesEdit::SetWipLimit { view: 2, column: "Validé".into(), limit: None });
        check(&o);
        assert_eq!(kanban(&m.views[2]).wip_limit.len(), 1);
        assert!(kanban(&m2.views[2]).wip_limit.is_empty() && !o.contains("wipLimit"));
        let (o, m) = edit(&text, VuesEdit::SetColumnSize { view: 0, id: "meta.Statut".into(), width: Some(120.5) });
        check(&o);
        assert_eq!(table(&m.views[0]).column_size, [("file.name".to_owned(), 280.0), ("meta.Statut".to_owned(), 120.5)]);
        let (o, m) = edit(&text, VuesEdit::SetSummary { view: 0, id: "file.size".into(), summary: None });
        check(&o);
        assert!(table(&m.views[0]).summaries.is_empty());
        let (o, m) = edit(&text, VuesEdit::SetPinned { view: 0, pinned: 0 });
        check(&o);
        assert_eq!(table(&m.views[0]).pinned, 0);
        let (o, m) = edit(&text, VuesEdit::SetGroup { view: 2, group: Some(SortKey { property: "meta.Client".into(), descending: false }) });
        check(&o);
        assert!(m.views[2].group_by.is_some());
        let (o, m) = edit(&text, VuesEdit::SetDisplayName { id: "meta.Client".into(), name: Some("Client final".into()) });
        check(&o);
        assert_eq!(m.title_of("meta.Client"), "Client final");
        let (o, m) = edit(&text, VuesEdit::SetFormula { name: "age".into(), expr: Some("today() - file.mtime".into()) });
        check(&o);
        assert_eq!(m.formulas.len(), 2);
    }

    #[test]
    fn a_formula_is_renamed_everywhere() {
        let text = "version: 1\ntarget:\n  filters: 'formula.ret == \"x\"'\nformulas:\n  ret: 'today()'\n  other: 'formula.ret + formula.retard'\nproperties:\n  formula.ret: {displayName: R}\nviews:\n  - type: calendar\n    date: formula.ret\n  - type: table\n    order: [file.name, formula.ret]\n";
        let (o, m) = edit(text, VuesEdit::RenameFormula { from: "ret".into(), to: "echeance".into() });
        assert!(!o.contains("formula.ret ") && !o.contains("formula.ret]") && o.contains("formula.retard"), "{o}");
        assert_eq!(m.formulas.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["echeance", "other"]);
        assert_eq!(m.title_of("formula.echeance"), "R");
        assert_eq!(calendar(&m.views[0]).date.as_deref(), Some("formula.echeance"));
        assert_eq!(table(&m.views[1]).order, ["file.name", "formula.echeance"]);
        assert_eq!(m.target.filters, Some(Filter::Expr("formula.echeance == \"x\"".into())));
        assert!(apply(text, &[VuesEdit::RenameFormula { from: "ret".into(), to: "1x".into() }]).is_err());
    }

    #[test]
    fn card_block_is_made_and_dropped() {
        let text = "version: 1\nviews:\n  - type: kanban\n    name: K\n    column: Statut\n";
        let (o, m) = edit(text, VuesEdit::SetCardFields { view: 0, fields: vec!["meta.A".into()] });
        assert_eq!(kanban(&m.views[0]).card.fields, ["meta.A"]);
        assert!(o.contains("    card:\n      fields:\n        - meta.A\n"), "{o}");
        let (o, m) = edit(&o, VuesEdit::SetCardCover { view: 0, cover: Some("thumbnail".into()) });
        assert_eq!(kanban(&m.views[0]).card.cover.as_deref(), Some("thumbnail"));
        let (o, _) = edit(&o, VuesEdit::SetCardFields { view: 0, fields: vec![] });
        let (o, m) = edit(&o, VuesEdit::SetCardCover { view: 0, cover: None });
        assert!(!o.contains("card"), "{o}");
        assert_eq!(kanban(&m.views[0]).card, Card::default());
        let (o, m) = edit("version: 1\nviews:\n  - type: kanban\n    card: {}\n", VuesEdit::SetCardTitle { view: 0, title: Some("file.name".into()) });
        assert_eq!(kanban(&m.views[0]).card.title, "file.name", "{o}");
    }

    #[test]
    fn views_are_added_duplicated_and_deleted() {
        let (o, m) = edit(PROJETS, VuesEdit::AddView { kind: "calendar".into(), name: "Agenda".into() });
        assert_eq!(m.views.len(), 4);
        assert_eq!(m.views[3].kind, "calendar");
        assert!(calendar(&m.views[3]).date.is_none());
        assert_eq!(m.warnings.len(), 1);
        assert!(o.ends_with("  - type: calendar\n    name: Agenda\n"), "{o}");
        let (_, m) = edit(PROJETS, VuesEdit::AddView { kind: "table".into(), name: "T2".into() });
        assert_eq!(table(&m.views[3]).order, ["file.name"]);
        let (_, m) = edit(PROJETS, VuesEdit::DuplicateView { view: 2, name: "Suivi 2".into() });
        assert_eq!(m.views.len(), 4);
        assert_eq!(m.views[3].layout, m.views[2].layout);
        assert_eq!(m.views[3].name, "Suivi 2");
        // the tabs dragged: the views change places, whole, in the file as in the model
        let names = |m: &Vues| m.views.iter().map(|v| v.name.clone()).collect::<Vec<_>>();
        let before = names(&Vues::parse(PROJETS).unwrap());
        assert!(before.len() >= 3, "{before:?}");
        let (o, m) = edit(PROJETS, VuesEdit::MoveView { view: 0, to: 2 });
        assert_eq!(names(&m), [before[1].clone(), before[2].clone(), before[0].clone()].into_iter().chain(before[3..].iter().cloned()).collect::<Vec<_>>());
        assert!(Vues::parse(&o).unwrap().warnings.is_empty());
        let (_, back) = edit(&o, VuesEdit::MoveView { view: 2, to: 0 });
        assert_eq!(names(&back), before, "moved back");
        let (o, m) = edit(PROJETS, VuesEdit::MoveView { view: before.len() - 1, to: 0 });
        assert_eq!(m.views[0].name, before[before.len() - 1], "{o}");
        assert_eq!(o.lines().count(), PROJETS.lines().count(), "no line is lost or added");
        let (_, m) = edit(PROJETS, VuesEdit::DeleteView { view: 1 });
        assert_eq!(m.views.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Tous", "Suivi"]);
        let (_, m) = edit(PROJETS, VuesEdit::RenameView { view: 0, name: "Tout : actif".into() });
        assert_eq!(m.views[0].name, "Tout : actif");
        let (_, m) = edit(PROJETS, VuesEdit::SetViewType { view: 0, kind: "kanban".into() });
        assert!(matches!(m.views[0].layout, Layout::Kanban(_)));
        assert!(apply(PROJETS, &[VuesEdit::SetPinned { view: 9, pinned: 1 }]).is_err());
    }

    #[test]
    fn crlf_and_bom_are_kept() {
        let text = format!("\u{feff}{}", PROJETS.replace('\n', "\r\n"));
        let (o, m) = edit(&text, VuesEdit::SetShowEmpty { view: 2, show: false });
        assert!(o.starts_with('\u{feff}') && !o.replace("\r\n", "").contains('\n'));
        assert!(!kanban(&m.views[2]).show_empty);
    }
}
