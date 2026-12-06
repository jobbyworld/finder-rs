//! The model of a view file ([`Base`]): the YAML that the `.vues` files share with Obsidian Bases, read by
//! [`crate::vues`]. The expressions are in [`crate::base_expr`], the query in [`crate::vues_query`].
//!
//! The file is YAML: `filters` (a tree of `and` / `or` / `not` whose leaves are expressions) apply to every view,
//! `formulas` give expressions a name (`formula.name`), `properties` give a column its `displayName`, and `views`
//! lists the views (`type`, `name`, `filters`, `order` the columns, `sort`, `groupBy`, `limit`, `summaries`,
//! `columnSize`). A key that is not known is ignored: the file of a plugin (`tasknotesKanban`...) is read as a
//! table. Only a YAML that does not parse, or that is not a mapping, is an error.
//!
//! Nothing here writes a file.

use std::path::PathBuf;

use yaml_rust2::{Yaml, YamlLoader};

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
