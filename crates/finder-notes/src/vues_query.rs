//! The query of a `.vues` (see `docs/vues-format.md`, § 8): the target and the filters of a view become **one SQL
//! query with bound parameters** on `tags.db` ([`compile`]) and a **residual** filter, the part that does not
//! translate, evaluated in Rust on the rows the query returned ([`Query::finish`]). The result is the same as an
//! evaluation of everything in Rust; only the speed changes (the tests check it on a base in memory).
//!
//! The core does not depend on SQLite: the app runs [`Query::sql`] with [`Query::params`] on its own connection,
//! reads each row with [`RowData::from_columns`] (the columns of [`SELECT_COLUMNS`]), fills [`RowData::metas`] and
//! [`RowData::tags`] with what it knows (the resolved meta values, the inherited tags), and calls
//! [`Query::finish`] for the residual filter, the sort and the limit of the view.
//!
//! What goes to SQL: comparisons of a field with a constant or of two fields of the same kind, `&& || !`,
//! `contains` / `startsWith` / `endsWith` of a text with a constant, `isEmpty`, `file.hasTag`, `file.inFolder`,
//! `file.hasProperty`, `contains` / `containsAny` / `containsAll` of the tags and of a multiple choice, a constant list
//! `.contains(field)`, the arithmetic of numbers, a date plus or minus a constant duration, the formulas of the file
//! that are made of these. Everything that is a constant (`today()`, `"7 days"`, `date("2025-01-01")`) is computed
//! once. Only the subtrees that translate completely go to SQL, and only as members of an `and`.

use std::path::Path;
use std::sync::Arc;

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};

use crate::base::{Filter, SortKey};
use crate::base_expr::{self, parse_date, parse_duration, sort_order, truthy, EvalCtx, Expr, Formulas, NoVault, NoteData, V};
use crate::meta::{MetaDef, MetaType};
use crate::vues::{TargetKind, Vues};

/// A value bound to a `?` of the query
#[derive(Clone, PartialEq, Debug)]
pub enum Param {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
}

/// A tag of the `tags` table
#[derive(Clone, PartialEq, Debug)]
pub struct TagNode {
    pub id: i64,
    pub name: String,
    pub parent: Option<i64>,
    /// `#rrggbb`, the color of its chip (gray when it does not read)
    pub color: String,
}

#[derive(Clone)]
/// What the query needs to know about the app and the database
pub struct Ctx<'a> {
    /// the `.vues` file (`this`)
    pub file: &'a Path,
    /// the roots resolved ([`Vues::resolve_roots`]) and put in the stored form of the database (lower case on Windows)
    pub roots: Vec<String>,
    /// the separator of the stored paths
    pub sep: char,
    /// the stored paths are in lower case (Windows): the arguments of `file.inFolder` are put in lower case too
    pub fold_paths: bool,
    /// the meta properties (`meta_defs`)
    pub defs: &'a [MetaDef],
    /// the tags (`tags`)
    pub tags: &'a [TagNode],
    /// the time of `now()` and `today()`, local
    pub now: NaiveDateTime,
    /// everything goes to the residual filter (to check the translation, or to find a bug)
    pub force_residual: bool,
}

impl Ctx<'_> {
    fn def(&self, name: &str) -> Option<(usize, &MetaDef)> {
        self.defs.iter().enumerate().find(|(_, d)| d.name == name).or_else(|| self.defs.iter().enumerate().find(|(_, d)| d.name.to_lowercase() == name.to_lowercase()))
    }

    /// The path of a tag from the top of the tree (`Client/Actif`)
    pub fn tag_path(&self, id: i64) -> Option<String> {
        let mut parts = vec![];
        let mut at = Some(id);
        while let Some(i) = at {
            if parts.len() > 64 {
                break;
            }
            let t = self.tags.iter().find(|t| t.id == i)?;
            parts.push(t.name.as_str());
            at = t.parent;
        }
        parts.reverse();
        Some(parts.join("/"))
    }

    fn tags_named(&self, wanted: &str, fold: bool) -> Vec<i64> {
        let w = wanted.trim_start_matches('#');
        self.tags
            .iter()
            .filter(|t| self.tag_path(t.id).is_some_and(|p| if fold { p.to_lowercase() == w.to_lowercase() } else { p == w }))
            .map(|t| t.id)
            .collect()
    }

    fn with_children(&self, ids: &[i64]) -> Vec<i64> {
        let mut out = ids.to_vec();
        let mut i = 0;
        while i < out.len() {
            let p = out[i];
            for t in self.tags {
                if t.parent == Some(p) && !out.contains(&t.id) {
                    out.push(t.id);
                }
            }
            i += 1;
        }
        out
    }

    fn sep_text(&self) -> String {
        self.sep.to_string()
    }
}

/// The columns of the query, in order (`p.modified` is the date of the PDF; `files.modified` is `modified`)
pub const SELECT_COLUMNS: &[&str] = &[
    "path", "name", "parent", "is_dir", "size", "modified", "last_opened", "open_count", "pages", "title", "author", "subject", "keywords", "creator", "producer", "pdf_version", "pdf_created", "pdf_modified", "encrypted",
    "needs_password", "can_print", "can_copy", "can_modify", "can_annotate", "can_fill_forms", "can_assemble", "error",
];

const SELECT: &str = "SELECT f.path, f.name, f.parent, COALESCE(f.is_dir, 0), f.size, f.modified, f.last_opened, COALESCE(f.open_count, 0), \
p.pages, p.title, p.author, p.subject, p.keywords, p.creator, p.producer, p.pdf_version, p.created, p.modified, \
p.encrypted, p.needs_password, p.can_print, p.can_copy, p.can_modify, p.can_annotate, p.can_fill_forms, p.can_assemble, p.error\n\
FROM files f LEFT JOIN pdf_info p ON p.path = f.path";

/// The value of a property for the row `f`: its own, or the one of the nearest folder above that has one
const META_VALUE: &str = "(SELECT m.value FROM meta_values m WHERE m.def_id = ? AND (m.path = f.path OR substr(f.path, 1, length(m.path) + 1) = m.path || ?) ORDER BY length(m.path) DESC LIMIT 1)";
/// The value of a property that is not passed on to the items of a folder: the own value only (the separator is
/// still a parameter, so both forms take the same ones)
const META_OWN_VALUE: &str = "(SELECT m.value FROM meta_values m WHERE m.def_id = ? AND m.path = f.path AND ? IS NOT NULL LIMIT 1)";

/// The pdf fields: name in the file, column, type
const PDF_FIELDS: &[(&str, &str, Ty)] = &[
    ("pages", "pages", Ty::Num),
    ("title", "title", Ty::Text),
    ("author", "author", Ty::Text),
    ("subject", "subject", Ty::Text),
    ("keywords", "keywords", Ty::Text),
    ("creator", "creator", Ty::Text),
    ("producer", "producer", Ty::Text),
    ("version", "pdf_version", Ty::Text),
    ("created", "created", Ty::Date(false)),
    ("modified", "modified", Ty::Date(false)),
    ("encrypted", "encrypted", Ty::Bool),
    ("needsPassword", "needs_password", Ty::Bool),
    ("canPrint", "can_print", Ty::Bool),
    ("canCopy", "can_copy", Ty::Bool),
    ("canModify", "can_modify", Ty::Bool),
    ("canAnnotate", "can_annotate", Ty::Bool),
    ("canFillForms", "can_fill_forms", Ty::Bool),
    ("canAssemble", "can_assemble", Ty::Bool),
    ("error", "error", Ty::Text),
];

/// `text` as the body of a LIKE pattern (escape character `\`)
fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

// ---- the translation

/// A piece of SQL and its parameters
#[derive(Clone, Debug, Default)]
struct S {
    sql: String,
    p: Vec<Param>,
}

impl S {
    fn new(sql: impl Into<String>, p: Vec<Param>) -> S {
        S { sql: sql.into(), p }
    }

    fn lit(b: bool) -> S {
        S::new(if b { "1" } else { "0" }, vec![])
    }

    /// `fmt` with each `{}` replaced by the pieces, in order
    fn join(fmt: &str, parts: &[&S]) -> S {
        S::build(fmt, parts, vec![])
    }

    /// `fmt` with each `{}` replaced by the next piece and each `?` bound to the next of `lits`: the parameters
    /// are in the order of the text
    fn build(fmt: &str, parts: &[&S], lits: Vec<Param>) -> S {
        let mut sql = String::new();
        let mut p = vec![];
        let (mut parts, mut lits) = (parts.iter(), lits.into_iter());
        let mut chars = fmt.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '{' && chars.peek() == Some(&'}') {
                chars.next();
                if let Some(part) = parts.next() {
                    sql.push_str(&part.sql);
                    p.extend(part.p.iter().cloned());
                }
            } else {
                if c == '?' {
                    p.extend(lits.next());
                }
                sql.push(c);
            }
        }
        S { sql, p }
    }

    fn all(parts: Vec<S>, op: &str) -> S {
        let mut sql = String::from("(");
        let mut p = vec![];
        for (i, s) in parts.into_iter().enumerate() {
            if i > 0 {
                sql.push_str(op);
            }
            sql.push_str(&s.sql);
            p.extend(s.p);
        }
        sql.push(')');
        S { sql, p }
    }
}

/// The kind of value a piece of SQL gives
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ty {
    /// 1, 0 or NULL
    Bool,
    Num,
    Text,
    /// `file.ext`: the SQL is the name of the file
    Ext,
    /// seconds since 1970; true for a day of a meta property (midnight UTC), false for an instant
    Date(bool),
    /// the stored text of a choice (an id, or a JSON list of ids); the index of its definition
    Choice(usize),
    /// the tags: own only (true) or inherited
    Tags(bool),
}

enum Val {
    Field(S, Ty),
    Const(V),
}

struct Compiler<'a> {
    ctx: &'a Ctx<'a>,
    vues: &'a Vues,
    depth: usize,
}

const PURE_CALLS: &[&str] = &["today", "now", "date", "duration", "number", "list", "max", "min", "abs", "floor", "ceil", "round", "if"];

fn is_pure(e: &Expr) -> bool {
    match e {
        Expr::Lit(_) => true,
        Expr::Ident(_) => false,
        Expr::List(v) => v.iter().all(is_pure),
        Expr::Map(v) => v.iter().all(|(_, e)| is_pure(e)),
        Expr::Unary(_, a) => is_pure(a),
        Expr::Binary(_, a, b) => is_pure(a) && is_pure(b),
        Expr::Member(o, _) => is_pure(o),
        Expr::Index(o, i) => is_pure(o) && is_pure(i),
        Expr::Call(name, args) => PURE_CALLS.contains(&name.as_str()) && args.iter().all(is_pure),
        Expr::Method(o, _, args) => is_pure(o) && args.iter().all(is_pure),
    }
}

fn flip(op: &str) -> &'static str {
    match op {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        ">=" => "<=",
        "==" => "==",
        _ => "!=",
    }
}

fn day_seconds(d: NaiveDateTime) -> f64 {
    d.and_utc().timestamp() as f64
}

fn instant_seconds(d: NaiveDateTime) -> f64 {
    Local.from_local_datetime(&d).earliest().map_or_else(|| d.and_utc().timestamp() as f64, |t| t.timestamp() as f64)
}

impl<'a> Compiler<'a> {
    fn constant(&self, e: &Expr) -> Option<V> {
        let note = Arc::new(NoteData::synthetic("x", vec![]));
        let formulas = Formulas::new();
        EvalCtx::new(note.clone(), note, &NoVault, self.ctx.now, &formulas).eval(e).ok()
    }

    fn meta(&self, name: &str) -> Option<Val> {
        let Some((i, def)) = self.ctx.def(name) else { return Some(Val::Const(V::Null)) };
        let raw = S::new(if def.config.no_inherit { META_OWN_VALUE } else { META_VALUE }, vec![Param::Int(def.id), Param::Text(self.ctx.sep_text())]);
        Some(match def.ty {
            MetaType::Text | MetaType::LongText => Val::Field(raw, Ty::Text),
            MetaType::Number => Val::Field(S::join("CAST({} AS REAL)", &[&raw]), Ty::Num),
            MetaType::Date => Val::Field(S::join("CAST({} AS REAL)", &[&raw]), Ty::Date(true)),
            MetaType::Bool => Val::Field(S::join("(CASE {} WHEN '1' THEN 1 WHEN '0' THEN 0 END)", &[&raw]), Ty::Bool),
            MetaType::Choice => Val::Field(raw, Ty::Choice(i)),
            MetaType::Formula => return None,
        })
    }

    fn file_field(&self, name: &str) -> Option<Val> {
        let f = |sql: &str, ty| Some(Val::Field(S::new(sql, vec![]), ty));
        match name {
            "path" => f("f.path", Ty::Text),
            "name" => f("f.name", Ty::Text),
            "folder" => f("f.parent", Ty::Text),
            "ext" => f("f.name", Ty::Ext),
            // the icon of a table is drawn from the path; as a value it is the extension (a sort groups the types)
            "icon" => f("f.name", Ty::Ext),
            "isDir" => f("COALESCE(f.is_dir, 0)", Ty::Bool),
            "size" => f("f.size", Ty::Num),
            "mtime" => f("f.modified", Ty::Date(false)),
            "lastOpened" => f("f.last_opened", Ty::Date(false)),
            "openCount" => f("COALESCE(f.open_count, 0)", Ty::Num),
            "tags" => f("", Ty::Tags(false)),
            "ownTags" => f("", Ty::Tags(true)),
            _ => None,
        }
    }

    fn value(&mut self, e: &Expr) -> Option<Val> {
        if is_pure(e) {
            return self.constant(e).map(Val::Const);
        }
        fn ident(e: &Expr) -> Option<&str> {
            match e {
                Expr::Ident(n) => Some(n.as_str()),
                _ => None,
            }
        }
        match e {
            Expr::Ident(n) if !matches!(n.as_str(), "file" | "pdf" | "meta" | "note" | "this" | "formula") => self.meta(n),
            Expr::Member(o, n) => match ident(o)? {
                "file" => self.file_field(n),
                "pdf" => PDF_FIELDS.iter().find(|(k, _, _)| k == n).map(|(_, c, ty)| Val::Field(S::new(format!("p.{c}"), vec![]), *ty)),
                "meta" | "note" => self.meta(n),
                "formula" => {
                    let (_, src) = self.vues.formulas.iter().find(|(k, _)| k == n)?;
                    if self.depth > 8 {
                        return None;
                    }
                    let parsed = base_expr::parse(src).ok()?;
                    self.depth += 1;
                    let v = self.value(&parsed);
                    self.depth -= 1;
                    v
                }
                _ => None,
            },
            Expr::Index(o, i) if matches!(ident(o), Some("meta" | "note")) => match &**i {
                Expr::Lit(V::Str(n)) => self.meta(n),
                _ => None,
            },
            Expr::Unary('-', a) => match self.value(a)? {
                Val::Field(s, Ty::Num) => Some(Val::Field(S::join("(-{})", &[&s]), Ty::Num)),
                _ => None,
            },
            Expr::Binary(op, a, b) if matches!(*op, "+" | "-" | "*" | "/") => {
                let (l, r) = (self.value(a)?, self.value(b)?);
                self.arith(op, l, r)
            }
            _ => None,
        }
    }

    fn arith(&self, op: &str, l: Val, r: Val) -> Option<Val> {
        let num = |v: &Val| -> Option<S> {
            match v {
                Val::Field(s, Ty::Num) => Some(s.clone()),
                Val::Const(V::Num(n)) => Some(S::new("?", vec![Param::Real(*n)])),
                _ => None,
            }
        };
        match (&l, &r) {
            (Val::Field(_, Ty::Num), _) | (_, Val::Field(_, Ty::Num)) => {
                let (a, b) = (num(&l)?, num(&r)?);
                let s = if op == "/" { S::join("(CAST({} AS REAL) / {})", &[&a, &b]) } else { S::join(&format!("({{}} {op} {{}})"), &[&a, &b]) };
                Some(Val::Field(s, Ty::Num))
            }
            (Val::Field(s, Ty::Date(day)), Val::Const(c)) if op == "+" || op == "-" => {
                let d = match c {
                    V::Dur(d) => *d,
                    V::Str(t) => parse_duration(t)?,
                    _ => return None,
                };
                if d.months != 0 {
                    return None;
                }
                Some(Val::Field(S::build(&format!("({{}} {op} ?)"), &[s], vec![Param::Real(d.ms / 1000.0)]), Ty::Date(*day)))
            }
            _ => None,
        }
    }

    /// A condition: SQL that is 1 or 0, never NULL
    fn cond(&mut self, e: &Expr) -> Option<S> {
        if is_pure(e) {
            return self.constant(e).map(|v| S::lit(truthy(&v)));
        }
        match e {
            Expr::Binary("&&", a, b) => {
                let (a, b) = (self.cond(a)?, self.cond(b)?);
                Some(S::join("({} AND {})", &[&a, &b]))
            }
            Expr::Binary("||", a, b) => {
                let (a, b) = (self.cond(a)?, self.cond(b)?);
                Some(S::join("({} OR {})", &[&a, &b]))
            }
            Expr::Unary('!', a) => {
                let a = self.cond(a)?;
                Some(S::join("(NOT {})", &[&a]))
            }
            Expr::Binary(op, a, b) if matches!(*op, "==" | "!=" | "<" | "<=" | ">" | ">=") => {
                let (l, r) = (self.value(a)?, self.value(b)?);
                self.compare(op, l, r)
            }
            Expr::Method(o, name, args) => self.method(o, name, args),
            Expr::Member(o, n) if matches!(&**o, Expr::Ident(f) if f == "formula") => {
                let (_, src) = self.vues.formulas.iter().find(|(k, _)| k == n)?;
                if self.depth > 8 {
                    return None;
                }
                let parsed = base_expr::parse(src).ok()?;
                self.depth += 1;
                let c = self.cond(&parsed);
                self.depth -= 1;
                c
            }
            other => {
                let v = self.value(other)?;
                self.truthy_of(v)
            }
        }
    }

    fn truthy_of(&self, v: Val) -> Option<S> {
        Some(match v {
            Val::Const(c) => S::lit(truthy(&c)),
            Val::Field(s, ty) => match ty {
                Ty::Bool => S::join("COALESCE({}, 0)", &[&s]),
                Ty::Num => S::join("(COALESCE({}, 0) != 0)", &[&s]),
                Ty::Text => S::join("(COALESCE({}, '') != '')", &[&s]),
                Ty::Date(_) => S::join("({} IS NOT NULL)", &[&s]),
                Ty::Choice(_) => S::join("(COALESCE({}, '') NOT IN ('', '[]'))", &[&s]),
                Ty::Ext => S::new("(COALESCE(f.is_dir, 0) = 0 AND instr(f.name, '.') > 0 AND f.name NOT LIKE '%.')", vec![]),
                Ty::Tags(own) => self.tags_exists(None, own),
            },
        })
    }

    /// `EXISTS` a tag of `ids` (any tag when None) on the path, or on a folder above it when not `own`
    fn tags_exists(&self, ids: Option<&[i64]>, own: bool) -> S {
        let mut sql = String::from("EXISTS (SELECT 1 FROM items i WHERE ");
        let mut p = vec![];
        if let Some(ids) = ids {
            if ids.is_empty() {
                return S::lit(false);
            }
            sql.push_str(&format!("i.tag_id IN ({}) AND ", vec!["?"; ids.len()].join(", ")));
            p.extend(ids.iter().map(|i| Param::Int(*i)));
        }
        if own {
            sql.push_str("i.path = f.path)");
        } else {
            sql.push_str("(i.path = f.path OR substr(f.path, 1, length(i.path) + 1) = i.path || ?))");
            p.push(Param::Text(self.ctx.sep_text()));
        }
        S { sql, p }
    }

    fn date_param(c: &V, day: bool) -> Option<Param> {
        let d = match c {
            V::Date(d, _) => *d,
            V::Str(s) => parse_date(s)?.0,
            _ => return None,
        };
        Some(Param::Real(if day { day_seconds(d) } else { instant_seconds(d) }))
    }

    fn ext_eq(&self, want: &str) -> Option<S> {
        if want.is_empty() || !want.is_ascii() || want.contains(['.', '%', '_', '\\']) {
            return None;
        }
        if want != want.to_lowercase() {
            return Some(S::lit(false));
        }
        Some(S::new("(COALESCE(f.is_dir, 0) = 0 AND f.name LIKE ? ESCAPE '\\')", vec![Param::Text(format!("%.{want}"))]))
    }

    fn choice_id(&self, def: usize, label: &str) -> Option<i64> {
        self.ctx.defs[def].config.options.iter().find(|o| o.label == label).map(|o| o.id)
    }

    fn compare(&self, op: &str, l: Val, r: Val) -> Option<S> {
        let (op, l, r) = match (l, r) {
            (Val::Const(a), Val::Const(b)) => {
                let e = Expr::Binary(flip(flip(op)), Box::new(Expr::Lit(a)), Box::new(Expr::Lit(b)));
                return self.constant(&e).map(|v| S::lit(truthy(&v)));
            }
            (l @ Val::Const(_), r @ Val::Field(..)) => (flip(op), r, l),
            (l, r) => (op, l, r),
        };
        let ordering = matches!(op, "<" | "<=" | ">" | ">=");
        let null_safe = |s: &S, param: Param| -> S {
            match op {
                "==" => S::build("({} IS ?)", &[s], vec![param]),
                "!=" => S::build("({} IS NOT ?)", &[s], vec![param]),
                _ => S::build(&format!("COALESCE({{}} {op} ?, 0)"), &[s], vec![param]),
            }
        };
        match (l, r) {
            (Val::Field(s, ty), Val::Const(c)) => {
                if c.is_null() {
                    return Some(match op {
                        "==" => match ty {
                            Ty::Tags(_) | Ty::Ext => return None,
                            _ => S::join("({} IS NULL)", &[&s]),
                        },
                        "!=" => match ty {
                            Ty::Tags(_) | Ty::Ext => return None,
                            _ => S::join("({} IS NOT NULL)", &[&s]),
                        },
                        _ => S::lit(false),
                    });
                }
                match (ty, &c) {
                    (Ty::Text, V::Str(t)) if !ordering => Some(null_safe(&s, Param::Text(t.clone()))),
                    (Ty::Num, V::Num(n)) => Some(null_safe(&s, Param::Real(*n))),
                    (Ty::Date(day), _) => Some(null_safe(&s, Self::date_param(&c, day)?)),
                    (Ty::Bool, V::Bool(b)) if !ordering => Some(null_safe(&s, Param::Int(*b as i64))),
                    (Ty::Ext, V::Str(t)) if !ordering => {
                        let eq = self.ext_eq(t)?;
                        Some(if op == "==" { eq } else { S::join("(NOT {})", &[&eq]) })
                    }
                    (Ty::Choice(d), V::Str(label)) if !ordering => {
                        if self.ctx.defs[d].is_multiple() {
                            return Some(S::lit(op == "!="));
                        }
                        match self.choice_id(d, label) {
                            Some(id) => Some(null_safe(&s, Param::Text(id.to_string()))),
                            None => Some(S::lit(op == "!=")),
                        }
                    }
                    _ => None,
                }
            }
            (Val::Field(a, ta), Val::Field(b, tb)) => {
                let same = matches!((ta, tb), (Ty::Num, Ty::Num) | (Ty::Date(true), Ty::Date(true)) | (Ty::Date(false), Ty::Date(false))) || (!ordering && ta == Ty::Text && tb == Ty::Text);
                if !same {
                    return None;
                }
                Some(match op {
                    "==" => S::join("({} IS {})", &[&a, &b]),
                    "!=" => S::join("({} IS NOT {})", &[&a, &b]),
                    _ => S::join(&format!("COALESCE({{}} {op} {{}}, 0)"), &[&a, &b]),
                })
            }
            _ => None,
        }
    }

    fn const_args(&self, args: &[Expr]) -> Option<Vec<V>> {
        args.iter().map(|a| if is_pure(a) { self.constant(a) } else { None }).collect()
    }

    fn strings(args: &[V]) -> Option<Vec<String>> {
        let mut out = vec![];
        for a in args {
            match a {
                V::Str(s) => out.push(s.clone()),
                V::List(l) => out.extend(Self::strings(l)?),
                _ => return None,
            }
        }
        Some(out)
    }

    fn in_folder(&self, want: &str) -> S {
        let mut want = want.trim_matches('/').to_owned();
        if want.is_empty() {
            return S::lit(true);
        }
        if self.ctx.fold_paths {
            want = want.to_lowercase();
        }
        let sep = self.ctx.sep;
        let sub = want.replace('/', &sep.to_string());
        let folders: Vec<String> = if self.ctx.roots.is_empty() {
            vec![if sep == '/' { format!("/{sub}") } else { sub }]
        } else {
            self.ctx.roots.iter().map(|r| format!("{}{sep}{sub}", r.trim_end_matches(sep))).collect()
        };
        S::all(
            folders.into_iter().map(|f| S::new("(f.parent = ? OR f.parent LIKE ? ESCAPE '\\')", vec![Param::Text(f.clone()), Param::Text(format!("{}%", escape(&format!("{f}{sep}"))))])).collect(),
            " OR ",
        )
    }

    fn method(&mut self, o: &Expr, name: &str, args: &[Expr]) -> Option<S> {
        if matches!(o, Expr::Ident(n) if n == "file") {
            let a = self.const_args(args)?;
            return match name {
                "hasTag" => {
                    let mut ids = vec![];
                    for w in Self::strings(&a)? {
                        ids.extend(self.ctx.tags_named(&w, true));
                    }
                    let ids = self.ctx.with_children(&ids);
                    Some(self.tags_exists(Some(&ids), false))
                }
                "inFolder" => match a.as_slice() {
                    [V::Str(w)] => Some(self.in_folder(w)),
                    _ => None,
                },
                "hasProperty" => match a.as_slice() {
                    [V::Str(p)] => match self.ctx.def(p) {
                        Some((_, d)) if d.ty == MetaType::Formula => None,
                        Some(_) => match self.meta(p)? {
                            Val::Field(s, Ty::Choice(_)) => Some(S::join("(COALESCE({}, '') NOT IN ('', '[]'))", &[&s])),
                            Val::Field(s, _) => Some(S::join("({} IS NOT NULL)", &[&s])),
                            Val::Const(_) => Some(S::lit(false)),
                        },
                        None => Some(S::lit(false)),
                    },
                    _ => None,
                },
                _ => None,
            };
        }
        let recv = self.value(o)?;
        if name == "isEmpty" && args.is_empty() {
            return Some(match recv {
                Val::Const(_) => return None,
                Val::Field(s, ty) => match ty {
                    Ty::Text => S::join("({} IS NULL OR {} = '')", &[&s, &s]),
                    Ty::Choice(_) => S::join("(COALESCE({}, '') IN ('', '[]'))", &[&s]),
                    Ty::Tags(own) => S::join("(NOT {})", &[&self.tags_exists(None, own)]),
                    Ty::Ext => S::join("(NOT {})", &[&self.truthy_of(Val::Field(s, Ty::Ext))?]),
                    _ => S::join("({} IS NULL)", &[&s]),
                },
            });
        }
        match recv {
            Val::Field(s, Ty::Text) => {
                let a = self.const_args(args)?;
                let [V::Str(t)] = a.as_slice() else { return None };
                if t.is_empty() {
                    return None;
                }
                let p = || Param::Text(t.clone());
                match name {
                    "contains" => Some(S::build("(COALESCE(instr({}, ?), 0) > 0)", &[&s], vec![p()])),
                    "startsWith" => Some(S::build("COALESCE(substr({}, 1, length(?)) = ?, 0)", &[&s], vec![p(), p()])),
                    "endsWith" => Some(S::build("COALESCE(length({}) >= length(?) AND substr({}, -length(?)) = ?, 0)", &[&s, &s], vec![p(), p(), p()])),
                    _ => None,
                }
            }
            Val::Field(_, Ty::Tags(own)) => {
                let words = Self::strings(&self.const_args(args)?)?;
                let one = |w: &str| {
                    let exact = self.ctx.tags_named(w, false);
                    let ids = if own { exact } else { self.ctx.with_children(&exact) };
                    self.tags_exists(Some(&ids), own)
                };
                match name {
                    "contains" if words.len() == 1 => Some(one(&words[0])),
                    "containsAny" => Some(if words.is_empty() { S::lit(false) } else { S::all(words.iter().map(|w| one(w)).collect(), " OR ") }),
                    "containsAll" => Some(if words.is_empty() { S::lit(true) } else { S::all(words.iter().map(|w| one(w)).collect(), " AND ") }),
                    _ => None,
                }
            }
            Val::Field(s, Ty::Choice(d)) if self.ctx.defs[d].is_multiple() => {
                let words = Self::strings(&self.const_args(args)?)?;
                let one = |w: &str| match self.choice_id(d, w) {
                    Some(id) => S::build("((',' || replace(replace(replace(COALESCE({}, ''), '[', ''), ']', ''), ' ', '') || ',') LIKE ?)", &[&s], vec![Param::Text(format!("%,{id},%"))]),
                    None => S::lit(false),
                };
                match name {
                    "contains" if words.len() == 1 => Some(one(&words[0])),
                    "containsAny" => Some(if words.is_empty() { S::lit(false) } else { S::all(words.iter().map(|w| one(w)).collect(), " OR ") }),
                    "containsAll" => Some(if words.is_empty() { S::lit(true) } else { S::all(words.iter().map(|w| one(w)).collect(), " AND ") }),
                    _ => None,
                }
            }
            Val::Const(V::List(items)) if name == "contains" && args.len() == 1 => {
                let Val::Field(s, ty) = self.value(&args[0])? else { return None };
                let items: Vec<&V> = items.iter().filter(|v| !v.is_null()).collect();
                let in_list = |params: Vec<Param>| -> S {
                    if params.is_empty() {
                        return S::lit(false);
                    }
                    S::build(&format!("COALESCE({{}} IN ({}), 0)", vec!["?"; params.len()].join(", ")), &[&s], params)
                };
                match ty {
                    Ty::Text => Some(in_list(items.iter().map(|v| if let V::Str(t) = v { Some(Param::Text(t.clone())) } else { None }).collect::<Option<_>>()?)),
                    Ty::Num => Some(in_list(items.iter().map(|v| if let V::Num(n) = v { Some(Param::Real(*n)) } else { None }).collect::<Option<_>>()?)),
                    Ty::Choice(d) if !self.ctx.defs[d].is_multiple() => {
                        let labels = items.iter().map(|v| if let V::Str(t) = v { Some(t.as_str()) } else { None }).collect::<Option<Vec<_>>>()?;
                        Some(in_list(labels.iter().filter_map(|l| self.choice_id(d, l)).map(|id| Param::Text(id.to_string())).collect()))
                    }
                    Ty::Ext => {
                        let mut parts = vec![];
                        for v in items {
                            let V::Str(t) = v else { return None };
                            parts.push(self.ext_eq(t)?);
                        }
                        Some(if parts.is_empty() { S::lit(false) } else { S::all(parts, " OR ") })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

// ---- the filter tree

/// A filter tree split: the SQL of what translates, and what is left for the rows
struct Split {
    sql: Option<S>,
    residual: Option<Filter>,
}

impl Split {
    fn none() -> Split {
        Split { sql: None, residual: None }
    }
}

fn split(f: &Filter, c: &mut Compiler, errors: &mut Vec<String>, counts: &mut (usize, usize)) -> Split {
    match f {
        Filter::Expr(src) => match base_expr::parse(src) {
            Err(e) => {
                errors.push(format!("filtre {src} : {e}"));
                Split::none()
            }
            Ok(e) => match if c.ctx.force_residual { None } else { c.cond(&e) } {
                Some(s) => {
                    counts.0 += 1;
                    Split { sql: Some(s), residual: None }
                }
                None => {
                    counts.1 += 1;
                    Split { sql: None, residual: Some(f.clone()) }
                }
            },
        },
        Filter::And(children) => {
            let mut sql = vec![];
            let mut res = vec![];
            for ch in children {
                let s = split(ch, c, errors, counts);
                sql.extend(s.sql);
                res.extend(s.residual);
            }
            Split { sql: (!sql.is_empty()).then(|| S::all(sql, " AND ")), residual: match res.len() { 0 => None, 1 => res.pop(), _ => Some(Filter::And(res)) } }
        }
        Filter::Or(children) | Filter::Not(children) => {
            let mut parts = vec![];
            let mut residual = false;
            let before = *counts;
            for ch in children {
                let s = split(ch, c, errors, counts);
                residual |= s.residual.is_some();
                match (s.sql, s.residual) {
                    (Some(q), None) => parts.push(q),
                    (None, None) => {}
                    _ => {}
                }
            }
            if residual {
                // the whole node is evaluated on the rows: its leaves count as residual
                let leaves = (counts.0 - before.0) + (counts.1 - before.1);
                *counts = (before.0, before.1 + leaves);
                return Split { sql: None, residual: Some(f.clone()) };
            }
            if parts.is_empty() {
                return Split::none();
            }
            let any = S::all(parts, " OR ");
            Split { sql: Some(if matches!(f, Filter::Not(_)) { S::join("(NOT {})", &[&any]) } else { any }), residual: None }
        }
    }
}

// ---- the query

/// The query of a view, and what is left to do on its rows
#[derive(Clone, Debug)]
pub struct Query {
    pub sql: String,
    pub params: Vec<Param>,
    /// the part of the filters evaluated on the rows ([`Query::finish`])
    pub residual: Option<Filter>,
    /// leaves of filters translated into SQL, and evaluated on the rows
    pub sql_leaves: usize,
    pub residual_leaves: usize,
    /// the filters that do not parse (they are left out), in French
    pub errors: Vec<String>,
    pub sort: Vec<SortKey>,
    pub limit: Option<usize>,
}

/// Builds the query of the view `view` (out of range: the first one). See the module.
pub fn compile(vues: &Vues, view: usize, ctx: &Ctx) -> Query {
    let v = vues.views.get(view).or(vues.views.first());
    let mut conditions = vec![S::new("f.name IS NOT NULL", vec![])];
    let sep = ctx.sep;
    if !ctx.roots.is_empty() {
        let roots: Vec<S> = ctx
            .roots
            .iter()
            .map(|r| {
                let base = if r.len() > 1 { r.trim_end_matches(sep).to_owned() } else { r.clone() };
                if vues.target.recursive {
                    let prefix = if base.ends_with(sep) { base } else { format!("{base}{sep}") };
                    S::new("f.path LIKE ? ESCAPE '\\'", vec![Param::Text(format!("{}%", escape(&prefix)))])
                } else {
                    S::new("f.parent = ?", vec![Param::Text(base)])
                }
            })
            .collect();
        conditions.push(S::all(roots, " OR "));
    }
    match vues.target.kind {
        TargetKind::All => {}
        TargetKind::Files => conditions.push(S::new("COALESCE(f.is_dir, 0) = 0", vec![])),
        TargetKind::Folders => conditions.push(S::new("f.is_dir = 1", vec![])),
    }
    let mut filters: Vec<Filter> = vues.target.filters.iter().chain(v.and_then(|v| v.filters.as_ref())).cloned().collect();
    let mut errors = vec![];
    // the quick filters that are on, of the target and of the view
    for r in vues.target.quick.iter().chain(v.map_or(&[][..], |v| &v.quick[..])).filter(|r| r.active) {
        match r.to_expr(ctx.defs) {
            Ok(Some(e)) => filters.push(Filter::Expr(e)),
            Ok(None) => {}
            Err(e) => errors.push(format!("filtre « {} » : {e}", vues.title_of(&r.property))),
        }
    }
    let mut counts = (0, 0);
    let mut c = Compiler { ctx, vues, depth: 0 };
    let s = split(&Filter::And(filters), &mut c, &mut errors, &mut counts);
    conditions.extend(s.sql);
    let all = S::all(conditions, "\n  AND ");
    let mut sql = format!("{SELECT}\nWHERE {}\nORDER BY f.path", &all.sql[1..all.sql.len() - 1]);
    if let Some(n) = vues.target.limit {
        sql.push_str(&format!("\nLIMIT {n}"));
    }
    Query { sql, params: all.p, residual: s.residual, sql_leaves: counts.0, residual_leaves: counts.1, errors, sort: v.map(|v| v.sort.clone()).unwrap_or_default(), limit: v.and_then(|v| v.limit) }
}

// ---- the rows

/// A row of the query, with what the app adds to it
#[derive(Clone, Debug, Default)]
pub struct RowData {
    /// the stored path
    pub path: String,
    pub name: String,
    pub parent: String,
    pub is_dir: bool,
    pub size: Option<i64>,
    /// seconds since 1970
    pub modified: Option<f64>,
    pub last_opened: Option<f64>,
    pub open_count: i64,
    /// the fields of `pdf_info`, by their name in the file (`pages`, `canPrint`...); the empty ones are left out
    pub pdf: Vec<(String, V)>,
    /// the meta properties of the path, resolved (own value, else the one of the nearest folder above), by name:
    /// see [`meta_value`]. Filled by the app
    pub metas: Vec<(String, V)>,
    /// the tags of the path with inheritance (folders above and parent tags), as `Parent/Child`. Filled by the app
    pub tags: Vec<String>,
    /// the own tags of the path. Filled by the app
    pub own_tags: Vec<String>,
}

fn p_text(p: &Param) -> Option<String> {
    match p {
        Param::Text(s) => Some(s.clone()),
        Param::Int(i) => Some(i.to_string()),
        Param::Real(r) => Some(r.to_string()),
        Param::Null => None,
    }
}

fn p_num(p: &Param) -> Option<f64> {
    match p {
        Param::Int(i) => Some(*i as f64),
        Param::Real(r) => Some(*r),
        Param::Text(s) => s.trim().parse().ok(),
        Param::Null => None,
    }
}

/// An instant as a date of the formulas (local time)
pub fn instant(secs: f64) -> V {
    match Local.timestamp_opt(secs.floor() as i64, ((secs.fract()) * 1e9) as u32).earliest() {
        Some(t) => V::Date(t.naive_local(), true),
        None => V::Null,
    }
}

/// A day of a meta property (midnight UTC in the base) as a date of the formulas
pub fn day(secs: f64) -> V {
    match DateTime::from_timestamp(secs.floor() as i64, 0) {
        Some(t) => V::Date(t.naive_utc(), false),
        None => V::Null,
    }
}

/// The value of a meta property for the formulas, from its stored text: a choice gives the label of its option (a
/// list of labels when `multiple`), a date a day, a bool `true` / `false`. A text that does not read is `null`.
pub fn meta_value(def: &MetaDef, text: &str) -> V {
    let t = text.trim();
    match def.ty {
        MetaType::Text | MetaType::LongText | MetaType::Formula => V::Str(text.to_owned()),
        MetaType::Number => t.parse().map_or(V::Null, V::Num),
        MetaType::Bool => match t {
            "1" => V::Bool(true),
            "0" => V::Bool(false),
            _ => V::Null,
        },
        MetaType::Date => {
            let at = |s: f64| match day(s) {
                V::Date(d, _) => V::Date(d, def.config.time),
                other => other,
            };
            match crate::meta::date_parts(t) {
                (Some(s), Some(e)) => V::List(vec![at(s), at(e)]),
                (Some(s), None) => at(s),
                _ => V::Null,
            }
        }
        MetaType::Choice => {
            let labels: Vec<V> = crate::meta::decode_ids(t).iter().filter_map(|id| def.config.label_of(*id)).map(|l| V::Str(l.to_owned())).collect();
            if def.is_multiple() {
                V::List(labels)
            } else {
                labels.into_iter().next().unwrap_or(V::Null)
            }
        }
    }
}

impl RowData {
    /// Reads the columns of [`SELECT_COLUMNS`], in order. None when there are not enough or the path is empty
    pub fn from_columns(cols: &[Param]) -> Option<RowData> {
        if cols.len() < SELECT_COLUMNS.len() {
            return None;
        }
        let path = p_text(&cols[0])?;
        let mut pdf = vec![];
        for (i, (name, _, ty)) in PDF_FIELDS.iter().enumerate() {
            let c = &cols[8 + i];
            let v = match ty {
                Ty::Num => p_num(c).map(V::Num),
                Ty::Text => p_text(c).map(V::Str),
                Ty::Date(_) => p_num(c).map(instant),
                Ty::Bool => p_num(c).map(|n| V::Bool(n != 0.0)),
                _ => None,
            };
            if let Some(v) = v {
                pdf.push(((*name).to_owned(), v));
            }
        }
        Some(RowData {
            path,
            name: p_text(&cols[1]).unwrap_or_default(),
            parent: p_text(&cols[2]).unwrap_or_default(),
            is_dir: p_num(&cols[3]).is_some_and(|n| n != 0.0),
            size: p_num(&cols[4]).map(|n| n as i64),
            modified: p_num(&cols[5]),
            last_opened: p_num(&cols[6]),
            open_count: p_num(&cols[7]).map_or(0, |n| n as i64),
            pdf,
            ..Default::default()
        })
    }

    /// `file.ext`: lower case, without the dot, empty for a folder
    pub fn ext(&self) -> String {
        if self.is_dir {
            return String::new();
        }
        self.name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default()
    }

    /// `file.basename`: the name without its extension
    pub fn basename(&self) -> String {
        if self.is_dir {
            return self.name.clone();
        }
        self.name.rsplit_once('.').map_or_else(|| self.name.clone(), |(b, _)| b.to_owned())
    }
}

/// Evaluates the fields and the residual filters of a `.vues` on rows
pub struct Evaluator {
    formulas: Formulas,
    this: Arc<NoteData>,
    now: NaiveDateTime,
    roots: Vec<String>,
    sep: char,
    fold_paths: bool,
}

/// `file.inFolder("X")` with its argument in lower case (the stored paths of Windows)
fn lower_in_folder(e: &Expr) -> Expr {
    let m = |e: &Expr| Box::new(lower_in_folder(e));
    match e {
        Expr::Method(o, name, args) if name == "inFolder" && matches!(&**o, Expr::Ident(n) if n == "file") => {
            Expr::Method(o.clone(), name.clone(), args.iter().map(|a| if let Expr::Lit(V::Str(s)) = a { Expr::Lit(V::Str(s.to_lowercase())) } else { lower_in_folder(a) }).collect())
        }
        Expr::List(v) => Expr::List(v.iter().map(lower_in_folder).collect()),
        Expr::Map(v) => Expr::Map(v.iter().map(|(k, e)| (k.clone(), lower_in_folder(e))).collect()),
        Expr::Unary(op, a) => Expr::Unary(*op, m(a)),
        Expr::Binary(op, a, b) => Expr::Binary(op, m(a), m(b)),
        Expr::Member(o, n) => Expr::Member(m(o), n.clone()),
        Expr::Index(o, i) => Expr::Index(m(o), m(i)),
        Expr::Call(n, args) => Expr::Call(n.clone(), args.iter().map(lower_in_folder).collect()),
        Expr::Method(o, n, args) => Expr::Method(m(o), n.clone(), args.iter().map(lower_in_folder).collect()),
        Expr::Lit(_) | Expr::Ident(_) => e.clone(),
    }
}

impl Evaluator {
    pub fn new(vues: &Vues, ctx: &Ctx) -> Evaluator {
        let formulas = vues.formulas.iter().map(|(k, src)| (k.clone(), base_expr::parse(src).map(|e| if ctx.fold_paths { lower_in_folder(&e) } else { e }))).collect();
        let name = ctx.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut this = NoteData::synthetic(&name, vec![]);
        this.path = ctx.file.to_path_buf();
        Evaluator { formulas, this: Arc::new(this), now: ctx.now, roots: ctx.roots.clone(), sep: ctx.sep, fold_paths: ctx.fold_paths }
    }

    /// The note the formulas see for a row
    pub fn note(&self, row: &RowData) -> Arc<NoteData> {
        let sep = self.sep;
        let slashes = |s: &str| s.replace(sep, "/");
        let root = self.roots.iter().map(|r| r.trim_end_matches(sep)).find(|r| row.path.starts_with(&format!("{r}{sep}")));
        let folder = match root {
            Some(r) => slashes(row.parent.strip_prefix(r).unwrap_or(&row.parent)).trim_matches('/').to_owned(),
            None => slashes(&row.parent).trim_matches('/').to_owned(),
        };
        let mtime = row.modified.map(instant);
        let naive = |v: &Option<V>| match v {
            Some(V::Date(d, _)) => *d,
            _ => NaiveDateTime::default(),
        };
        let mut props: Vec<(String, V)> = row.metas.iter().filter(|(_, v)| !v.is_null()).cloned().collect();
        props.push(("meta".into(), V::Map(row.metas.clone())));
        props.push(("pdf".into(), V::Map(row.pdf.clone())));
        let ext = row.ext();
        let opt = |v: Option<V>| v.unwrap_or(V::Null);
        let extra = vec![
            ("path".to_owned(), V::Str(row.path.clone())),
            ("folder".to_owned(), V::Str(row.parent.clone())),
            ("ext".to_owned(), V::Str(ext.clone())),
            ("icon".to_owned(), V::Str(ext.clone())),
            ("basename".to_owned(), V::Str(row.basename())),
            ("isDir".to_owned(), V::Bool(row.is_dir)),
            ("size".to_owned(), opt(row.size.map(|n| V::Num(n as f64)))),
            ("mtime".to_owned(), opt(mtime.clone())),
            ("lastOpened".to_owned(), opt(row.last_opened.map(instant))),
            ("openCount".to_owned(), V::Num(row.open_count as f64)),
            ("ownTags".to_owned(), V::List(row.own_tags.iter().cloned().map(V::Str).collect())),
            ("tags".to_owned(), V::List(row.tags.iter().cloned().map(V::Str).collect())),
        ];
        Arc::new(NoteData {
            path: row.path.clone().into(),
            rel: slashes(&row.path),
            name: row.name.clone(),
            basename: row.basename(),
            ext,
            folder,
            size: row.size.unwrap_or(0).max(0) as u64,
            ctime: naive(&mtime),
            mtime: naive(&mtime),
            mtime_raw: None,
            props,
            raw: vec![],
            tags: row.tags.clone(),
            links: vec![],
            extra,
        })
    }

    fn ctx<'a>(&'a self, note: Arc<NoteData>) -> EvalCtx<'a> {
        EvalCtx::new(note, self.this.clone(), &NoVault, self.now, &self.formulas)
    }

    fn parse(&self, src: &str) -> Result<Expr, String> {
        base_expr::parse(src).map(|e| if self.fold_paths { lower_in_folder(&e) } else { e })
    }

    /// An expression read as the filters are (paths in lower case on Windows)
    pub fn parse_expr(&self, src: &str) -> Result<Expr, String> {
        self.parse(src)
    }

    /// The value of an expression for a row
    pub fn eval_expr(&self, note: &Arc<NoteData>, e: &Expr) -> Result<V, String> {
        self.ctx(note.clone()).eval(e)
    }

    /// The value of a field (`meta.Statut`, `file.size`, `formula.x`...) or of an expression for a row
    pub fn value(&self, note: &Arc<NoteData>, id: &str) -> Result<V, String> {
        let e = match self.parse(id) {
            Ok(e) => e,
            // the id of a property with spaces (`A informer`) is a name, not an expression: it is read as `meta["A informer"]`
            Err(message) => match crate::vues::field(id) {
                crate::vues::Field::Meta(name) if name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-' | ':' | '\u{a0}')) => self.parse(&format!("meta[\"{name}\"]")).map_err(|_| message)?,
                _ => return Err(message),
            },
        };
        self.ctx(note.clone()).eval(&e)
    }

    /// A filter on a row: None when it has no condition (its leaves do not parse); an error counts as false
    pub fn passes(&self, f: &Filter, note: &Arc<NoteData>, errors: &mut Vec<String>) -> Option<bool> {
        match f {
            Filter::Expr(src) => {
                let e = self.parse(src).ok()?;
                match self.ctx(note.clone()).eval(&e) {
                    Ok(v) => Some(truthy(&v)),
                    Err(m) => {
                        let m = format!("filtre {src} : {m}");
                        if !errors.contains(&m) {
                            errors.push(m);
                        }
                        Some(false)
                    }
                }
            }
            Filter::And(v) => {
                let r: Vec<bool> = v.iter().filter_map(|c| self.passes(c, note, errors)).collect();
                (!r.is_empty()).then(|| r.iter().all(|b| *b))
            }
            Filter::Or(v) | Filter::Not(v) => {
                let r: Vec<bool> = v.iter().filter_map(|c| self.passes(c, note, errors)).collect();
                if r.is_empty() {
                    return None;
                }
                let any = r.iter().any(|b| *b);
                Some(if matches!(f, Filter::Not(_)) { !any } else { any })
            }
        }
    }
}

/// The rows of a view, ready to draw
#[derive(Clone, Debug, Default)]
pub struct Finished {
    pub rows: Vec<RowData>,
    /// before the limit of the view
    pub total: usize,
    /// the errors of evaluation of the residual filter and of the sort, once each, in French
    pub errors: Vec<String>,
}

impl Query {
    /// Applies the residual filter, the sort and the limit of the view to the rows of the query
    pub fn finish(&self, rows: Vec<RowData>, ev: &Evaluator) -> Finished {
        let mut errors = vec![];
        let mut kept: Vec<(RowData, Arc<NoteData>)> = rows
            .into_iter()
            .map(|r| {
                let n = ev.note(&r);
                (r, n)
            })
            .filter(|(_, n)| self.residual.as_ref().is_none_or(|f| ev.passes(f, n, &mut errors).unwrap_or(true)))
            .collect();
        if !self.sort.is_empty() {
            let keys: Vec<Vec<V>> = kept
                .iter()
                .map(|(_, n)| {
                    self.sort
                        .iter()
                        .map(|k| {
                            ev.value(n, &k.property).unwrap_or_else(|m| {
                                let m = format!("tri {} : {m}", k.property);
                                if !errors.contains(&m) {
                                    errors.push(m);
                                }
                                V::Null
                            })
                        })
                        .collect()
                })
                .collect();
            let mut order: Vec<usize> = (0..kept.len()).collect();
            order.sort_by(|&a, &b| {
                for (i, k) in self.sort.iter().enumerate() {
                    let o = sort_order(&keys[a][i], &keys[b][i]);
                    let o = if k.descending { o.reverse() } else { o };
                    if o.is_ne() {
                        return o;
                    }
                }
                path_order(&kept[a].0.path, &kept[b].0.path)
            });
            let mut slots: Vec<Option<(RowData, Arc<NoteData>)>> = kept.into_iter().map(Some).collect();
            kept = order.into_iter().filter_map(|i| slots[i].take()).collect();
        } else {
            // the base gives the rows by path in byte order: "fichier-102" before "fichier-12"
            kept.sort_by(|a, b| path_order(&a.0.path, &b.0.path));
        }
        let total = kept.len();
        if let Some(n) = self.limit {
            kept.truncate(n);
        }
        Finished { rows: kept.into_iter().map(|(r, _)| r).collect(), total, errors }
    }
}

/// Paths in natural order, folder by folder ("fichier-12" before "fichier-102")
fn path_order(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.split('/'), b.split('/'));
    loop {
        match (x.next(), y.next()) {
            (Some(p), Some(q)) => match finder_widgets::columns::natural_cmp(p, q).then_with(|| p.cmp(q)) {
                std::cmp::Ordering::Equal => {}
                o => return o,
            },
            (p, q) => return p.is_some().cmp(&q.is_some()),
        }
    }
}

// ---- tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_without_a_sort_come_in_natural_order() {
        assert!(path_order("/a/fichier-12.md", "/a/fichier-102.md").is_lt());
        assert!(path_order("/a/b/z.md", "/a/b2/a.md").is_lt());
        assert!(path_order("/a/b", "/a/b/c").is_lt());
    }
    use crate::meta::{ChoiceOption, Config};
    use chrono::NaiveDate;
    use rusqlite::{types::Value, Connection};

    const SCHEMA: &str = "
        CREATE TABLE tags (id INTEGER PRIMARY KEY, name TEXT NOT NULL, color TEXT NOT NULL DEFAULT '#000000', parent_id INTEGER, position INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE items (path TEXT NOT NULL, tag_id INTEGER NOT NULL, PRIMARY KEY (path, tag_id));
        CREATE TABLE files (path TEXT PRIMARY KEY, last_opened REAL, open_count INTEGER NOT NULL DEFAULT 0, name TEXT, parent TEXT, is_dir INTEGER, size INTEGER, modified REAL, last_seen REAL, last_full_scan REAL);
        CREATE TABLE pdf_info (path TEXT PRIMARY KEY, size INTEGER, mtime REAL, pages INTEGER, encrypted INTEGER, needs_password INTEGER, can_print INTEGER, can_copy INTEGER, can_modify INTEGER, can_annotate INTEGER, can_fill_forms INTEGER, can_assemble INTEGER, title TEXT, author TEXT, subject TEXT, keywords TEXT, creator TEXT, producer TEXT, created REAL, modified REAL, pdf_version TEXT, error TEXT, read_at REAL);
        CREATE TABLE meta_defs (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, type TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', config TEXT NOT NULL DEFAULT '{}', position INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE meta_values (path TEXT NOT NULL, def_id INTEGER NOT NULL, value TEXT NOT NULL, source TEXT NOT NULL DEFAULT 'user', PRIMARY KEY (path, def_id));
    ";

    fn opt(id: i64, label: &str) -> ChoiceOption {
        ChoiceOption { id, label: label.into(), color: String::new() }
    }

    fn defs() -> Vec<MetaDef> {
        let d = |id, name: &str, ty, config| MetaDef { id, name: name.into(), ty, description: String::new(), config };
        vec![
            d(1, "Statut", MetaType::Choice, Config { options: vec![opt(1, "À faire"), opt(2, "En cours"), opt(3, "Validé"), opt(4, "Archivé")], ..Default::default() }),
            d(2, "Échéance", MetaType::Date, Config::default()),
            d(3, "Montant", MetaType::Number, Config::default()),
            d(4, "Client", MetaType::Text, Config::default()),
            d(5, "Payée", MetaType::Bool, Config::default()),
            d(6, "Thèmes", MetaType::Choice, Config { multiple: true, options: vec![opt(1, "Rouge"), opt(2, "Vert"), opt(3, "Bleu")], ..Default::default() }),
            d(7, "Résumé", MetaType::Formula, Config { formula: "{filename}".into(), ..Default::default() }),
        ]
    }

    fn tags() -> Vec<TagNode> {
        let t = |id, name: &str, parent| TagNode { id, name: name.into(), parent, color: String::new() };
        vec![t(1, "Client", None), t(2, "Actif", Some(1)), t(3, "Ancien", Some(1)), t(4, "Facture", None), t(5, "Urgent", None)]
    }

    fn secs(y: i32, m: u32, d: u32) -> f64 {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp() as f64
    }

    /// A base: /r is the root; folders a (tag Client/Actif, Statut En cours), a/sub, b (tag Client/Ancien), archives
    fn base() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        for t in tags() {
            db.execute("INSERT INTO tags (id, name, parent_id) VALUES (?, ?, ?)", rusqlite::params![t.id, t.name, t.parent]).unwrap();
        }
        for d in defs() {
            db.execute("INSERT INTO meta_defs (id, name, type, config) VALUES (?, ?, ?, ?)", rusqlite::params![d.id, d.name, d.ty.name(), d.config.to_json()]).unwrap();
        }
        let file = |path: &str, is_dir: bool, size: i64, modified: f64| {
            let (parent, name) = path.rsplit_once('/').unwrap();
            db.execute("INSERT INTO files (path, name, parent, is_dir, size, modified, open_count) VALUES (?, ?, ?, ?, ?, ?, ?)", rusqlite::params![path, name, parent, is_dir as i64, size, modified, size % 3]).unwrap();
        };
        file("/r", true, 0, secs(2025, 1, 1));
        file("/r/a", true, 0, secs(2025, 1, 2));
        file("/r/a/sub", true, 0, secs(2025, 1, 3));
        file("/r/b", true, 0, secs(2025, 1, 4));
        file("/r/archives", true, 0, secs(2025, 1, 5));
        file("/r/a/devis.PDF", false, 1200, secs(2025, 3, 1));
        file("/r/a/notes.md", false, 50, secs(2025, 6, 1));
        file("/r/a/sub/facture_01.pdf", false, 9000, secs(2025, 7, 1));
        file("/r/a/sub/photo.jpg", false, 300000, secs(2024, 12, 24));
        file("/r/b/contrat.docx", false, 4000, secs(2023, 5, 5));
        file("/r/b/facture 2.pdf", false, 8000, secs(2025, 11, 30));
        file("/r/archives/vieux.pdf", false, 10, secs(2020, 1, 1));
        file("/r/archives/.cache", false, 1, secs(2020, 1, 1));
        file("/r/sans extension", false, 7, secs(2025, 2, 2));
        file("/out/ailleurs.pdf", false, 5, secs(2025, 2, 2));
        db.execute("INSERT INTO files (path, last_opened, open_count) VALUES ('/r/jamais indexé.pdf', 1, 1)", []).unwrap();
        let pdf = |path: &str, pages: i64, title: Option<&str>, author: &str, copy: i64, error: Option<&str>| {
            db.execute("INSERT INTO pdf_info (path, pages, title, author, can_copy, error, created) VALUES (?, ?, ?, ?, ?, ?, ?)", rusqlite::params![path, pages, title, author, copy, error, secs(2024, 2, 2)]).unwrap();
        };
        pdf("/r/a/devis.PDF", 2, Some("Devis Dupont"), "Alice", 1, None);
        pdf("/r/a/sub/facture_01.pdf", 12, Some("Facture janvier"), "Bob", 0, None);
        pdf("/r/b/facture 2.pdf", 1, None, "Alice", 1, None);
        pdf("/r/archives/vieux.pdf", 0, None, "", 1, Some("illisible"));
        let item = |path: &str, tag: i64| db.execute("INSERT INTO items (path, tag_id) VALUES (?, ?)", rusqlite::params![path, tag]).unwrap();
        item("/r/a", 2);
        item("/r/b", 3);
        item("/r/a/sub/facture_01.pdf", 4);
        item("/r/b/facture 2.pdf", 4);
        item("/r/b/facture 2.pdf", 5);
        let meta = |path: &str, def: i64, value: &str| db.execute("INSERT INTO meta_values (path, def_id, value) VALUES (?, ?, ?)", rusqlite::params![path, def, value]).unwrap();
        meta("/r/a", 1, "2");
        meta("/r/a/sub/facture_01.pdf", 1, "3");
        meta("/r/b", 1, "4");
        meta("/r/a/devis.PDF", 2, &secs(2025, 12, 15).to_string());
        meta("/r/a/sub/facture_01.pdf", 2, &secs(2025, 11, 1).to_string());
        meta("/r/a/devis.PDF", 3, "1500.5");
        meta("/r/a/sub/facture_01.pdf", 3, "90");
        meta("/r/b/facture 2.pdf", 3, "300");
        meta("/r/a", 4, "Dupont");
        meta("/r/b", 4, "Martin & fils");
        meta("/r/a/sub/facture_01.pdf", 5, "1");
        meta("/r/b/facture 2.pdf", 5, "0");
        meta("/r/a/notes.md", 6, "[1,3]");
        meta("/r/a/sub/photo.jpg", 6, "[2]");
        db
    }

    fn to_param(v: Value) -> Param {
        match v {
            Value::Null => Param::Null,
            Value::Integer(i) => Param::Int(i),
            Value::Real(r) => Param::Real(r),
            Value::Text(t) => Param::Text(t),
            Value::Blob(_) => Param::Null,
        }
    }

    fn to_value(p: &Param) -> Value {
        match p {
            Param::Null => Value::Null,
            Param::Int(i) => Value::Integer(*i),
            Param::Real(r) => Value::Real(*r),
            Param::Text(t) => Value::Text(t.clone()),
        }
    }

    /// The meta values and the tags of a path, computed in Rust (the way the apps do)
    fn fill(db: &Connection, row: &mut RowData, ctx: &Ctx) {
        let ancestors = |path: &str| -> Vec<String> {
            let mut out = vec![path.to_owned()];
            let mut p = path.to_owned();
            while let Some((up, _)) = p.rsplit_once('/') {
                if up.is_empty() {
                    break;
                }
                out.push(up.to_owned());
                p = up.to_owned();
            }
            out
        };
        for d in ctx.defs {
            if d.ty == MetaType::Formula {
                row.metas.push((d.name.clone(), V::Str(row.name.clone())));
                continue;
            }
            let found = ancestors(&row.path).into_iter().find_map(|a| db.query_row("SELECT value FROM meta_values WHERE path = ? AND def_id = ?", rusqlite::params![a, d.id], |r| r.get::<_, String>(0)).ok());
            row.metas.push((d.name.clone(), found.map_or(V::Null, |t| meta_value(d, &t))));
        }
        let mut own = db.prepare("SELECT tag_id FROM items WHERE path = ?").unwrap();
        let mut ids = |p: &str| own.query_map([p], |r| r.get::<_, i64>(0)).unwrap().map(Result::unwrap).collect::<Vec<i64>>();
        row.own_tags = ids(&row.path).into_iter().filter_map(|i| ctx.tag_path(i)).collect();
        let mut all = vec![];
        for a in ancestors(&row.path) {
            for id in ids(&a) {
                let mut at = Some(id);
                while let Some(i) = at {
                    let p = ctx.tag_path(i).unwrap();
                    if !all.contains(&p) {
                        all.push(p);
                    }
                    at = ctx.tags.iter().find(|t| t.id == i).and_then(|t| t.parent);
                }
            }
        }
        row.tags = all;
    }

    fn run(db: &Connection, vues: &Vues, ctx: &Ctx) -> (Query, Finished) {
        let q = compile(vues, 0, ctx);
        let mut st = db.prepare(&q.sql).unwrap_or_else(|e| panic!("{e}\n{}", q.sql));
        let rows: Vec<RowData> = st
            .query_map(rusqlite::params_from_iter(q.params.iter().map(to_value)), |r| Ok((0..SELECT_COLUMNS.len()).map(|i| to_param(r.get::<_, Value>(i).unwrap())).collect::<Vec<_>>()))
            .unwrap_or_else(|e| panic!("{e}\n{}\n{:?}", q.sql, q.params))
            .map(|r| {
                let mut row = RowData::from_columns(&r.unwrap()).unwrap();
                fill(db, &mut row, ctx);
                row
            })
            .collect();
        let ev = Evaluator::new(vues, ctx);
        let f = q.finish(rows, &ev);
        (q, f)
    }

    fn ctx<'a>(defs: &'a [MetaDef], tags: &'a [TagNode], force: bool) -> Ctx<'a> {
        Ctx { file: Path::new("/r/projets.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs, tags, now: NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap(), force_residual: force }
    }

    fn vues_with(filter: &str, kind: &str) -> Vues {
        let text = format!("version: 1\ntarget:\n  roots: ['.']\n  kind: {kind}\n  filters:\n    and:\n      - {}\nformulas:\n  gros: 'file.size > 1000'\n  ttc: 'meta.Montant * 1.2'\n", crate::frontmatter::scalar(filter, false));
        Vues::parse(&text).unwrap()
    }

    fn names(f: &Finished) -> Vec<String> {
        let mut v: Vec<String> = f.rows.iter().map(|r| r.path.trim_start_matches("/r/").to_owned()).collect();
        v.sort();
        v
    }

    /// Each filter: SQL and the evaluation in Rust give the same rows, and the filter is (or is not) in SQL
    #[test]
    fn sql_and_rust_agree() {
        let db = base();
        let (defs, tags) = (defs(), tags());
        let cases: &[(&str, bool, &[&str])] = &[
            ("file.ext == \"pdf\"", true, &["a/devis.PDF", "a/sub/facture_01.pdf", "archives/vieux.pdf", "b/facture 2.pdf"]),
            ("file.ext != \"pdf\"", true, &["a/notes.md", "a/sub/photo.jpg", "archives/.cache", "b/contrat.docx", "sans extension"]),
            ("[\"pdf\", \"md\"].contains(file.ext)", true, &["a/devis.PDF", "a/notes.md", "a/sub/facture_01.pdf", "archives/vieux.pdf", "b/facture 2.pdf"]),
            ("file.ext == \"PDF\"", true, &[]),
            ("file.ext", true, &["a/devis.PDF", "a/notes.md", "a/sub/facture_01.pdf", "a/sub/photo.jpg", "archives/.cache", "archives/vieux.pdf", "b/contrat.docx", "b/facture 2.pdf"]),
            ("file.size > 4000", true, &["a/sub/facture_01.pdf", "a/sub/photo.jpg", "b/facture 2.pdf"]),
            ("file.size / 2 >= 4500", true, &["a/sub/facture_01.pdf", "a/sub/photo.jpg"]),
            ("file.mtime >= date(\"2025-06-01\")", true, &["a/notes.md", "a/sub/facture_01.pdf", "b/facture 2.pdf"]),
            ("file.mtime > now() - \"365d\"", true, &["a/devis.PDF", "a/notes.md", "a/sub/facture_01.pdf", "a/sub/photo.jpg", "b/facture 2.pdf", "sans extension"]),
            ("file.hasTag(\"Client\")", true, &["a/devis.PDF", "a/notes.md", "a/sub/facture_01.pdf", "a/sub/photo.jpg", "b/contrat.docx", "b/facture 2.pdf"]),
            ("file.hasTag(\"client/actif\")", true, &["a/devis.PDF", "a/notes.md", "a/sub/facture_01.pdf", "a/sub/photo.jpg"]),
            ("file.hasTag(\"Facture\", \"Inconnu\")", true, &["a/sub/facture_01.pdf", "b/facture 2.pdf"]),
            ("file.tags.contains(\"Client\")", true, &["a/devis.PDF", "a/notes.md", "a/sub/facture_01.pdf", "a/sub/photo.jpg", "b/contrat.docx", "b/facture 2.pdf"]),
            ("file.ownTags.containsAll([\"Facture\", \"Urgent\"])", true, &["b/facture 2.pdf"]),
            ("file.ownTags.isEmpty()", true, &["a/devis.PDF", "a/notes.md", "a/sub/photo.jpg", "archives/.cache", "archives/vieux.pdf", "b/contrat.docx", "sans extension"]),
            ("file.inFolder(\"a\")", true, &["a/devis.PDF", "a/notes.md", "a/sub/facture_01.pdf", "a/sub/photo.jpg"]),
            ("file.inFolder(\"a/sub\") || file.inFolder(\"b\")", true, &["a/sub/facture_01.pdf", "a/sub/photo.jpg", "b/contrat.docx", "b/facture 2.pdf"]),
            ("!file.inFolder(\"archives\") && file.ext == \"pdf\"", true, &["a/devis.PDF", "a/sub/facture_01.pdf", "b/facture 2.pdf"]),
            ("meta.Statut == \"En cours\"", true, &["a/devis.PDF", "a/notes.md", "a/sub/photo.jpg"]),
            ("meta.Statut != \"Archivé\"", true, &["a/devis.PDF", "a/notes.md", "a/sub/facture_01.pdf", "a/sub/photo.jpg", "archives/.cache", "archives/vieux.pdf", "sans extension"]),
            ("meta.Statut == \"Inexistant\"", true, &[]),
            ("[\"Validé\", \"Archivé\"].contains(meta.Statut)", true, &["a/sub/facture_01.pdf", "b/contrat.docx", "b/facture 2.pdf"]),
            ("Statut.isEmpty()", true, &["archives/.cache", "archives/vieux.pdf", "sans extension"]),
            ("meta.Échéance < today() + \"30d\"", true, &["a/devis.PDF", "a/sub/facture_01.pdf"]),
            ("meta.Échéance < date(\"2025-12-01\")", true, &["a/sub/facture_01.pdf"]),
            ("meta.Échéance == \"2025-12-15\"", true, &["a/devis.PDF"]),
            ("meta.Montant >= 300", true, &["a/devis.PDF", "b/facture 2.pdf"]),
            ("formula.ttc > 100", true, &["a/devis.PDF", "a/sub/facture_01.pdf", "b/facture 2.pdf"]),
            ("formula.gros", true, &["a/devis.PDF", "a/sub/facture_01.pdf", "a/sub/photo.jpg", "b/contrat.docx", "b/facture 2.pdf"]),
            ("meta[\"Client\"].contains(\"&\")", true, &["b/contrat.docx", "b/facture 2.pdf"]),
            ("Client.startsWith(\"Dup\")", true, &["a/devis.PDF", "a/notes.md", "a/sub/facture_01.pdf", "a/sub/photo.jpg"]),
            ("Client.endsWith(\"fils\")", true, &["b/contrat.docx", "b/facture 2.pdf"]),
            // a quick filter "ne commence pas par" (vues_rules): an empty field does not match
            ("!meta.Client.isEmpty() && (!(meta.Client.lower().startsWith(\"dup\")))", false, &["b/contrat.docx", "b/facture 2.pdf"]),
            ("Client == null", true, &["archives/.cache", "archives/vieux.pdf", "sans extension"]),
            ("meta.Payée", true, &["a/sub/facture_01.pdf"]),
            ("meta.Payée == false", true, &["b/facture 2.pdf"]),
            ("!meta.Payée", true, &["a/devis.PDF", "a/notes.md", "a/sub/photo.jpg", "archives/.cache", "archives/vieux.pdf", "b/contrat.docx", "b/facture 2.pdf", "sans extension"]),
            ("meta.Thèmes.contains(\"Bleu\")", true, &["a/notes.md"]),
            ("meta.Thèmes.containsAny([\"Vert\", \"Rouge\"])", true, &["a/notes.md", "a/sub/photo.jpg"]),
            ("meta.Inconnue == null", true, &["a/devis.PDF", "a/notes.md", "a/sub/facture_01.pdf", "a/sub/photo.jpg", "archives/.cache", "archives/vieux.pdf", "b/contrat.docx", "b/facture 2.pdf", "sans extension"]),
            ("file.hasProperty(\"Échéance\")", true, &["a/devis.PDF", "a/sub/facture_01.pdf"]),
            ("pdf.pages > 1", true, &["a/devis.PDF", "a/sub/facture_01.pdf"]),
            ("pdf.error.isEmpty() && file.ext == \"pdf\"", true, &["a/devis.PDF", "a/sub/facture_01.pdf", "b/facture 2.pdf"]),
            ("pdf.canCopy == false", true, &["a/sub/facture_01.pdf"]),
            ("pdf.author == \"Alice\"", true, &["a/devis.PDF", "b/facture 2.pdf"]),
            ("pdf.created < today()", true, &["a/devis.PDF", "a/sub/facture_01.pdf", "archives/vieux.pdf", "b/facture 2.pdf"]),
            ("file.openCount == 2", true, &["a/notes.md", "b/facture 2.pdf"]),
            // the residual ones
            ("file.name.lower().contains(\"facture\")", false, &["a/sub/facture_01.pdf", "b/facture 2.pdf"]),
            ("file.name.replace(/^f.*/i, \"\") == \"\" || file.basename == \"devis\"", false, &["a/devis.PDF", "a/sub/facture_01.pdf", "b/facture 2.pdf"]),
            ("meta.Résumé == \"notes.md\"", false, &["a/notes.md"]),
            ("file.basename == \"devis\"", false, &["a/devis.PDF"]),
            ("this.file.name == \"projets.vues\" && file.ext == \"md\"", false, &["a/notes.md"]),
        ];
        for (filter, in_sql, expected) in cases {
            let v = vues_with(filter, "files");
            let (q, sql) = run(&db, &v, &ctx(&defs, &tags, false));
            let (_, rust) = run(&db, &v, &ctx(&defs, &tags, true));
            assert_eq!(names(&sql), names(&rust), "{filter}: SQL and Rust differ\n{}\n{:?}\nerrors {:?} {:?}", q.sql, q.params, sql.errors, rust.errors);
            assert_eq!(names(&sql), *expected, "{filter}\n{}", q.sql);
            assert_eq!(q.residual.is_none(), *in_sql, "{filter}: residual {:?}", q.residual);
        }
    }

    #[test]
    fn target_roots_kind_and_trees() {
        let db = base();
        let (defs, tags) = (defs(), tags());
        let c = ctx(&defs, &tags, false);
        let v = Vues::parse("version: 1\ntarget:\n  kind: folders\n").unwrap();
        assert_eq!(names(&run(&db, &v, &c).1), ["a", "a/sub", "archives", "b"]);
        let v = Vues::parse("version: 1\ntarget:\n  recursive: false\n").unwrap();
        assert_eq!(names(&run(&db, &v, &c).1), ["a", "archives", "b", "sans extension"]);
        // a tree: or / not with a residual leaf goes whole to Rust, the and keeps its SQL part
        let v = Vues::parse("version: 1\ntarget:\n  kind: files\n  filters:\n    and:\n      - 'file.size > 5'\n      - or:\n          - 'file.name.lower().startsWith(\"f\")'\n          - 'meta.Montant > 1000'\n      - not:\n          - 'file.inFolder(\"b\")'\n      - 'file.ext == '\n").unwrap();
        let (q, f) = run(&db, &v, &c);
        assert_eq!(names(&f), ["a/devis.PDF", "a/sub/facture_01.pdf"]);
        assert_eq!((q.sql_leaves, q.residual_leaves), (2, 2));
        assert_eq!(q.errors.len(), 1);
        assert!(matches!(q.residual, Some(Filter::Or(_))), "{:?}", q.residual);
        let (_, r) = run(&db, &v, &ctx(&defs, &tags, true));
        assert_eq!(names(&r), names(&f));
        // the whole base
        let mut c2 = ctx(&defs, &tags, false);
        c2.roots = vec![];
        let v = Vues::parse("version: 1\ntarget:\n  kind: files\n  filters: 'file.inFolder(\"/out\")'\n").unwrap();
        let (_, f) = run(&db, &v, &c2);
        assert_eq!(f.rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["/out/ailleurs.pdf"]);
        c2.force_residual = true;
        assert_eq!(run(&db, &v, &c2).1.rows.len(), 1);
    }

    #[test]
    fn view_filters_sort_and_limit() {
        let db = base();
        let (defs, tags) = (defs(), tags());
        let c = ctx(&defs, &tags, false);
        let v = Vues::parse(
            "version: 1\ntarget:\n  kind: files\nviews:\n  - type: table\n    filters: 'file.ext == \"pdf\"'\n    sort:\n      - property: meta.Montant\n        direction: desc\n      - property: file.name\n    limit: 3\n",
        )
        .unwrap();
        let (q, f) = run(&db, &v, &c);
        assert!(q.residual.is_none());
        assert_eq!(f.total, 4);
        assert_eq!(f.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["devis.PDF", "facture 2.pdf", "facture_01.pdf"]);
        let row = &f.rows[0];
        assert_eq!(row.pdf.iter().find(|(k, _)| k == "title").map(|(_, v)| v.show()), Some("Devis Dupont".into()));
        let ev = Evaluator::new(&v, &c);
        let n = ev.note(row);
        assert_eq!(ev.value(&n, "meta.Statut").unwrap().show(), "En cours");
        assert_eq!(ev.value(&n, "file.folder").unwrap().show(), "/r/a");
        assert_eq!(ev.value(&n, "file.ext").unwrap().show(), "pdf");
        // a property whose name has spaces is read by its name, and `meta.` or `meta[""]` say the same
        assert_eq!(ev.value(&n, "meta[\"Statut\"]").unwrap().show(), "En cours");
        assert!(ev.value(&n, "Un nom avec espaces").is_ok_and(|v| matches!(v, V::Null)), "an unknown name is empty, not an error");
        assert!(ev.value(&n, "meta.Un autre nom").is_ok());
        assert!(ev.value(&n, "1 +").is_err(), "an expression that is wrong stays an error");
        assert_eq!(ev.value(&n, "file.tags").unwrap().show(), V::List(vec![V::Str("Client/Actif".into()), V::Str("Client".into())]).show());
        let v = Vues::parse("version: 1\ntarget:\n  kind: files\n  limit: 2\n").unwrap();
        assert_eq!(run(&db, &v, &c).1.rows.len(), 2);
    }

    #[test]
    fn windows_paths() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        for (path, parent, name, dir) in [("c:\\docs", "c:\\", "docs", 1), ("c:\\docs\\archives", "c:\\docs", "Archives", 1), ("c:\\docs\\archives\\x.pdf", "c:\\docs\\archives", "x.pdf", 0), ("c:\\docs\\y_z.pdf", "c:\\docs", "y_z.pdf", 0), ("c:\\docsx\\w.pdf", "c:\\docsx", "w.pdf", 0)] {
            db.execute("INSERT INTO files (path, name, parent, is_dir, size) VALUES (?, ?, ?, ?, 1)", rusqlite::params![path, name, parent, dir]).unwrap();
        }
        let (defs, tags) = (vec![], vec![]);
        let make = |force| Ctx { file: Path::new("c:\\docs\\v.vues"), roots: vec!["c:\\docs".into()], sep: '\\', fold_paths: true, defs: &defs, tags: &tags, now: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap(), force_residual: force };
        for (filter, expected) in [("file.inFolder(\"Archives\")", vec!["c:\\docs\\archives\\x.pdf"]), ("!file.inFolder(\"Archives\")", vec!["c:\\docs\\y_z.pdf"]), ("file.folder == \"c:\\\\docs\"", vec!["c:\\docs\\y_z.pdf"])] {
            let v = Vues::parse(&format!("version: 1\ntarget:\n  kind: files\n  filters: {}\n", crate::frontmatter::scalar(filter, false))).unwrap();
            for force in [false, true] {
                let (q, f) = run(&db, &v, &make(force));
                assert_eq!(f.rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), expected, "{filter} {force}\n{}", q.sql);
            }
        }
    }

    /// On a real base (`FINDER_VUES_DB`, the `tags.db`) and a folder of it (`FINDER_VUES_ROOT`): a `.vues` filters,
    /// sorts and reads the `pdf.*` fields that the indexation wrote
    #[test]
    #[ignore = "needs FINDER_VUES_DB and FINDER_VUES_ROOT"]
    fn a_real_base_gives_the_pdf_fields() {
        let (Ok(db), Ok(root)) = (std::env::var("FINDER_VUES_DB"), std::env::var("FINDER_VUES_ROOT")) else { return };
        let db = Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let root = if cfg!(windows) { root.to_lowercase() } else { root };
        let ctx = Ctx {
            file: Path::new("essai.vues"),
            roots: vec![root.clone()],
            sep: std::path::MAIN_SEPARATOR,
            fold_paths: cfg!(windows),
            defs: &[],
            tags: &[],
            now: chrono::Local::now().naive_local(),
            force_residual: false,
        };
        let text = "version: 1\ntarget:\n  roots: ['.']\n  kind: files\n  filters: 'pdf.pages > 20 && !pdf.encrypted'\nviews:\n  - type: table\n    name: Gros PDF\n    order: [file.name, pdf.pages, pdf.title, pdf.author, pdf.producer, pdf.version, pdf.created, pdf.canCopy]\n    sort:\n      - property: pdf.pages\n        direction: DESC\n    limit: 5\n";
        let vues = Vues::parse(text).unwrap();
        let (q, f) = run(&db, &vues, &ctx);
        assert!(f.errors.is_empty(), "{:?}\n{}", f.errors, q.sql);
        assert!(!f.rows.is_empty(), "no PDF of more than 20 pages under {root}");
        let ev = Evaluator::new(&vues, &ctx);
        let mut last = f64::INFINITY;
        for row in &f.rows {
            let note = ev.note(row);
            let pages = match ev.value(&note, "pdf.pages").unwrap() {
                V::Num(n) => n,
                other => panic!("pdf.pages of {}: {other:?}", row.path),
            };
            assert!(pages > 20.0 && pages <= last, "the filter and the sort on pdf.pages");
            last = pages;
            let shown: Vec<String> = ["pdf.title", "pdf.author", "pdf.producer", "pdf.version", "pdf.created", "pdf.canCopy"]
                .iter()
                .map(|id| format!("{id}={:?}", ev.value(&note, id).unwrap()))
                .collect();
            println!("{pages:>5} {} | {}", row.name, shown.join(" | "));
        }
        println!("{} PDF de plus de 20 pages (5 montrés)", f.total);
    }
}
