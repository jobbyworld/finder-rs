//! The smart folders of a `.vues` (see `docs/vues-smartfolders.md`): the key `folders` builds a **tree of virtual
//! folders** over the rows of the target. Each node is a value (an option of a choice, a value of a field, a period of
//! a date, a child tag, a subfolder, or a row of another target) and holds the rows of its parent that match it; the
//! views of the file are shown on the rows of the node chosen.
//!
//! The tree is computed in memory on the rows of the target ([`build_tree`]), with the evaluator of the views: a
//! `match` is an expression where `node` is the node tested (`node.value`, `node.title`, `node.file.*`, `node.meta.*`,
//! `node.parent.…`). The rows of another target (the entities) are read by the app with the same query machinery and
//! given here. Nothing here reads the database.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{Datelike, NaiveDate, NaiveDateTime};
use yaml_rust2::Yaml;

use crate::base::{get, parse_sort, text_of, SortKey};
use crate::base_expr::{sort_order, truthy, Expr, NoteData, V};
use crate::meta::{MetaDef, MetaType};
use crate::vues::{bool_of, list_of_text, parse_target, usize_of, Target};
use crate::vues_query::{Evaluator, RowData, TagNode};

/// The title of the node of the rows that match no node of a level
pub const NO_VALUE: &str = "Sans valeur";
/// The title of the node that holds the rows of the nodes past `limit`
pub const OTHERS: &str = "Autres…";

/// The key `folders` of a `.vues`
#[derive(Clone, PartialEq, Debug)]
pub struct SmartFolders {
    /// the title of the root; the name of the file without `.vues` when it is missing
    pub name: Option<String>,
    pub levels: Vec<Level>,
    /// the root and a node with children show their rows (all the rows below); false: only a leaf shows rows
    pub show_rows: bool,
    /// the number of rows of each node
    pub counts: bool,
    /// the path of the node opened with the file (`Authentication/Password Management`)
    pub default: Option<String>,
    /// the views shown in a node
    pub views: LevelViews,
}

/// Which views a node shows
#[derive(Clone, PartialEq, Debug, Default)]
pub enum LevelViews {
    #[default]
    All,
    /// these views, at every level
    Only(Vec<String>),
    /// name of a level to its views; a level that is not named shows all of them
    ByLevel(Vec<(String, Vec<String>)>),
}

/// A level of the tree: what its nodes are and which rows each one holds
#[derive(Clone, PartialEq, Debug)]
pub struct Level {
    pub name: String,
    pub source: Source,
    /// an expression on the row, true when the row is in the node (`node` is the node tested)
    pub matches: Option<String>,
    /// `node.title`, `node.count` or `node.value`, and whether it goes down
    pub sort: Option<SortKey>,
    pub hide_empty: bool,
    /// a node *Sans valeur* for the rows that match no node
    pub empty: bool,
    pub limit: Option<usize>,
    /// a date: the length of the periods
    pub bucket: Bucket,
    /// a choice: the options kept, in this order
    pub only: Option<Vec<String>>,
}

/// What the nodes of a level are
#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    /// a field (`meta.Statut`, `file.ext`...): one node per option of a choice, per value, or per period of a date
    Field(String),
    /// `tags.children("Parent")`: one node per child tag of `Parent`
    TagChildren(String),
    /// one node per subfolder of the roots (of the folder of the node above, when it is a folder too)
    Folders,
    /// one node per row of another target
    Rows(Entities),
}

/// The rows of another target, as the nodes of a level
#[derive(Clone, PartialEq, Debug)]
pub struct Entities {
    pub target: Target,
    /// the text of a node: a field id or an expression
    pub title: String,
    /// what `node.value` is
    pub key: String,
    pub sort: Vec<SortKey>,
    /// for a level under another one: true when the entity belongs to the node above (`node` is that node)
    pub parent: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Bucket {
    Day,
    Week,
    #[default]
    Month,
    Quarter,
    Year,
}

impl Bucket {
    fn parse(s: &str) -> Option<Bucket> {
        Some(match s {
            "day" => Bucket::Day,
            "week" => Bucket::Week,
            "month" => Bucket::Month,
            "quarter" => Bucket::Quarter,
            "year" => Bucket::Year,
            _ => return None,
        })
    }

    /// The first day of the period of `d`, and the text of the period
    fn period(self, d: NaiveDate) -> (NaiveDate, String) {
        const MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
        match self {
            Bucket::Day => (d, format!("{} {} {}", d.day(), MONTHS[d.month0() as usize], d.year())),
            Bucket::Week => {
                let w = d.iso_week();
                let start = NaiveDate::from_isoywd_opt(w.year(), w.week(), chrono::Weekday::Mon).unwrap_or(d);
                (start, format!("Semaine {} de {}", w.week(), w.year()))
            }
            Bucket::Month => (d.with_day(1).unwrap_or(d), format!("{} {}", capitalized(MONTHS[d.month0() as usize]), d.year())),
            Bucket::Quarter => {
                let q = d.month0() / 3;
                (NaiveDate::from_ymd_opt(d.year(), q * 3 + 1, 1).unwrap_or(d), format!("T{} {}", q + 1, d.year()))
            }
            Bucket::Year => (NaiveDate::from_ymd_opt(d.year(), 1, 1).unwrap_or(d), d.year().to_string()),
        }
    }
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

// ---- reading

fn parse_source(y: &Yaml, at: &str, warnings: &mut Vec<String>) -> Option<Source> {
    if let Yaml::Hash(h) = y {
        let target = parse_target(get(h, "target"), &mut vec![]);
        let sort = match get(h, "sort") {
            Some(Yaml::Array(items)) => items.iter().filter_map(parse_sort).collect(),
            Some(other) => parse_sort(other).into_iter().collect(),
            None => vec![],
        };
        return Some(Source::Rows(Entities {
            target,
            title: get(h, "title").and_then(text_of).unwrap_or_else(|| "file.basename".into()),
            key: get(h, "key").and_then(text_of).unwrap_or_else(|| "file.path".into()),
            sort,
            parent: get(h, "parent").and_then(text_of),
        }));
    }
    let text = text_of(y)?.trim().to_owned();
    if text == "folders" {
        return Some(Source::Folders);
    }
    if let Some(rest) = text.strip_prefix("tags.children(").and_then(|r| r.strip_suffix(')')) {
        let parent = rest.trim().trim_matches(|c| c == '"' || c == '\'').to_owned();
        if parent.is_empty() {
            warnings.push(format!("{at} : tags.children() sans étiquette parente"));
            return None;
        }
        return Some(Source::TagChildren(parent));
    }
    if text.is_empty() {
        return None;
    }
    Some(Source::Field(text))
}

fn parse_level(y: &Yaml, n: usize, warnings: &mut Vec<String>) -> Option<Level> {
    let Yaml::Hash(h) = y else {
        warnings.push(format!("folders.levels[{n}] n’est pas un dictionnaire : ignoré"));
        return None;
    };
    let name = get(h, "name").and_then(text_of).unwrap_or_else(|| format!("Niveau {}", n + 1));
    let Some(source) = get(h, "source").and_then(|s| parse_source(s, &format!("niveau « {name} »"), warnings)) else {
        warnings.push(format!("niveau « {name} » sans « source » : ignoré"));
        return None;
    };
    let bucket = match get(h, "bucket").and_then(text_of) {
        Some(b) => Bucket::parse(&b).unwrap_or_else(|| {
            warnings.push(format!("niveau « {name} » : bucket « {b} » inconnu (day, week, month, quarter, year)"));
            Bucket::Month
        }),
        None => Bucket::Month,
    };
    if matches!(source, Source::Rows(_)) && get(h, "match").is_none() {
        warnings.push(format!("niveau « {name} » : une source d’une autre cible a besoin de « match » (chaque nœud contient toutes les lignes)"));
    }
    if bool_of(get(h, "deep")) == Some(true) {
        warnings.push(format!("niveau « {name} » : « deep » n’est pas encore pris en charge"));
    }
    Some(Level {
        name,
        source,
        matches: get(h, "match").and_then(text_of),
        sort: get(h, "sort").and_then(parse_sort),
        hide_empty: bool_of(get(h, "hideEmpty")).unwrap_or(false),
        empty: bool_of(get(h, "empty")).unwrap_or(true),
        limit: usize_of(get(h, "limit")),
        bucket,
        only: list_of_text(get(h, "only")),
    })
}

/// Reads the key `folders`; None without it, or when it has no level (with a warning)
pub fn parse(y: Option<&Yaml>, warnings: &mut Vec<String>) -> Option<SmartFolders> {
    let y = y?;
    let Yaml::Hash(h) = y else {
        warnings.push("« folders » n’est pas un dictionnaire : les vues sont montrées sans l’arbre".into());
        return None;
    };
    let levels: Vec<Level> = match get(h, "levels") {
        Some(Yaml::Array(items)) => items.iter().enumerate().filter_map(|(i, l)| parse_level(l, i, warnings)).collect(),
        _ => vec![],
    };
    if levels.is_empty() {
        warnings.push("« folders » sans niveau : les vues sont montrées sans l’arbre".into());
        return None;
    }
    let views = match get(h, "views") {
        Some(Yaml::Hash(m)) => LevelViews::ByLevel(m.iter().filter_map(|(k, v)| Some((text_of(k)?, list_of_text(Some(v)).unwrap_or_default()))).collect()),
        other => list_of_text(other).map_or(LevelViews::All, LevelViews::Only),
    };
    Some(SmartFolders {
        name: get(h, "name").and_then(text_of),
        levels,
        show_rows: bool_of(get(h, "showRows")).unwrap_or(true),
        counts: bool_of(get(h, "counts")).unwrap_or(true),
        default: get(h, "default").and_then(text_of),
        views,
    })
}

impl SmartFolders {
    /// The names of the views a node of `depth` shows (0: the root); None: all of them
    pub fn views_at(&self, depth: usize) -> Option<&[String]> {
        match &self.views {
            LevelViews::All => None,
            LevelViews::Only(v) => Some(v),
            LevelViews::ByLevel(m) => {
                let level = self.levels.get(depth.checked_sub(1)?)?;
                m.iter().find(|(k, _)| k.eq_ignore_ascii_case(&level.name)).map(|(_, v)| &v[..])
            }
        }
    }
}

// ---- the tree

/// A node of the tree
#[derive(Clone, Debug)]
pub struct Node {
    pub title: String,
    pub value: V,
    /// 0 for the root, 1 for the first level...
    pub depth: usize,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// the rows of the node: indexes in the rows given to [`build_tree`]
    pub rows: Vec<usize>,
    /// the node *Sans valeur* or *Autres…*
    pub rest: bool,
    /// a node of another target: its row
    entity: Option<Arc<NoteData>>,
    entity_row: Option<RowData>,
}

/// The tree of a `.vues` with `folders`
#[derive(Clone, Debug, Default)]
pub struct Tree {
    /// the root first
    pub nodes: Vec<Node>,
    /// the names of the levels, from the top
    pub levels: Vec<String>,
    /// what could not be read or evaluated, in French, once each
    pub warnings: Vec<String>,
    /// the number of rows of each node is shown (`folders.counts`)
    pub counts: bool,
}

/// What [`build_tree`] needs besides the rows
pub struct TreeInput<'a> {
    pub folders: &'a SmartFolders,
    /// the title of the root when `folders.name` is missing
    pub file_title: &'a str,
    /// the rows of the target (after its filters, without the filters of a view)
    pub rows: &'a [RowData],
    pub ev: &'a Evaluator,
    pub defs: &'a [MetaDef],
    pub tags: &'a [TagNode],
    /// the roots of the target, stored paths
    pub roots: &'a [String],
    pub sep: char,
    /// for each level, the rows of its other target (empty for the other sources)
    pub entities: &'a [Vec<RowData>],
}

/// `node` replaced by its value in an expression
fn bind(e: &Expr, node: &V) -> Expr {
    let b = |e: &Expr| Box::new(bind(e, node));
    match e {
        Expr::Ident(n) if n == "node" => Expr::Lit(node.clone()),
        Expr::Lit(_) | Expr::Ident(_) => e.clone(),
        Expr::List(v) => Expr::List(v.iter().map(|e| bind(e, node)).collect()),
        Expr::Map(v) => Expr::Map(v.iter().map(|(k, e)| (k.clone(), bind(e, node))).collect()),
        Expr::Unary(op, a) => Expr::Unary(*op, b(a)),
        Expr::Binary(op, a, c) => Expr::Binary(op, b(a), b(c)),
        Expr::Member(o, n) => Expr::Member(b(o), n.clone()),
        Expr::Index(o, i) => Expr::Index(b(o), b(i)),
        Expr::Call(n, args) => Expr::Call(n.clone(), args.iter().map(|e| bind(e, node)).collect()),
        Expr::Method(o, n, args) => Expr::Method(b(o), n.clone(), args.iter().map(|e| bind(e, node)).collect()),
    }
}

/// The path of each tag, `Parent/Child`
fn tag_paths(tags: &[TagNode]) -> HashMap<i64, String> {
    let by_id: HashMap<i64, &TagNode> = tags.iter().map(|t| (t.id, t)).collect();
    tags.iter()
        .map(|t| {
            let mut parts = vec![t.name.clone()];
            let mut at = t.parent;
            let mut guard = 0;
            while let (Some(p), true) = (at.and_then(|i| by_id.get(&i)), guard < 64) {
                parts.push(p.name.clone());
                at = p.parent;
                guard += 1;
            }
            parts.reverse();
            (t.id, parts.join("/"))
        })
        .collect()
}

/// A candidate node of a level, before its rows are known
struct Candidate {
    title: String,
    value: V,
    /// the key the rows of a field source are compared with
    key: Option<String>,
    entity: Option<(Arc<NoteData>, RowData)>,
}

struct Builder<'a> {
    input: &'a TreeInput<'a>,
    notes: Vec<Arc<NoteData>>,
    tree: Tree,
    /// per level: the keys of each row (a field source), computed once
    keys: Vec<Option<Vec<Vec<String>>>>,
    /// per level: the parsed `match` and `parent`
    matches: Vec<Option<Result<Expr, String>>>,
    parents: Vec<Option<Result<Expr, String>>>,
    tag_paths: HashMap<i64, String>,
}

fn warn(tree: &mut Tree, m: String) {
    if !tree.warnings.contains(&m) {
        tree.warnings.push(m);
    }
}

fn value_text(v: &V) -> String {
    match v {
        V::Bool(true) => "Oui".into(),
        V::Bool(false) => "Non".into(),
        V::Str(s) => s.clone(),
        other => other.show(),
    }
}

impl Builder<'_> {
    /// The value `node` stands for in an expression
    fn node_value(&self, i: usize, count: Option<usize>) -> V {
        let n = &self.tree.nodes[i];
        let mut m = vec![
            ("value".to_owned(), n.value.clone()),
            ("title".to_owned(), V::Str(n.title.clone())),
            ("level".to_owned(), V::Str(if n.depth == 0 { String::new() } else { self.tree.levels.get(n.depth - 1).cloned().unwrap_or_default() })),
            ("depth".to_owned(), V::Num(n.depth as f64)),
            ("count".to_owned(), count.map_or(V::Null, |c| V::Num(c as f64))),
        ];
        if let (Some(note), Some(row)) = (&n.entity, &n.entity_row) {
            m.extend(Self::entity_fields(note, row));
        }
        m.push(("parent".to_owned(), n.parent.map_or(V::Null, |p| self.node_value(p, Some(self.tree.nodes[p].rows.len())))));
        V::Map(m)
    }

    fn candidate_value(&self, c: &Candidate, depth: usize, parent: usize) -> V {
        let mut m = vec![
            ("value".to_owned(), c.value.clone()),
            ("title".to_owned(), V::Str(c.title.clone())),
            ("level".to_owned(), V::Str(self.tree.levels.get(depth - 1).cloned().unwrap_or_default())),
            ("depth".to_owned(), V::Num(depth as f64)),
            ("count".to_owned(), V::Null),
        ];
        if let Some((note, row)) = &c.entity {
            m.extend(Self::entity_fields(note, row));
        }
        m.push(("parent".to_owned(), self.node_value(parent, Some(self.tree.nodes[parent].rows.len()))));
        V::Map(m)
    }

    /// `file`, `meta` and `pdf` of a row of another target
    fn entity_fields(note: &NoteData, row: &RowData) -> Vec<(String, V)> {
        let mut file: Vec<(String, V)> = note.extra.iter().filter(|(k, _)| k != "meta" && k != "pdf").cloned().collect();
        file.push(("name".to_owned(), V::Str(row.name.clone())));
        vec![("file".to_owned(), V::Map(file)), ("meta".to_owned(), V::Map(row.metas.clone())), ("pdf".to_owned(), V::Map(row.pdf.clone()))]
    }

    fn eval_on(&mut self, e: &Expr, node: &V, note: &Arc<NoteData>, what: &str) -> bool {
        match self.input.ev.eval_expr(note, &bind(e, node)) {
            Ok(v) => truthy(&v),
            Err(m) => {
                warn(&mut self.tree, format!("{what} : {m}"));
                false
            }
        }
    }

    /// The keys of a row for a field source (several for a list), computed once per level
    fn row_keys(&mut self, level: usize, id: &str, bucket: Bucket) -> &Vec<Vec<String>> {
        if self.keys[level].is_none() {
            let mut all = Vec::with_capacity(self.notes.len());
            for n in &self.notes {
                let v = match self.input.ev.value(n, id) {
                    Ok(v) => v,
                    Err(m) => {
                        let m = format!("niveau « {} » : {m}", self.input.folders.levels[level].name);
                        if !self.tree.warnings.contains(&m) {
                            self.tree.warnings.push(m);
                        }
                        V::Null
                    }
                };
                let items = match v {
                    V::List(items) => items,
                    other => vec![other],
                };
                all.push(items.iter().filter_map(|v| key_of(v, bucket).map(|(_, k, _)| k)).collect());
            }
            self.keys[level] = Some(all);
        }
        self.keys[level].as_ref().unwrap()
    }

    /// The candidates of `level` under the node `parent`
    fn candidates(&mut self, level: usize, parent: usize) -> Vec<Candidate> {
        let input = self.input;
        let l = &input.folders.levels[level];
        match &l.source {
            Source::Field(id) => {
                let id = id.clone();
                let bucket = l.bucket;
                let def = field_meta(&id).and_then(|name| input.defs.iter().find(|d| d.name.eq_ignore_ascii_case(&name)));
                if let Some(d) = def.filter(|d| d.ty == MetaType::Choice) {
                    let mut options: Vec<&str> = d.config.options.iter().map(|o| o.label.as_str()).collect();
                    if let Some(only) = &l.only {
                        options = only.iter().filter_map(|w| options.iter().find(|o| o.eq_ignore_ascii_case(w)).copied()).collect();
                    }
                    return options.into_iter().map(|o| Candidate { title: o.to_owned(), value: V::Str(o.to_owned()), key: Some(o.to_owned()), entity: None }).collect();
                }
                if field_meta(&id).is_some() && def.is_none() {
                    warn(&mut self.tree, format!("niveau « {} » : la propriété « {id} » n’existe pas", l.name));
                }
                // the distinct values of the rows of the parent, in their order
                let rows = self.tree.nodes[parent].rows.clone();
                let mut seen: HashMap<String, (V, String)> = HashMap::new();
                for &r in &rows {
                    let n = self.notes[r].clone();
                    let v = input.ev.value(&n, &id).unwrap_or(V::Null);
                    let items = match v {
                        V::List(items) => items,
                        other => vec![other],
                    };
                    for v in items {
                        if let Some((value, key, title)) = key_of(&v, bucket) {
                            seen.entry(key).or_insert((value, title));
                        }
                    }
                }
                let mut out: Vec<Candidate> = seen.into_iter().map(|(k, (value, title))| Candidate { title, value, key: Some(k), entity: None }).collect();
                out.sort_by(|a, b| sort_order(&a.value, &b.value).then_with(|| a.title.cmp(&b.title)));
                out
            }
            Source::TagChildren(parent_tag) => {
                let Some((&pid, _)) = self.tag_paths.iter().find(|(_, p)| p.eq_ignore_ascii_case(parent_tag)) else {
                    warn(&mut self.tree, format!("niveau « {} » : l’étiquette « {parent_tag} » n’existe pas", l.name));
                    return vec![];
                };
                input
                    .tags
                    .iter()
                    .filter(|t| t.parent == Some(pid))
                    .filter_map(|t| {
                        let path = self.tag_paths.get(&t.id)?.clone();
                        Some(Candidate { title: t.name.clone(), value: V::Str(path), key: None, entity: None })
                    })
                    .collect()
            }
            Source::Folders => {
                // the folder of the nearest folder node above, else the roots
                let mut bases: Vec<String> = input.roots.iter().map(|r| r.trim_end_matches(input.sep).to_owned()).collect();
                let mut at = Some(parent);
                while let Some(i) = at {
                    let n = &self.tree.nodes[i];
                    if n.depth > 0 && matches!(input.folders.levels[n.depth - 1].source, Source::Folders) && !n.rest {
                        if let V::Str(p) = &n.value {
                            bases = vec![p.clone()];
                        }
                        break;
                    }
                    at = n.parent;
                }
                let mut found: Vec<(String, String)> = vec![];
                for &r in &self.tree.nodes[parent].rows {
                    let path = &input.rows[r].path;
                    for b in &bases {
                        let Some(rest) = path.strip_prefix(b.as_str()).and_then(|r| r.strip_prefix(input.sep)) else { continue };
                        if let Some((first, _)) = rest.split_once(input.sep) {
                            let folder = format!("{b}{}{first}", input.sep);
                            if !found.iter().any(|(f, _)| *f == folder) {
                                found.push((folder, first.to_owned()));
                            }
                        }
                    }
                }
                found.sort_by(|a, b| natural(&a.1, &b.1));
                found.into_iter().map(|(path, name)| Candidate { title: name, value: V::Str(path), key: None, entity: None }).collect()
            }
            Source::Rows(e) => {
                let rows = input.entities.get(level).cloned().unwrap_or_default();
                let mut out = vec![];
                for row in rows {
                    let note = input.ev.note(&row);
                    let title = value_text(&input.ev.value(&note, &e.title).unwrap_or(V::Null));
                    let value = input.ev.value(&note, &e.key).unwrap_or(V::Null);
                    let c = Candidate { title, value, key: None, entity: Some((note.clone(), row)) };
                    // the entity belongs to the node above
                    if parent != 0 {
                        if let Some(Ok(p)) = self.parents[level].clone() {
                            let nv = self.node_value(parent, None);
                            let what = format!("niveau « {} », parent", l.name);
                            if !self.eval_on(&p, &nv, &note, &what) {
                                continue;
                            }
                        }
                    }
                    out.push(c);
                }
                out
            }
        }
    }

    /// The rows of the parent that are in the candidate
    fn rows_of(&mut self, level: usize, parent: usize, c: &Candidate) -> Vec<usize> {
        let rows = self.tree.nodes[parent].rows.clone();
        let l = &self.input.folders.levels[level];
        if let Some(m) = self.matches[level].clone() {
            return match m {
                Ok(e) => {
                    let nv = self.candidate_value(c, level + 1, parent);
                    let what = format!("niveau « {} », match", l.name);
                    rows.into_iter().filter(|&r| {
                        let n = self.notes[r].clone();
                        self.eval_on(&e, &nv, &n, &what)
                    }).collect()
                }
                Err(_) => rows, // shown without filtering, with the warning
            };
        }
        match &l.source {
            Source::Field(id) => {
                let (id, bucket) = (id.clone(), l.bucket);
                let Some(k) = &c.key else { return vec![] };
                let keys = self.row_keys(level, &id, bucket);
                rows.into_iter().filter(|&r| keys[r].iter().any(|x| x == k)).collect()
            }
            Source::TagChildren(_) => {
                let V::Str(want) = &c.value else { return vec![] };
                let prefix = format!("{want}/").to_lowercase();
                let want = want.to_lowercase();
                rows.into_iter().filter(|&r| self.input.rows[r].tags.iter().any(|t| { let t = t.to_lowercase(); t == want || t.starts_with(&prefix) })).collect()
            }
            Source::Folders => {
                let V::Str(folder) = &c.value else { return vec![] };
                let prefix = format!("{folder}{}", self.input.sep);
                rows.into_iter().filter(|&r| self.input.rows[r].path.starts_with(&prefix)).collect()
            }
            Source::Rows(_) => rows,
        }
    }

    fn push(&mut self, node: Node) -> usize {
        let i = self.tree.nodes.len();
        if let Some(p) = node.parent {
            self.tree.nodes[p].children.push(i);
        }
        self.tree.nodes.push(node);
        i
    }

    fn expand(&mut self, parent: usize, level: usize) {
        if level >= self.input.folders.levels.len() || self.tree.nodes.len() > MAX_NODES {
            return;
        }
        let l = self.input.folders.levels[level].clone();
        let candidates = self.candidates(level, parent);
        let mut made: Vec<(Candidate, Vec<usize>)> = vec![];
        for c in candidates {
            let rows = self.rows_of(level, parent, &c);
            if l.hide_empty && rows.is_empty() {
                continue;
            }
            made.push((c, rows));
        }
        if let Some(s) = &l.sort {
            let key = |c: &Candidate, rows: &Vec<usize>| -> V {
                match s.property.trim_start_matches("node.") {
                    "count" => V::Num(rows.len() as f64),
                    "value" => c.value.clone(),
                    _ => V::Str(c.title.to_lowercase()),
                }
            };
            made.sort_by(|a, b| {
                let o = sort_order(&key(&a.0, &a.1), &key(&b.0, &b.1));
                if s.descending { o.reverse() } else { o }
            });
        }
        let mut others: Vec<usize> = vec![];
        if let Some(n) = l.limit {
            for (_, rows) in made.drain(n.min(made.len())..) {
                others.extend(rows);
            }
        }
        let parent_rows = self.tree.nodes[parent].rows.clone();
        let mut placed: HashSet<usize> = HashSet::new();
        let mut children = vec![];
        for (c, rows) in made {
            placed.extend(rows.iter().copied());
            let entity = c.entity.as_ref().map(|(n, _)| n.clone());
            let entity_row = c.entity.map(|(_, r)| r);
            children.push(self.push(Node { title: c.title, value: c.value, depth: level + 1, parent: Some(parent), children: vec![], rows, rest: false, entity, entity_row }));
        }
        if !others.is_empty() {
            others.sort_unstable();
            others.dedup();
            placed.extend(others.iter().copied());
            children.push(self.push(Node { title: OTHERS.into(), value: V::Null, depth: level + 1, parent: Some(parent), children: vec![], rows: others, rest: true, entity: None, entity_row: None }));
        }
        if l.empty {
            let left: Vec<usize> = parent_rows.into_iter().filter(|r| !placed.contains(r)).collect();
            if !left.is_empty() {
                children.push(self.push(Node { title: NO_VALUE.into(), value: V::Null, depth: level + 1, parent: Some(parent), children: vec![], rows: left, rest: true, entity: None, entity_row: None }));
            }
        }
        for c in children {
            self.expand(c, level + 1);
        }
    }
}

/// The name of the meta property of a field id, if it is one
fn field_meta(id: &str) -> Option<String> {
    match crate::vues::field(id) {
        crate::vues::Field::Meta(n) => Some(n),
        _ => None,
    }
}

/// The most nodes a tree gets (a guard for a level of distinct values on many rows)
pub const MAX_NODES: usize = 5000;

/// A value as a node: its value, the key the rows are compared with, its title. None for an empty value
fn key_of(v: &V, bucket: Bucket) -> Option<(V, String, String)> {
    match v {
        V::Null => None,
        V::Str(s) if s.trim().is_empty() => None,
        V::Date(d, _) => {
            let (start, title) = bucket.period(d.date());
            let at: NaiveDateTime = start.and_hms_opt(0, 0, 0)?;
            Some((V::Date(at, false), start.to_string(), title))
        }
        other => {
            let t = value_text(other);
            Some((other.clone(), t.clone(), t))
        }
    }
}

/// Names in natural order, case ignored ("P-12" before "P-102")
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let mut x = a.chars().peekable();
    let mut y = b.chars().peekable();
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut n = String::new();
                while let Some(c) = x.peek().copied().filter(char::is_ascii_digit) {
                    n.push(c);
                    x.next();
                }
                let mut m = String::new();
                while let Some(d) = y.peek().copied().filter(char::is_ascii_digit) {
                    m.push(d);
                    y.next();
                }
                let o = n.trim_start_matches('0').len().cmp(&m.trim_start_matches('0').len()).then_with(|| n.trim_start_matches('0').cmp(m.trim_start_matches('0')));
                if o.is_ne() {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                if c != d {
                    return c.cmp(&d);
                }
                x.next();
                y.next();
            }
        }
    }
}

/// Builds the tree of the smart folders on the rows of the target
pub fn build_tree(input: &TreeInput) -> Tree {
    let f = input.folders;
    let notes: Vec<Arc<NoteData>> = input.rows.iter().map(|r| input.ev.note(r)).collect();
    let root = Node {
        title: f.name.clone().unwrap_or_else(|| input.file_title.to_owned()),
        value: V::Null,
        depth: 0,
        parent: None,
        children: vec![],
        rows: (0..input.rows.len()).collect(),
        rest: false,
        entity: None,
        entity_row: None,
    };
    let mut tree = Tree { nodes: vec![root], levels: f.levels.iter().map(|l| l.name.clone()).collect(), warnings: vec![], counts: f.counts };
    let parse = |src: &Option<String>, what: &str, level: &str, tree: &mut Tree| {
        src.as_ref().map(|s| {
            let r = input.ev.parse_expr(s);
            if let Err(m) = &r {
                warn(tree, format!("niveau « {level} », {what} illisible ({m}) : montré sans filtrer"));
            }
            r
        })
    };
    let matches = f.levels.iter().map(|l| parse(&l.matches, "match", &l.name, &mut tree)).collect();
    let parents = f.levels.iter().map(|l| parse(&if let Source::Rows(e) = &l.source { e.parent.clone() } else { None }, "parent", &l.name, &mut tree)).collect();
    let mut b = Builder { input, notes, tree, keys: vec![None; f.levels.len()], matches, parents, tag_paths: tag_paths(input.tags) };
    b.expand(0, 0);
    if b.tree.nodes.len() > MAX_NODES {
        warn(&mut b.tree, format!("plus de {MAX_NODES} nœuds : l’arbre est coupé"));
    }
    b.tree
}

// ---- the paths of the nodes

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('/', "\\/").replace('=', "\\=")
}

/// The parts of a path, split on the `/` that are not escaped, with their `=` (unescaped later)
fn split_escaped(s: &str, sep: char) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.last_mut().unwrap().push('\\');
                if let Some(n) = chars.next() {
                    out.last_mut().unwrap().push(n);
                }
            }
            c if c == sep => out.push(String::new()),
            c => out.last_mut().unwrap().push(c),
        }
    }
    out
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

impl Tree {
    /// The nodes from the root to `i`, the root first
    pub fn chain(&self, i: usize) -> Vec<usize> {
        let mut out = vec![];
        let mut at = Some(i);
        while let Some(n) = at.filter(|&n| n < self.nodes.len()) {
            out.push(n);
            at = self.nodes[n].parent;
        }
        out.reverse();
        out
    }

    /// The path of a node, `Section=Authentication/Contrôle=Password Management` (empty for the root)
    pub fn path_of(&self, i: usize) -> String {
        self.chain(i)
            .into_iter()
            .skip(1)
            .map(|n| {
                let node = &self.nodes[n];
                format!("{}={}", escape(self.levels.get(node.depth - 1).map_or("", String::as_str)), escape(&node.title))
            })
            .collect::<Vec<_>>()
            .join("/")
    }

    /// The node of a path (`Niveau=titre/...` or only the titles, `A/B`), case ignored; the nearest node found and
    /// whether the whole path was found
    pub fn find(&self, path: &str) -> (usize, bool) {
        let mut at = 0;
        if path.trim().is_empty() {
            return (0, true);
        }
        for part in split_escaped(path.trim(), '/') {
            let (level, title) = match split_escaped(&part, '=').as_slice() {
                [l, t] => (Some(unescape(l)), unescape(t)),
                _ => (None, unescape(&part)),
            };
            let next = self.nodes[at].children.iter().copied().find(|&c| {
                let n = &self.nodes[c];
                n.title.eq_ignore_ascii_case(title.trim()) && level.as_ref().is_none_or(|l| self.levels.get(n.depth - 1).is_some_and(|x| x.eq_ignore_ascii_case(l.trim())))
            });
            match next {
                Some(c) => at = c,
                None => return (at, false),
            }
        }
        (at, true)
    }

    /// The stored paths of the rows of a node
    pub fn paths_of(&self, i: usize, rows: &[RowData]) -> HashSet<String> {
        self.nodes.get(i).map(|n| n.rows.iter().filter_map(|&r| rows.get(r).map(|r| r.path.clone())).collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::{ChoiceOption, Config};
    use crate::vues::Vues;
    use crate::vues_query::Ctx;
    use std::path::Path;

    fn defs() -> Vec<MetaDef> {
        let opt = |id: i64, label: &str| ChoiceOption { id, label: label.into(), color: String::new() };
        let d = |id, name: &str, ty, config| MetaDef { id, name: name.into(), ty, description: String::new(), config };
        vec![
            d(1, "Statut", MetaType::Choice, Config { options: vec![opt(1, "À faire"), opt(2, "En cours"), opt(3, "Fini")], ..Default::default() }),
            d(2, "Mots", MetaType::Choice, Config { options: vec![opt(1, "web"), opt(2, "mobile")], multiple: true, ..Default::default() }),
            d(3, "Échéance", MetaType::Date, Config::default()),
            d(4, "Responsable", MetaType::Text, Config::default()),
        ]
    }

    fn row(path: &str, metas: Vec<(&str, V)>, tags: &[&str]) -> RowData {
        let (parent, name) = path.rsplit_once('/').unwrap();
        RowData { path: path.into(), name: name.into(), parent: parent.into(), metas: metas.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(), tags: tags.iter().map(|t| t.to_string()).collect(), ..Default::default() }
    }

    fn s(t: &str) -> V {
        V::Str(t.into())
    }

    fn date(t: &str) -> V {
        V::Date(NaiveDate::parse_from_str(t, "%Y-%m-%d").unwrap().and_hms_opt(0, 0, 0).unwrap(), false)
    }

    fn rows() -> Vec<RowData> {
        vec![
            row("/r/ACME/P1/a.md", vec![("Statut", s("En cours")), ("Mots", V::List(vec![s("web"), s("mobile")])), ("Échéance", date("2026-03-20")), ("Responsable", s("Marie"))], &["Client/Actif"]),
            row("/r/ACME/P2/b.md", vec![("Statut", s("À faire")), ("Mots", V::List(vec![s("web")])), ("Échéance", date("2026-03-02")), ("Responsable", s("Paul"))], &["Client/Actif", "Urgent"]),
            row("/r/Zed/P3/c.md", vec![("Statut", s("Fini")), ("Mots", V::List(vec![])), ("Échéance", date("2026-05-01")), ("Responsable", s("Marie"))], &["Client/Archivé"]),
            row("/r/loose.md", vec![("Statut", V::Null), ("Mots", V::Null), ("Échéance", V::Null), ("Responsable", V::Null)], &[]),
        ]
    }

    fn tags() -> Vec<TagNode> {
        vec![
            TagNode { id: 1, name: "Client".into(), parent: None, color: String::new() },
            TagNode { id: 2, name: "Actif".into(), parent: Some(1), color: String::new() },
            TagNode { id: 3, name: "Archivé".into(), parent: Some(1), color: String::new() },
            TagNode { id: 4, name: "Urgent".into(), parent: None, color: String::new() },
        ]
    }

    fn tree_of(yaml: &str, entities: Vec<Vec<RowData>>) -> (Tree, Vec<RowData>) {
        let text = format!("version: 1\ntarget:\n  roots: [\"/r\"]\nfolders:\n{yaml}\nviews:\n  - type: table\n    name: T\n");
        let v = Vues::parse(&text).unwrap();
        assert!(v.warnings.iter().all(|w| !w.contains("folders")), "{:?}", v.warnings);
        let d = defs();
        let t = tags();
        let ctx = Ctx { file: Path::new("/r/x.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &t, now: NaiveDateTime::default(), force_residual: false };
        let ev = Evaluator::new(&v, &ctx);
        let rows = rows();
        let roots = vec!["/r".to_owned()];
        let mut ents = entities;
        ents.resize(v.folders.as_ref().unwrap().levels.len(), vec![]);
        let tree = build_tree(&TreeInput { folders: v.folders.as_ref().unwrap(), file_title: "x", rows: &rows, ev: &ev, defs: &d, tags: &t, roots: &roots, sep: '/', entities: &ents });
        (tree, rows)
    }

    /// title (count) of the children of a node
    fn kids(t: &Tree, i: usize) -> Vec<String> {
        t.nodes[i].children.iter().map(|&c| format!("{} ({})", t.nodes[c].title, t.nodes[c].rows.len())).collect()
    }

    #[test]
    fn a_choice_gives_its_options_in_order_and_the_rest_under_no_value() {
        let (t, _) = tree_of("  levels:\n    - name: Statut\n      source: meta.Statut", vec![]);
        assert_eq!(t.nodes[0].rows.len(), 4);
        assert_eq!(kids(&t, 0), ["À faire (1)", "En cours (1)", "Fini (1)", "Sans valeur (1)"]);
        let (t, _) = tree_of("  levels:\n    - source: meta.Statut\n      only: [Fini, En cours]\n      hideEmpty: true\n      empty: false", vec![]);
        assert_eq!(kids(&t, 0), ["Fini (1)", "En cours (1)"]);
    }

    #[test]
    fn a_multiple_choice_puts_a_row_in_several_nodes() {
        let (t, _) = tree_of("  levels:\n    - source: meta.Mots", vec![]);
        assert_eq!(kids(&t, 0), ["web (2)", "mobile (1)", "Sans valeur (2)"]);
    }

    #[test]
    fn folders_tags_dates_and_levels_under_levels() {
        let (t, rows) = tree_of("  levels:\n    - name: Client\n      source: folders\n    - name: Projet\n      source: folders\n      empty: false", vec![]);
        assert_eq!(kids(&t, 0), ["ACME (2)", "Zed (1)", "Sans valeur (1)"]);
        assert_eq!(kids(&t, t.nodes[0].children[0]), ["P1 (1)", "P2 (1)"]);
        // a node path and its reading
        let p2 = t.nodes[t.nodes[0].children[0]].children[1];
        assert_eq!(t.path_of(p2), "Client=ACME/Projet=P2");
        assert_eq!(t.find("Client=ACME/Projet=P2"), (p2, true));
        assert_eq!(t.find("acme/p2"), (p2, true));
        assert_eq!(t.find("ACME/Nope"), (t.nodes[0].children[0], false));
        assert_eq!(t.paths_of(p2, &rows).into_iter().collect::<Vec<_>>(), ["/r/ACME/P2/b.md"]);
        let (t, _) = tree_of("  levels:\n    - source: tags.children(\"Client\")\n      empty: false", vec![]);
        assert_eq!(kids(&t, 0), ["Actif (2)", "Archivé (1)"]);
        let (t, _) = tree_of("  levels:\n    - source: meta.Échéance\n      bucket: month\n      empty: false", vec![]);
        assert_eq!(kids(&t, 0), ["Mars 2026 (2)", "Mai 2026 (1)"]);
        let (t, _) = tree_of("  levels:\n    - source: meta.Responsable\n      sort: { property: node.count, direction: desc }\n      empty: false", vec![]);
        assert_eq!(kids(&t, 0), ["Marie (2)", "Paul (1)"]);
    }

    #[test]
    fn a_level_of_other_rows_matches_by_an_expression() {
        let people = vec![row("/p/Marie.md", vec![("Statut", V::Null)], &[]), row("/p/Paul.md", vec![("Statut", V::Null)], &[]), row("/p/Léa.md", vec![("Statut", V::Null)], &[])];
        let yaml = "  levels:\n    - name: Personne\n      source:\n        target: { roots: [\"/p\"] }\n      match: 'meta.Responsable == node.title'\n      hideEmpty: true\n    - name: Statut\n      source: meta.Statut\n      hideEmpty: true\n      empty: false";
        let (t, _) = tree_of(yaml, vec![people]);
        assert_eq!(kids(&t, 0), ["Marie (2)", "Paul (1)", "Sans valeur (1)"]);
        assert_eq!(kids(&t, t.nodes[0].children[0]), ["En cours (1)", "Fini (1)"]);
        assert!(t.warnings.is_empty(), "{:?}", t.warnings);
        // node.parent in a match
        let yaml = "  levels:\n    - source: meta.Responsable\n      empty: false\n    - source: meta.Statut\n      match: 'meta.Statut == node.value && meta.Responsable == node.parent.title'\n      hideEmpty: true\n      empty: false";
        let (t, _) = tree_of(yaml, vec![]);
        assert_eq!(kids(&t, t.nodes[0].children[0]), ["En cours (1)", "Fini (1)"]);
    }

    #[test]
    fn the_key_reads_and_says_what_is_wrong() {
        let mut w = vec![];
        assert!(parse(Some(&yaml_rust2::YamlLoader::load_from_str("levels: []").unwrap()[0]), &mut w).is_none());
        assert!(w[0].contains("sans niveau"));
        let text = "version: 1\nfolders:\n  name: Racine\n  showRows: false\n  default: A/B\n  views: { Section: [T] }\n  levels:\n    - name: Section\n      source: meta.S\n    - name: Sans source\nviews:\n  - type: table\n    name: T\n";
        let v = Vues::parse(text).unwrap();
        let f = v.folders.unwrap();
        assert_eq!((f.name.as_deref(), f.show_rows, f.default.as_deref(), f.levels.len()), (Some("Racine"), false, Some("A/B"), 1));
        assert_eq!(f.views_at(1), Some(&["T".to_owned()][..]));
        assert_eq!(f.views_at(0), None);
        assert!(v.warnings.iter().any(|w| w.contains("Sans source")), "{:?}", v.warnings);
        // escaped names
        let t = Tree::default();
        assert_eq!(split_escaped(&escape("a/b=c"), '/').len(), 1);
        assert_eq!(unescape(&escape("a/b=c")), "a/b=c");
        let _ = t;
    }
}
