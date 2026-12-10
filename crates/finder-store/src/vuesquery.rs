//! What a `.vues` view shows: the query compiled by `finder_notes::vues_query`, run on the database of the Finder, and
//! the rows completed with their meta properties and their tags. No drawing here: the application draws the result.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use finder_notes::meta::{MetaDef, MetaType};
use finder_notes::vues::Vues;
use finder_notes::vues_query::{self, compile, Ctx, Evaluator, Param, RowData, TagNode};
use rusqlite::types::Value;

use crate::tagstore::{key, TagStore};

/// What the query gave
pub struct Built {
    pub rows: Vec<RowData>,
    pub total: usize,
    pub ev: Evaluator,
    pub errors: Vec<String>,
    pub defs: Vec<MetaDef>,
    pub tags: Vec<TagNode>,
    /// the key it was built for: (hash of the text, view, version of the store, data_version of the database)
    pub key: (u64, usize, u64, i64),
    pub at: Instant,
    /// grows at each build: the views redraw their caches when it changes
    pub version: u64,
}

/// The `data_version` of the database: it moves when another program writes it
pub fn data_version(store: Option<&TagStore>) -> i64 {
    store.and_then(|s| s.db.query_row("PRAGMA data_version", [], |r| r.get(0)).ok()).unwrap_or(0)
}

pub fn build(store: Option<&TagStore>, text: &str, path: &Path, view: usize, key_of: (u64, usize, u64, i64), version: u64) -> Built {
    let mut built = Built {
        rows: vec![],
        total: 0,
        ev: Evaluator::new(&Vues::default(), &empty_ctx(&[], &[], path)),
        errors: vec![],
        defs: vec![],
        tags: vec![],
        key: key_of,
        at: Instant::now(),
        version,
    };
    let Some(store) = store else {
        built.errors.push("Base des étiquettes introuvable".into());
        return built;
    };
    let vues = match Vues::parse(text) {
        Ok(v) => v,
        Err(_) => return built, // the view shows the error of the file
    };
    built.defs = store.meta_defs();
    built.tags = store.all().into_iter().map(|t| TagNode { id: t.id, name: t.name, parent: t.parent, color: t.color }).collect();
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let roots: Vec<String> = vues.resolve_roots(&dir, home.as_deref()).iter().map(|r| key(r)).collect();
    let ctx = Ctx {
        file: &path,
        roots,
        sep: std::path::MAIN_SEPARATOR,
        fold_paths: cfg!(windows),
        defs: &built.defs,
        tags: &built.tags,
        now: chrono::Local::now().naive_local(),
        force_residual: false,
    };
    let query = compile(&vues, view, &ctx);
    built.errors = query.errors.clone();
    let rows = match run(store, &query, &ctx) {
        Ok(rows) => rows,
        Err(e) => {
            built.errors.push(format!("Requête refusée : {e}"));
            vec![]
        }
    };
    let ev = Evaluator::new(&vues, &ctx);
    let done = query.finish(rows, &ev);
    built.errors.extend(done.errors);
    built.total = done.total;
    built.rows = done.rows;
    built.ev = ev;
    built
}

pub fn empty_ctx<'a>(defs: &'a [MetaDef], tags: &'a [TagNode], file: &'a Path) -> Ctx<'a> {
    Ctx { file, roots: vec![], sep: std::path::MAIN_SEPARATOR, fold_paths: false, defs, tags, now: chrono::Local::now().naive_local(), force_residual: false }
}

fn to_value(p: &Param) -> Value {
    match p {
        Param::Null => Value::Null,
        Param::Int(i) => Value::Integer(*i),
        Param::Real(r) => Value::Real(*r),
        Param::Text(t) => Value::Text(t.clone()),
    }
}

fn to_param(v: Value) -> Param {
    match v {
        Value::Integer(i) => Param::Int(i),
        Value::Real(r) => Param::Real(r),
        Value::Text(t) => Param::Text(t),
        _ => Param::Null,
    }
}

/// The folder and then every folder above a stored path, the path first
fn ancestors(path: &str, sep: char) -> Vec<&str> {
    let mut out = vec![path];
    let mut p = path;
    while let Some((up, _)) = p.rsplit_once(sep) {
        if up.is_empty() {
            break;
        }
        out.push(up);
        p = up;
    }
    out
}

/// Runs the query and fills the metas and the tags of the rows (the two tables are read once)
fn run(store: &TagStore, q: &vues_query::Query, ctx: &Ctx) -> Result<Vec<RowData>, String> {
    let mut statement = store.db.prepare(&q.sql).map_err(|e| e.to_string())?;
    let columns = vues_query::SELECT_COLUMNS.len();
    let raw: Vec<Vec<Param>> = statement
        .query_map(rusqlite::params_from_iter(q.params.iter().map(to_value)), |r| (0..columns).map(|i| r.get::<_, Value>(i).map(to_param)).collect())
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let mut values: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    if let Ok(mut s) = store.db.prepare("SELECT path, def_id, value FROM meta_values") {
        if let Ok(rows) = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))) {
            for (path, def, value) in rows.flatten() {
                values.entry(path).or_default().push((def, value));
            }
        }
    }
    let mut items: HashMap<String, Vec<i64>> = HashMap::new();
    if let Ok(mut s) = store.db.prepare("SELECT path, tag_id FROM items") {
        if let Ok(rows) = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
            for (path, tag) in rows.flatten() {
                items.entry(path).or_default().push(tag);
            }
        }
    }
    let tag_paths: HashMap<i64, String> = ctx.tags.iter().filter_map(|t| Some((t.id, ctx.tag_path(t.id)?))).collect();
    let parent_of: HashMap<i64, Option<i64>> = ctx.tags.iter().map(|t| (t.id, t.parent)).collect();
    let mut out = Vec::with_capacity(raw.len());
    for cols in raw {
        let Some(mut row) = RowData::from_columns(&cols) else { continue };
        let above = ancestors(&row.path, ctx.sep);
        for d in ctx.defs {
            if d.ty == MetaType::Formula {
                row.metas.push((d.name.clone(), finder_notes::base_expr::V::Str(row.name.clone())));
                continue;
            }
            // a property that is not passed on is read on the row only
            let reach = if d.config.no_inherit { &above[..1] } else { &above[..] };
            let found = reach.iter().find_map(|a| values.get(*a).and_then(|v| v.iter().find(|(id, _)| *id == d.id)).map(|(_, t)| t));
            row.metas.push((d.name.clone(), found.map_or(finder_notes::base_expr::V::Null, |t| vues_query::meta_value(d, t))));
        }
        row.own_tags = items.get(&row.path).into_iter().flatten().filter_map(|i| tag_paths.get(i).cloned()).collect();
        let mut all: Vec<String> = vec![];
        for a in &above {
            for id in items.get(*a).into_iter().flatten() {
                let mut at = Some(*id);
                let mut guard = 0;
                while let Some(i) = at {
                    if let Some(p) = tag_paths.get(&i) {
                        if !all.contains(p) {
                            all.push(p.clone());
                        }
                    }
                    guard += 1;
                    at = if guard > 64 { None } else { parent_of.get(&i).copied().flatten() };
                }
            }
        }
        row.tags = all;
        out.push(row);
    }
    Ok(out)
}

