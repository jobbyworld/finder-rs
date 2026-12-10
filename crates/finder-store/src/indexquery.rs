//! The criteria of the "Index" pane and the query they make on the SQLite index of the Finder (`tags.db`, tables
//! `files` and `pdf_info`), instead of a walk of the disk. They are the same criteria as the "Recherche" pane (name
//! without case or accents, kind, size, date) and the ones of the PDF files read into `pdf_info`: pages, encryption,
//! rights, title, author, keywords, producer, version, and the meta properties. The query is built with bound values
//! (nothing typed goes into the SQL text) and runs on a read-only connection, so it is fast and cannot change the base.

use std::path::{Path, PathBuf};

use finder_notes::meta::MetaType;
use rusqlite::{functions::FunctionFlags, types::Value, Connection, OpenFlags};

use crate::tagstore::{default_path, key};
use crate::text::fold;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    All,
    Files,
    Folders,
    Pdf,
    Image,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::All => "Tout",
            Kind::Files => "Fichiers",
            Kind::Folders => "Dossiers",
            Kind::Pdf => "PDF",
            Kind::Image => "Images",
        }
    }
}

/// The most rows shown; the query asks for one more to know that there are others
pub const LIMIT: usize = 1000;
const IMAGE_EXTENSIONS: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg"];

/// What a criterion on a meta property asks of the value
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MetaOp {
    /// the property has a value (own or inherited)
    Has,
    /// the property has no value
    Missing,
    /// a text contains the typed text (case and accents ignored)
    Contains,
    /// the typed number, the typed day or the option (its id) is the value
    Equals,
    /// a number or a date from the typed one (included)
    AtLeast,
    /// a number or a date up to the typed one (included)
    AtMost,
    Yes,
    No,
}

impl MetaOp {
    pub fn label(self, ty: MetaType) -> &'static str {
        match (self, ty) {
            (MetaOp::Has, _) => "a une valeur",
            (MetaOp::Missing, _) => "est vide",
            (MetaOp::Contains, _) => "contient",
            (MetaOp::Equals, MetaType::Choice) => "est",
            (MetaOp::Equals, _) => "=",
            (MetaOp::AtLeast, MetaType::Date) => "à partir du",
            (MetaOp::AtLeast, _) => "≥",
            (MetaOp::AtMost, MetaType::Date) => "jusqu'au",
            (MetaOp::AtMost, _) => "≤",
            (MetaOp::Yes, _) => "oui",
            (MetaOp::No, _) => "non",
        }
    }

    /// The operators that mean something for a type
    pub fn for_type(ty: MetaType) -> &'static [MetaOp] {
        use MetaOp::*;
        match ty {
            MetaType::Text | MetaType::LongText => &[Contains, Equals, Has, Missing],
            MetaType::Number | MetaType::Date => &[Equals, AtLeast, AtMost, Has, Missing],
            MetaType::Bool => &[Yes, No, Has, Missing],
            MetaType::Choice => &[Equals, Has, Missing],
            MetaType::Formula => &[],
        }
    }

    pub fn needs_value(self) -> bool {
        matches!(self, MetaOp::Contains | MetaOp::Equals | MetaOp::AtLeast | MetaOp::AtMost)
    }
}

/// A criterion on a meta property: the value is the own one of the item or the one of its nearest folder that
/// has one (what the "Propriétés" pane shows)
#[derive(Clone)]
pub struct MetaCriterion {
    pub def: i64,
    pub ty: MetaType,
    pub op: MetaOp,
    /// typed text, or the id of the option of a choice
    pub text: String,
}

/// A yes / no / either criterion
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tri {
    Any,
    Yes,
    No,
}

impl Tri {
    pub fn label(self) -> &'static str {
        match self {
            Tri::Any => "Indifférent",
            Tri::Yes => "Oui",
            Tri::No => "Non",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Size,
    Modified,
    Pages,
}

impl Sort {
    pub fn label(self) -> &'static str {
        match self {
            Sort::Name => "Nom",
            Sort::Size => "Taille",
            Sort::Modified => "Date de modification",
            Sort::Pages => "Pages (PDF)",
        }
    }
}

#[derive(Clone)]
pub struct IndexFilters {
    pub query: String,
    /// search the whole index, not only the folder shown
    pub whole_index: bool,
    pub kind: Kind,
    pub min_mb: f32,
    pub max_mb: f32,
    /// modified in the last N days, 0 for any date
    pub days: u32,
    // the PDF files: any of these keeps only the PDF files read into `pdf_info`
    pub min_pages: u32,
    pub max_pages: u32,
    pub encrypted: Tri,
    pub needs_password: Tri,
    /// the PDF files that could not be read
    pub unreadable: Tri,
    pub no_copy: bool,
    pub no_print: bool,
    pub no_modify: bool,
    pub title: String,
    pub author: String,
    /// in the keywords or the subject
    pub keywords: String,
    /// in the creator or the producer
    pub producer: String,
    pub version: String,
    /// created (date of the PDF) in the last N days, 0 for any date
    pub created_days: u32,
    pub sort: Sort,
    pub descending: bool,
    /// the criteria on the meta properties (all of them must hold)
    pub meta: Vec<MetaCriterion>,
}

impl Default for IndexFilters {
    fn default() -> Self {
        IndexFilters {
            query: String::new(),
            whole_index: false,
            kind: Kind::All,
            min_mb: 0.0,
            max_mb: 0.0,
            days: 0,
            min_pages: 0,
            max_pages: 0,
            encrypted: Tri::Any,
            needs_password: Tri::Any,
            unreadable: Tri::Any,
            no_copy: false,
            no_print: false,
            no_modify: false,
            title: String::new(),
            author: String::new(),
            keywords: String::new(),
            producer: String::new(),
            version: String::new(),
            created_days: 0,
            sort: Sort::Name,
            descending: false,
            meta: Vec::new(),
        }
    }
}

impl IndexFilters {
    /// Whether a criterion on the content of the PDF files is set (the result is then only PDF files)
    pub fn pdf_criteria(&self) -> bool {
        self.min_pages > 0
            || self.max_pages > 0
            || self.encrypted != Tri::Any
            || self.needs_password != Tri::Any
            || self.unreadable != Tri::Any
            || self.no_copy
            || self.no_print
            || self.no_modify
            || [&self.title, &self.author, &self.keywords, &self.producer, &self.version].iter().any(|t| !t.trim().is_empty())
            || self.created_days > 0
    }
}

/// A row of the result
#[derive(Clone, Debug)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub parent: String,
    pub is_dir: bool,
    pub size: Option<i64>,
    pub modified: Option<f64>,
    pub pages: Option<i64>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub encrypted: bool,
    pub error: Option<String>,
}

/// What the index holds, to tell how complete a search can be
#[derive(Clone, Copy, Default)]
pub struct Stats {
    pub entries: i64,
    pub pdfs: i64,
    pub pdfs_read: i64,
}

/// `text` as a LIKE pattern body: the characters that mean something to LIKE are escaped (escape character `\`)
fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// The query and its values for the criteria. `scope` is the folder (and its sub-folders) to search, `now` the
/// time for the "in the last N days" criteria, in seconds since the epoch
pub fn build_query(f: &IndexFilters, scope: Option<&Path>, now: f64) -> (String, Vec<Value>) {
    let mut conditions: Vec<String> = vec!["f.name IS NOT NULL".into()];
    let mut values: Vec<Value> = Vec::new();
    // a name or a text criterion: case and accents ignored (the `fold` function registered on the connection)
    let contains = |conditions: &mut Vec<String>, values: &mut Vec<Value>, columns: &[&str], text: &str| {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let pattern = format!("%{}%", escape(&fold(text)));
        let any: Vec<String> = columns.iter().map(|c| format!("fold({c}) LIKE ? ESCAPE '\\'")).collect();
        conditions.push(format!("({})", any.join(" OR ")));
        for _ in columns {
            values.push(Value::Text(pattern.clone()));
        }
    };
    contains(&mut conditions, &mut values, &["f.name"], &f.query);
    if let Some(scope) = scope {
        let folder = key(scope);
        let separator = std::path::MAIN_SEPARATOR;
        conditions.push("(f.path = ? OR f.path LIKE ? ESCAPE '\\')".into());
        values.push(Value::Text(folder.clone()));
        values.push(Value::Text(format!("{}%", escape(&format!("{}{separator}", folder.trim_end_matches(separator))))));
    }
    let pdf_only = f.pdf_criteria();
    match f.kind {
        Kind::All => {}
        Kind::Files => conditions.push("COALESCE(f.is_dir, 0) = 0".into()),
        Kind::Folders => conditions.push("f.is_dir = 1".into()),
        Kind::Pdf => conditions.push("COALESCE(f.is_dir, 0) = 0 AND LOWER(f.name) LIKE '%.pdf'".into()),
        Kind::Image => {
            let any: Vec<String> = IMAGE_EXTENSIONS.iter().map(|e| format!("LOWER(f.name) LIKE '%.{e}'")).collect();
            conditions.push(format!("(COALESCE(f.is_dir, 0) = 0 AND ({}))", any.join(" OR ")));
        }
    }
    // a size is the one of a file: the folders are left out when it is asked for
    if f.min_mb > 0.0 {
        conditions.push("COALESCE(f.is_dir, 0) = 0 AND f.size >= ?".into());
        values.push(Value::Integer((f.min_mb * 1_000_000.0) as i64));
    }
    if f.max_mb > 0.0 {
        conditions.push("COALESCE(f.is_dir, 0) = 0 AND f.size <= ?".into());
        values.push(Value::Integer((f.max_mb * 1_000_000.0) as i64));
    }
    if f.days > 0 {
        conditions.push("f.modified >= ?".into());
        values.push(Value::Real(now - f64::from(f.days) * 86_400.0));
    }
    if pdf_only {
        conditions.push("p.path IS NOT NULL".into());
    }
    if f.min_pages > 0 {
        conditions.push("p.pages >= ?".into());
        values.push(Value::Integer(i64::from(f.min_pages)));
    }
    if f.max_pages > 0 {
        conditions.push("p.pages <= ?".into());
        values.push(Value::Integer(i64::from(f.max_pages)));
    }
    let flag = |conditions: &mut Vec<String>, column: &str, tri: Tri| match tri {
        Tri::Any => {}
        Tri::Yes => conditions.push(format!("p.{column} = 1")),
        Tri::No => conditions.push(format!("COALESCE(p.{column}, 0) = 0")),
    };
    flag(&mut conditions, "encrypted", f.encrypted);
    flag(&mut conditions, "needs_password", f.needs_password);
    match f.unreadable {
        Tri::Any => {}
        Tri::Yes => conditions.push("(p.error IS NOT NULL AND p.error != '')".into()),
        Tri::No => conditions.push("(p.error IS NULL OR p.error = '')".into()),
    }
    for (on, column) in [(f.no_copy, "can_copy"), (f.no_print, "can_print"), (f.no_modify, "can_modify")] {
        if on {
            conditions.push(format!("p.{column} = 0"));
        }
    }
    contains(&mut conditions, &mut values, &["p.title"], &f.title);
    contains(&mut conditions, &mut values, &["p.author"], &f.author);
    contains(&mut conditions, &mut values, &["p.keywords", "p.subject"], &f.keywords);
    contains(&mut conditions, &mut values, &["p.producer", "p.creator"], &f.producer);
    if !f.version.trim().is_empty() {
        conditions.push("p.pdf_version LIKE ? ESCAPE '\\'".into());
        values.push(Value::Text(format!("%{}%", escape(f.version.trim()))));
    }
    if f.created_days > 0 {
        conditions.push("p.created >= ?".into());
        values.push(Value::Real(now - f64::from(f.created_days) * 86_400.0));
    }
    meta_conditions(f, now, &mut conditions, &mut values);
    let direction = if f.descending { "DESC" } else { "ASC" };
    let order = match f.sort {
        Sort::Name => format!("fold(f.name) {direction}"),
        Sort::Size => format!("f.size {direction}"),
        Sort::Modified => format!("f.modified {direction}"),
        // the files without a page count (not PDF, not read) come last whichever the direction
        Sort::Pages => format!("(p.pages IS NULL), p.pages {direction}"),
    };
    let sql = format!(
        "SELECT f.path, f.name, f.parent, COALESCE(f.is_dir, 0), f.size, f.modified, p.pages, p.title, p.author, COALESCE(p.encrypted, 0), p.error\n\
         FROM files f LEFT JOIN pdf_info p ON p.path = f.path\n\
         WHERE {}\n\
         ORDER BY {order}, f.path\n\
         LIMIT {}",
        conditions.join("\n  AND "),
        LIMIT + 1
    );
    (sql, values)
}

/// The value of a property for the row `f`: its own, or the one of the nearest folder above that has one
/// (a property whose scope does not pass its values on, `config.no_inherit`, is read on the row only)
const META_VALUE: &str = "(SELECT m.value FROM meta_values m WHERE m.def_id = ? AND (m.path = f.path OR (substr(f.path, 1, length(m.path) + 1) = m.path || ? AND COALESCE((SELECT json_extract(d.config, '$.no_inherit') FROM meta_defs d WHERE d.id = m.def_id), 0) = 0)) ORDER BY length(m.path) DESC LIMIT 1)";

/// The conditions of the criteria on the meta properties. A criterion whose typed value is not a number or a day
/// is left out.
fn meta_conditions(f: &IndexFilters, now: f64, conditions: &mut Vec<String>, values: &mut Vec<Value>) {
    let today = chrono::DateTime::from_timestamp(now as i64, 0).map_or_else(|| chrono::NaiveDate::from_ymd_opt(2000, 1, 1).unwrap(), |d| d.date_naive());
    for c in &f.meta {
        let text = c.text.trim();
        if c.op.needs_value() && text.is_empty() {
            continue;
        }
        let separator = std::path::MAIN_SEPARATOR.to_string();
        let mut params: Vec<Value> = vec![Value::Integer(c.def), Value::Text(separator)];
        let value = META_VALUE;
        let condition = match c.op {
            MetaOp::Has => format!("{value} IS NOT NULL"),
            MetaOp::Missing => format!("{value} IS NULL"),
            MetaOp::Yes => format!("{value} = '1'"),
            MetaOp::No => format!("{value} = '0'"),
            MetaOp::Contains => {
                params.push(Value::Text(format!("%{}%", escape(&fold(text)))));
                format!("fold({value}) LIKE ? ESCAPE '\\'")
            }
            MetaOp::Equals | MetaOp::AtLeast | MetaOp::AtMost => {
                let compare = match c.op {
                    MetaOp::AtLeast => ">=",
                    MetaOp::AtMost => "<=",
                    _ => "=",
                };
                match c.ty {
                    MetaType::Date => {
                        let Some(day) = finder_dates::date_input::parse_date(text, today).map(|d| d.and_time(chrono::NaiveTime::MIN).and_utc().timestamp() as f64) else { continue };
                        // a date is a range from its start to its end (`start..end`, or one instant): it matches a day
                        // it overlaps; « à partir du » keeps what ends that day or later, « jusqu'au » what starts that day
                        // or before
                        let (test, wanted): (&str, Vec<f64>) = match c.op {
                            MetaOp::AtLeast => ("e >= ?", vec![day]),
                            MetaOp::AtMost => ("s < ?", vec![day + 86_400.0]),
                            _ => ("s < ? AND e >= ?", vec![day + 86_400.0, day]),
                        };
                        params.extend(wanted.into_iter().map(Value::Real));
                        format!(
                            "EXISTS (SELECT 1 FROM (SELECT CAST(v AS REAL) AS s, CAST(CASE WHEN instr(v, '..') > 0 THEN substr(v, instr(v, '..') + 2) ELSE v END AS REAL) AS e FROM (SELECT {value} AS v) WHERE v IS NOT NULL) WHERE {test})"
                        )
                    }
                    MetaType::Number => {
                        let n = text.replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite());
                        let Some(n) = n else { continue };
                        params.push(Value::Real(n));
                        format!("CAST({value} AS REAL) {compare} ?")
                    }
                    MetaType::Choice => {
                        let Ok(id) = text.parse::<i64>() else { continue };
                        params.push(Value::Text(format!("%,{id},%")));
                        // one id (`3`) or a list (`[3,5]`)
                        format!("(',' || replace(replace(replace({value}, '[', ''), ']', ''), ' ', '') || ',') LIKE ?")
                    }
                    _ => {
                        params.push(Value::Text(text.to_owned()));
                        format!("{value} = ?")
                    }
                }
            }
        };
        conditions.push(condition);
        values.extend(params);
    }
}

/// The function `fold(text)` of the queries: lower case without accents, like the "Recherche" pane
pub fn register_fold(db: &Connection) -> rusqlite::Result<()> {
    db.create_scalar_function("fold", 1, FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC, |ctx| Ok(ctx.get::<Option<String>>(0)?.map(|s| fold(&s))))
}

/// Runs the query of the criteria: the rows (at most `LIMIT`), whether there are more, and the SQL
pub fn run(db: &Connection, filters: &IndexFilters, scope: Option<&Path>, now: f64) -> rusqlite::Result<(Vec<Row>, bool, String)> {
    register_fold(db)?;
    let (sql, values) = build_query(filters, scope, now);
    let mut statement = db.prepare(&sql)?;
    let mut rows: Vec<Row> = statement
        .query_map(rusqlite::params_from_iter(values.iter()), |r| {
            Ok(Row {
                path: PathBuf::from(r.get::<_, String>(0)?),
                name: r.get(1)?,
                parent: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                is_dir: r.get::<_, i64>(3)? != 0,
                size: r.get(4)?,
                modified: r.get(5)?,
                pages: r.get(6)?,
                title: r.get(7)?,
                author: r.get(8)?,
                encrypted: r.get::<_, i64>(9)? != 0,
                error: r.get::<_, Option<String>>(10)?.filter(|e| !e.is_empty()),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let more = rows.len() > LIMIT;
    rows.truncate(LIMIT);
    Ok((rows, more, sql))
}

pub fn read_stats(db: &Connection) -> rusqlite::Result<Stats> {
    let count = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0));
    Ok(Stats {
        entries: count("SELECT COUNT(*) FROM files WHERE name IS NOT NULL")?,
        pdfs: count("SELECT COUNT(*) FROM files WHERE name IS NOT NULL AND COALESCE(is_dir, 0) = 0 AND LOWER(name) LIKE '%.pdf'")?,
        pdfs_read: count("SELECT COUNT(*) FROM files f JOIN pdf_info p ON p.path = f.path WHERE f.name IS NOT NULL")?,
    })
}

pub fn open() -> rusqlite::Result<Connection> {
    let db = Connection::open_with_flags(default_path(), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    Ok(db)
}


#[cfg(test)]
mod tests {
    use super::*;
    /// A path of the fixtures, written with `/` and no drive, as the one of the platform (an absolute path with a drive,
    /// in lower case like `tagstore::key`, on Windows)
    fn native(path: &str) -> String {
        if cfg!(windows) { format!("c:{}", path.replace('/', "\\")).to_lowercase() } else { path.to_owned() }
    }

    /// A script of SQL whose quoted strings that start with `/` are paths of the fixtures
    fn native_sql(sql: &str) -> String {
        sql.split('\x27').enumerate().map(|(i, part)| if i % 2 == 1 && part.starts_with('/') { native(part) } else { part.to_owned() }).collect::<Vec<_>>().join("'")
    }


    const NOW: f64 = 1_800_000_000.0;
    const DAY: f64 = 86_400.0;

    /// An index in memory: three PDF files read, a text file and a folder
    fn index() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(crate::tagstore::SCHEMA).unwrap();
        crate::tagstore::add_index_columns(&db);
        let file = |path: &str, name: &str, parent: &str, is_dir: i64, size: i64, modified: f64| {
            db.execute("INSERT INTO files (path, name, parent, is_dir, size, modified) VALUES (?, ?, ?, ?, ?, ?)", rusqlite::params![native(path), name, native(parent), is_dir, size, modified]).unwrap();
        };
        file("/a", "a", "/", 1, 0, NOW);
        file("/a/École.pdf", "École.pdf", "/a", 0, 5_000_000, NOW - 2.0 * DAY);
        file("/a/notes.txt", "notes.txt", "/a", 0, 100, NOW - 400.0 * DAY);
        file("/a/50%_off.pdf", "50%_off.pdf", "/a", 0, 2_000, NOW);
        file("/ab/Rapport.pdf", "Rapport.pdf", "/ab", 0, 9_000_000, NOW - 40.0 * DAY);
        file("/ab/Secret.pdf", "Secret.pdf", "/ab", 0, 1_000, NOW);
        let pdf = |path: &str, pages: i64, encrypted: i64, can_copy: i64, title: &str, author: &str, producer: &str, version: &str, created: f64| {
            db.execute(
                "INSERT INTO pdf_info (path, pages, encrypted, needs_password, can_copy, can_print, can_modify, title, author, producer, pdf_version, created, error) VALUES (?, ?, ?, 0, ?, 1, 1, ?, ?, ?, ?, ?, NULL)",
                rusqlite::params![native(path), pages, encrypted, can_copy, title, author, producer, version, created],
            )
            .unwrap();
        };
        pdf("/a/École.pdf", 120, 0, 1, "Plan de l'école", "Éloïse Martin", "LibreOffice 7", "1.7", NOW - 3.0 * DAY);
        pdf("/a/50%_off.pdf", 2, 0, 1, "Promo", "Bob", "Word", "1.4", NOW - 500.0 * DAY);
        pdf("/ab/Rapport.pdf", 30, 0, 1, "Rapport annuel", "Alice", "Word", "1.5", NOW - 40.0 * DAY);
        pdf("/ab/Secret.pdf", 4, 1, 0, "Secret", "Alice", "Acrobat", "1.7", NOW);
        db.execute("INSERT INTO pdf_info (path, error) VALUES ('/ab/Secret.pdf.bad', 'not a pdf')", []).unwrap();
        db
    }

    fn names(db: &Connection, f: &IndexFilters) -> Vec<String> {
        run(db, f, None, NOW).unwrap().0.into_iter().map(|r| r.name).collect()
    }

    #[test]
    fn the_name_is_found_without_case_or_accents() {
        let db = index();
        let f = IndexFilters { query: "ECOLE".into(), ..Default::default() };
        assert_eq!(names(&db, &f), ["École.pdf"]);
    }

    #[test]
    fn like_characters_typed_are_not_patterns() {
        let db = index();
        assert_eq!(names(&db, &IndexFilters { query: "50%".into(), ..Default::default() }), ["50%_off.pdf"]);
        assert_eq!(names(&db, &IndexFilters { query: "_".into(), ..Default::default() }), ["50%_off.pdf"]);
    }

    #[test]
    fn the_pages_of_the_pdf_files_bound_the_result() {
        let db = index();
        assert_eq!(names(&db, &IndexFilters { min_pages: 25, ..Default::default() }), ["École.pdf", "Rapport.pdf"]);
        assert_eq!(names(&db, &IndexFilters { min_pages: 3, max_pages: 30, ..Default::default() }), ["Rapport.pdf", "Secret.pdf"]);
    }

    #[test]
    fn a_pdf_criterion_leaves_out_the_other_files() {
        let db = index();
        let rows = names(&db, &IndexFilters { created_days: 36_000, ..Default::default() });
        assert!(!rows.contains(&"notes.txt".to_string()) && !rows.contains(&"a".to_string()));
    }

    #[test]
    fn encryption_rights_and_text_criteria_combine() {
        let db = index();
        assert_eq!(names(&db, &IndexFilters { encrypted: Tri::Yes, ..Default::default() }), ["Secret.pdf"]);
        assert_eq!(names(&db, &IndexFilters { no_copy: true, ..Default::default() }), ["Secret.pdf"]);
        assert_eq!(names(&db, &IndexFilters { author: "alice".into(), encrypted: Tri::No, ..Default::default() }), ["Rapport.pdf"]);
        assert_eq!(names(&db, &IndexFilters { author: "eloise".into(), ..Default::default() }), ["École.pdf"]);
        assert_eq!(names(&db, &IndexFilters { producer: "word".into(), version: "1.5".into(), ..Default::default() }), ["Rapport.pdf"]);
    }

    #[test]
    fn size_and_date_apply_to_the_files() {
        let db = index();
        assert_eq!(names(&db, &IndexFilters { min_mb: 4.0, ..Default::default() }), ["École.pdf", "Rapport.pdf"]);
        let recent = names(&db, &IndexFilters { days: 10, kind: Kind::Files, ..Default::default() });
        assert_eq!(recent, ["50%_off.pdf", "École.pdf", "Secret.pdf"]);
        assert_eq!(names(&db, &IndexFilters { kind: Kind::Folders, ..Default::default() }), ["a"]);
    }

    #[test]
    fn sorting_by_pages_puts_the_unread_last() {
        let db = index();
        let f = IndexFilters { sort: Sort::Pages, descending: true, kind: Kind::Files, ..Default::default() };
        let rows = names(&db, &f);
        assert_eq!(&rows[..4], ["École.pdf", "Rapport.pdf", "Secret.pdf", "50%_off.pdf"]);
        assert_eq!(rows[4], "notes.txt");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_scope_does_not_take_the_folders_that_share_its_prefix() {
        let db = index();
        let (rows, _, _) = run(&db, &IndexFilters { kind: Kind::Pdf, ..Default::default() }, Some(Path::new("/a")), NOW).unwrap();
        let names: Vec<String> = rows.into_iter().map(|r| r.name).collect();
        assert_eq!(names, ["50%_off.pdf", "École.pdf"]);
    }

    #[test]
    fn more_rows_than_the_limit_are_reported() {
        let db = index();
        db.execute_batch("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1100) INSERT INTO files (path, name, parent, is_dir, size, modified) SELECT '/z/' || i, 'f' || i, '/z', 0, 1, 0 FROM n").unwrap();
        let (rows, more, _) = run(&db, &IndexFilters::default(), None, NOW).unwrap();
        assert_eq!(rows.len(), LIMIT);
        assert!(more);
    }

    #[test]
    fn a_meta_property_is_read_on_the_item_or_its_nearest_folder() {
        let db = index();
        db.execute_batch(&native_sql(
            "INSERT INTO meta_defs (id, name, type, config) VALUES (1, 'Client', 'text', '{}'), (2, 'Pages', 'number', '{}'), (3, 'Statut', 'choice', '{\"multiple\":true}'), (4, 'Revu', 'bool', '{}');
             INSERT INTO meta_values (path, def_id, value) VALUES ('/a', 1, 'Écoles du Sud'), ('/a/notes.txt', 1, 'Autre'), ('/ab/Rapport.pdf', 2, '12'),
                ('/ab/Rapport.pdf', 3, '[2,5]'), ('/ab/Secret.pdf', 3, '5'), ('/a', 4, '1'), ('/a/notes.txt', 4, '0');",
        ))
        .unwrap();
        let c = |def, ty, op, text: &str| MetaCriterion { def, ty, op, text: text.into() };
        let with = |m: Vec<MetaCriterion>| IndexFilters { meta: m, kind: Kind::Files, ..Default::default() };
        // inherited from /a, but the own value of notes.txt wins
        assert_eq!(names(&db, &with(vec![c(1, MetaType::Text, MetaOp::Contains, "ecole")])), ["50%_off.pdf", "École.pdf"]);
        assert_eq!(names(&db, &with(vec![c(1, MetaType::Text, MetaOp::Equals, "Autre")])), ["notes.txt"]);
        assert_eq!(names(&db, &with(vec![c(2, MetaType::Number, MetaOp::AtLeast, "10")])), ["Rapport.pdf"]);
        assert_eq!(names(&db, &with(vec![c(2, MetaType::Number, MetaOp::AtMost, "10")])), Vec::<String>::new());
        assert_eq!(names(&db, &with(vec![c(3, MetaType::Choice, MetaOp::Equals, "5")])), ["Rapport.pdf", "Secret.pdf"]);
        assert_eq!(names(&db, &with(vec![c(3, MetaType::Choice, MetaOp::Equals, "2")])), ["Rapport.pdf"]);
        assert_eq!(names(&db, &with(vec![c(4, MetaType::Bool, MetaOp::Yes, "")])), ["50%_off.pdf", "École.pdf"]);
        assert_eq!(names(&db, &with(vec![c(4, MetaType::Bool, MetaOp::No, "")])), ["notes.txt"]);
        assert_eq!(names(&db, &with(vec![c(1, MetaType::Text, MetaOp::Missing, "")])), ["Rapport.pdf", "Secret.pdf"]);
        // two criteria must both hold; an empty value leaves the criterion out
        assert_eq!(names(&db, &with(vec![c(3, MetaType::Choice, MetaOp::Equals, "5"), c(2, MetaType::Number, MetaOp::Has, "")])), ["Rapport.pdf"]);
        assert_eq!(names(&db, &with(vec![c(1, MetaType::Text, MetaOp::Contains, "  ")])).len(), 5);
        // a property that is not passed on: only the items that have their own value
        db.execute("UPDATE meta_defs SET config = '{\"no_inherit\":true}' WHERE id = 1", []).unwrap();
        assert_eq!(names(&db, &with(vec![c(1, MetaType::Text, MetaOp::Contains, "ecole")])), Vec::<String>::new());
        assert_eq!(names(&db, &with(vec![c(1, MetaType::Text, MetaOp::Equals, "Autre")])), ["notes.txt"]);
    }

    #[test]
    fn a_range_of_dates_matches_the_days_it_overlaps() {
        let db = index();
        let day = |d: u32| chrono::NaiveDate::from_ymd_opt(2026, 3, d).unwrap().and_time(chrono::NaiveTime::MIN).and_utc().timestamp();
        db.execute_batch(&native_sql(&format!(
            "INSERT INTO meta_defs (id, name, type, config) VALUES (5, 'Période', 'date', '{{\"range\":true}}');
             INSERT INTO meta_values (path, def_id, value) VALUES ('/ab/Rapport.pdf', 5, '{}..{}'), ('/ab/Secret.pdf', 5, '{}');",
            day(10),
            day(20),
            day(15) + 3600
        )))
        .unwrap();
        let c = |op, text: &str| MetaCriterion { def: 5, ty: MetaType::Date, op, text: text.into() };
        let with = |m: Vec<MetaCriterion>| IndexFilters { meta: m, kind: Kind::Files, ..Default::default() };
        assert_eq!(names(&db, &with(vec![c(MetaOp::Equals, "12/03/2026")])), ["Rapport.pdf"], "inside the range");
        assert_eq!(names(&db, &with(vec![c(MetaOp::Equals, "15/03/2026")])), ["Rapport.pdf", "Secret.pdf"], "a date with a time is on its day");
        assert_eq!(names(&db, &with(vec![c(MetaOp::AtLeast, "18/03/2026")])), ["Rapport.pdf"], "it ends after");
        assert_eq!(names(&db, &with(vec![c(MetaOp::AtMost, "11/03/2026")])), ["Rapport.pdf"], "it starts before");
        assert_eq!(names(&db, &with(vec![c(MetaOp::Equals, "21/03/2026")])), Vec::<String>::new());
    }
}
