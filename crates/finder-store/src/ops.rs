//! The tags and the meta properties read and changed by name, for `finder-ctl` and its MCP server: a tag is its path in
//! the tree (`Travail/Facture`), a property its name, an option of a list its label, a date is typed as in the app
//! (`15/03/2026`, `2026-03-15`, `demain`). Every change goes through the methods of [`TagStore`], so a value put on a
//! note is also written to its front matter, and the app sees it (it follows `PRAGMA data_version`).
//!
//! A [`Batch`] is checked whole before anything is written: it runs once without writing (what a `dry_run` returns),
//! and only when every operation is valid does it run again in one transaction.

use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};

use finder_notes::meta::{self, ListMode, MetaDef, MetaType, Resolved};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::indexquery::{self, IndexFilters, Kind, MetaCriterion, MetaOp};
use crate::tagstore::{key, How, Tag, TagStore, NEW_TAG_COLORS};
use crate::text::fold;

pub type Result<T> = std::result::Result<T, String>;

// the paths

/// A path given by the person: `~` is the home folder, a relative path starts from the current folder, `.` and `..`
/// are resolved on the text (the links are not followed: the app keeps the paths as they are shown)
pub fn normalize(text: &str) -> PathBuf {
    let text = text.trim();
    let home = || std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
    let raw = if text == "~" {
        home()
    } else if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        home().join(rest)
    } else {
        PathBuf::from(text)
    };
    let absolute = if raw.is_absolute() { raw } else { std::env::current_dir().unwrap_or_default().join(raw) };
    let mut out = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().len() > 1 {
        if let Some(t) = out.to_str().map(|t| t.trim_end_matches(['/', '\\']).to_owned()) {
            if !t.is_empty() {
                return PathBuf::from(t);
            }
        }
    }
    out
}

/// The paths given, normalized; a path that is not on the disk is refused unless `allow_missing`
fn paths_of(texts: &[String], allow_missing: bool) -> Result<Vec<PathBuf>> {
    if texts.is_empty() {
        return Err("aucun chemin donné".into());
    }
    texts
        .iter()
        .map(|t| {
            let p = normalize(t);
            if allow_missing || p.exists() { Ok(p) } else { Err(format!("chemin introuvable: {}", p.display())) }
        })
        .collect()
}

// the tags

fn tag_path(all: &[Tag], id: i64) -> String {
    let mut names = Vec::new();
    let mut at = Some(id);
    while let Some(t) = at.and_then(|i| all.iter().find(|t| t.id == i)) {
        names.push(t.name.clone());
        at = t.parent;
        if names.len() > 64 {
            break;
        }
    }
    names.reverse();
    names.join("/")
}

/// The tag a text names: its whole path (`Travail/Facture`, case ignored), or a single name found once in the tree
fn find_tag(all: &[Tag], text: &str) -> Result<Option<i64>> {
    let parts = TagStore::split_path(text);
    if parts.is_empty() {
        return Err("nom de tag vide".into());
    }
    let mut parent = None;
    let mut found = true;
    for part in &parts {
        match all.iter().find(|t| t.parent == parent && fold(&t.name) == fold(part)) {
            Some(t) => parent = Some(t.id),
            None => {
                found = false;
                break;
            }
        }
    }
    if found {
        return Ok(parent);
    }
    if parts.len() == 1 {
        let same: Vec<&Tag> = all.iter().filter(|t| fold(&t.name) == fold(&parts[0])).collect();
        match same.as_slice() {
            [one] => return Ok(Some(one.id)),
            [] => {}
            many => {
                let paths: Vec<String> = many.iter().map(|t| tag_path(all, t.id)).collect();
                return Err(format!("tag ambigu «{text}»: {}; donne son chemin", paths.join(", ")));
            }
        }
    }
    Ok(None)
}

fn how_name(how: How) -> &'static str {
    match how {
        How::Own => "own",
        How::Folder => "folder",
        How::Parent => "parent",
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct TagInfo {
    pub id: i64,
    /// the names from the top level, `Travail/Facture`
    pub path: String,
    pub name: String,
    pub color: String,
    pub depth: usize,
    /// how many files and folders have it put on them (its own items)
    pub items: usize,
}

/// Every tag, in the order of the tree
pub fn tags(store: &TagStore) -> Vec<TagInfo> {
    let all = store.all();
    let mut counts: HashMap<i64, usize> = HashMap::new();
    if let Ok(mut statement) = store.db.prepare("SELECT tag_id, COUNT(*) FROM items WHERE path NOT IN (SELECT path FROM gone) GROUP BY tag_id") {
        if let Ok(rows) = statement.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
            counts.extend(rows.flatten().map(|(t, n)| (t, n as usize)));
        }
    }
    all.iter()
        .map(|t| TagInfo { id: t.id, path: tag_path(&all, t.id), name: t.name.clone(), color: t.color.clone(), depth: t.depth, items: counts.get(&t.id).copied().unwrap_or(0) })
        .collect()
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ItemTag {
    pub tag: String,
    /// `own` (put on the item), `folder` (put on a folder that holds it), `parent` (the parent of another tag)
    pub how: &'static str,
}

#[derive(Serialize, Debug, Clone)]
pub struct ItemTags {
    pub path: String,
    pub tags: Vec<ItemTag>,
}

/// The tags of items: their own ones, or with `effective` also those of their folders and the parents of the tags
pub fn tags_of(store: &TagStore, paths: &[String], effective: bool) -> Result<Vec<ItemTags>> {
    let all = store.all();
    let order: HashMap<i64, usize> = all.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    paths_of(paths, true)?
        .into_iter()
        .map(|p| {
            let mut found: Vec<(i64, How)> = if effective { store.effective(&p).into_iter().collect() } else { store.own(&p).into_iter().map(|t| (t, How::Own)).collect() };
            found.sort_by_key(|(t, _)| order.get(t).copied().unwrap_or(usize::MAX));
            Ok(ItemTags { path: key(&p), tags: found.into_iter().map(|(t, how)| ItemTag { tag: tag_path(&all, t), how: how_name(how) }).collect() })
        })
        .collect()
}

/// The files and folders a tag is put on. Without `exact`, the tags under it count too (`Travail` finds what has
/// `Travail/Facture`). The items of a tagged folder are not listed: they have the tag by the folder
pub fn tagged(store: &TagStore, tag: &str, exact: bool) -> Result<Vec<String>> {
    let all = store.all();
    let id = find_tag(&all, tag)?.ok_or_else(|| format!("tag inconnu: {tag}"))?;
    if !exact {
        return Ok(store.tagged_with(id));
    }
    let mut statement = store.db.prepare("SELECT path FROM items WHERE tag_id = ? AND path NOT IN (SELECT path FROM gone) ORDER BY path").map_err(|e| e.to_string())?;
    let rows = statement.query_map(params![id], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

// the properties

#[derive(Serialize, Debug, Clone)]
pub struct PropInfo {
    pub id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub ty: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// a list: `closed` takes only its options, `open` adds a new label it is given
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<&'static str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// the shared list it takes its options from
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_list: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// a number: `plain`, `rating` or `duration`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<&'static str>,
    /// a date: with a time of day, and as a range (start → end)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub time: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub range: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub formula: String,
    /// the items of a folder get its value
    pub inherit: bool,
    /// how many items hold a value of their own
    pub usage: usize,
}

/// Every property, in its order
pub fn props(store: &TagStore) -> Vec<PropInfo> {
    let lists: HashMap<i64, String> = store.meta_lists().into_iter().map(|(id, name, _)| (id, name)).collect();
    store
        .meta_defs()
        .iter()
        .map(|d| PropInfo {
            id: d.id,
            name: d.name.clone(),
            ty: d.ty.name(),
            description: d.description.clone(),
            group: d.config.group.clone(),
            list: (d.ty == MetaType::Choice).then_some(if d.config.mode == ListMode::Open { "open" } else { "closed" }),
            multiple: d.is_multiple(),
            options: if d.ty == MetaType::Choice { d.config.options.iter().map(|o| o.label.clone()).collect() } else { vec![] },
            shared_list: d.config.list.and_then(|l| lists.get(&l).cloned()),
            unit: d.config.unit.clone(),
            format: (d.ty == MetaType::Number).then_some(match d.config.number_format {
                meta::NumberFormat::Plain => "plain",
                meta::NumberFormat::Rating => "rating",
                meta::NumberFormat::Duration => "duration",
            }),
            time: d.ty == MetaType::Date && d.config.time,
            range: d.ty == MetaType::Date && d.config.range,
            formula: if d.ty == MetaType::Formula { d.config.formula.clone() } else { String::new() },
            inherit: !d.config.no_inherit,
            usage: store.meta_usage(d.id),
        })
        .collect()
}

fn find_def<'a>(defs: &'a [MetaDef], name: &str) -> Result<&'a MetaDef> {
    let wanted = fold(name.trim());
    defs.iter().find(|d| fold(&d.name) == wanted).ok_or_else(|| {
        let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
        format!("propriété inconnue «{name}» (propriétés: {})", names.join(", "))
    })
}

/// A stored value as the person reads it (a date by the configuration of the property)
pub fn shown(def: &MetaDef, stored: &str) -> String {
    match def.ty {
        MetaType::Date => meta::date_label(def, stored),
        _ => meta::display(def, stored),
    }
}

fn day_text(def: &MetaDef, seconds: f64) -> String {
    meta::date_label(def, &(seconds.floor() as i64).to_string())
}

#[derive(Serialize, Debug, Clone)]
pub struct PropValue {
    pub property: String,
    /// the value as the app shows it
    pub value: String,
    /// what the base holds (an option is its id, a date its seconds); none for a summary or a formula
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored: Option<String>,
    /// `own`, `inherited` (from a folder above), `summary` (a folder: the values below it) or `formula`
    pub how: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ItemProps {
    pub path: String,
    pub values: Vec<PropValue>,
}

/// The values of the properties on items: their own ones, or with `resolved` what the app shows (inherited from a
/// folder, the summary of a folder, the formulas)
pub fn props_of(store: &TagStore, paths: &[String], resolved: bool) -> Result<Vec<ItemProps>> {
    let defs = store.meta_defs();
    let sep = std::path::MAIN_SEPARATOR;
    let mut all: HashMap<i64, BTreeMap<String, String>> = HashMap::new();
    let mut out = vec![];
    for p in paths_of(paths, true)? {
        let k = key(&p);
        let mut values = vec![];
        let mut texts: HashMap<String, String> = HashMap::new();
        if !resolved {
            let own = store.meta_values_of(&p);
            for d in &defs {
                if let Some(v) = own.get(&d.id) {
                    values.push(PropValue { property: d.name.clone(), value: shown(d, v), stored: Some(v.clone()), how: "own", from: None });
                }
            }
        } else {
            for d in defs.iter().filter(|d| d.ty != MetaType::Formula) {
                let stored = all.entry(d.id).or_insert_with(|| store.meta_all(d.id));
                let r = meta::resolve_scoped(stored, &k, sep, || p.is_dir(), &|_, _| None, d.config.scope());
                let text = meta::resolved_text(d, &r, &|s| day_text(d, s));
                let value = match &r {
                    Resolved::Own(v) => PropValue { property: d.name.clone(), value: text.clone(), stored: Some(v.clone()), how: "own", from: None },
                    Resolved::Inherited { value, from } => PropValue { property: d.name.clone(), value: text.clone(), stored: Some(value.clone()), how: "inherited", from: Some(from.clone()) },
                    Resolved::Summary(_) => PropValue { property: d.name.clone(), value: text.clone(), stored: None, how: "summary", from: None },
                    Resolved::None => continue,
                };
                texts.insert(fold(&d.name), text);
                values.push(value);
            }
            for d in defs.iter().filter(|d| d.ty == MetaType::Formula) {
                let text = meta::eval_formula(&d.config.formula, &|name| texts.get(&fold(name)).cloned().or_else(|| meta::file_var(&p, name)));
                if !text.trim().is_empty() {
                    values.push(PropValue { property: d.name.clone(), value: text, stored: None, how: "formula", from: None });
                }
            }
            // in the order of the properties
            let order: HashMap<&str, usize> = defs.iter().enumerate().map(|(i, d)| (d.name.as_str(), i)).collect();
            values.sort_by_key(|v| order.get(v.property.as_str()).copied().unwrap_or(usize::MAX));
        }
        out.push(ItemProps { path: k, values });
    }
    Ok(out)
}

/// What a property takes, for an agent about to write it: its definition, the formats it reads with examples, what to
/// know, and values already in the base
#[derive(Serialize, Debug, Clone)]
pub struct PropHelp {
    pub property: PropInfo,
    /// how a value is written, with examples that this property reads
    pub accepts: Vec<String>,
    pub examples: Vec<Json>,
    pub notes: Vec<String>,
    /// some values of the base, as the app shows them, the most used first
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub in_use: Vec<String>,
}

/// The examples of values a property reads (each one is read by `parse_input`, a test checks it)
fn examples_for(def: &MetaDef) -> (Vec<String>, Vec<Json>) {
    use serde_json::json;
    let c = &def.config;
    match def.ty {
        MetaType::Text => (vec!["any text".into()], vec![json!("Dupont SA")]),
        MetaType::LongText => (vec!["any text, several lines allowed".into()], vec![json!("ligne 1\nligne 2")]),
        MetaType::Number => match c.number_format {
            meta::NumberFormat::Duration => (
                vec!["a duration: 1h30, 90 min, 1:30, 2 j; a number alone is minutes".into()],
                vec![json!("1h30"), json!("90 min"), json!(45)],
            ),
            meta::NumberFormat::Rating => (
                vec![format!("a note from 0 to {}: a number, or as many stars", c.max_stars())],
                vec![json!(4), json!("★★★")],
            ),
            meta::NumberFormat::Plain => (
                vec![format!("a number, comma or point{}", if c.unit.is_empty() { String::new() } else { format!(" (the unit {} is shown, not typed)", c.unit) })],
                vec![json!(12), json!("1200,5")],
            ),
        },
        MetaType::Bool => (vec!["true / false, oui / non".into()], vec![json!(true), json!("non")]),
        MetaType::Date => match (c.range, c.time) {
            (true, true) => (
                vec!["a date with a time, or a range: start → end".into()],
                vec![json!("15/03/2026 à 14:00"), json!("12/03/2026 14:30 → 20/03/2026 18:00")],
            ),
            (true, false) => (
                vec!["a day, or a range: 12/03/2026 au 20/03/2026".into()],
                vec![json!("15/03/2026"), json!("12/03/2026 au 20/03/2026"), json!("2026-03-15")],
            ),
            (false, true) => (vec!["a day with a time".into()], vec![json!("15/03/2026 à 14:00"), json!("2026-03-15T14:00"), json!("demain à 9h")]),
            (false, false) => (vec!["a day: dd/mm/yyyy, yyyy-mm-dd, or words (demain, lundi prochain)".into()], vec![json!("15/03/2026"), json!("2026-03-15"), json!("demain")]),
        },
        MetaType::Choice => {
            let labels: Vec<&str> = c.options.iter().map(|o| o.label.as_str()).take(2).collect();
            let first = labels.first().copied().unwrap_or("Option");
            let mut accepts = vec![format!("the label of an option ({}), case ignored", if c.mode == ListMode::Open { "open list: a new label joins it" } else { "closed list: create_options to add one" })];
            let examples = if c.multiple {
                accepts.push("several: an array of labels, or labels separated by commas; mode add / remove changes some of them".into());
                vec![json!(labels), json!(labels.join(", "))]
            } else {
                vec![json!(first)]
            };
            (accepts, examples)
        }
        MetaType::Formula => (vec!["nothing: a formula is computed".into()], vec![]),
    }
}

/// What one property takes, with examples and some values of the base
pub fn prop_help(store: &TagStore, name: &str) -> Result<PropHelp> {
    let defs = store.meta_defs();
    let def = find_def(&defs, name)?.clone();
    let property = props(store).into_iter().find(|p| p.id == def.id).ok_or("propriété introuvable")?;
    let (accepts, examples) = examples_for(&def);
    let mut notes = vec![];
    if def.config.no_inherit {
        notes.push("a value on a folder is NOT passed on to what it holds".to_owned());
    } else {
        notes.push("a value on a folder is inherited by what it holds; set it on the folder to give it to all".to_owned());
    }
    if def.ty == MetaType::Formula {
        notes.push(format!("template: {}; variables: filename, stem, ext, parent, path, size, modified and the other properties", def.config.formula));
    }
    if def.config.link != meta::LinkKind::None {
        notes.push(format!("the values are {} the app can open", match def.config.link {
            meta::LinkKind::Email => "mail addresses",
            meta::LinkKind::Url => "web addresses",
            meta::LinkKind::Tel => "phone numbers",
            _ => "files (a path or the name of a note)",
        }));
    }
    if def.config.color {
        notes.push("the value is a color #rrggbb".to_owned());
    }
    if property.shared_list.is_some() {
        notes.push("its options are those of a shared list: an option added here is added to the other properties of the list".to_owned());
    }
    if !def.description.is_empty() {
        notes.push(format!("description: {}", def.description));
    }
    // the values used most
    let mut counts: HashMap<String, usize> = HashMap::new();
    for v in store.meta_all(def.id).values() {
        if def.ty == MetaType::Choice {
            for id in meta::decode_ids(v) {
                if let Some(l) = def.config.label_of(id) {
                    *counts.entry(l.to_owned()).or_default() += 1;
                }
            }
        } else {
            *counts.entry(shown(&def, v)).or_default() += 1;
        }
    }
    let mut in_use: Vec<(String, usize)> = counts.into_iter().collect();
    in_use.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let in_use = in_use.into_iter().take(12).map(|(v, n)| format!("{} ({n})", v.lines().next().unwrap_or("").chars().take(60).collect::<String>())).collect();
    Ok(PropHelp { property, accepts, examples, notes, in_use })
}

// the search

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct FindQuery {
    /// a part of the name, case and accents ignored
    pub name: String,
    /// the folder searched with its sub-folders (the whole index when none)
    pub under: Option<String>,
    /// `all`, `files`, `folders`, `pdf`, `image`
    pub kind: Option<String>,
    /// the items that have this tag (put on them, on a folder above, or a tag under it)
    pub tag: Option<String>,
    /// conditions on the properties: `Statut=Validé`, `Montant>=100`, `Échéance<=31/12/2026`, `Client~dupont`
    /// (contains), `Statut` (has a value), `!Statut` (has none)
    #[serde(rename = "where")]
    pub conditions: Vec<String>,
    /// the most rows (200 when 0)
    pub limit: usize,
}

#[derive(Serialize, Debug, Clone)]
pub struct Found {
    pub path: String,
    pub is_dir: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    /// the modification date, `2026-03-15 14:30`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct FindResult {
    pub rows: Vec<Found>,
    /// more rows than the limit
    pub more: bool,
}

fn criterion(defs: &[MetaDef], text: &str) -> Result<MetaCriterion> {
    let t = text.trim();
    if let Some(name) = t.strip_prefix('!') {
        let d = find_def(defs, name)?;
        return Ok(MetaCriterion { def: d.id, ty: d.ty, op: MetaOp::Missing, text: String::new() });
    }
    let found = [("~", MetaOp::Contains), (">=", MetaOp::AtLeast), ("<=", MetaOp::AtMost), ("=", MetaOp::Equals)]
        .into_iter()
        .filter_map(|(sign, op)| t.find(sign).map(|at| (at, sign, op)))
        .min_by_key(|(at, sign, _)| (*at, usize::MAX - sign.len()));
    let Some((at, sign, mut op)) = found else {
        let d = find_def(defs, t)?;
        return Ok(MetaCriterion { def: d.id, ty: d.ty, op: MetaOp::Has, text: String::new() });
    };
    let d = find_def(defs, &t[..at])?;
    let mut value = t[at + sign.len()..].trim().to_owned();
    match (d.ty, op) {
        (MetaType::Choice, MetaOp::Equals) => {
            value = d.config.find(&value).ok_or_else(|| format!("«{value}» n'est pas une option de «{}» ({})", d.name, labels(d)))?.to_string();
        }
        (MetaType::Bool, MetaOp::Equals) => {
            op = match meta::parse_input(&mut d.clone(), &value, today()).as_deref() {
                Some("1") => MetaOp::Yes,
                Some("0") => MetaOp::No,
                _ => return Err(format!("«{value}» n'est pas oui ou non")),
            };
        }
        (MetaType::Date, _) => value = iso_to_french(&value),
        _ => {}
    }
    if !MetaOp::for_type(d.ty).contains(&op) && !matches!(op, MetaOp::Yes | MetaOp::No) {
        return Err(format!("la condition «{t}» ne s'applique pas à une propriété de type {}", d.ty.name()));
    }
    Ok(MetaCriterion { def: d.id, ty: d.ty, op, text: value })
}

fn labels(d: &MetaDef) -> String {
    d.config.options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>().join(", ")
}

/// Searches the index of the app (the table `files`: the folders shown or indexed) by name, kind, tag and properties
pub fn find(store: &TagStore, q: &FindQuery) -> Result<FindResult> {
    let defs = store.meta_defs();
    let limit = if q.limit == 0 { 200 } else { q.limit };
    let kind = match q.kind.as_deref().map(|k| k.trim().to_lowercase()).as_deref() {
        None | Some("") | Some("all") => Kind::All,
        Some("files") | Some("file") => Kind::Files,
        Some("folders") | Some("folder") | Some("dirs") => Kind::Folders,
        Some("pdf") => Kind::Pdf,
        Some("image") | Some("images") => Kind::Image,
        Some(other) => return Err(format!("genre inconnu «{other}» (all, files, folders, pdf, image)")),
    };
    let filters = IndexFilters { query: q.name.clone(), whole_index: true, kind, meta: q.conditions.iter().map(|c| criterion(&defs, c)).collect::<Result<_>>()?, ..Default::default() };
    let under = q.under.as_deref().map(normalize);
    // the scopes searched: the folder asked, or each item that has the tag (within that folder)
    let scopes: Vec<Option<PathBuf>> = match &q.tag {
        None => vec![under.clone()],
        Some(tag) => {
            let roots = tagged(store, tag, false)?;
            let inside = |p: &Path| under.as_ref().is_none_or(|u| p.starts_with(u));
            let mut scopes: Vec<Option<PathBuf>> = roots.iter().map(PathBuf::from).filter(|p| inside(p)).map(Some).collect();
            // a tagged folder above the folder asked: everything in it has the tag
            if let Some(u) = &under {
                if roots.iter().any(|r| u.starts_with(r)) {
                    scopes = vec![Some(u.clone())];
                }
            }
            scopes
        }
    };
    indexquery::register_fold(&store.db).map_err(|e| e.to_string())?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let mut seen = std::collections::HashSet::new();
    let mut rows = vec![];
    let mut more = false;
    for scope in scopes {
        let (found, over, _) = indexquery::run(&store.db, &filters, scope.as_deref(), now).map_err(|e| e.to_string())?;
        more |= over;
        for r in found {
            let path = r.path.to_string_lossy().into_owned();
            if seen.insert(path.clone()) {
                let modified = r.modified.and_then(|s| chrono::DateTime::from_timestamp(s as i64, 0)).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string());
                rows.push(Found { path, is_dir: r.is_dir, size: r.size.filter(|_| !r.is_dir), modified });
            }
        }
    }
    // a tagged item the index does not hold yet is found all the same when only the tag is asked
    if let Some(tag) = q.tag.as_ref().filter(|_| q.name.trim().is_empty() && kind == Kind::All && q.conditions.is_empty()) {
        for root in tagged(store, tag, false)? {
            let p = PathBuf::from(&root);
            if under.as_ref().is_none_or(|u| p.starts_with(u)) && seen.insert(root.clone()) {
                rows.push(Found { path: root, is_dir: p.is_dir(), size: None, modified: None });
            }
        }
    }
    rows.sort_by(|a, b| a.path.cmp(&b.path));
    if rows.len() > limit {
        rows.truncate(limit);
        more = true;
    }
    Ok(FindResult { rows, more })
}

// the changes

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// `2026-03-15` (and `2026-03-15 14:30`, `2026-03-15T14:30`) as the app reads a date: `15/03/2026`
fn iso_to_french(text: &str) -> String {
    let t = text.trim();
    let (Some(day), Some(rest)) = (t.get(..10), t.get(10..)) else { return t.to_owned() };
    match chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") {
        Ok(d) => {
            let rest = rest.trim_start_matches(['T', ' ']);
            let time = rest.get(..5).filter(|r| chrono::NaiveTime::parse_from_str(r, "%H:%M").is_ok());
            match time {
                Some(time) => format!("{} à {time}", d.format("%d/%m/%Y")),
                None if rest.is_empty() => d.format("%d/%m/%Y").to_string(),
                None => t.to_owned(),
            }
        }
        Err(_) => t.to_owned(),
    }
}

/// How `set` treats the options of a list that takes several
#[derive(Deserialize, Serialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SetMode {
    /// the value given replaces the one there
    #[default]
    Replace,
    /// the options given join those there
    Add,
    /// the options given leave those there
    Remove,
}

/// One operation of a batch
#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    /// puts tags on items; `create` makes the tags that do not exist (with the levels above them)
    Tag {
        paths: Vec<String>,
        tags: Vec<String>,
        #[serde(default)]
        create: bool,
    },
    /// takes own tags off items
    Untag { paths: Vec<String>, tags: Vec<String> },
    /// puts values on items: `{"Statut": "Validé", "Montant": 120, "Thèmes": ["a", "b"], "Note": null}` (null removes)
    Set {
        paths: Vec<String>,
        values: serde_json::Map<String, Json>,
        /// a closed list gets the labels it does not have yet (an open list always does)
        #[serde(default)]
        create_options: bool,
        #[serde(default)]
        mode: SetMode,
    },
    /// removes the own values of properties from items
    Unset { paths: Vec<String>, properties: Vec<String> },
    CreateTag {
        tag: String,
        #[serde(default)]
        color: Option<String>,
    },
    RenameTag { tag: String, name: String },
    /// puts a tag under another one (`parent` none or empty: at the top level)
    MoveTag {
        tag: String,
        #[serde(default)]
        parent: Option<String>,
    },
    RecolorTag { tag: String, color: String },
    /// deletes a tag and takes it off its items; the tags under it go up a level
    DeleteTag { tag: String },
    CreateProperty {
        name: String,
        /// text, longtext, number, bool, date, choice, formula
        #[serde(rename = "type")]
        ty: String,
        #[serde(default)]
        description: String,
        /// choice: its options, whether it takes several, whether it is open (takes new labels)
        #[serde(default)]
        options: Vec<String>,
        #[serde(default)]
        multiple: bool,
        #[serde(default)]
        open: bool,
        /// number: the unit shown after it
        #[serde(default)]
        unit: String,
        /// date: with a time of day / as a range
        #[serde(default)]
        time: bool,
        #[serde(default)]
        range: bool,
        /// formula: the template, `{filename} {Statut}`
        #[serde(default)]
        formula: String,
    },
    AddOption { property: String, option: String },
    RenameOption { property: String, option: String, to: String },
    /// the items that had `from` get `into`, and `from` leaves the list
    MergeOption { property: String, from: String, into: String },
    /// the option leaves the list and the values that held it
    RemoveOption { property: String, option: String },
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Batch {
    #[serde(default)]
    pub dry_run: bool,
    /// paths that are not on the disk are taken (a file gone, a path the base still knows)
    #[serde(default)]
    pub allow_missing: bool,
    pub ops: Vec<Op>,
}

/// One change made (or that a dry run would make)
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum Change {
    TagCreated { tag: String },
    Tagged { path: String, tag: String },
    Untagged { path: String, tag: String },
    TagRenamed { tag: String, to: String },
    TagMoved { tag: String, parent: Option<String> },
    TagRecolored { tag: String, color: String },
    TagDeleted { tag: String, items: usize },
    PropertyCreated { property: String, #[serde(rename = "type")] ty: String },
    OptionAdded { property: String, option: String },
    OptionRenamed { property: String, option: String, to: String },
    OptionMerged { property: String, from: String, into: String, items: usize },
    OptionRemoved { property: String, option: String, items: usize },
    ValueSet { path: String, property: String, value: String, #[serde(skip_serializing_if = "Option::is_none")] previous: Option<String> },
    ValueRemoved { path: String, property: String, previous: String },
}

#[derive(Serialize, Debug, Clone)]
pub struct Report {
    pub dry_run: bool,
    pub changes: Vec<Change>,
    /// operations that changed nothing (a tag already there, the same value)
    pub unchanged: usize,
    /// the notes whose front matter could not take a value
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Runs a batch: checked whole without writing first; then, unless `dry_run`, written in one transaction
pub fn apply(store: &mut TagStore, batch: &Batch) -> Result<Report> {
    let mut check = Session::new(store, true, batch.allow_missing);
    for (i, op) in batch.ops.iter().enumerate() {
        check.run(op).map_err(|e| if batch.ops.len() > 1 { format!("opération {}: {e}", i + 1) } else { e })?;
    }
    if batch.dry_run {
        return Ok(check.report());
    }
    store.db.execute_batch("BEGIN IMMEDIATE").map_err(|e| format!("la base est occupée: {e}"))?;
    let mut write = Session::new(store, false, batch.allow_missing);
    let mut failed = None;
    for (i, op) in batch.ops.iter().enumerate() {
        if let Err(e) = write.run(op) {
            failed = Some(format!("opération {}: {e}", i + 1));
            break;
        }
    }
    let mut report = write.report();
    if let Some(e) = failed {
        let _ = store.db.execute_batch("ROLLBACK");
        return Err(e);
    }
    store.db.execute_batch("COMMIT").map_err(|e| e.to_string())?;
    store.changed();
    report.warnings.extend(store.take_sync_errors());
    Ok(report)
}

/// The state of a batch running: the tags and properties as the operations before left them (a dry run makes them in
/// memory, with negative ids)
struct Session<'a> {
    store: &'a mut TagStore,
    dry: bool,
    allow_missing: bool,
    tags: Vec<Tag>,
    defs: Vec<MetaDef>,
    next_fake: i64,
    changes: Vec<Change>,
    unchanged: usize,
    /// a dry run: the own values it would leave, by (path, property)
    values: HashMap<(String, i64), Option<String>>,
    /// a dry run: the own tags it would leave
    tagged: HashMap<(String, i64), bool>,
}

impl<'a> Session<'a> {
    fn new(store: &'a mut TagStore, dry: bool, allow_missing: bool) -> Self {
        let tags = store.all();
        let defs = store.meta_defs();
        Session { store, dry, allow_missing, tags, defs, next_fake: -1, changes: vec![], unchanged: 0, values: HashMap::new(), tagged: HashMap::new() }
    }

    fn report(&self) -> Report {
        Report { dry_run: self.dry, changes: self.changes.clone(), unchanged: self.unchanged, warnings: vec![] }
    }

    fn fake(&mut self) -> i64 {
        self.next_fake -= 1;
        self.next_fake + 1
    }

    fn path_of(&self, id: i64) -> String {
        tag_path(&self.tags, id)
    }

    fn tag_id(&self, text: &str) -> Result<i64> {
        find_tag(&self.tags, text)?.ok_or_else(|| format!("tag inconnu: {text} (create pour le créer)"))
    }

    /// The tag at a path, made with the levels above it that are missing
    fn tag_or_create(&mut self, text: &str, color: Option<&str>) -> Result<i64> {
        if let Some(id) = find_tag(&self.tags, text)? {
            return Ok(id);
        }
        let parts = TagStore::split_path(text);
        let mut parent: Option<i64> = None;
        for (i, part) in parts.iter().enumerate() {
            if let Some(t) = self.tags.iter().find(|t| t.parent == parent && fold(&t.name) == fold(part)) {
                parent = Some(t.id);
                continue;
            }
            let last = i + 1 == parts.len();
            let color = color.filter(|_| last).map(str::to_owned).unwrap_or_else(|| NEW_TAG_COLORS[self.tags.len() % NEW_TAG_COLORS.len()].to_owned());
            let id = if self.dry { self.fake() } else { self.store.create(part, &color, parent).ok_or_else(|| format!("le tag «{part}» n'a pas pu être créé"))? };
            let depth = parent.and_then(|p| self.tags.iter().find(|t| t.id == p)).map_or(0, |t| t.depth + 1);
            self.tags.push(Tag { id, name: part.clone(), color, parent, depth });
            self.changes.push(Change::TagCreated { tag: self.path_of(id) });
            parent = Some(id);
        }
        parent.ok_or_else(|| "nom de tag vide".into())
    }

    fn has_tag(&self, path: &Path, tag: i64) -> bool {
        self.tagged.get(&(key(path), tag)).copied().unwrap_or_else(|| self.store.own(path).contains(&tag))
    }

    fn def(&self, name: &str) -> Result<MetaDef> {
        find_def(&self.defs, name).cloned()
    }

    /// Writes the configuration of a property changed by the batch (an option added) and reads the definitions again
    fn save_def(&mut self, def: &MetaDef) -> Result<()> {
        if self.dry || def.id < 0 {
            if let Some(d) = self.defs.iter_mut().find(|d| d.id == def.id) {
                *d = def.clone();
            }
            meta_share(&mut self.defs, def.id);
            return Ok(());
        }
        if !self.store.update_meta(def) {
            return Err(format!("la propriété «{}» n'a pas pu être enregistrée", def.name));
        }
        self.defs = self.store.meta_defs();
        Ok(())
    }

    fn own_value(&self, path: &Path, def: i64) -> Option<String> {
        if def < 0 {
            return self.values.get(&(key(path), def)).cloned().flatten();
        }
        match self.values.get(&(key(path), def)) {
            Some(v) => v.clone(),
            None => self.store.meta_value(path, def),
        }
    }

    fn write_value(&mut self, path: &Path, def: &MetaDef, stored: Option<String>) {
        let previous = self.own_value(path, def.id);
        if previous == stored {
            self.unchanged += 1;
            return;
        }
        let p = key(path);
        match &stored {
            Some(v) => self.changes.push(Change::ValueSet { path: p.clone(), property: def.name.clone(), value: shown(def, v), previous: previous.as_deref().map(|v| shown(def, v)) }),
            None => self.changes.push(Change::ValueRemoved { path: p.clone(), property: def.name.clone(), previous: previous.as_deref().map(|v| shown(def, v)).unwrap_or_default() }),
        }
        if self.dry {
            self.values.insert((p, def.id), stored);
        } else {
            self.store.set_meta_value(path, def.id, stored.as_deref());
        }
    }

    /// The stored value of a JSON value for a property; the options added to the list go to `def`
    fn parse(&mut self, def: &mut MetaDef, value: &Json, previous: Option<&str>, mode: SetMode, create_options: bool) -> Result<Option<String>> {
        if value.is_null() {
            return Ok(None);
        }
        if def.ty == MetaType::Formula {
            return Err(format!("«{}» est une formule: elle est calculée, pas écrite", def.name));
        }
        if def.ty == MetaType::Choice {
            let mut labels: Vec<String> = match value {
                Json::Array(items) => items.iter().map(json_text).collect(),
                other if def.config.multiple => json_text(other).split(',').map(|s| s.trim().to_owned()).collect(),
                other => vec![json_text(other)],
            };
            labels.retain(|l| !l.trim().is_empty());
            if !def.config.multiple && labels.len() > 1 {
                return Err(format!("«{}» ne prend qu'une option, {} données", def.name, labels.len()));
            }
            let mut ids = vec![];
            for label in &labels {
                let id = match def.config.find(label) {
                    Some(id) => id,
                    None if def.config.mode == ListMode::Open || create_options => {
                        let id = def.config.add_option(label).ok_or("option vide")?;
                        self.changes.push(Change::OptionAdded { property: def.name.clone(), option: label.trim().to_owned() });
                        id
                    }
                    None if mode == SetMode::Remove => continue,
                    None => return Err(format!("«{label}» n'est pas une option de «{}» ({}); create_options (--create-options) pour l'ajouter", def.name, labels_of(def))),
                };
                ids.push(id);
            }
            let before = previous.map(meta::decode_ids).unwrap_or_default();
            let after: Vec<i64> = match (mode, def.config.multiple) {
                (SetMode::Replace, _) | (SetMode::Add, false) => ids,
                (SetMode::Add, true) => {
                    let mut all = before.clone();
                    all.extend(ids.into_iter().filter(|i| !before.contains(i)));
                    all
                }
                (SetMode::Remove, _) => before.into_iter().filter(|i| !ids.contains(i)).collect(),
            };
            let text = meta::encode_ids(&after, def.config.multiple);
            return Ok((!text.is_empty()).then_some(text));
        }
        if mode != SetMode::Replace {
            return Err(format!("add et remove ne valent que pour une liste de choix, pas pour «{}»", def.name));
        }
        let mut text = json_text(value);
        if def.ty == MetaType::Date {
            text = iso_to_french(&text);
        }
        if text.trim().is_empty() {
            return Ok(None);
        }
        meta::parse_input(def, &text, today()).map(Some).ok_or_else(|| format!("«{text}» n'est pas une valeur de «{}» ({})", def.name, def.ty.label()))
    }

    fn run(&mut self, op: &Op) -> Result<()> {
        match op {
            Op::Tag { paths, tags, create } => {
                let paths = paths_of(paths, self.allow_missing)?;
                let ids: Vec<i64> = tags.iter().map(|t| if *create { self.tag_or_create(t, None) } else { self.tag_id(t) }).collect::<Result<_>>()?;
                for p in &paths {
                    for &id in &ids {
                        if self.has_tag(p, id) {
                            self.unchanged += 1;
                            continue;
                        }
                        self.changes.push(Change::Tagged { path: key(p), tag: self.path_of(id) });
                        if self.dry {
                            self.tagged.insert((key(p), id), true);
                        } else {
                            self.store.tag(p, id);
                        }
                    }
                }
            }
            Op::Untag { paths, tags } => {
                let paths = paths_of(paths, true)?;
                let ids: Vec<i64> = tags.iter().map(|t| self.tag_id(t)).collect::<Result<_>>()?;
                for p in &paths {
                    for &id in &ids {
                        if !self.has_tag(p, id) {
                            self.unchanged += 1;
                            continue;
                        }
                        self.changes.push(Change::Untagged { path: key(p), tag: self.path_of(id) });
                        if self.dry {
                            self.tagged.insert((key(p), id), false);
                        } else {
                            self.store.untag(p, id);
                        }
                    }
                }
            }
            Op::Set { paths, values, create_options, mode } => {
                let paths = paths_of(paths, self.allow_missing)?;
                if values.is_empty() {
                    return Err("aucune valeur donnée".into());
                }
                for (name, value) in values {
                    let mut def = self.def(name)?;
                    let before = def.config.clone();
                    let mut stored = vec![];
                    for p in &paths {
                        let previous = self.own_value(p, def.id);
                        stored.push(self.parse(&mut def, value, previous.as_deref(), *mode, *create_options)?);
                    }
                    if def.config != before {
                        self.save_def(&def)?;
                        def = self.def(&def.name)?;
                    }
                    for (p, s) in paths.iter().zip(stored) {
                        self.write_value(p, &def, s);
                    }
                }
            }
            Op::Unset { paths, properties } => {
                let paths = paths_of(paths, true)?;
                for name in properties {
                    let def = self.def(name)?;
                    for p in &paths {
                        self.write_value(p, &def, None);
                    }
                }
            }
            Op::CreateTag { tag, color } => {
                if find_tag(&self.tags, tag)?.is_some_and(|id| self.path_of(id).to_lowercase() == TagStore::split_path(tag).join("/").to_lowercase()) {
                    self.unchanged += 1;
                } else {
                    let color = color.as_deref().map(check_color).transpose()?;
                    // a single name found elsewhere in the tree is a new tag at the top level all the same
                    let parts = TagStore::split_path(tag);
                    if parts.len() == 1 && find_tag(&self.tags, tag)?.is_some() {
                        let color = color.unwrap_or_else(|| NEW_TAG_COLORS[self.tags.len() % NEW_TAG_COLORS.len()].to_owned());
                        let id = if self.dry { self.fake() } else { self.store.create(&parts[0], &color, None).ok_or("le tag n'a pas pu être créé")? };
                        self.tags.push(Tag { id, name: parts[0].clone(), color, parent: None, depth: 0 });
                        self.changes.push(Change::TagCreated { tag: parts[0].clone() });
                    } else {
                        self.tag_or_create(tag, color.as_deref())?;
                    }
                }
            }
            Op::RenameTag { tag, name } => {
                let id = self.tag_id(tag)?;
                let name = name.trim();
                if name.is_empty() || name.contains('/') {
                    return Err(format!("nom de tag invalide «{name}»"));
                }
                let from = self.path_of(id);
                if !self.dry {
                    self.store.rename(id, name);
                }
                if let Some(t) = self.tags.iter_mut().find(|t| t.id == id) {
                    t.name = name.to_owned();
                }
                self.changes.push(Change::TagRenamed { tag: from, to: self.path_of(id) });
            }
            Op::MoveTag { tag, parent } => {
                let id = self.tag_id(tag)?;
                let parent = match parent.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                    Some(p) => Some(self.tag_id(p)?),
                    None => None,
                };
                if parent.is_some_and(|p| p == id || self.in_subtree(id, p)) {
                    return Err(format!("«{tag}» ne peut pas aller sous lui-même"));
                }
                if !self.dry && !self.store.move_tag(id, parent) {
                    return Err(format!("«{tag}» n'a pas pu être déplacé"));
                }
                if let Some(t) = self.tags.iter_mut().find(|t| t.id == id) {
                    t.parent = parent;
                }
                self.changes.push(Change::TagMoved { tag: self.path_of(id), parent: parent.map(|p| self.path_of(p)) });
            }
            Op::RecolorTag { tag, color } => {
                let id = self.tag_id(tag)?;
                let color = check_color(color)?;
                if !self.dry {
                    self.store.recolor(id, &color);
                }
                self.changes.push(Change::TagRecolored { tag: self.path_of(id), color });
            }
            Op::DeleteTag { tag } => {
                let id = self.tag_id(tag)?;
                let items = if id < 0 { 0 } else { self.store.db.query_row("SELECT COUNT(*) FROM items WHERE tag_id = ?", params![id], |r| r.get::<_, i64>(0)).unwrap_or(0) as usize };
                let path = self.path_of(id);
                if !self.dry {
                    self.store.delete(id);
                }
                let parent = self.tags.iter().find(|t| t.id == id).and_then(|t| t.parent);
                for t in self.tags.iter_mut().filter(|t| t.parent == Some(id)) {
                    t.parent = parent;
                }
                self.tags.retain(|t| t.id != id);
                self.changes.push(Change::TagDeleted { tag: path, items });
            }
            Op::CreateProperty { name, ty, description, options, multiple, open, unit, time, range, formula } => {
                let t = MetaType::parse(ty.trim()).or_else(|| MetaType::ALL.into_iter().find(|t| fold(t.label()) == fold(ty.trim()))).ok_or_else(|| format!("type inconnu «{ty}» (text, longtext, number, bool, date, choice, formula)"))?;
                let name = name.trim();
                if name.is_empty() {
                    return Err("nom de propriété vide".into());
                }
                if find_def(&self.defs, name).is_ok() {
                    return Err(format!("la propriété «{name}» existe déjà"));
                }
                let mut config = meta::Config { multiple: *multiple, mode: if *open { ListMode::Open } else { ListMode::Closed }, unit: unit.clone(), time: *time, range: *range, formula: formula.clone(), ..Default::default() };
                for o in options {
                    config.add_option(o);
                }
                let id = if self.dry { self.fake() } else { self.store.create_meta(name, t).ok_or_else(|| format!("la propriété «{name}» n'a pas pu être créée"))? };
                let def = MetaDef { id, name: name.to_owned(), ty: t, description: description.clone(), config };
                self.defs.push(def.clone());
                if !self.dry {
                    self.save_def(&def)?;
                }
                self.changes.push(Change::PropertyCreated { property: name.to_owned(), ty: t.name().to_owned() });
            }
            Op::AddOption { property, option } => {
                let mut def = self.choice(property)?;
                if def.config.find(option).is_some() {
                    self.unchanged += 1;
                } else {
                    def.config.add_option(option).ok_or("option vide")?;
                    self.save_def(&def)?;
                    self.changes.push(Change::OptionAdded { property: def.name.clone(), option: option.trim().to_owned() });
                }
            }
            Op::RenameOption { property, option, to } => {
                let mut def = self.choice(property)?;
                let id = option_id(&def, option)?;
                if !def.config.rename_option(id, to) {
                    return Err(format!("«{to}» est vide ou déjà une option de «{}»", def.name));
                }
                self.save_def(&def)?;
                self.changes.push(Change::OptionRenamed { property: def.name.clone(), option: option.trim().to_owned(), to: to.trim().to_owned() });
            }
            Op::MergeOption { property, from, into } => {
                let mut def = self.choice(property)?;
                let (a, b) = (option_id(&def, from)?, option_id(&def, into)?);
                if a == b {
                    self.unchanged += 1;
                    return Ok(());
                }
                let items = if def.id < 0 { 0 } else { self.store.choice_usage(def.id, a) };
                if self.dry {
                    def.config.remove_option(a);
                    self.save_def(&def)?;
                } else {
                    self.store.merge_choice_option(def.id, a, b);
                    self.defs = self.store.meta_defs();
                }
                self.changes.push(Change::OptionMerged { property: def.name.clone(), from: from.trim().to_owned(), into: into.trim().to_owned(), items });
            }
            Op::RemoveOption { property, option } => {
                let mut def = self.choice(property)?;
                let id = option_id(&def, option)?;
                let items = if def.id < 0 { 0 } else { self.store.choice_usage(def.id, id) };
                if self.dry {
                    def.config.remove_option(id);
                    self.save_def(&def)?;
                } else {
                    self.store.remove_choice_option(def.id, id);
                    self.defs = self.store.meta_defs();
                }
                self.changes.push(Change::OptionRemoved { property: def.name.clone(), option: option.trim().to_owned(), items });
            }
        }
        Ok(())
    }

    fn in_subtree(&self, root: i64, tag: i64) -> bool {
        let mut at = Some(tag);
        let mut steps = 0;
        while let Some(id) = at {
            if id == root {
                return true;
            }
            at = self.tags.iter().find(|t| t.id == id).and_then(|t| t.parent);
            steps += 1;
            if steps > 64 {
                break;
            }
        }
        false
    }

    fn choice(&self, property: &str) -> Result<MetaDef> {
        let def = self.def(property)?;
        if def.ty != MetaType::Choice {
            return Err(format!("«{}» n'est pas une liste de choix", def.name));
        }
        Ok(def)
    }
}

/// After a property changed its options, those of the same shared list get them (in memory)
fn meta_share(defs: &mut [MetaDef], from: i64) {
    crate::metastore::share_options(defs, from);
}

fn option_id(def: &MetaDef, label: &str) -> Result<i64> {
    def.config.find(label).ok_or_else(|| format!("«{label}» n'est pas une option de «{}» ({})", def.name, labels_of(def)))
}

fn labels_of(def: &MetaDef) -> String {
    labels(def)
}

fn json_text(value: &Json) -> String {
    match value {
        Json::String(s) => s.clone(),
        Json::Bool(true) => "oui".into(),
        Json::Bool(false) => "non".into(),
        Json::Null => String::new(),
        other => other.to_string(),
    }
}

fn check_color(color: &str) -> Result<String> {
    let c = color.trim();
    let c = if c.starts_with('#') { c.to_owned() } else { format!("#{c}") };
    if c.len() == 7 && c[1..].chars().all(|ch| ch.is_ascii_hexdigit()) {
        Ok(c.to_lowercase())
    } else {
        Err(format!("couleur invalide «{color}» (#rrggbb)"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store() -> TagStore {
        TagStore::open(Some(Path::new(":memory:"))).unwrap()
    }

    fn batch(ops: Json, dry: bool) -> Batch {
        Batch { dry_run: dry, allow_missing: true, ops: serde_json::from_value(ops).unwrap() }
    }

    #[test]
    fn tags_are_created_put_and_taken_off_by_their_path() {
        let mut s = store();
        let r = apply(&mut s, &batch(json!([{"op": "tag", "paths": ["/x/a.pdf", "/x/b.pdf"], "tags": ["Travail/Facture"], "create": true}]), false)).unwrap();
        assert_eq!(r.changes.iter().filter(|c| matches!(c, Change::TagCreated { .. })).count(), 2);
        assert_eq!(r.changes.iter().filter(|c| matches!(c, Change::Tagged { .. })).count(), 2);
        let of = tags_of(&s, &["/x/a.pdf".into()], true).unwrap();
        assert_eq!(of[0].tags, vec![ItemTag { tag: "Travail".into(), how: "parent" }, ItemTag { tag: "Travail/Facture".into(), how: "own" }]);
        // a single name found once in the tree
        assert_eq!(tagged(&s, "facture", true).unwrap(), vec![key(Path::new("/x/a.pdf")), key(Path::new("/x/b.pdf"))]);
        let again = apply(&mut s, &batch(json!([{"op": "tag", "paths": ["/x/a.pdf"], "tags": ["Facture"]}]), false)).unwrap();
        assert_eq!((again.changes.len(), again.unchanged), (0, 1));
        apply(&mut s, &batch(json!([{"op": "untag", "paths": ["/x/a.pdf"], "tags": ["Travail/Facture"]}]), false)).unwrap();
        assert!(tags_of(&s, &["/x/a.pdf".into()], false).unwrap()[0].tags.is_empty());
        assert!(apply(&mut s, &batch(json!([{"op": "tag", "paths": ["/x/a.pdf"], "tags": ["Inconnu"]}]), false)).is_err());
    }

    #[test]
    fn a_dry_run_says_what_would_change_and_writes_nothing() {
        let mut s = store();
        let r = apply(
            &mut s,
            &batch(
                json!([
                    {"op": "create_property", "name": "Statut", "type": "choice", "options": ["À faire", "Fini"]},
                    {"op": "tag", "paths": ["/x/a"], "tags": ["Neuf"], "create": true},
                    {"op": "set", "paths": ["/x/a"], "values": {"Statut": "Fini"}}
                ]),
                true,
            ),
        )
        .unwrap();
        assert!(r.dry_run);
        assert_eq!(r.changes.len(), 4, "{:?}", r.changes);
        assert!(s.all().is_empty() && s.meta_defs().is_empty());
    }

    #[test]
    fn a_batch_with_an_error_writes_nothing() {
        let mut s = store();
        s.create_meta("Montant", MetaType::Number).unwrap();
        let e = apply(&mut s, &batch(json!([
            {"op": "tag", "paths": ["/x/a"], "tags": ["T"], "create": true},
            {"op": "set", "paths": ["/x/a"], "values": {"Montant": "beaucoup"}}
        ]), false));
        assert!(e.unwrap_err().starts_with("opération 2"));
        assert!(s.all().is_empty());
    }

    #[test]
    fn values_are_read_by_their_type_and_shown_as_in_the_app() {
        let mut s = store();
        apply(&mut s, &batch(json!([
            {"op": "create_property", "name": "Statut", "type": "choice", "options": ["À faire", "Fini"]},
            {"op": "create_property", "name": "Thèmes", "type": "choice", "multiple": true, "open": true},
            {"op": "create_property", "name": "Montant", "type": "number", "unit": "€"},
            {"op": "create_property", "name": "Payé", "type": "bool"},
            {"op": "create_property", "name": "Échéance", "type": "date"},
            {"op": "create_property", "name": "Titre", "type": "formula", "formula": "{stem} ({Statut})"}
        ]), false)).unwrap();
        let r = apply(&mut s, &batch(json!([{"op": "set", "paths": ["/x/a.pdf"], "values": {
            "statut": "fini", "Thèmes": "rouge, vert", "Montant": 12.5, "Payé": true, "Échéance": "2026-03-15"
        }}]), false)).unwrap();
        assert_eq!(r.changes.iter().filter(|c| matches!(c, Change::OptionAdded { .. })).count(), 2);
        let shown = |s: &TagStore| props_of(s, &["/x/a.pdf".into()], true).unwrap()[0].values.iter().map(|v| (v.property.clone(), v.value.clone())).collect::<Vec<_>>();
        assert_eq!(
            shown(&s),
            [("Statut", "Fini"), ("Thèmes", "rouge, vert"), ("Montant", "12.50 €"), ("Payé", "Oui"), ("Échéance", "15/03/2026"), ("Titre", "a (Fini)")].map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
        // a closed list refuses a new label unless asked
        assert!(apply(&mut s, &batch(json!([{"op": "set", "paths": ["/x/a.pdf"], "values": {"Statut": "Annulé"}}]), false)).is_err());
        apply(&mut s, &batch(json!([{"op": "set", "paths": ["/x/a.pdf"], "values": {"Statut": "Annulé"}, "create_options": true}]), false)).unwrap();
        // add and remove on a list of several
        apply(&mut s, &batch(json!([{"op": "set", "paths": ["/x/a.pdf"], "values": {"Thèmes": ["bleu"]}, "mode": "add"}]), false)).unwrap();
        apply(&mut s, &batch(json!([{"op": "set", "paths": ["/x/a.pdf"], "values": {"Thèmes": "rouge"}, "mode": "remove"}]), false)).unwrap();
        let v = shown(&s);
        assert!(v.contains(&("Statut".into(), "Annulé".into())) && v.contains(&("Thèmes".into(), "vert, bleu".into())), "{v:?}");
        // the same value again changes nothing; unset removes
        let same = apply(&mut s, &batch(json!([{"op": "set", "paths": ["/x/a.pdf"], "values": {"Montant": "12,5"}}]), false)).unwrap();
        assert_eq!((same.changes.len(), same.unchanged), (0, 1));
        apply(&mut s, &batch(json!([{"op": "unset", "paths": ["/x/a.pdf"], "properties": ["Montant"]}]), false)).unwrap();
        assert!(!shown(&s).iter().any(|(p, _)| p == "Montant"));
        assert!(apply(&mut s, &batch(json!([{"op": "set", "paths": ["/x/a.pdf"], "values": {"Titre": "x"}}]), false)).is_err());
    }

    #[test]
    fn a_folder_passes_its_value_on_and_a_dated_text_is_read_in_iso_or_in_french() {
        let mut s = store();
        apply(&mut s, &batch(json!([{"op": "create_property", "name": "Client", "type": "text"}, {"op": "set", "paths": ["/x"], "values": {"Client": "Dupont"}}]), false)).unwrap();
        let v = &props_of(&s, &["/x/a.pdf".into()], true).unwrap()[0].values[0];
        assert_eq!((v.how, v.from.as_deref(), v.value.as_str()), ("inherited", Some(key(Path::new("/x")).as_str()), "Dupont"));
        assert_eq!(iso_to_french("2026-03-15"), "15/03/2026");
        assert_eq!(iso_to_french("2026-03-15T14:30:00"), "15/03/2026 à 14:30");
        assert_eq!(iso_to_french("demain"), "demain");
    }

    #[test]
    fn options_are_renamed_merged_and_removed_by_their_label() {
        let mut s = store();
        apply(&mut s, &batch(json!([
            {"op": "create_property", "name": "Statut", "type": "choice", "options": ["A", "B", "C"]},
            {"op": "set", "paths": ["/x/1"], "values": {"Statut": "A"}},
            {"op": "set", "paths": ["/x/2"], "values": {"Statut": "B"}},
            {"op": "rename_option", "property": "Statut", "option": "C", "to": "Z"},
            {"op": "merge_option", "property": "Statut", "from": "A", "into": "B"}
        ]), false)).unwrap();
        assert_eq!(props(&s)[0].options, vec!["B", "Z"]);
        assert_eq!(props_of(&s, &["/x/1".into()], false).unwrap()[0].values[0].value, "B");
    }

    #[test]
    fn tags_are_renamed_moved_and_deleted() {
        let mut s = store();
        apply(&mut s, &batch(json!([
            {"op": "create_tag", "tag": "A/B", "color": "00ff00"},
            {"op": "create_tag", "tag": "C"},
            {"op": "move_tag", "tag": "A/B", "parent": "C"},
            {"op": "rename_tag", "tag": "C/B", "name": "D"},
            {"op": "recolor_tag", "tag": "D", "color": "#123456"}
        ]), false)).unwrap();
        let paths: Vec<String> = tags(&s).into_iter().map(|t| format!("{} {}", t.path, t.color)).collect();
        assert!(paths.contains(&"C/D #123456".to_owned()), "{paths:?}");
        assert!(apply(&mut s, &batch(json!([{"op": "move_tag", "tag": "C", "parent": "C/D"}]), false)).is_err());
        apply(&mut s, &batch(json!([{"op": "delete_tag", "tag": "C"}]), false)).unwrap();
        assert!(tags(&s).iter().any(|t| t.path == "D"));
    }

    #[test]
    fn the_conditions_of_a_search_are_read_on_the_properties() {
        let mut s = store();
        apply(&mut s, &batch(json!([
            {"op": "create_property", "name": "Statut", "type": "choice", "options": ["A", "B"]},
            {"op": "create_property", "name": "Montant", "type": "number"},
            {"op": "create_property", "name": "Payé", "type": "bool"}
        ]), false)).unwrap();
        let defs = s.meta_defs();
        let c = criterion(&defs, "statut=b").unwrap();
        assert!(c.op == MetaOp::Equals && c.text == "2");
        assert!(criterion(&defs, "Montant>=10").unwrap().op == MetaOp::AtLeast);
        assert!(criterion(&defs, "Payé=oui").unwrap().op == MetaOp::Yes);
        assert!(criterion(&defs, "!Statut").unwrap().op == MetaOp::Missing);
        assert!(criterion(&defs, "Statut").unwrap().op == MetaOp::Has);
        assert!(criterion(&defs, "Statut=Z").is_err());
        assert!(criterion(&defs, "Inconnu=1").is_err());
    }

    #[test]
    fn the_examples_of_the_help_are_read_by_their_property() {
        let mut s = store();
        let mut defs = vec![];
        for (name, ty) in [("t", "text"), ("l", "longtext"), ("n", "number"), ("b", "bool"), ("c", "choice")] {
            defs.push(json!({"op": "create_property", "name": name, "type": ty, "options": ["Un", "Deux"]}));
        }
        defs.push(json!({"op": "create_property", "name": "m", "type": "choice", "options": ["Un", "Deux"], "multiple": true}));
        for (name, time, range) in [("d", false, false), ("dt", true, false), ("dr", false, true), ("dtr", true, true)] {
            defs.push(json!({"op": "create_property", "name": name, "type": "date", "time": time, "range": range}));
        }
        apply(&mut s, &batch(Json::Array(defs), false)).unwrap();
        // a duration and a rating
        for (name, format) in [("du", meta::NumberFormat::Duration), ("r", meta::NumberFormat::Rating)] {
            let id = s.create_meta(name, MetaType::Number).unwrap();
            let mut d = s.meta_def(id).unwrap();
            d.config.number_format = format;
            s.update_meta(&d);
        }
        for d in s.meta_defs() {
            let help = prop_help(&s, &d.name).unwrap();
            assert!(!help.examples.is_empty(), "{}", d.name);
            for e in &help.examples {
                let r = apply(&mut s, &batch(json!([{"op": "set", "paths": ["/x/a"], "values": {d.name.clone(): e}}]), true));
                assert!(r.is_ok(), "{} {e}: {r:?}", d.name);
            }
        }
    }

    #[test]
    fn a_path_is_made_absolute_on_its_text() {
        assert_eq!(normalize("/a/./b/../c/"), PathBuf::from("/a/c"));
        assert_eq!(normalize("/"), PathBuf::from("/"));
    }
}
