//! Obsidian Bases (`.base` files): the model of the file ([`Base`]), the notes it works on ([`NoteStore`]) and the
//! evaluation of a view over a vault ([`run_view`]). The expressions are in [`crate::base_expr`], the drawing in
//! [`crate::base_view`].
//!
//! A `.base` is YAML: `filters` (a tree of `and` / `or` / `not` whose leaves are expressions) apply to every view,
//! `formulas` give expressions a name (`formula.name`), `properties` give a column its `displayName`, and `views`
//! lists the views (`type`, `name`, `filters`, `order` the columns, `sort`, `groupBy`, `limit`, `summaries`,
//! `columnSize`). A key that is not known is ignored: the file of a plugin (`tasknotesKanban`...) is read as a
//! table. Only a YAML that does not parse, or that is not a mapping, is an error.
//!
//! Nothing here writes a file. The rows are the markdown notes of a [`VaultIndex`]; their properties are read once
//! and kept with the modification time of the file ([`NoteStore`]), so that a second evaluation only reads the
//! notes that changed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{Local, NaiveDateTime};
use yaml_rust2::{Yaml, YamlLoader};

use crate::base_expr::{compare, from_yaml, parse, sort_order, EvalCtx, Expr, Formulas, NoteData, VaultLookup, V};
use crate::embed::{self, VaultIndex};
use crate::frontmatter;

// ---- the file

/// A tree of conditions: the leaves are expressions
#[derive(Clone, PartialEq, Debug)]
pub enum Filter {
    Expr(String),
    And(Vec<Filter>),
    Or(Vec<Filter>),
    /// none of them is true
    Not(Vec<Filter>),
}

/// A sort key or the group of a view
#[derive(Clone, PartialEq, Debug)]
pub struct SortKey {
    pub property: String,
    pub descending: bool,
}

/// What kind of view to draw. A kind that is not known (a plugin's) is drawn as a table
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewKind {
    Table,
    Cards,
    List,
}

/// A view of a base
#[derive(Clone, PartialEq, Debug)]
pub struct View {
    /// the `type` as written (`table`, `cards`, `list`, `tasknotesKanban`...)
    pub kind: String,
    pub name: String,
    pub filters: Option<Filter>,
    /// the columns: the ids of properties (`file.name`, `status`, `note.x`, `formula.x`)
    pub order: Vec<String>,
    pub sort: Vec<SortKey>,
    pub group_by: Option<SortKey>,
    pub limit: Option<usize>,
    /// property id to the name of its summary (read, not drawn)
    pub summaries: Vec<(String, String)>,
    /// property id to a width in points
    pub column_size: Vec<(String, f32)>,
}

impl View {
    /// How the view is drawn; a type that is not `table`, `cards` or `list` is a table
    pub fn drawn_as(&self) -> ViewKind {
        match self.kind.as_str() {
            "cards" => ViewKind::Cards,
            "list" => ViewKind::List,
            _ => ViewKind::Table,
        }
    }

    /// The type is not one of the three that are drawn (the name of the plugin's view is shown)
    pub fn is_foreign(&self) -> bool {
        !matches!(self.kind.as_str(), "table" | "cards" | "list")
    }
}

/// A `.base` file
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Base {
    pub filters: Option<Filter>,
    /// name to expression, in the order of the file
    pub formulas: Vec<(String, String)>,
    /// property id to its `displayName`
    pub display_names: Vec<(String, String)>,
    pub views: Vec<View>,
}

pub(crate) fn get<'a>(h: &'a yaml_rust2::yaml::Hash, key: &str) -> Option<&'a Yaml> {
    h.get(&Yaml::String(key.to_owned()))
}

pub(crate) fn text_of(y: &Yaml) -> Option<String> {
    match y {
        Yaml::String(s) | Yaml::Real(s) => Some(s.clone()),
        Yaml::Integer(i) => Some(i.to_string()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

pub(crate) fn parse_filter(y: &Yaml) -> Option<Filter> {
    match y {
        Yaml::Hash(h) => {
            let mut parts = vec![];
            for (key, wrap) in [("and", 0), ("or", 1), ("not", 2)] {
                if let Some(Yaml::Array(items)) = get(h, key) {
                    let children: Vec<Filter> = items.iter().filter_map(parse_filter).collect();
                    parts.push(match wrap {
                        0 => Filter::And(children),
                        1 => Filter::Or(children),
                        _ => Filter::Not(children),
                    });
                }
            }
            match parts.len() {
                0 => None,
                1 => parts.pop(),
                _ => Some(Filter::And(parts)),
            }
        }
        other => text_of(other).filter(|s| !s.trim().is_empty()).map(Filter::Expr),
    }
}

pub(crate) fn parse_sort(y: &Yaml) -> Option<SortKey> {
    let Yaml::Hash(h) = y else { return None };
    let property = text_of(get(h, "property")?)?;
    let descending = get(h, "direction").and_then(text_of).is_some_and(|d| d.eq_ignore_ascii_case("desc"));
    Some(SortKey { property, descending })
}

pub(crate) fn string_pairs(y: Option<&Yaml>) -> Vec<(String, String)> {
    match y {
        Some(Yaml::Hash(h)) => h.iter().filter_map(|(k, v)| Some((text_of(k)?, text_of(v)?))).collect(),
        _ => vec![],
    }
}

fn parse_view(y: &Yaml) -> Option<View> {
    let Yaml::Hash(h) = y else { return None };
    let kind = get(h, "type").and_then(text_of).unwrap_or_else(|| "table".to_owned());
    let name = get(h, "name").and_then(text_of).unwrap_or_default();
    let order = match get(h, "order") {
        Some(Yaml::Array(items)) => items.iter().filter_map(text_of).collect(),
        _ => vec![],
    };
    let sort = match get(h, "sort") {
        Some(Yaml::Array(items)) => items.iter().filter_map(parse_sort).collect(),
        _ => vec![],
    };
    let limit = match get(h, "limit") {
        Some(Yaml::Integer(n)) if *n >= 0 => Some(*n as usize),
        _ => None,
    };
    let column_size = match get(h, "columnSize") {
        Some(Yaml::Hash(m)) => m
            .iter()
            .filter_map(|(k, v)| {
                let w = match v {
                    Yaml::Integer(i) => *i as f32,
                    Yaml::Real(s) => s.parse().ok()?,
                    _ => return None,
                };
                Some((text_of(k)?, w))
            })
            .collect(),
        _ => vec![],
    };
    Some(View {
        kind,
        name,
        filters: get(h, "filters").and_then(parse_filter),
        order,
        sort,
        group_by: get(h, "groupBy").and_then(parse_sort),
        limit,
        summaries: string_pairs(get(h, "summaries")),
        column_size,
    })
}

impl Base {
    /// Reads the text of a `.base`. Unknown keys are ignored; only a YAML that does not parse (the message tells where)
    /// or that is not a mapping is an error. A base without views has one table.
    pub fn parse(text: &str) -> Result<Base, String> {
        let docs = YamlLoader::load_from_str(text).map_err(|e| format!("the base is not valid YAML: {e}"))?;
        let mut base = Base::default();
        match docs.first() {
            None | Some(Yaml::Null) => {}
            Some(Yaml::Hash(h)) => {
                base.filters = get(h, "filters").and_then(parse_filter);
                base.formulas = string_pairs(get(h, "formulas"));
                if let Some(Yaml::Hash(props)) = get(h, "properties") {
                    for (k, v) in props {
                        if let (Some(id), Yaml::Hash(p)) = (text_of(k), v) {
                            if let Some(name) = get(p, "displayName").and_then(text_of) {
                                base.display_names.push((id, name));
                            }
                        }
                    }
                }
                if let Some(Yaml::Array(views)) = get(h, "views") {
                    base.views = views.iter().filter_map(parse_view).collect();
                }
            }
            Some(_) => return Err("the base is not a YAML mapping".to_owned()),
        }
        if base.views.is_empty() {
            base.views.push(View { kind: "table".into(), name: "Table".into(), filters: None, order: vec![], sort: vec![], group_by: None, limit: None, summaries: vec![], column_size: vec![] });
        }
        Ok(base)
    }

    /// The title of a column: its `displayName`, else the id without `note.`, `file.` or `formula.`
    pub fn title_of(&self, id: &str) -> String {
        if let Some((_, n)) = self.display_names.iter().find(|(k, _)| k == id) {
            return n.clone();
        }
        for prefix in ["note.", "file.", "formula."] {
            if let Some(rest) = id.strip_prefix(prefix) {
                return rest.to_owned();
            }
        }
        id.to_owned()
    }
}

// ---- the notes

fn system_time_to_naive(t: std::time::SystemTime) -> NaiveDateTime {
    chrono::DateTime::<Local>::from(t).naive_local()
}

/// The tags written in the text of a note (`#tag`, `#a/b`), outside the code
pub fn body_tags(body: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut fence: Option<String> = None;
    for line in body.lines() {
        let t = line.trim_start();
        if let Some(f) = &fence {
            if t.starts_with(f.as_str()) {
                fence = None;
            }
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = Some(t[..3].to_owned());
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut in_code = false;
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '`' {
                in_code = !in_code;
            } else if c == '#' && !in_code && (i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '(') {
                let mut j = i + 1;
                while j < chars.len() && (chars[j].is_alphanumeric() || matches!(chars[j], '_' | '-' | '/')) {
                    j += 1;
                }
                let tag: String = chars[i + 1..j].iter().collect();
                if !tag.is_empty() && tag.chars().any(|c| !c.is_ascii_digit()) {
                    let full = format!("#{tag}");
                    if !out.contains(&full) {
                        out.push(full);
                    }
                }
                i = j;
                continue;
            }
            i += 1;
        }
    }
    out
}

fn tags_of_property(v: &V) -> Vec<String> {
    let items: Vec<String> = match v {
        V::List(l) => l.iter().map(|v| v.show()).collect(),
        V::Str(s) => s.split([',', ' ']).map(str::to_owned).collect(),
        _ => vec![],
    };
    items.into_iter().map(|t| t.trim().trim_start_matches('#').to_owned()).filter(|t| !t.is_empty()).map(|t| format!("#{t}")).collect()
}

/// Reads a file as a note: its properties, tags and links for a markdown file, only its metadata for another
pub fn load_note(path: &Path, root: Option<&Path>, meta: &std::fs::Metadata) -> NoteData {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let basename = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let rel_path = root.and_then(|r| path.strip_prefix(r).ok()).unwrap_or(path);
    let rel = rel_path.to_string_lossy().replace('\\', "/");
    let folder = rel.rsplit_once('/').map(|(f, _)| f.to_owned()).unwrap_or_default();
    let mtime_raw = meta.modified().ok();
    let mtime = mtime_raw.map(system_time_to_naive).unwrap_or_default();
    let ctime = meta.created().ok().map(system_time_to_naive).unwrap_or(mtime);
    let mut note = NoteData { path: path.to_owned(), rel, name, basename, ext: ext.clone(), folder, size: meta.len(), ctime, mtime, mtime_raw, props: vec![], raw: vec![], tags: vec![], links: vec![], extra: vec![] };
    if ext == "md" {
        if let Some(text) = embed::read_text(path) {
            read_properties(&mut note, &text);
        }
    }
    note
}

/// Fills the properties, tags and links of `note` from the text of the file
pub fn read_properties(note: &mut NoteData, text: &str) {
    let split = frontmatter::split(text);
    if let Some(front) = split.front {
        match YamlLoader::load_from_str(front) {
            Ok(docs) => {
                if let Some(Yaml::Hash(h)) = docs.first() {
                    for (k, v) in h {
                        let key = match k {
                            Yaml::String(s) | Yaml::Real(s) => s.clone(),
                            Yaml::Integer(i) => i.to_string(),
                            Yaml::Boolean(b) => b.to_string(),
                            _ => continue,
                        };
                        if note.props.iter().all(|(k, _)| *k != key) {
                            note.props.push((key, from_yaml(v)));
                        }
                    }
                }
            }
            Err(_) => {
                // a YAML that does not parse as a whole: the keys that can be read one by one, as texts
                for e in frontmatter::read(text).entries.into_iter().filter(|e| !e.duplicate) {
                    note.props.push((e.key.clone(), V::Str(e.value.to_text())));
                }
            }
        }
        note.raw = frontmatter::read(text).entries.into_iter().filter(|e| !e.duplicate).map(|e| (e.key, e.value)).collect();
    }
    let mut tags = note.prop("tags").map(tags_of_property).unwrap_or_default();
    for t in body_tags(split.body) {
        if !tags.contains(&t) {
            tags.push(t);
        }
    }
    note.tags = tags;
    note.links = embed::links(split.body).into_iter().map(|l| l.target.name).filter(|n| !n.is_empty()).collect();
}

/// The notes read from the disk, kept with the modification time and the size of their file: a note is read again
/// only when one of them changed. Share it between evaluations.
#[derive(Default)]
pub struct NoteStore {
    notes: HashMap<PathBuf, Arc<NoteData>>,
    root: Option<PathBuf>,
}

impl NoteStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// The note of a file, read if it is new or changed; None when the file cannot be read
    pub fn get(&mut self, path: &Path) -> Option<Arc<NoteData>> {
        let meta = std::fs::metadata(path).ok()?;
        let mtime = meta.modified().ok();
        if let Some(n) = self.notes.get(path) {
            if n.mtime_raw == mtime && n.size == meta.len() {
                return Some(n.clone());
            }
        }
        let n = Arc::new(load_note(path, self.root.as_deref(), &meta));
        self.notes.insert(path.to_owned(), n.clone());
        Some(n)
    }

    /// Reads again what changed in the markdown notes of `files`, forgets the other files, and gives a number that is
    /// the same as long as no note changed
    pub fn sync(&mut self, root: Option<&Path>, files: &[PathBuf]) -> u64 {
        if self.root.as_deref() != root {
            self.root = root.map(Path::to_owned);
            self.notes.clear();
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let keep: HashSet<&PathBuf> = files.iter().collect();
        self.notes.retain(|p, _| keep.contains(p));
        for f in files.iter().filter(|f| is_note(f)) {
            f.hash(&mut h);
            match self.get(f) {
                Some(n) => (n.mtime_raw, n.size).hash(&mut h),
                None => 0u8.hash(&mut h),
            }
        }
        h.finish()
    }

    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }
}

fn is_note(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))
}

struct Lookup<'a> {
    index: &'a VaultIndex,
    store: RefCell<&'a mut NoteStore>,
}

impl VaultLookup for Lookup<'_> {
    fn lookup(&self, name: &str, from: &Path) -> Option<Arc<NoteData>> {
        let path = self.index.resolve(name, Some(from))?.to_owned();
        self.store.borrow_mut().get(&path)
    }
}

// ---- evaluation of a view

enum CFilter {
    Expr(String, Result<Expr, String>),
    And(Vec<CFilter>),
    Or(Vec<CFilter>),
    Not(Vec<CFilter>),
}

fn compile(f: &Filter) -> CFilter {
    match f {
        Filter::Expr(s) => CFilter::Expr(s.clone(), parse(s)),
        Filter::And(v) => CFilter::And(v.iter().map(compile).collect()),
        Filter::Or(v) => CFilter::Or(v.iter().map(compile).collect()),
        Filter::Not(v) => CFilter::Not(v.iter().map(compile).collect()),
    }
}

fn passes(f: &CFilter, ctx: &EvalCtx) -> Result<bool, String> {
    match f {
        CFilter::Expr(src, parsed) => {
            let e = parsed.as_ref().map_err(|e| format!("filter {src}: {e}"))?;
            let v = ctx.eval(e).map_err(|e| format!("filter {src}: {e}"))?;
            Ok(truthy(&v))
        }
        CFilter::And(v) => {
            for c in v {
                if !passes(c, ctx)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        CFilter::Or(v) => {
            let mut error = None;
            for c in v {
                match passes(c, ctx) {
                    Ok(true) => return Ok(true),
                    Ok(false) => {}
                    Err(e) => error = Some(e),
                }
            }
            match error {
                Some(e) => Err(e),
                None => Ok(v.is_empty()),
            }
        }
        CFilter::Not(v) => {
            for c in v {
                if passes(c, ctx)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
}

fn truthy(v: &V) -> bool {
    match v {
        V::Null => false,
        V::Bool(b) => *b,
        V::Num(n) => *n != 0.0 && !n.is_nan(),
        V::Str(s) => !s.is_empty(),
        V::List(l) => !l.is_empty(),
        _ => true,
    }
}

/// A column of a result
#[derive(Clone, PartialEq, Debug)]
pub struct ResultColumn {
    pub id: String,
    pub title: String,
    /// the cells are properties of the notes, not `file.*` or formulas
    pub editable: bool,
    /// the cell is the name of the note: a click opens it
    pub link: bool,
    /// every cell is a number
    pub numeric: bool,
    pub width: Option<f32>,
    /// the type of the property for the editor of its cells (`types.json`, else the type of the first value)
    pub ptype: frontmatter::PropType,
}

/// A cell: the text, and when it can be edited the value of the property it starts from
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ResultCell {
    pub text: String,
    pub error: bool,
    /// `Some`: the cell is a property of a markdown note that can be edited, this is its value in the file (what an
    /// untouched cell gives back)
    pub edit: Option<frontmatter::Value>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct ResultRow {
    pub path: PathBuf,
    /// the note without its extension
    pub name: String,
    pub cells: Vec<ResultCell>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct ResultGroup {
    /// the group value as text; None for a view without `groupBy`
    pub label: Option<String>,
    pub rows: Vec<ResultRow>,
}

/// What a view gives
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ViewResult {
    pub columns: Vec<ResultColumn>,
    pub groups: Vec<ResultGroup>,
    /// the rows kept by the filters, before `limit`
    pub total: usize,
    /// what went wrong, each message once (the filter or the cell that failed first)
    pub errors: Vec<String>,
    /// how many notes were left out because a filter failed on them
    pub excluded_by_error: usize,
    /// the notes read
    pub notes: usize,
    /// the properties a column can show: `file.*`, the properties of the notes (the most used first) and `formula.*`
    pub available: Vec<String>,
}

impl ViewResult {
    pub fn row_count(&self) -> usize {
        self.groups.iter().map(|g| g.rows.len()).sum()
    }
}

fn is_link_column(id: &str) -> bool {
    matches!(id, "file.name" | "file.basename" | "file.path" | "file")
}

fn note_error(errors: &mut Vec<String>, message: String) {
    if errors.len() < 12 && !errors.contains(&message) {
        errors.push(message);
    }
}

/// The text of a cell of a view
fn show_cell(id: &str, v: &V, note: &NoteData) -> String {
    match id {
        "file.name" | "file" if note.ext == "md" => note.basename.clone(),
        _ => v.show(),
    }
}

/// Evaluates the view `view` of `base` over the markdown notes of `index`: the filters of the base and of the view,
/// the sort, the groups, the `limit`, and the cells of the columns. `this` is the file the formulas see as `this` (the
/// base file, or the note that embeds it). A formula that fails shows its message in its cell, a filter that fails
/// leaves the note out and tells it once in `errors`.
pub fn run_view(base: &Base, view: usize, this: &Path, index: &VaultIndex, store: &mut NoteStore, now: NaiveDateTime) -> ViewResult {
    let mut result = ViewResult::default();
    let Some(view) = base.views.get(view) else { return result };
    let formulas: Formulas = base.formulas.iter().map(|(k, v)| (k.clone(), parse(v))).collect();
    let filters: Vec<CFilter> = base.filters.iter().chain(view.filters.iter()).map(compile).collect();
    let this_note = store.get(this).unwrap_or_else(|| Arc::new(NoteData::synthetic(&this.to_string_lossy(), vec![])));
    let files: Vec<PathBuf> = index.files().iter().filter(|f| is_note(f)).cloned().collect();
    let lookup = Lookup { index, store: RefCell::new(store) };
    result.notes = files.len();

    // phase one: the notes that pass the filters, with what they are sorted and grouped by
    struct Kept {
        note: Arc<NoteData>,
        sort: Vec<V>,
        group: V,
    }
    let mut kept: Vec<Kept> = vec![];
    let mut key_counts: HashMap<String, usize> = HashMap::new();
    for file in &files {
        let Some(note) = lookup.store.borrow_mut().get(file) else { continue };
        for (k, _) in &note.props {
            *key_counts.entry(k.clone()).or_default() += 1;
        }
        let ctx = EvalCtx::new(note.clone(), this_note.clone(), &lookup, now, &formulas);
        let mut ok = true;
        for f in &filters {
            match passes(f, &ctx) {
                Ok(true) => {}
                Ok(false) => {
                    ok = false;
                    break;
                }
                Err(e) => {
                    note_error(&mut result.errors, e);
                    result.excluded_by_error += 1;
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        let mut value_of = |key: &str| match ctx.property(key) {
            Ok(v) => v,
            Err(e) => {
                note_error(&mut result.errors, format!("{key}: {e}"));
                V::Null
            }
        };
        let sort = view.sort.iter().map(|s| value_of(&s.property)).collect();
        let group = view.group_by.as_ref().map(|g| value_of(&g.property)).unwrap_or(V::Null);
        kept.push(Kept { note, sort, group });
    }
    result.total = kept.len();

    // sort (stable: the notes keep the order of the index among equals)
    if !view.sort.is_empty() {
        kept.sort_by(|a, b| {
            for (i, key) in view.sort.iter().enumerate() {
                let o = sort_order(&a.sort[i], &b.sort[i]);
                let o = if key.descending { o.reverse() } else { o };
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            std::cmp::Ordering::Equal
        });
    }
    if let Some(limit) = view.limit {
        kept.truncate(limit);
    }

    // the columns
    let ids: Vec<String> = if view.order.is_empty() { vec!["file.name".to_owned()] } else { view.order.clone() };
    result.columns = ids
        .iter()
        .map(|id| ResultColumn {
            id: id.clone(),
            title: base.title_of(id),
            editable: !id.starts_with("file.") && !id.starts_with("formula.") && id != "file",
            link: is_link_column(id),
            numeric: true,
            width: view.column_size.iter().find(|(k, _)| k == id).map(|(_, w)| *w),
            ptype: frontmatter::PropType::Text,
        })
        .collect();
    let mut all_numeric = vec![true; ids.len()];
    let mut any_value = vec![false; ids.len()];

    // phase two: the cells of the notes that are kept
    let mut rows: Vec<(V, ResultRow)> = vec![];
    for k in kept {
        let ctx = EvalCtx::new(k.note.clone(), this_note.clone(), &lookup, now, &formulas);
        let mut cells = Vec::with_capacity(ids.len());
        for (c, id) in ids.iter().enumerate() {
            let col = &result.columns[c];
            let value = ctx.property(id);
            let mut cell = match &value {
                Ok(v) => {
                    if !v.is_null() {
                        any_value[c] = true;
                        if !matches!(v, V::Num(_)) {
                            all_numeric[c] = false;
                        }
                    }
                    ResultCell { text: show_cell(id, v, &k.note), error: false, edit: None }
                }
                Err(e) => {
                    note_error(&mut result.errors, format!("{id}: {e}"));
                    all_numeric[c] = false;
                    ResultCell { text: format!("#ERROR {e}"), error: true, edit: None }
                }
            };
            if col.editable && k.note.ext == "md" && !cell.error {
                let key = id.strip_prefix("note.").unwrap_or(id);
                match k.note.raw_value(key) {
                    Some(raw) => {
                        if editable_value(raw) {
                            cell.text = raw.to_text();
                            cell.edit = Some(raw.clone());
                        }
                    }
                    None if k.note.prop(key).is_none() => cell.edit = Some(frontmatter::Value::Empty),
                    None => {}
                }
            }
            cells.push(cell);
        }
        rows.push((k.group, ResultRow { path: k.note.path.clone(), name: k.note.basename.clone(), cells }));
    }
    let types = index.root().map(frontmatter::read_types).unwrap_or_default();
    for (c, col) in result.columns.iter_mut().enumerate() {
        col.numeric = all_numeric[c] && any_value[c];
        if col.editable {
            let key = col.id.strip_prefix("note.").unwrap_or(&col.id);
            let first = rows.iter().filter_map(|(_, r)| r.cells[c].edit.as_ref()).find(|v| !matches!(v, frontmatter::Value::Empty));
            col.ptype = frontmatter::type_of(&types, key, first.unwrap_or(&frontmatter::Value::Empty));
        }
    }
    let mut keys: Vec<(String, usize)> = key_counts.into_iter().collect();
    keys.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    result.available = ["file.name", "file.basename", "file.path", "file.folder", "file.ext", "file.size", "file.ctime", "file.mtime", "file.tags", "file.links"].iter().map(|s| s.to_string()).collect();
    result.available.extend(keys.into_iter().take(300).map(|(k, _)| k));
    result.available.extend(base.formulas.iter().map(|(k, _)| format!("formula.{k}")));

    // the groups
    match &view.group_by {
        None => result.groups.push(ResultGroup { label: None, rows: rows.into_iter().map(|(_, r)| r).collect() }),
        Some(g) => {
            let mut groups: Vec<(V, ResultGroup)> = vec![];
            for (value, row) in rows {
                match groups.iter_mut().find(|(v, _)| group_eq(v, &value)) {
                    Some((_, group)) => group.rows.push(row),
                    None => groups.push((value.clone(), ResultGroup { label: Some(value.show()), rows: vec![row] })),
                }
            }
            groups.sort_by(|a, b| {
                let o = sort_order(&a.0, &b.0);
                if g.descending { o.reverse() } else { o }
            });
            result.groups = groups.into_iter().map(|(_, g)| g).collect();
        }
    }
    result
}

fn group_eq(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Null, V::Null) => true,
        _ => compare(a, b) == Some(std::cmp::Ordering::Equal) || (a.show() == b.show() && std::mem::discriminant(a) == std::mem::discriminant(b)),
    }
}

/// A value of the front matter that the cell can edit: not a map or a list of maps, and a list whose items have no
/// comma (the cell is the items joined with `, `, and a comma would cut an item in two)
pub fn editable_value(v: &frontmatter::Value) -> bool {
    match v {
        frontmatter::Value::Other(_) => false,
        frontmatter::Value::List(items) => items.iter().all(|i| !i.contains(',')),
        _ => true,
    }
}

/// What the person typed in a cell, as the value to write in the property. `current` is the value the cell started from
/// (`ResultCell::edit`), `text` the text of the editor, `ty` the type of the property (`types.json`, else the type
/// of the value). Returns:
///
/// - `Ok(None)` when nothing changes: the text is the one the cell showed (so an editor that is left without a
///   change, or the shape of a list, never writes anything), or the cell was empty and stays empty;
/// - `Ok(Some(value))` to write;
/// - `Err(reason)` when the text is not a value of the type (letters in a number): nothing is written.
pub fn value_from_edit(current: &frontmatter::Value, text: &str, ty: frontmatter::PropType) -> Result<Option<frontmatter::Value>, String> {
    if text == current.to_text() {
        return Ok(None);
    }
    if text.trim().is_empty() {
        return Ok(match current {
            frontmatter::Value::Empty => None,
            _ => Some(frontmatter::Value::Empty),
        });
    }
    if !editable_value(current) {
        return Err("this value cannot be edited here".to_owned());
    }
    let new = frontmatter::convert(&frontmatter::Value::Text(text.to_owned()), ty);
    if new == frontmatter::Value::Empty {
        return Err(format!("{text:?} is not a valid {}", ty.name()));
    }
    if new == *current {
        return Ok(None);
    }
    Ok(Some(new))
}

/// What a new note made from a view starts with: the folder and the properties that the filters imply
#[derive(Clone, PartialEq, Debug, Default)]
pub struct NewNoteDefaults {
    /// from `file.inFolder("x")`
    pub folder: Option<String>,
    pub properties: Vec<(String, frontmatter::Value)>,
}

fn conditions<'a>(f: &'a Filter, out: &mut Vec<&'a str>) {
    match f {
        Filter::Expr(s) => out.push(s),
        // only what must all be true says something about a new note
        Filter::And(v) => v.iter().for_each(|c| conditions(c, out)),
        Filter::Or(_) | Filter::Not(_) => {}
    }
}

fn literal_value(v: &V) -> Option<frontmatter::Value> {
    Some(match v {
        V::Str(s) if frontmatter::is_datetime(s) => frontmatter::Value::DateTime(s.clone()),
        V::Str(s) if frontmatter::is_date(s) => frontmatter::Value::Date(s.clone()),
        V::Str(s) => frontmatter::Value::Text(s.clone()),
        V::Num(n) => frontmatter::Value::Number(*n),
        V::Bool(b) => frontmatter::Value::Bool(*b),
        _ => return None,
    })
}

/// The properties and the folder implied by the filters of the base and of the view, when that is trivial:
/// `file.hasTag("x")` gives `tags: [x]`, `file.inFolder("f")` the folder, `status == "todo"` (or `note.status == ...`)
/// gives `status: todo`. A filter that is anything else, or inside an `or` or a `not`, gives nothing.
pub fn new_note_defaults(base: &Base, view: usize) -> NewNoteDefaults {
    let mut out = NewNoteDefaults::default();
    let mut srcs: Vec<&str> = vec![];
    base.filters.iter().for_each(|f| conditions(f, &mut srcs));
    base.views.get(view).and_then(|v| v.filters.as_ref()).into_iter().for_each(|f| conditions(f, &mut srcs));
    for src in srcs {
        let Ok(expr) = parse(src) else { continue };
        match &expr {
            Expr::Method(obj, name, args) if matches!(&**obj, Expr::Ident(n) if n == "file") => {
                let first = args.iter().find_map(|a| match a {
                    Expr::Lit(V::Str(s)) => Some(s.clone()),
                    _ => None,
                });
                match (name.as_str(), first) {
                    ("hasTag", Some(tag)) => {
                        let tag = tag.trim_start_matches('#').to_owned();
                        match out.properties.iter_mut().find(|(k, _)| k == "tags") {
                            Some((_, frontmatter::Value::List(l))) => {
                                if !l.contains(&tag) {
                                    l.push(tag);
                                }
                            }
                            _ => out.properties.push(("tags".into(), frontmatter::Value::List(vec![tag]))),
                        }
                    }
                    ("inFolder", Some(f)) => out.folder = Some(f.trim_matches('/').to_owned()),
                    _ => {}
                }
            }
            Expr::Binary("==", a, b) => {
                let (prop, lit) = match (&**a, &**b) {
                    (p, Expr::Lit(l)) => (p, l),
                    (Expr::Lit(l), p) => (p, l),
                    _ => continue,
                };
                let name = match prop {
                    Expr::Ident(n) if !matches!(n.as_str(), "file" | "note" | "this" | "formula" | "value" | "index" | "acc") => n.clone(),
                    Expr::Member(o, n) if matches!(&**o, Expr::Ident(x) if x == "note") => n.clone(),
                    _ => continue,
                };
                if let Some(v) = literal_value(lit) {
                    if !out.properties.iter().any(|(k, _)| *k == name) {
                        out.properties.push((name, v));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The value of an expression on the first notes of a view, to show while a formula is typed: the message of the syntax
/// error, else for each of the `notes` (at most `limit`) its name and its value or the message of the failure. The
/// formulas of the base are available as they are. Nothing is written.
#[allow(clippy::too_many_arguments)]
pub fn preview_formula(base: &Base, expr: &str, notes: &[PathBuf], limit: usize, this: &Path, index: &VaultIndex, store: &mut NoteStore, now: NaiveDateTime) -> Result<Vec<(String, Result<String, String>)>, String> {
    let parsed = parse(expr)?;
    let formulas: Formulas = base.formulas.iter().map(|(k, v)| (k.clone(), parse(v))).collect();
    let this_note = store.get(this).unwrap_or_else(|| Arc::new(NoteData::synthetic(&this.to_string_lossy(), vec![])));
    let lookup = Lookup { index, store: RefCell::new(store) };
    let mut out = vec![];
    for path in notes.iter().take(limit) {
        let Some(note) = lookup.store.borrow_mut().get(path) else { continue };
        let ctx = EvalCtx::new(note.clone(), this_note.clone(), &lookup, now, &formulas);
        out.push((note.basename.clone(), ctx.eval(&parsed).map(|v| v.show())));
    }
    Ok(out)
}

// ---- tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pyegui-base-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join(".obsidian")).unwrap();
        d
    }

    fn write(root: &Path, rel: &str, text: &str) -> PathBuf {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        p
    }

    fn now() -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 5, 10).unwrap().and_hms_opt(12, 0, 0).unwrap()
    }


    #[test]
    fn a_new_note_starts_with_what_the_filters_imply() {
        let b = Base::parse("filters:\n  and:\n    - file.hasTag(\"task\")\n    - file.inFolder(\"Tasks/\")\n    - or:\n        - status == \"x\"\nviews:\n  - type: table\n    name: T\n    filters:\n      and:\n        - status == \"todo\"\n        - note.n == 3\n        - done == false\n        - file.hasTag(\"#b\")\n        - date(due) < today()\n").unwrap();
        let d = new_note_defaults(&b, 0);
        assert_eq!(d.folder.as_deref(), Some("Tasks"));
        assert_eq!(
            d.properties,
            vec![
                ("tags".to_owned(), frontmatter::Value::List(vec!["task".into(), "b".into()])),
                ("status".to_owned(), frontmatter::Value::Text("todo".into())),
                ("n".to_owned(), frontmatter::Value::Number(3.0)),
                ("done".to_owned(), frontmatter::Value::Bool(false)),
            ]
        );
        assert_eq!(new_note_defaults(&Base::parse("").unwrap(), 0), NewNoteDefaults::default());
    }

    #[test]
    fn a_formula_is_previewed_on_the_first_notes() {
        let (root, index) = vault("preview");
        let mut store = NoteStore::new();
        store.sync(Some(&root), index.files());
        let b = Base::parse("formulas:\n  d: n * 2\n").unwrap();
        let notes = vec![root.join("a.md"), root.join("b.md"), root.join("sub/c.md")];
        let r = preview_formula(&b, "formula.d + 1", &notes, 2, &root.join("t.base"), &index, &mut store, now()).unwrap();
        assert_eq!(r, vec![("a".to_owned(), Ok("7".to_owned())), ("b".to_owned(), Ok("21".to_owned()))]);
        let r = preview_formula(&b, "n.nope()", &notes, 1, &root.join("t.base"), &index, &mut store, now()).unwrap();
        assert!(r[0].1.is_err());
        assert!(preview_formula(&b, "1 +", &notes, 1, &root.join("t.base"), &index, &mut store, now()).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn parses_filters_formulas_properties_and_views() {
        let b = Base::parse(
            "filters:\n  and:\n    - file.hasTag(\"task\")\n    - or:\n        - status == \"a\"\n        - not:\n            - status == \"b\"\nformulas:\n  x: n * 2\nproperties:\n  note.status:\n    displayName: Statut\n  formula.x:\n    displayName: Double\nviews:\n  - type: table\n    name: T\n    order: [file.name, status, formula.x]\n    sort:\n      - property: n\n        direction: DESC\n    groupBy:\n      property: status\n      direction: ASC\n    limit: 5\n    summaries:\n      n: Sum\n    columnSize:\n      file.name: 220\n    unknownKey: [1, 2]\n  - type: tasknotesKanban\n    name: K\nfuture: yes\n",
        )
        .unwrap();
        assert_eq!(b.formulas, vec![("x".to_owned(), "n * 2".to_owned())]);
        assert_eq!(b.views.len(), 2);
        let v = &b.views[0];
        assert_eq!(v.order, ["file.name", "status", "formula.x"]);
        assert_eq!(v.sort, vec![SortKey { property: "n".into(), descending: true }]);
        assert_eq!(v.group_by, Some(SortKey { property: "status".into(), descending: false }));
        assert_eq!(v.limit, Some(5));
        assert_eq!(v.summaries, vec![("n".to_owned(), "Sum".to_owned())]);
        assert_eq!(v.column_size, vec![("file.name".to_owned(), 220.0)]);
        assert!(!v.is_foreign());
        assert!(b.views[1].is_foreign());
        assert_eq!(b.views[1].drawn_as(), ViewKind::Table);
        assert_eq!(b.title_of("note.status"), "Statut");
        assert_eq!(b.title_of("formula.x"), "Double");
        assert_eq!(b.title_of("file.name"), "name");
        let Some(Filter::And(parts)) = &b.filters else { panic!("{:?}", b.filters) };
        assert_eq!(parts.len(), 2);
        assert!(matches!(&parts[1], Filter::Or(o) if matches!(o[1], Filter::Not(_))));
    }

    #[test]
    fn a_bad_base_is_an_error_and_an_empty_one_has_a_table() {
        assert!(Base::parse("views: [").is_err());
        assert!(Base::parse("- a\n- b\n").is_err());
        let b = Base::parse("").unwrap();
        assert_eq!(b.views.len(), 1);
        assert_eq!(b.views[0].kind, "table");
        // unknown keys and odd shapes are ignored, never an error
        let b = Base::parse("views: 3\nfilters: 4\nformulas: [1]\nproperties: x\n").unwrap();
        assert_eq!(b.views.len(), 1);
    }

    fn vault(name: &str) -> (PathBuf, VaultIndex) {
        let root = temp(name);
        write(&root, "a.md", "---\nstatus: open\nn: 3\ndue: 2026-05-09\ntags: [task, x]\n---\nbody #inline [[b]]\n");
        write(&root, "b.md", "---\nstatus: done\nn: 10\ntags:\n  - task\n---\n");
        write(&root, "sub/c.md", "---\nstatus: open\nn: 7\n---\n#task here\n");
        write(&root, "d.md", "no properties\n");
        write(&root, "e.png", "x");
        let index = VaultIndex::scan(&root);
        (root, index)
    }

    #[test]
    fn evaluates_filters_formulas_sort_group_and_limit() {
        let (root, index) = vault("evaluates");
        let base_path = write(&root, "t.base", "");
        let mut store = NoteStore::new();
        store.sync(Some(&root), index.files());
        let b = Base::parse("filters:\n  and:\n    - file.hasTag(\"task\")\nformulas:\n  double: n * 2\n  late: date(due) < today()\n  broken: n.nope()\nviews:\n  - type: table\n    name: T\n    order: [file.name, status, n, formula.double, formula.late, formula.broken]\n    sort:\n      - property: n\n        direction: DESC\n  - type: table\n    name: G\n    groupBy:\n      property: status\n    order: [file.name]\n    limit: 2\n    sort:\n      - property: file.name\n  - type: table\n    name: F\n    filters: n.nope()\n    order: [file.name]\n").unwrap();
        let r = run_view(&b, 0, &base_path, &index, &mut store, now());
        // a (tag in the property), b (tag in the list), c (tag in the text); d has none, e.png is not a note
        assert_eq!(r.total, 3);
        let names: Vec<&str> = r.groups[0].rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["b", "c", "a"]);
        let a = &r.groups[0].rows[2];
        assert_eq!(a.cells[3].text, "6");
        assert_eq!(a.cells[4].text, "true");
        assert!(a.cells[5].error && a.cells[5].text.starts_with("#ERROR"), "{:?}", a.cells[5]);
        // the empty formula of a row without `due`
        assert_eq!(r.groups[0].rows[0].cells[4].text, "false");
        assert!(r.errors.iter().any(|e| e.contains("broken")));
        assert!(r.columns[2].numeric && !r.columns[1].numeric);
        assert!(r.columns[1].editable && !r.columns[0].editable && !r.columns[3].editable && r.columns[0].link);
        // a property of a note can be edited, with the value of the file
        assert_eq!(a.cells[1].edit, Some(frontmatter::Value::Text("open".into())));
        // groups, limit
        let r = run_view(&b, 1, &base_path, &index, &mut store, now());
        assert_eq!(r.total, 3);
        assert_eq!(r.row_count(), 2);
        let labels: Vec<_> = r.groups.iter().map(|g| g.label.clone().unwrap()).collect();
        assert_eq!(labels, ["done", "open"]);
        // a filter that fails leaves the notes out and says it once
        let r = run_view(&b, 2, &base_path, &index, &mut store, now());
        assert_eq!(r.row_count(), 0);
        assert_eq!(r.excluded_by_error, 3);
        assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn this_and_file_lookups() {
        let (root, index) = vault("this");
        let base_path = write(&root, "t.base", "");
        let mut store = NoteStore::new();
        let b = Base::parse("views:\n  - type: table\n    name: T\n    filters:\n      and:\n        - file.hasLink(this.file)\n    order: [file.name]\n  - type: table\n    name: U\n    filters: file(\"b\").asLink() == link(\"b\")\n    order: [file.name]\n").unwrap();
        // the note a is embedded as `this`: b does not link to a, a links to b
        let r = run_view(&b, 0, &root.join("b.md"), &index, &mut store, now());
        assert_eq!(r.groups[0].rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>(), ["a"]);
        let r = run_view(&b, 0, &base_path, &index, &mut store, now());
        assert_eq!(r.row_count(), 0);
        let r = run_view(&b, 1, &base_path, &index, &mut store, now());
        assert_eq!(r.row_count(), 4);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_store_reads_a_note_again_only_when_its_file_changed() {
        let (root, index) = vault("store");
        let mut store = NoteStore::new();
        let one = store.sync(Some(&root), index.files());
        let a = store.get(&root.join("a.md")).unwrap();
        assert_eq!(store.sync(Some(&root), index.files()), one);
        assert!(Arc::ptr_eq(&a, &store.get(&root.join("a.md")).unwrap()));
        write(&root, "a.md", "---\nstatus: changed, longer\n---\n");
        let two = store.sync(Some(&root), index.files());
        assert_ne!(one, two);
        assert_eq!(store.get(&root.join("a.md")).unwrap().prop("status").unwrap().show(), "changed, longer");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn lists_and_values_round_trip_when_untouched() {
        use frontmatter::{PropType, Value};
        let list = Value::List(vec!["a".into(), "b c".into(), "x/y".into()]);
        // the editor leaves with the text it started with: no change, whatever the type
        assert_eq!(value_from_edit(&list, &list.to_text(), PropType::MultiText), Ok(None));
        assert_eq!(value_from_edit(&list, &list.to_text(), PropType::Tags), Ok(None));
        assert_eq!(value_from_edit(&list, &list.to_text(), PropType::Text), Ok(None));
        for v in [Value::Text("x".into()), Value::Number(3.0), Value::Number(1.5), Value::Bool(true), Value::Date("2026-01-02".into()), Value::DateTime("2026-01-02T10:30".into()), Value::Empty, Value::List(vec![])] {
            for ty in PropType::ALL {
                assert_eq!(value_from_edit(&v, &v.to_text(), ty), Ok(None), "{v:?} {ty:?}");
            }
        }
        // a real edit of a list
        assert_eq!(value_from_edit(&list, "a, z", PropType::MultiText), Ok(Some(Value::List(vec!["a".into(), "z".into()]))));
        // emptying a list is an edit
        assert_eq!(value_from_edit(&list, "  ", PropType::MultiText), Ok(Some(Value::Empty)));
        // a value that is not a type is refused, never written
        assert!(value_from_edit(&Value::Number(1.0), "abc", PropType::Number).is_err());
        assert!(value_from_edit(&Value::Date("2026-01-02".into()), "tomorrow", PropType::Date).is_err());
        assert_eq!(value_from_edit(&Value::Number(1.0), "2", PropType::Number), Ok(Some(Value::Number(2.0))));
        assert_eq!(value_from_edit(&Value::Empty, "hello", PropType::Text), Ok(Some(Value::Text("hello".into()))));
        assert_eq!(value_from_edit(&Value::Empty, "", PropType::Text), Ok(None));
        // a map or a list with a comma is not edited
        assert!(!editable_value(&Value::Other("a: 1".into())));
        assert!(!editable_value(&Value::List(vec!["a, b".into()])));
        assert!(value_from_edit(&Value::Other("a: 1".into()), "x", PropType::Text).is_err());
    }

    #[test]
    fn the_cell_of_a_list_shows_the_text_the_editor_starts_from() {
        let (root, index) = vault("cell");
        let mut store = NoteStore::new();
        let b = Base::parse("views:\n  - type: table\n    name: T\n    order: [file.name, tags, due, n, missing]\n").unwrap();
        let r = run_view(&b, 0, &root.join("t.base"), &index, &mut store, now());
        let a = r.groups[0].rows.iter().find(|r| r.name == "a").unwrap();
        assert_eq!(a.cells[1].text, "task, x");
        assert_eq!(a.cells[1].edit, Some(frontmatter::Value::List(vec!["task".into(), "x".into()])));
        assert_eq!(a.cells[2].text, "2026-05-09");
        assert_eq!(a.cells[3].text, "3");
        // a property the note does not have can be added
        assert_eq!(a.cells[4].edit, Some(frontmatter::Value::Empty));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn body_tags_skip_code_and_headings() {
        let t = body_tags("# Title\ntext #one and `#code` #two/sub\n```\n#fenced\n```\n#123 #a_b-c (#paren)\nno#tag\n");
        assert_eq!(t, ["#one", "#two/sub", "#a_b-c", "#paren"]);
    }

    /// Every `.base` of the real vault parses and its views evaluate without a panic (skipped when the folder is not
    /// there)
    #[test]
    fn the_bases_of_the_real_vault_parse_and_run() {
        // a vault with bases, given by the variable PYEGUI_TEST_VAULT (the test is skipped without it)
        let Ok(vault) = std::env::var("PYEGUI_TEST_VAULT") else { return };
        let vault = Path::new(&vault);
        if !vault.is_dir() {
            return;
        }
        let index = VaultIndex::scan(vault);
        let mut store = NoteStore::new();
        let mut count = 0;
        for f in index.files().iter().filter(|f| f.extension().is_some_and(|e| e == "base")) {
            let text = fs::read_to_string(f).unwrap();
            let b = Base::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            assert!(!b.views.is_empty());
            for i in 0..b.views.len() {
                let r = run_view(&b, i, f, &index, &mut store, Local::now().naive_local());
                eprintln!("{} view {i} {:?}: {} rows of {}, {} excluded, errors {:?}", f.file_name().unwrap().to_string_lossy(), b.views[i].name, r.row_count(), r.total, r.excluded_by_error, r.errors);
                for e in &r.errors {
                    assert!(!e.contains("unknown function") && !e.contains("has no method"), "{}: view {i}: {e}", f.display());
                }
            }
            count += 1;
        }
        assert!(count > 0);
    }
}
