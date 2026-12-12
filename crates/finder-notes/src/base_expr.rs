//! The formula language of the Bases of Obsidian: a parser and an evaluator for the expressions of the
//! `filters`, the `formulas` and the sort and group properties of a `.base` file (see [`crate::base`]).
//!
//! An expression is read by [`parse`] (`Expr`) and evaluated by [`EvalCtx::eval`] for one note ([`NoteData`]) with
//! the values of [`V`]. Nothing here panics on a bad formula: a parse error is a `String`, an evaluation error is
//! an `Err(String)` that the caller shows in the cell (or reports once for a filter).
//!
//! What is supported (a subset of Obsidian, see `docs/framework/notes.md`):
//!
//! - literals: numbers, `"text"` / `'text'`, `true`, `false`, `null`, lists `[a, b]`, regular expressions
//!   `/re/flags` (flags `g i m s`; look-around and back references work), objects `{k: v}`;
//! - names: a bare name is a property of the note (`status`), `note.status` / `note["status"]` too,
//!   `file.name` (with the extension) `.basename` `.path` `.folder` `.ext` `.ctime` `.mtime` `.size` `.tags`
//!   `.links` `.properties`, `formula.x` (recursion is refused), `this` (`this.file`, `this.status`: the note
//!   that embeds the base, or the base file) and, in `map` / `filter` / `reduce`, `value`, `index` and `acc`;
//! - operators `== != < <= > >= && || ! + - * / %`; a date plus or minus a duration (`today() + "7 days"`,
//!   `now() - "1d"`, `"2h30m"`), a date minus a date (a duration, `.days`, `.hours`...);
//! - global functions: `if` (lazy), `now`, `today`, `date`, `duration`, `number`, `list`, `max`, `min`, `file`,
//!   `link`, `abs`, `floor`, `ceil`, `round`;
//! - methods of every value: `isEmpty`, `isType`, `toString`; of a text: `contains`, `containsAny`,
//!   `containsAll`, `startsWith`, `endsWith`, `lower`, `upper`, `trim`, `title`, `replace` (a text, or a
//!   `/regex/flags`: `$1` `$&`), `split`, `slice`, `repeat`, `reverse`, `length`, `asLink`; of a number: `abs`,
//!   `ceil`, `floor`, `round(digits)`, `toFixed(n)`; of a list: `contains`, `containsAny`, `containsAll`, `join`,
//!   `sort`, `unique`, `flat`, `reverse`, `slice`, `length`, `map`, `filter`, `reduce`; of a date: `format`
//!   (`YYYY YY MM M MMMM MMM DD D Do dddd ddd HH H hh h mm m ss s SSS A a WW W Q X x Z`, `[literal]`; English
//!   names), `date`, `time`, `relative`, `year` `month` `day` `hour` `minute` `second` `millisecond`; of an
//!   object: `keys`, `values`; of a file: `hasTag`, `hasLink`, `inFolder`, `hasProperty`, `asLink`.
//!
//! A method called on an empty value gives an empty value (`due.isEmpty()` is true, `due.format("YYYY")` is empty
//! when there is no `due`), so that a formula does not fail on a note without the property.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{Datelike, Duration as ChronoDuration, Local, Months, NaiveDate, NaiveDateTime, Timelike};

use crate::frontmatter;

// ---- values

/// A duration: whole months (a year is 12) and milliseconds
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Dur {
    pub months: i64,
    pub ms: f64,
}

impl Dur {
    /// The length in milliseconds (a month counts 30 days)
    pub fn total_ms(&self) -> f64 {
        self.ms + self.months as f64 * 30.0 * 86_400_000.0
    }
}

/// A link to a note: what was written (a path or a name) and the text to show
#[derive(Clone, PartialEq, Debug)]
pub struct LinkV {
    pub target: String,
    pub label: Option<String>,
}

impl LinkV {
    /// What two links are compared by: the name of the note, without folder, extension, anchor or alias, folded
    pub fn key(&self) -> String {
        link_key(&self.target)
    }

    pub fn shown(&self) -> String {
        match &self.label {
            Some(l) => l.clone(),
            None => stem(&self.target),
        }
    }
}

fn stem(target: &str) -> String {
    let t = target.split(['|', '#']).next().unwrap_or("").replace('\\', "/");
    let name = t.rsplit('/').next().unwrap_or("");
    name.strip_suffix(".md").unwrap_or(name).to_owned()
}

fn link_key(target: &str) -> String {
    crate::embed::fold(&stem(target))
}

/// The data of a note read from the disk: what the formulas can ask
#[derive(Clone, Debug)]
pub struct NoteData {
    pub path: PathBuf,
    /// the path from the vault, with `/`
    pub rel: String,
    /// the file name with its extension (`file.name`)
    pub name: String,
    pub basename: String,
    pub ext: String,
    /// the folder from the vault, with `/` (empty at the root)
    pub folder: String,
    pub size: u64,
    pub ctime: NaiveDateTime,
    pub mtime: NaiveDateTime,
    pub mtime_raw: Option<std::time::SystemTime>,
    /// the properties of the front matter, as values for the formulas
    pub props: Vec<(String, V)>,
    /// the same, as the front matter model reads them (what a cell edit starts from)
    pub raw: Vec<(String, frontmatter::Value)>,
    /// the tags with their `#`: those of the property `tags` and those of the text
    pub tags: Vec<String>,
    /// the targets of the links `[[...]]` of the text, as written
    pub links: Vec<String>,
    /// more fields of `file`, read before the ones above (`file.isDir` of a `.vues` row...)
    pub extra: Vec<(String, V)>,
}

impl NoteData {
    pub fn prop(&self, key: &str) -> Option<&V> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn raw_value(&self, key: &str) -> Option<&frontmatter::Value> {
        self.raw.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// A note with these properties and nothing else (for scripts and tests)
    pub fn synthetic(name: &str, props: Vec<(String, V)>) -> NoteData {
        let now = Local::now().naive_local();
        let (basename, ext) = match name.rsplit_once('.') {
            Some((b, e)) => (b.to_owned(), e.to_owned()),
            None => (name.to_owned(), String::new()),
        };
        NoteData { path: PathBuf::from(name), rel: name.to_owned(), name: name.to_owned(), basename, ext, folder: String::new(), size: 0, ctime: now, mtime: now, mtime_raw: None, props, raw: vec![], tags: vec![], links: vec![], extra: vec![] }
    }

    fn has_tag(&self, wanted: &str) -> bool {
        let w = wanted.trim_start_matches('#').to_lowercase();
        self.tags.iter().any(|t| {
            let t = t.trim_start_matches('#').to_lowercase();
            t == w || t.starts_with(&format!("{w}/"))
        })
    }

    fn has_link(&self, key: &str) -> bool {
        self.links.iter().any(|l| link_key(l) == key)
    }
}

/// A value of a formula
#[derive(Clone, Debug)]
pub enum V {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<V>),
    Map(Vec<(String, V)>),
    /// a date (and whether it has a time of day)
    Date(NaiveDateTime, bool),
    Dur(Dur),
    Link(LinkV),
    /// a file (`file`, `file("x")`)
    File(Arc<NoteData>),
    /// `this`
    This(Arc<NoteData>),
    /// `note`: the properties of a note
    Note(Arc<NoteData>),
    Formulas,
    Regex(String, String),
}

impl V {
    pub fn type_name(&self) -> &'static str {
        match self {
            V::Null => "null",
            V::Bool(_) => "boolean",
            V::Num(_) => "number",
            V::Str(_) => "string",
            V::List(_) => "list",
            V::Map(_) => "object",
            V::Date(..) => "date",
            V::Dur(_) => "duration",
            V::Link(_) => "link",
            V::File(_) | V::This(_) => "file",
            V::Note(_) => "object",
            V::Formulas => "object",
            V::Regex(..) => "regexp",
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, V::Null)
    }

    /// The value as the text of a cell
    pub fn show(&self) -> String {
        match self {
            V::Null => String::new(),
            V::Bool(b) => b.to_string(),
            V::Num(n) => fmt_num(*n),
            V::Str(s) => s.clone(),
            V::List(items) => items.iter().map(|v| v.show()).collect::<Vec<_>>().join(", "),
            V::Map(m) => format!("{{{}}}", m.iter().map(|(k, v)| format!("{k}: {}", v.show())).collect::<Vec<_>>().join(", ")),
            V::Date(d, t) => fmt_date(*d, *t),
            V::Dur(d) => fmt_dur(*d),
            V::Link(l) => l.shown(),
            V::File(f) | V::This(f) => f.basename.clone(),
            V::Note(n) => format!("{{{}}}", n.props.iter().map(|(k, v)| format!("{k}: {}", v.show())).collect::<Vec<_>>().join(", ")),
            V::Formulas => "formula".to_owned(),
            V::Regex(p, f) => format!("/{p}/{f}"),
        }
    }
}

/// A number as JavaScript writes it: no `.0` for a whole number
pub fn fmt_num(n: f64) -> String {
    if n.is_nan() {
        "NaN".to_owned()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity" } else { "-Infinity" }.to_owned()
    } else if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn fmt_date(d: NaiveDateTime, has_time: bool) -> String {
    if !has_time {
        d.format("%Y-%m-%d").to_string()
    } else if d.second() == 0 {
        d.format("%Y-%m-%d %H:%M").to_string()
    } else {
        d.format("%Y-%m-%d %H:%M:%S").to_string()
    }
}

fn fmt_dur(d: Dur) -> String {
    let mut parts: Vec<String> = vec![];
    let mut push = |n: i64, unit: &str| {
        if n != 0 {
            parts.push(format!("{n} {unit}{}", if n.abs() == 1 { "" } else { "s" }));
        }
    };
    push(d.months / 12, "year");
    push(d.months % 12, "month");
    let mut ms = d.ms;
    let sign = if ms < 0.0 { -1.0 } else { 1.0 };
    ms = ms.abs();
    for (len, unit) in [(86_400_000.0, "day"), (3_600_000.0, "hour"), (60_000.0, "minute"), (1000.0, "second")] {
        let n = (ms / len).floor();
        ms -= n * len;
        push((n * sign) as i64, unit);
    }
    if ms > 0.0 {
        push((ms * sign) as i64, "millisecond");
    }
    if parts.is_empty() { "0 seconds".to_owned() } else { parts.join(" ") }
}

// ---- dates

/// Reads a date or a datetime: `2024-05-01`, `2024-05-01T10:30`, with seconds, a fraction, a zone (`Z`, `+02:00`: the
/// result is in local time)
pub fn parse_date(s: &str) -> Option<(NaiveDateTime, bool)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return d.and_hms_opt(0, 0, 0).map(|d| (d, false));
    }
    let t = s.replacen(' ', "T", 1);
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(&t) {
        return Some((d.with_timezone(&Local).naive_local(), true));
    }
    for f in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(&t, f) {
            return Some((d, true));
        }
    }
    None
}

/// Reads a duration: `7 days`, `1d`, `2h30m`, `-1 week`, `1 month`
pub fn parse_duration(s: &str) -> Option<Dur> {
    let chars: Vec<char> = s.trim().chars().collect();
    if chars.is_empty() {
        return None;
    }
    let mut i = 0;
    let mut out = Dur::default();
    let mut any = false;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let start = i;
        if chars[i] == '-' || chars[i] == '+' {
            i += 1;
        }
        while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
            i += 1;
        }
        let n: f64 = chars[start..i].iter().collect::<String>().parse().ok()?;
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let us = i;
        while i < chars.len() && chars[i].is_alphabetic() {
            i += 1;
        }
        let unit: String = chars[us..i].iter().collect();
        match unit.as_str() {
            "y" | "yr" | "year" | "years" => out.months += (n * 12.0) as i64,
            "M" | "month" | "months" => out.months += n as i64,
            "w" | "week" | "weeks" => out.ms += n * 7.0 * 86_400_000.0,
            "d" | "day" | "days" => out.ms += n * 86_400_000.0,
            "h" | "hr" | "hour" | "hours" => out.ms += n * 3_600_000.0,
            "m" | "min" | "minute" | "minutes" => out.ms += n * 60_000.0,
            "s" | "sec" | "second" | "seconds" => out.ms += n * 1000.0,
            "ms" | "millisecond" | "milliseconds" => out.ms += n,
            _ => return None,
        }
        any = true;
    }
    any.then_some(out)
}

fn add_dur(d: NaiveDateTime, has_time: bool, dur: Dur, sign: i64) -> Result<V, String> {
    let mut out = d;
    let months = dur.months * sign;
    if months > 0 {
        out = out.checked_add_months(Months::new(u32::try_from(months).map_err(|_| "duration out of range")?)).ok_or("date out of range")?;
    } else if months < 0 {
        out = out.checked_sub_months(Months::new(u32::try_from(-months).map_err(|_| "duration out of range")?)).ok_or("date out of range")?;
    }
    let ms = dur.ms * sign as f64;
    if !ms.is_finite() || ms.abs() > 1e17 {
        return Err("duration out of range".to_owned());
    }
    let delta = ChronoDuration::try_milliseconds(ms as i64).ok_or("duration out of range")?;
    out = out.checked_add_signed(delta).ok_or("date out of range")?;
    let time = has_time || (dur.ms % 86_400_000.0) != 0.0;
    Ok(V::Date(out, time))
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// Writes a date with the tokens of moment.js: `YYYY-MM-DD HH:mm`, `[text]` kept as it is
pub fn format_date(d: NaiveDateTime, fmt: &str) -> String {
    const TOKENS: [&str; 33] = ["YYYY", "MMMM", "dddd", "SSS", "YY", "MMM", "MM", "DD", "Do", "ddd", "dd", "HH", "hh", "mm", "ss", "WW", "ww", "ZZ", "M", "D", "d", "H", "h", "m", "s", "A", "a", "W", "w", "Q", "X", "x", "Z"];
    let chars: Vec<char> = fmt.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            if let Some(close) = chars[i + 1..].iter().position(|&c| c == ']') {
                out.extend(&chars[i + 1..i + 1 + close]);
                i += close + 2;
                continue;
            }
        }
        let rest: String = chars[i..].iter().take(4).collect();
        let Some(tok) = TOKENS.iter().find(|t| rest.starts_with(**t)) else {
            out.push(chars[i]);
            i += 1;
            continue;
        };
        i += tok.chars().count();
        let h12 = if d.hour() % 12 == 0 { 12 } else { d.hour() % 12 };
        let weekday = d.weekday().num_days_from_monday() as usize;
        match *tok {
            "YYYY" => out.push_str(&format!("{:04}", d.year())),
            "YY" => out.push_str(&format!("{:02}", d.year().rem_euclid(100))),
            "MMMM" => out.push_str(MONTHS[d.month0() as usize]),
            "MMM" => out.push_str(&MONTHS[d.month0() as usize][..3]),
            "MM" => out.push_str(&format!("{:02}", d.month())),
            "M" => out.push_str(&d.month().to_string()),
            "DD" => out.push_str(&format!("{:02}", d.day())),
            "D" => out.push_str(&d.day().to_string()),
            "Do" => {
                let n = d.day();
                let suffix = match (n % 10, n % 100) {
                    (_, 11..=13) => "th",
                    (1, _) => "st",
                    (2, _) => "nd",
                    (3, _) => "rd",
                    _ => "th",
                };
                out.push_str(&format!("{n}{suffix}"));
            }
            "dddd" => out.push_str(DAYS[weekday]),
            "ddd" => out.push_str(&DAYS[weekday][..3]),
            "dd" => out.push_str(&DAYS[weekday][..2]),
            "d" => out.push_str(&d.weekday().num_days_from_sunday().to_string()),
            "HH" => out.push_str(&format!("{:02}", d.hour())),
            "H" => out.push_str(&d.hour().to_string()),
            "hh" => out.push_str(&format!("{h12:02}")),
            "h" => out.push_str(&h12.to_string()),
            "mm" => out.push_str(&format!("{:02}", d.minute())),
            "m" => out.push_str(&d.minute().to_string()),
            "ss" => out.push_str(&format!("{:02}", d.second())),
            "s" => out.push_str(&d.second().to_string()),
            "SSS" => out.push_str(&format!("{:03}", d.nanosecond() / 1_000_000)),
            "A" => out.push_str(if d.hour() < 12 { "AM" } else { "PM" }),
            "a" => out.push_str(if d.hour() < 12 { "am" } else { "pm" }),
            "WW" | "ww" => out.push_str(&format!("{:02}", d.iso_week().week())),
            "W" | "w" => out.push_str(&d.iso_week().week().to_string()),
            "Q" => out.push_str(&(d.month0() / 3 + 1).to_string()),
            "X" => out.push_str(&d.and_utc().timestamp().to_string()),
            "x" => out.push_str(&d.and_utc().timestamp_millis().to_string()),
            "Z" | "ZZ" => {
                let offset = d.and_local_timezone(Local).single().map(|t| t.offset().local_minus_utc()).unwrap_or(0);
                let sign = if offset < 0 { '-' } else { '+' };
                let o = offset.abs();
                out.push_str(&if *tok == "Z" { format!("{sign}{:02}:{:02}", o / 3600, o / 60 % 60) } else { format!("{sign}{:02}{:02}", o / 3600, o / 60 % 60) });
            }
            _ => {}
        }
    }
    out
}

fn relative(d: NaiveDateTime, now: NaiveDateTime) -> String {
    let secs = (d - now).num_seconds();
    let n = secs.abs();
    let (count, unit) = if n < 60 {
        (n, "second")
    } else if n < 3600 {
        (n / 60, "minute")
    } else if n < 86_400 {
        (n / 3600, "hour")
    } else if n < 86_400 * 30 {
        (n / 86_400, "day")
    } else if n < 86_400 * 365 {
        (n / (86_400 * 30), "month")
    } else {
        (n / (86_400 * 365), "year")
    };
    let plural = if count == 1 { "" } else { "s" };
    if secs < 0 { format!("{count} {unit}{plural} ago") } else { format!("in {count} {unit}{plural}") }
}

// ---- syntax

/// An expression
#[derive(Clone, Debug)]
pub enum Expr {
    Lit(V),
    Ident(String),
    List(Vec<Expr>),
    Map(Vec<(String, Expr)>),
    Unary(char, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Method(Box<Expr>, String, Vec<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Regex(String, String),
    Op(&'static str),
}

const OPS: [&str; 20] = ["==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "%", "<", ">", "!", "(", ")", "[", "]", "{", "}"];

fn lex(src: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut toks: Vec<Tok> = vec![];
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i < chars.len() && chars[i] == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()) {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let text: String = chars[start..i].iter().collect();
            toks.push(Tok::Num(text.parse().map_err(|_| format!("bad number {text}"))?));
        } else if c == '"' || c == '\'' {
            let mut s = String::new();
            i += 1;
            loop {
                let Some(&ch) = chars.get(i) else { return Err("unterminated text".to_owned()) };
                i += 1;
                if ch == c {
                    break;
                }
                if ch == '\\' {
                    let Some(&e) = chars.get(i) else { return Err("unterminated text".to_owned()) };
                    i += 1;
                    s.push(match e {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        other => other,
                    });
                } else {
                    s.push(ch);
                }
            }
            toks.push(Tok::Str(s));
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                i += 1;
            }
            toks.push(Tok::Ident(chars[start..i].iter().collect()));
        } else if c == '.' {
            // a dot is a member access; it is its own token
            toks.push(Tok::Op("."));
            i += 1;
        } else if c == ',' {
            toks.push(Tok::Op(","));
            i += 1;
        } else if c == ':' {
            toks.push(Tok::Op(":"));
            i += 1;
        } else if c == '/' && !matches!(toks.last(), Some(Tok::Num(_) | Tok::Str(_) | Tok::Ident(_) | Tok::Regex(..) | Tok::Op(")") | Tok::Op("]"))) {
            // a regular expression where a value is expected
            i += 1;
            let mut pattern = String::new();
            let mut in_class = false;
            loop {
                let Some(&ch) = chars.get(i) else { return Err("unterminated regular expression".to_owned()) };
                i += 1;
                if ch == '\\' {
                    pattern.push(ch);
                    if let Some(&n) = chars.get(i) {
                        pattern.push(n);
                        i += 1;
                    }
                    continue;
                }
                if ch == '[' {
                    in_class = true;
                } else if ch == ']' {
                    in_class = false;
                } else if ch == '/' && !in_class {
                    break;
                }
                pattern.push(ch);
            }
            let mut flags = String::new();
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                flags.push(chars[i]);
                i += 1;
            }
            toks.push(Tok::Regex(pattern, flags));
        } else {
            let two: String = chars[i..].iter().take(2).collect();
            let op = OPS.iter().find(|o| two.starts_with(**o)).ok_or_else(|| format!("unexpected character {c:?}"))?;
            toks.push(Tok::Op(op));
            i += op.chars().count();
        }
    }
    Ok(toks)
}

const MAX_DEPTH: usize = 120;

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn eat(&mut self, op: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Op(o)) if *o == op) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, op: &str) -> Result<(), String> {
        if self.eat(op) {
            Ok(())
        } else {
            Err(format!("expected {op:?}{}", self.at()))
        }
    }

    fn at(&self) -> String {
        match self.peek() {
            Some(t) => format!(", found {}", describe(t)),
            None => ", found the end".to_owned(),
        }
    }

    fn binary(&mut self, ops: &[&'static str], next: fn(&mut Parser) -> Result<Expr, String>) -> Result<Expr, String> {
        let mut left = next(self)?;
        'outer: loop {
            for op in ops {
                if self.eat(op) {
                    let right = next(self)?;
                    left = Expr::Binary(op, Box::new(left), Box::new(right));
                    continue 'outer;
                }
            }
            return Ok(left);
        }
    }

    fn or(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("expression too deep".to_owned());
        }
        let r = self.binary(&["||"], Parser::and);
        self.depth -= 1;
        r
    }
    fn and(&mut self) -> Result<Expr, String> {
        self.binary(&["&&"], Parser::equality)
    }
    fn equality(&mut self) -> Result<Expr, String> {
        self.binary(&["==", "!="], Parser::comparison)
    }
    fn comparison(&mut self) -> Result<Expr, String> {
        self.binary(&["<=", ">=", "<", ">"], Parser::additive)
    }
    fn additive(&mut self) -> Result<Expr, String> {
        self.binary(&["+", "-"], Parser::multiplicative)
    }
    fn multiplicative(&mut self) -> Result<Expr, String> {
        self.binary(&["*", "/", "%"], Parser::unary)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat("!") {
            return Ok(Expr::Unary('!', Box::new(self.unary()?)));
        }
        if self.eat("-") {
            return Ok(Expr::Unary('-', Box::new(self.unary()?)));
        }
        self.postfix()
    }

    fn args(&mut self) -> Result<Vec<Expr>, String> {
        let mut args = vec![];
        if self.eat(")") {
            return Ok(args);
        }
        loop {
            args.push(self.or()?);
            if self.eat(",") {
                continue;
            }
            self.expect(")")?;
            return Ok(args);
        }
    }

    fn postfix(&mut self) -> Result<Expr, String> {
        let mut e = self.primary()?;
        loop {
            if self.eat(".") {
                let Some(Tok::Ident(name)) = self.peek().cloned() else { return Err(format!("expected a name after \".\"{}", self.at())) };
                self.pos += 1;
                if self.eat("(") {
                    let args = self.args()?;
                    e = Expr::Method(Box::new(e), name, args);
                } else {
                    e = Expr::Member(Box::new(e), name);
                }
            } else if self.eat("[") {
                let idx = self.or()?;
                self.expect("]")?;
                e = Expr::Index(Box::new(e), Box::new(idx));
            } else {
                return Ok(e);
            }
        }
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let Some(tok) = self.peek().cloned() else { return Err("the expression is incomplete".to_owned()) };
        self.pos += 1;
        match tok {
            Tok::Num(n) => Ok(Expr::Lit(V::Num(n))),
            Tok::Str(s) => Ok(Expr::Lit(V::Str(s))),
            Tok::Regex(p, f) => Ok(Expr::Lit(V::Regex(p, f))),
            Tok::Ident(name) => match name.as_str() {
                "true" => Ok(Expr::Lit(V::Bool(true))),
                "false" => Ok(Expr::Lit(V::Bool(false))),
                "null" => Ok(Expr::Lit(V::Null)),
                _ => {
                    if self.eat("(") {
                        let args = self.args()?;
                        Ok(Expr::Call(name, args))
                    } else {
                        Ok(Expr::Ident(name))
                    }
                }
            },
            Tok::Op("(") => {
                let e = self.or()?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::Op("[") => {
                let mut items = vec![];
                if !self.eat("]") {
                    loop {
                        items.push(self.or()?);
                        if self.eat(",") {
                            continue;
                        }
                        self.expect("]")?;
                        break;
                    }
                }
                Ok(Expr::List(items))
            }
            Tok::Op("{") => {
                let mut items = vec![];
                if !self.eat("}") {
                    loop {
                        let key = match self.peek().cloned() {
                            Some(Tok::Ident(k)) | Some(Tok::Str(k)) => k,
                            _ => return Err(format!("expected a key{}", self.at())),
                        };
                        self.pos += 1;
                        self.expect(":")?;
                        items.push((key, self.or()?));
                        if self.eat(",") {
                            continue;
                        }
                        self.expect("}")?;
                        break;
                    }
                }
                Ok(Expr::Map(items))
            }
            other => Err(format!("unexpected {}", describe(&other))),
        }
    }
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Num(n) => fmt_num(*n),
        Tok::Str(s) => format!("{s:?}"),
        Tok::Ident(s) => s.clone(),
        Tok::Regex(p, _) => format!("/{p}/"),
        Tok::Op(o) => format!("{o:?}"),
    }
}

/// Reads an expression
pub fn parse(src: &str) -> Result<Expr, String> {
    if src.trim().is_empty() {
        return Err("empty expression".to_owned());
    }
    let mut p = Parser { toks: lex(src)?, pos: 0, depth: 0 };
    let e = p.or()?;
    if p.pos < p.toks.len() {
        return Err(format!("unexpected {}", describe(&p.toks[p.pos])));
    }
    Ok(e)
}

// ---- evaluation

/// What the formulas can ask of the vault
pub trait VaultLookup {
    /// The note a name points at (`file("name")`), as seen from the note `from`
    fn lookup(&self, name: &str, from: &Path) -> Option<Arc<NoteData>>;
}

/// A vault without notes: `file("x")` finds nothing
pub struct NoVault;

impl VaultLookup for NoVault {
    fn lookup(&self, _name: &str, _from: &Path) -> Option<Arc<NoteData>> {
        None
    }
}

/// The formulas of a base, parsed: a name to the expression or to the message of its syntax error
pub type Formulas = HashMap<String, Result<Expr, String>>;

type R = Result<V, String>;

/// The context to evaluate expressions for one note
pub struct EvalCtx<'a> {
    pub note: Arc<NoteData>,
    pub this: Arc<NoteData>,
    pub vault: &'a dyn VaultLookup,
    pub now: NaiveDateTime,
    pub formulas: &'a Formulas,
    memo: RefCell<HashMap<String, R>>,
    stack: RefCell<Vec<String>>,
    locals: RefCell<Vec<(&'static str, V)>>,
}

thread_local! {
    static REGEXES: RefCell<HashMap<String, Result<fancy_regex::Regex, String>>> = RefCell::new(HashMap::new());
}

fn regex_of(pattern: &str, flags: &str) -> Result<fancy_regex::Regex, String> {
    let mut prefix = String::new();
    for f in flags.chars() {
        if matches!(f, 'i' | 'm' | 's') {
            prefix.push(f);
        }
    }
    let src = if prefix.is_empty() { pattern.to_owned() } else { format!("(?{prefix}){pattern}") };
    REGEXES.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 500 {
            c.clear();
        }
        c.entry(src.clone()).or_insert_with(|| fancy_regex::Regex::new(&src).map_err(|e| format!("bad regular expression: {e}"))).clone()
    })
}

/// Whether a value counts as true in a filter (`null`, `false`, `0`, `""` and `[]` do not)
pub fn truthy(v: &V) -> bool {
    match v {
        V::Null => false,
        V::Bool(b) => *b,
        V::Num(n) => *n != 0.0 && !n.is_nan(),
        V::Str(s) => !s.is_empty(),
        V::List(l) => !l.is_empty(),
        _ => true,
    }
}

fn eq(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Null, V::Null) => true,
        (V::Bool(x), V::Bool(y)) => x == y,
        (V::Num(x), V::Num(y)) => x == y,
        (V::Str(x), V::Str(y)) => x == y,
        (V::Date(x, _), V::Date(y, _)) => x == y,
        (V::Date(x, _), V::Str(s)) | (V::Str(s), V::Date(x, _)) => parse_date(s).is_some_and(|(y, _)| y == *x),
        (V::Dur(x), V::Dur(y)) => x.total_ms() == y.total_ms(),
        (V::List(x), V::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| eq(p, q)),
        (V::Map(x), V::Map(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.iter().any(|(k2, v2)| k == k2 && eq(v, v2))),
        (V::Link(x), V::Link(y)) => x.key() == y.key(),
        (V::File(x) | V::This(x), V::File(y) | V::This(y)) => x.path == y.path,
        (V::File(f) | V::This(f), V::Link(l)) | (V::Link(l), V::File(f) | V::This(f)) => link_key(&f.name) == l.key(),
        _ => false,
    }
}

/// Compares two values; None when they cannot be (a null or two types)
pub fn compare(a: &V, b: &V) -> Option<Ordering> {
    match (a, b) {
        (V::Num(x), V::Num(y)) => x.partial_cmp(y),
        (V::Str(x), V::Str(y)) => Some(finder_widgets::columns::natural_cmp(x, y).then_with(|| x.cmp(y))),
        (V::Date(x, _), V::Date(y, _)) => Some(x.cmp(y)),
        (V::Date(x, _), V::Str(s)) => parse_date(s).map(|(y, _)| x.cmp(&y)),
        (V::Str(s), V::Date(y, _)) => parse_date(s).map(|(x, _)| x.cmp(y)),
        (V::Bool(x), V::Bool(y)) => Some(x.cmp(y)),
        // a range of dates sorts by its start, then by its end
        (V::List(x), V::List(y)) if x.iter().chain(y).all(|v| matches!(v, V::Date(..))) => x.iter().zip(y).find_map(|(p, q)| compare(p, q).filter(|o| o.is_ne())).or(Some(Ordering::Equal)),
        (V::Dur(x), V::Dur(y)) => x.total_ms().partial_cmp(&y.total_ms()),
        (V::Link(x), V::Link(y)) => Some(x.key().cmp(&y.key())),
        (V::File(x), V::File(y)) => Some(finder_widgets::columns::natural_cmp(&x.name, &y.name)),
        _ => None,
    }
}

/// The order of the rows of a view: an empty value first, then by type, then by value
pub fn sort_order(a: &V, b: &V) -> Ordering {
    fn rank(v: &V) -> u8 {
        match v {
            V::Null => 0,
            V::Bool(_) => 1,
            V::Num(_) => 2,
            V::Date(..) => 3,
            V::Dur(_) => 4,
            V::Str(_) | V::Link(_) | V::File(_) => 5,
            _ => 6,
        }
    }
    compare(a, b).unwrap_or_else(|| rank(a).cmp(&rank(b)).then_with(|| a.show().cmp(&b.show())))
}

fn to_num(v: &V) -> Result<Option<f64>, String> {
    match v {
        V::Null => Ok(None),
        V::Num(n) => Ok(Some(*n)),
        V::Bool(b) => Ok(Some(*b as u8 as f64)),
        V::Date(d, _) => Ok(Some(d.and_utc().timestamp_millis() as f64)),
        V::Dur(d) => Ok(Some(d.total_ms())),
        V::Str(s) if s.trim().is_empty() => Ok(None),
        V::Str(s) => s.trim().parse::<f64>().map(Some).map_err(|_| format!("cannot turn {s:?} into a number")),
        other => Err(format!("cannot turn a {} into a number", other.type_name())),
    }
}

fn as_str(v: &V) -> String {
    v.show()
}

fn want_num(v: &V, what: &str) -> Result<f64, String> {
    match v {
        V::Num(n) => Ok(*n),
        other => Err(format!("{what} needs a number, not a {}", other.type_name())),
    }
}

fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

impl<'a> EvalCtx<'a> {
    pub fn new(note: Arc<NoteData>, this: Arc<NoteData>, vault: &'a dyn VaultLookup, now: NaiveDateTime, formulas: &'a Formulas) -> Self {
        EvalCtx { note, this, vault, now, formulas, memo: RefCell::new(HashMap::new()), stack: RefCell::new(vec![]), locals: RefCell::new(vec![]) }
    }

    /// Evaluates an expression
    pub fn eval(&self, e: &Expr) -> R {
        self.ev(e)
    }

    /// The value of a column or of a sort key: `file.name`, `note.x`, `formula.x`, or a property by its name
    pub fn property(&self, key: &str) -> R {
        if let Some(name) = key.strip_prefix("formula.") {
            return self.formula(name);
        }
        if let Some(field) = key.strip_prefix("file.") {
            return self.file_field(&self.note, field);
        }
        let name = key.strip_prefix("note.").unwrap_or(key);
        Ok(self.note.prop(name).cloned().unwrap_or(V::Null))
    }

    /// The value of the formula `name` of the base, for this note (kept: a formula is computed once per note)
    pub fn formula(&self, name: &str) -> R {
        if let Some(done) = self.memo.borrow().get(name) {
            return done.clone();
        }
        if self.stack.borrow().iter().any(|n| n == name) {
            return Err(format!("the formula {name} refers to itself"));
        }
        let result = match self.formulas.get(name) {
            None => Err(format!("no formula named {name}")),
            Some(Err(e)) => Err(format!("formula {name}: {e}")),
            Some(Ok(expr)) => {
                self.stack.borrow_mut().push(name.to_owned());
                // a formula does not see the `value` of the list function that calls it
                let saved = std::mem::take(&mut *self.locals.borrow_mut());
                let r = self.ev(expr);
                *self.locals.borrow_mut() = saved;
                self.stack.borrow_mut().pop();
                r
            }
        };
        self.memo.borrow_mut().insert(name.to_owned(), result.clone());
        result
    }

    fn local(&self, name: &str) -> Option<V> {
        self.locals.borrow().iter().rev().find(|(n, _)| *n == name).map(|(_, v)| v.clone())
    }

    fn ident(&self, name: &str) -> R {
        if let Some(v) = self.local(name) {
            return Ok(v);
        }
        Ok(match name {
            "file" => V::File(self.note.clone()),
            "note" => V::Note(self.note.clone()),
            "this" => V::This(self.this.clone()),
            "formula" => V::Formulas,
            _ => self.note.prop(name).cloned().unwrap_or(V::Null),
        })
    }

    fn file_field(&self, f: &Arc<NoteData>, field: &str) -> R {
        if let Some((_, v)) = f.extra.iter().find(|(k, _)| k == field) {
            return Ok(v.clone());
        }
        Ok(match field {
            "name" => V::Str(f.name.clone()),
            "basename" => V::Str(f.basename.clone()),
            "path" => V::Str(f.rel.clone()),
            "folder" => V::Str(f.folder.clone()),
            "ext" => V::Str(f.ext.clone()),
            "size" => V::Num(f.size as f64),
            "ctime" => V::Date(f.ctime, true),
            "mtime" => V::Date(f.mtime, true),
            "tags" => V::List(f.tags.iter().cloned().map(V::Str).collect()),
            "links" => V::List(f.links.iter().map(|l| V::Link(LinkV { target: l.clone(), label: None })).collect()),
            // not read by this model: empty
            "embeds" | "tasks" | "backlinks" => V::List(vec![]),
            "properties" => V::Map(f.props.clone()),
            other => return Err(format!("a file has no field {other}")),
        })
    }

    fn member(&self, o: &V, name: &str) -> R {
        match o {
            V::Null => Ok(V::Null),
            V::Map(m) => Ok(m.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).unwrap_or(V::Null)),
            V::Note(n) => Ok(n.prop(name).cloned().unwrap_or(V::Null)),
            V::This(t) => match name {
                "file" => Ok(V::File(t.clone())),
                "note" => Ok(V::Note(t.clone())),
                _ => Ok(t.prop(name).cloned().unwrap_or(V::Null)),
            },
            V::Formulas => self.formula(name),
            V::File(f) => self.file_field(f, name),
            V::List(l) if name == "length" => Ok(V::Num(l.len() as f64)),
            V::Str(s) if name == "length" => Ok(V::Num(s.chars().count() as f64)),
            V::Date(..) => self.call_method(o, name, &[]),
            V::Dur(d) => {
                let ms = d.total_ms();
                let unit = match name {
                    "days" => 86_400_000.0,
                    "hours" => 3_600_000.0,
                    "minutes" => 60_000.0,
                    "seconds" => 1000.0,
                    "milliseconds" => 1.0,
                    other => return Err(format!("a duration has no field {other}")),
                };
                Ok(V::Num(ms / unit))
            }
            V::List(_) | V::Str(_) => Ok(V::Null),
            other => Err(format!("a {} has no field {name}", other.type_name())),
        }
    }

    fn ev(&self, e: &Expr) -> R {
        match e {
            Expr::Lit(v) => Ok(v.clone()),
            Expr::Ident(n) => self.ident(n),
            Expr::List(items) => Ok(V::List(items.iter().map(|i| self.ev(i)).collect::<Result<_, _>>()?)),
            Expr::Map(items) => Ok(V::Map(items.iter().map(|(k, v)| Ok((k.clone(), self.ev(v)?))).collect::<Result<_, String>>()?)),
            Expr::Unary(op, x) => {
                let v = self.ev(x)?;
                match op {
                    '!' => Ok(V::Bool(!truthy(&v))),
                    _ => match v {
                        V::Num(n) => Ok(V::Num(-n)),
                        V::Null => Ok(V::Null),
                        V::Dur(d) => Ok(V::Dur(Dur { months: -d.months, ms: -d.ms })),
                        other => Err(format!("cannot negate a {}", other.type_name())),
                    },
                }
            }
            Expr::Binary(op, a, b) => match *op {
                "&&" => {
                    let l = self.ev(a)?;
                    if !truthy(&l) { Ok(l) } else { self.ev(b) }
                }
                "||" => {
                    let l = self.ev(a)?;
                    if truthy(&l) { Ok(l) } else { self.ev(b) }
                }
                _ => {
                    let l = self.ev(a)?;
                    let r = self.ev(b)?;
                    self.binary(op, l, r)
                }
            },
            Expr::Member(obj, name) => {
                let o = self.ev(obj)?;
                self.member(&o, name)
            }
            Expr::Index(obj, idx) => {
                let o = self.ev(obj)?;
                let i = self.ev(idx)?;
                match (&o, &i) {
                    (V::Null, _) => Ok(V::Null),
                    (V::List(l), V::Num(n)) => {
                        let k = if *n < 0.0 { l.len() as i64 + *n as i64 } else { *n as i64 };
                        Ok(usize::try_from(k).ok().and_then(|k| l.get(k)).cloned().unwrap_or(V::Null))
                    }
                    (V::Str(s), V::Num(n)) => Ok(s.chars().nth(*n as usize).map(|c| V::Str(c.to_string())).unwrap_or(V::Null)),
                    (_, V::Str(k)) => self.member(&o, k),
                    _ => Err(format!("cannot index a {} with a {}", o.type_name(), i.type_name())),
                }
            }
            Expr::Call(name, args) => self.call(name, args),
            Expr::Method(obj, name, args) => self.method(obj, name, args),
        }
    }

    fn binary(&self, op: &str, l: V, r: V) -> R {
        match op {
            "==" => Ok(V::Bool(eq(&l, &r))),
            "!=" => Ok(V::Bool(!eq(&l, &r))),
            "<" | "<=" | ">" | ">=" => {
                if l.is_null() || r.is_null() {
                    return Ok(V::Bool(false));
                }
                let Some(o) = compare(&l, &r) else { return Err(format!("cannot compare a {} and a {}", l.type_name(), r.type_name())) };
                Ok(V::Bool(match op {
                    "<" => o == Ordering::Less,
                    "<=" => o != Ordering::Greater,
                    ">" => o == Ordering::Greater,
                    _ => o != Ordering::Less,
                }))
            }
            "+" => match (&l, &r) {
                (V::Null, V::Null) => Ok(V::Null),
                (V::Num(a), V::Num(b)) => Ok(V::Num(a + b)),
                (V::Str(_), _) | (_, V::Str(_)) if !matches!(l, V::Date(..)) && !matches!(r, V::Date(..)) => Ok(V::Str(format!("{}{}", as_str(&l), as_str(&r)))),
                (V::Date(d, t), V::Dur(x)) => add_dur(*d, *t, *x, 1),
                (V::Date(d, t), V::Str(s)) => add_dur(*d, *t, parse_duration(s).ok_or_else(|| format!("{s:?} is not a duration"))?, 1),
                (V::Date(d, t), V::Num(n)) => add_dur(*d, *t, Dur { months: 0, ms: *n }, 1),
                (V::Dur(a), V::Dur(b)) => Ok(V::Dur(Dur { months: a.months + b.months, ms: a.ms + b.ms })),
                (V::List(a), V::List(b)) => Ok(V::List(a.iter().chain(b).cloned().collect())),
                (V::Null, _) | (_, V::Null) => Ok(V::Null),
                _ => Err(format!("cannot add a {} and a {}", l.type_name(), r.type_name())),
            },
            "-" => match (&l, &r) {
                (V::Num(a), V::Num(b)) => Ok(V::Num(a - b)),
                (V::Date(a, _), V::Date(b, _)) => Ok(V::Dur(Dur { months: 0, ms: (*a - *b).num_milliseconds() as f64 })),
                (V::Date(d, t), V::Dur(x)) => add_dur(*d, *t, *x, -1),
                (V::Date(d, t), V::Str(s)) => add_dur(*d, *t, parse_duration(s).ok_or_else(|| format!("{s:?} is not a duration"))?, -1),
                (V::Date(d, t), V::Num(n)) => add_dur(*d, *t, Dur { months: 0, ms: *n }, -1),
                (V::Dur(a), V::Dur(b)) => Ok(V::Dur(Dur { months: a.months - b.months, ms: a.ms - b.ms })),
                (V::Null, _) | (_, V::Null) => Ok(V::Null),
                _ => Err(format!("cannot subtract a {} from a {}", r.type_name(), l.type_name())),
            },
            "*" => match (&l, &r) {
                (V::Num(a), V::Num(b)) => Ok(V::Num(a * b)),
                (V::Dur(d), V::Num(n)) | (V::Num(n), V::Dur(d)) => Ok(V::Dur(Dur { months: (d.months as f64 * n) as i64, ms: d.ms * n })),
                (V::Null, _) | (_, V::Null) => Ok(V::Null),
                _ => Err(format!("cannot multiply a {} and a {}", l.type_name(), r.type_name())),
            },
            "/" => match (&l, &r) {
                (V::Num(a), V::Num(b)) => Ok(V::Num(a / b)),
                (V::Dur(d), V::Num(n)) => Ok(V::Dur(Dur { months: (d.months as f64 / n) as i64, ms: d.ms / n })),
                (V::Null, _) | (_, V::Null) => Ok(V::Null),
                _ => Err(format!("cannot divide a {} by a {}", l.type_name(), r.type_name())),
            },
            "%" => match (&l, &r) {
                (V::Num(a), V::Num(b)) => Ok(V::Num(a % b)),
                (V::Null, _) | (_, V::Null) => Ok(V::Null),
                _ => Err(format!("cannot take the remainder of a {} by a {}", l.type_name(), r.type_name())),
            },
            _ => Err(format!("unknown operator {op}")),
        }
    }

    fn args(&self, name: &str, args: &[Expr], min: usize, max: usize) -> Result<Vec<V>, String> {
        if args.len() < min || args.len() > max {
            return Err(format!("{name}() takes {} argument{}, not {}", if min == max { min.to_string() } else { format!("{min} to {max}") }, if max == 1 { "" } else { "s" }, args.len()));
        }
        args.iter().map(|a| self.ev(a)).collect()
    }

    fn call(&self, name: &str, args: &[Expr]) -> R {
        match name {
            "if" => {
                if args.len() < 2 || args.len() > 3 {
                    return Err("if() takes a condition, a value and optionally another value".to_owned());
                }
                if truthy(&self.ev(&args[0])?) {
                    self.ev(&args[1])
                } else if args.len() == 3 {
                    self.ev(&args[2])
                } else {
                    Ok(V::Null)
                }
            }
            "now" => {
                self.args(name, args, 0, 0)?;
                Ok(V::Date(self.now, true))
            }
            "today" => {
                self.args(name, args, 0, 0)?;
                Ok(V::Date(self.now.date().and_hms_opt(0, 0, 0).unwrap_or(self.now), false))
            }
            "date" => {
                let a = self.args(name, args, 1, 1)?;
                match &a[0] {
                    V::Null => Ok(V::Null),
                    d @ V::Date(..) => Ok(d.clone()),
                    V::Str(s) if s.trim().is_empty() => Ok(V::Null),
                    V::Str(s) => parse_date(s).map(|(d, t)| V::Date(d, t)).ok_or_else(|| format!("{s:?} is not a date")),
                    V::Num(n) => chrono::DateTime::from_timestamp_millis(*n as i64).map(|d| V::Date(d.naive_utc(), true)).ok_or_else(|| "date out of range".to_owned()),
                    V::File(f) => Ok(V::Date(f.mtime, true)),
                    other => Err(format!("cannot turn a {} into a date", other.type_name())),
                }
            }
            "duration" => {
                let a = self.args(name, args, 1, 1)?;
                match &a[0] {
                    d @ V::Dur(_) => Ok(d.clone()),
                    V::Str(s) => parse_duration(s).map(V::Dur).ok_or_else(|| format!("{s:?} is not a duration")),
                    V::Null => Ok(V::Null),
                    other => Err(format!("cannot turn a {} into a duration", other.type_name())),
                }
            }
            "number" => {
                let a = self.args(name, args, 1, 1)?;
                Ok(to_num(&a[0])?.map(V::Num).unwrap_or(V::Null))
            }
            "list" => {
                let a = self.args(name, args, 1, 1)?;
                Ok(match a.into_iter().next().unwrap_or(V::Null) {
                    V::Null => V::List(vec![]),
                    l @ V::List(_) => l,
                    other => V::List(vec![other]),
                })
            }
            "max" | "min" => {
                let mut items = vec![];
                for a in args {
                    match self.ev(a)? {
                        V::List(l) => items.extend(l),
                        V::Null => {}
                        v => items.push(v),
                    }
                }
                let mut best: Option<V> = None;
                for v in items {
                    if v.is_null() {
                        continue;
                    }
                    best = Some(match best {
                        None => v,
                        Some(b) => match compare(&v, &b) {
                            Some(o) if (name == "max" && o == Ordering::Greater) || (name == "min" && o == Ordering::Less) => v,
                            Some(_) => b,
                            None => return Err(format!("{name}() cannot compare a {} and a {}", v.type_name(), b.type_name())),
                        },
                    });
                }
                Ok(best.unwrap_or(V::Null))
            }
            "abs" | "floor" | "ceil" | "round" => {
                let a = self.args(name, args, 1, 2)?;
                match &a[0] {
                    V::Null => Ok(V::Null),
                    v => self.call_method(v, name, &a[1..]),
                }
            }
            "file" => {
                let a = self.args(name, args, 1, 1)?;
                match &a[0] {
                    V::Null => Ok(V::Null),
                    f @ V::File(_) => Ok(f.clone()),
                    V::This(t) => Ok(V::File(t.clone())),
                    V::Str(s) => Ok(self.vault.lookup(s, &self.note.path).map(V::File).unwrap_or(V::Null)),
                    V::Link(l) => Ok(self.vault.lookup(&l.target, &self.note.path).map(V::File).unwrap_or(V::Null)),
                    other => Err(format!("file() needs a name, not a {}", other.type_name())),
                }
            }
            "link" => {
                let a = self.args(name, args, 1, 2)?;
                let label = a.get(1).filter(|v| !v.is_null()).map(as_str);
                match &a[0] {
                    V::Null => Ok(V::Null),
                    V::File(f) | V::This(f) => Ok(V::Link(LinkV { target: f.path.to_string_lossy().into_owned(), label })),
                    V::Link(l) => Ok(V::Link(LinkV { target: l.target.clone(), label: label.or_else(|| l.label.clone()) })),
                    other => Ok(V::Link(LinkV { target: as_str(other), label })),
                }
            }
            _ => Err(format!("unknown function {name}()")),
        }
    }

    fn method(&self, obj: &Expr, name: &str, args: &[Expr]) -> R {
        if matches!(name, "map" | "filter" | "reduce") {
            let recv = self.ev(obj)?;
            let items = match recv {
                V::Null => return Ok(V::Null),
                V::List(l) => l,
                other => return Err(format!("{name}() needs a list, not a {}", other.type_name())),
            };
            return self.list_fn(name, items, args);
        }
        let recv = self.ev(obj)?;
        let argv: Vec<V> = args.iter().map(|a| self.ev(a)).collect::<Result<_, _>>()?;
        self.call_method(&recv, name, &argv)
    }

    fn with_locals<T>(&self, pairs: Vec<(&'static str, V)>, f: impl FnOnce() -> T) -> T {
        let n = pairs.len();
        self.locals.borrow_mut().extend(pairs);
        let r = f();
        let mut l = self.locals.borrow_mut();
        let len = l.len();
        l.truncate(len - n);
        r
    }

    fn list_fn(&self, name: &str, items: Vec<V>, args: &[Expr]) -> R {
        match name {
            "map" | "filter" => {
                if args.len() != 1 {
                    return Err(format!("{name}() takes one expression"));
                }
                let mut out = vec![];
                for (i, item) in items.into_iter().enumerate() {
                    let r = self.with_locals(vec![("value", item.clone()), ("index", V::Num(i as f64))], || self.ev(&args[0]))?;
                    if name == "map" {
                        out.push(r);
                    } else if truthy(&r) {
                        out.push(item);
                    }
                }
                Ok(V::List(out))
            }
            _ => {
                if args.is_empty() || args.len() > 2 {
                    return Err("reduce() takes an expression and a first value".to_owned());
                }
                let mut acc = match args.get(1) {
                    Some(init) => self.ev(init)?,
                    None => V::Null,
                };
                for (i, item) in items.into_iter().enumerate() {
                    acc = self.with_locals(vec![("acc", acc.clone()), ("value", item), ("index", V::Num(i as f64))], || self.ev(&args[0]))?;
                }
                Ok(acc)
            }
        }
    }

    fn call_method(&self, recv: &V, name: &str, a: &[V]) -> R {
        let need = |n: usize| -> Result<(), String> {
            if a.len() == n { Ok(()) } else { Err(format!("{name}() takes {n} argument{}", if n == 1 { "" } else { "s" })) }
        };
        // what every value has
        match name {
            "isEmpty" => {
                need(0)?;
                return Ok(V::Bool(match recv {
                    V::Null => true,
                    V::Str(s) => s.is_empty(),
                    V::List(l) => l.is_empty(),
                    V::Map(m) => m.is_empty(),
                    V::Note(n) | V::This(n) => n.props.is_empty(),
                    _ => false,
                }));
            }
            "isType" => {
                need(1)?;
                let t = as_str(&a[0]);
                return Ok(V::Bool(recv.type_name() == t || (t == "object" && matches!(recv, V::Map(_))) || (t == "date" && matches!(recv, V::Date(..)))));
            }
            "toString" => return Ok(V::Str(recv.show())),
            _ => {}
        }
        if recv.is_null() {
            return Ok(V::Null);
        }
        match recv {
            V::Str(s) => self.string_method(s, name, a),
            V::Num(n) => match name {
                "abs" => Ok(V::Num(n.abs())),
                "ceil" => Ok(V::Num(n.ceil())),
                "floor" => Ok(V::Num(n.floor())),
                "round" => {
                    let digits = match a.first() {
                        Some(d) => want_num(d, "round()")? as i32,
                        None => 0,
                    };
                    let f = 10f64.powi(digits);
                    Ok(V::Num(js_round(n * f) / f))
                }
                "toFixed" => {
                    need(1)?;
                    Ok(V::Str(format!("{:.*}", want_num(&a[0], "toFixed()")?.clamp(0.0, 100.0) as usize, n)))
                }
                _ => Err(format!("a number has no method {name}()")),
            },
            V::List(l) => self.list_method(l, name, a),
            V::Date(d, t) => match name {
                "format" => {
                    need(1)?;
                    Ok(V::Str(format_date(*d, &as_str(&a[0]))))
                }
                "date" => Ok(V::Date(d.date().and_hms_opt(0, 0, 0).unwrap_or(*d), false)),
                "time" => Ok(V::Str(d.format("%H:%M:%S").to_string())),
                "relative" => Ok(V::Str(relative(*d, self.now))),
                "year" => Ok(V::Num(d.year() as f64)),
                "month" => Ok(V::Num(d.month() as f64)),
                "day" => Ok(V::Num(d.day() as f64)),
                "hour" => Ok(V::Num(d.hour() as f64)),
                "minute" => Ok(V::Num(d.minute() as f64)),
                "second" => Ok(V::Num(d.second() as f64)),
                "millisecond" => Ok(V::Num((d.nanosecond() / 1_000_000) as f64)),
                "hasTime" => Ok(V::Bool(*t)),
                _ => Err(format!("a date has no method {name}()")),
            },
            V::Map(m) => match name {
                "keys" => Ok(V::List(m.iter().map(|(k, _)| V::Str(k.clone())).collect())),
                "values" => Ok(V::List(m.iter().map(|(_, v)| v.clone()).collect())),
                _ => Err(format!("an object has no method {name}()")),
            },
            V::File(f) | V::This(f) => match name {
                "hasTag" => Ok(V::Bool(a.iter().any(|t| match t {
                    V::List(l) => l.iter().any(|t| f.has_tag(&as_str(t))),
                    t => f.has_tag(&as_str(t)),
                }))),
                "hasLink" => {
                    need(1)?;
                    Ok(V::Bool(match &a[0] {
                        V::File(o) | V::This(o) => f.has_link(&link_key(&o.name)),
                        V::Link(l) => f.has_link(&l.key()),
                        V::Null => false,
                        other => f.has_link(&link_key(&as_str(other))),
                    }))
                }
                "inFolder" => {
                    need(1)?;
                    let want = as_str(&a[0]).trim_matches('/').to_owned();
                    Ok(V::Bool(f.folder == want || f.folder.starts_with(&format!("{want}/")) || want.is_empty()))
                }
                "hasProperty" => {
                    need(1)?;
                    let key = as_str(&a[0]);
                    Ok(V::Bool(f.prop(&key).is_some()))
                }
                "asLink" => Ok(V::Link(LinkV { target: f.path.to_string_lossy().into_owned(), label: a.first().filter(|v| !v.is_null()).map(as_str) })),
                _ => Err(format!("a file has no method {name}()")),
            },
            V::Link(l) => match name {
                "asLink" => Ok(recv.clone()),
                "linksTo" => Ok(V::Bool(false)),
                _ => Err(format!("a link has no method {name}() ({})", l.target)),
            },
            V::Regex(..) => match name {
                "matches" => {
                    need(1)?;
                    let V::Regex(p, f) = recv else { unreachable!() };
                    Ok(V::Bool(regex_of(p, f)?.is_match(&as_str(&a[0])).map_err(|e| e.to_string())?))
                }
                _ => Err(format!("a regular expression has no method {name}()")),
            },
            V::Bool(_) | V::Dur(_) | V::Note(_) | V::Formulas => Err(format!("a {} has no method {name}()", recv.type_name())),
            V::Null => Ok(V::Null),
        }
    }

    fn string_method(&self, s: &str, name: &str, a: &[V]) -> R {
        let need = |n: usize| -> Result<(), String> {
            if a.len() == n { Ok(()) } else { Err(format!("{name}() takes {n} argument{}", if n == 1 { "" } else { "s" })) }
        };
        let words = |a: &[V]| -> Vec<String> {
            a.iter()
                .flat_map(|v| match v {
                    V::List(l) => l.iter().map(as_str).collect::<Vec<_>>(),
                    v => vec![as_str(v)],
                })
                .collect()
        };
        match name {
            "contains" => {
                need(1)?;
                Ok(V::Bool(s.contains(&as_str(&a[0]))))
            }
            "containsAny" => Ok(V::Bool(words(a).iter().any(|w| s.contains(w.as_str())))),
            "containsAll" => Ok(V::Bool(words(a).iter().all(|w| s.contains(w.as_str())))),
            "startsWith" => {
                need(1)?;
                Ok(V::Bool(s.starts_with(&as_str(&a[0]))))
            }
            "endsWith" => {
                need(1)?;
                Ok(V::Bool(s.ends_with(&as_str(&a[0]))))
            }
            "lower" => Ok(V::Str(s.to_lowercase())),
            "upper" => Ok(V::Str(s.to_uppercase())),
            "trim" => Ok(V::Str(s.trim().to_owned())),
            "title" => Ok(V::Str(
                s.split(' ')
                    .map(|w| {
                        let mut c = w.chars();
                        match c.next() {
                            Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
            )),
            "length" => Ok(V::Num(s.chars().count() as f64)),
            "reverse" => Ok(V::Str(s.chars().rev().collect())),
            "repeat" => {
                need(1)?;
                Ok(V::Str(s.repeat(want_num(&a[0], "repeat()")?.clamp(0.0, 10_000.0) as usize)))
            }
            "slice" => {
                let chars: Vec<char> = s.chars().collect();
                let (from, to) = slice_range(chars.len(), a)?;
                Ok(V::Str(chars[from..to].iter().collect()))
            }
            "replace" => {
                need(2)?;
                let rep = as_str(&a[1]);
                match &a[0] {
                    V::Regex(p, f) => {
                        let re = regex_of(p, f)?;
                        let rep = rep.replace("$&", "$0");
                        let out = if f.contains('g') { re.replace_all(s, rep.as_str()) } else { re.replace(s, rep.as_str()) };
                        Ok(V::Str(out.into_owned()))
                    }
                    other => Ok(V::Str(s.replace(&as_str(other), &rep))),
                }
            }
            "split" => {
                let limit = a.get(1).map(|n| want_num(n, "split()")).transpose()?.map(|n| n.max(0.0) as usize);
                let Some(sep) = a.first() else { return Err("split() takes a separator".to_owned()) };
                let mut parts: Vec<String> = match sep {
                    V::Regex(p, f) => {
                        let re = regex_of(p, f)?;
                        let mut out = vec![];
                        let mut last = 0;
                        for m in re.find_iter(s).flatten() {
                            out.push(s[last..m.start()].to_owned());
                            last = m.end();
                        }
                        out.push(s[last..].to_owned());
                        out
                    }
                    other => {
                        let sep = as_str(other);
                        if sep.is_empty() { s.chars().map(String::from).collect() } else { s.split(&sep).map(str::to_owned).collect() }
                    }
                };
                if let Some(n) = limit {
                    parts.truncate(n);
                }
                Ok(V::List(parts.into_iter().map(V::Str).collect()))
            }
            "asLink" => Ok(V::Link(LinkV { target: s.to_owned(), label: a.first().filter(|v| !v.is_null()).map(as_str) })),
            _ => Err(format!("a text has no method {name}()")),
        }
    }

    fn list_method(&self, l: &[V], name: &str, a: &[V]) -> R {
        let any_in = |wanted: &[V]| wanted.iter().any(|w| l.iter().any(|x| eq(x, w)));
        let flat = |a: &[V]| -> Vec<V> {
            a.iter()
                .flat_map(|v| match v {
                    V::List(items) => items.clone(),
                    v => vec![v.clone()],
                })
                .collect()
        };
        match name {
            "contains" => {
                if a.len() != 1 {
                    return Err("contains() takes one argument".to_owned());
                }
                Ok(V::Bool(l.iter().any(|x| eq(x, &a[0]))))
            }
            "containsAny" => Ok(V::Bool(any_in(&flat(a)))),
            "containsAll" => Ok(V::Bool(flat(a).iter().all(|w| l.iter().any(|x| eq(x, w))))),
            "join" => {
                let sep = a.first().map(as_str).unwrap_or_else(|| ",".to_owned());
                Ok(V::Str(l.iter().map(|v| v.show()).collect::<Vec<_>>().join(&sep)))
            }
            "sort" => {
                let mut out = l.to_vec();
                out.sort_by(sort_order);
                Ok(V::List(out))
            }
            "unique" => {
                let mut out: Vec<V> = vec![];
                for v in l {
                    if !out.iter().any(|o| eq(o, v)) {
                        out.push(v.clone());
                    }
                }
                Ok(V::List(out))
            }
            "flat" => Ok(V::List(
                l.iter()
                    .flat_map(|v| match v {
                        V::List(items) => items.clone(),
                        v => vec![v.clone()],
                    })
                    .collect(),
            )),
            "reverse" => Ok(V::List(l.iter().rev().cloned().collect())),
            "length" => Ok(V::Num(l.len() as f64)),
            "slice" => {
                let (from, to) = slice_range(l.len(), a)?;
                Ok(V::List(l[from..to].to_vec()))
            }
            _ => Err(format!("a list has no method {name}()")),
        }
    }
}

fn slice_range(len: usize, a: &[V]) -> Result<(usize, usize), String> {
    let pos = |v: &V| -> Result<usize, String> {
        let n = want_num(v, "slice()")? as i64;
        Ok(if n < 0 { (len as i64 + n).max(0) as usize } else { (n as usize).min(len) })
    };
    let from = a.first().map(pos).transpose()?.unwrap_or(0);
    let to = a.get(1).map(pos).transpose()?.unwrap_or(len);
    Ok((from.min(to), to))
}

// ---- values from YAML

/// A value of the properties of a note
pub fn from_yaml(y: &yaml_rust2::Yaml) -> V {
    use yaml_rust2::Yaml;
    match y {
        Yaml::Null | Yaml::BadValue | Yaml::Alias(_) => V::Null,
        Yaml::Boolean(b) => V::Bool(*b),
        Yaml::Integer(i) => V::Num(*i as f64),
        Yaml::Real(s) => s.parse().map(V::Num).unwrap_or_else(|_| V::Str(s.clone())),
        Yaml::String(s) => from_text(s),
        Yaml::Array(items) => V::List(items.iter().map(from_yaml).collect()),
        Yaml::Hash(h) => V::Map(h.iter().map(|(k, v)| (yaml_key(k), from_yaml(v))).collect()),
    }
}

fn yaml_key(k: &yaml_rust2::Yaml) -> String {
    use yaml_rust2::Yaml;
    match k {
        Yaml::String(s) | Yaml::Real(s) => s.clone(),
        Yaml::Integer(i) => i.to_string(),
        Yaml::Boolean(b) => b.to_string(),
        _ => String::new(),
    }
}

/// A text of the properties: a date, a link `[[note]]` or a text
pub fn from_text(s: &str) -> V {
    if frontmatter::is_date(s) || frontmatter::is_datetime(s) {
        if let Some((d, t)) = parse_date(s) {
            return V::Date(d, t);
        }
    }
    let t = s.trim();
    if t.starts_with("[[") && t.ends_with("]]") && t.len() > 4 && !t[2..t.len() - 2].contains("]]") {
        let inner = &t[2..t.len() - 2];
        let (target, label) = match inner.split_once('|') {
            Some((a, b)) => (a, Some(b.to_owned())),
            None => (inner, None),
        };
        return V::Link(LinkV { target: target.to_owned(), label });
    }
    V::Str(s.to_owned())
}

// ---- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn note(props: Vec<(&str, V)>) -> Arc<NoteData> {
        let mut n = NoteData::synthetic("Tasks/a.md", props.into_iter().map(|(k, v)| (k.to_owned(), v)).collect());
        n.name = "a.md".into();
        n.basename = "a".into();
        n.folder = "Tasks".into();
        n.rel = "Tasks/a.md".into();
        n.tags = vec!["#task".into(), "#proj/x".into()];
        n.links = vec!["Other".into(), "Dir/Third|alias".into()];
        Arc::new(n)
    }

    fn run_with(src: &str, n: Arc<NoteData>, formulas: &Formulas) -> R {
        let e = parse(src)?;
        let now = NaiveDate::from_ymd_opt(2026, 5, 10).unwrap().and_hms_opt(14, 30, 5).unwrap();
        EvalCtx::new(n.clone(), n, &NoVault, now, formulas).eval(&e)
    }

    fn run(src: &str) -> String {
        match run_with(src, note(vec![("status", V::Str("open".into())), ("n", V::Num(3.0)), ("due", V::Str("2026-05-12".into())), ("list", V::List(vec![V::Num(1.0), V::Num(2.0), V::Num(3.0)]))]), &Formulas::new()) {
            Ok(v) => v.show(),
            Err(e) => format!("ERR {e}"),
        }
    }

    #[test]
    fn literals_operators_and_precedence() {
        assert_eq!(run("1 + 2 * 3"), "7");
        assert_eq!(run("(1 + 2) * 3"), "9");
        assert_eq!(run("10 % 4"), "2");
        assert_eq!(run("-n + 5"), "2");
        assert_eq!(run("\"a\" + 1 + 'b'"), "a1b");
        assert_eq!(run("1 < 2 && 2 <= 2 || false"), "true");
        assert_eq!(run("!(n == 3)"), "false");
        assert_eq!(run("0.1 + 0.2"), "0.30000000000000004");
        assert_eq!(run("status == \"open\" && n > 2"), "true");
        assert_eq!(run("missing == null"), "true");
        assert_eq!(run("missing != \"x\""), "true");
        assert_eq!(run("[1, 2].length"), "2");
    }

    #[test]
    fn if_is_lazy_and_truthiness() {
        assert_eq!(run("if(n > 2, \"big\", \"small\")"), "big");
        assert_eq!(run("if(missing, 1, 2)"), "2");
        assert_eq!(run("if(false, nope(), 2)"), "2");
    }

    #[test]
    fn empty_values_do_not_fail() {
        assert_eq!(run("missing.isEmpty()"), "true");
        assert_eq!(run("status.isEmpty()"), "false");
        assert_eq!(run("missing.format(\"YYYY\")"), "");
        assert_eq!(run("date(missing).isEmpty()"), "true");
        assert_eq!(run("missing && !missing.isEmpty()"), "");
        assert_eq!(run("list(missing).length"), "0");
        assert_eq!(run("missing + 1"), "");
        assert_eq!(run("date(missing) < today()"), "false");
    }

    #[test]
    fn dates_and_durations() {
        assert_eq!(run("today().format(\"YYYY-MM-DD\")"), "2026-05-10");
        assert_eq!(run("(today() + \"7 days\").format(\"YYYY-MM-DD\")"), "2026-05-17");
        assert_eq!(run("(today() - \"7d\").format(\"YYYY-MM-DD\")"), "2026-05-03");
        assert_eq!(run("(today() + \"1 month\").format(\"YYYY-MM-DD\")"), "2026-06-10");
        assert_eq!(run("date(due) < today()"), "false");
        assert_eq!(run("date(due) > today()"), "true");
        assert_eq!(run("due > today()"), "true");
        assert_eq!(run("((number(date(due)) - number(today())) / 86400000).floor()"), "2");
        assert_eq!(run("(date(due) - today()).days"), "2");
        assert_eq!(run("date(\"2026-05-10T09:05:00\").format(\"HH:mm [h] dddd D MMMM YYYY\")"), "09:05 h Sunday 10 May 2026");
        assert_eq!(run("date(\"2026-01-05\").format(\"YYYY-[W]WW\")"), "2026-W02");
        assert_eq!(run("now().format(\"hh:mm:ss A\")"), "02:30:05 PM");
        assert_eq!(run("date(\"nope\")"), "ERR \"nope\" is not a date");
        assert_eq!(run("today() + \"zzz\""), "ERR \"zzz\" is not a duration");
        assert_eq!(run("date(due).year"), "2026");
        assert_eq!(run("date(due).month()"), "5");
        assert_eq!(run("date(\"2026-05-08\").relative()"), "2 days ago");
    }

    #[test]
    fn text_methods() {
        assert_eq!(run("\"Hello\".lower() + \"x\".upper()"), "helloX");
        assert_eq!(run("\"  a \".trim().length"), "1");
        assert_eq!(run("\"a,b,c\".split(\",\").join(\"-\")"), "a-b-c");
        assert_eq!(run("\"abc\".contains(\"b\")"), "true");
        assert_eq!(run("\"abc\".containsAny(\"z\", \"c\")"), "true");
        assert_eq!(run("\"abc\".containsAll(\"a\", \"z\")"), "false");
        assert_eq!(run("\"abc\".startsWith(\"ab\") && \"abc\".endsWith(\"bc\")"), "true");
        assert_eq!(run("\"a-b-a\".replace(\"a\", \"x\")"), "x-b-x");
        assert_eq!(run("\"abcdef\".slice(1, 3)"), "bc");
        assert_eq!(run("\"hello world\".title()"), "Hello World");
        assert_eq!(run("\"1234567\".replace(/\\B(?=(\\d{3})+(?!\\d))/g, \" \")"), "1 234 567");
        assert_eq!(run("\"[txt](a%20b)\".replace(/^\\[[^\\]]+\\]\\((.*)\\)$/, \"$1\").replace(/%20/g, \" \")"), "a b");
        assert_eq!(run("\"AbC\".replace(/b/i, \"-\")"), "A-C");
        assert_eq!(run("\"a1b22\".split(/\\d+/).join(\"|\")"), "a|b|");
        assert!(run("\"x\".replace(/(/, \"\")").starts_with("ERR bad regular expression"));
    }

    #[test]
    fn numbers_and_lists() {
        assert_eq!(run("(2.5).round()"), "3");
        assert_eq!(run("(3.14159).round(2)"), "3.14");
        assert_eq!(run("(3.14159).toFixed(1)"), "3.1");
        assert_eq!(run("(-2.5).abs() + 7.9.floor() + 1.1.ceil()"), "11.5");
        assert_eq!(run("number(\"12\") + 1"), "13");
        assert!(run("number(\"x\")").starts_with("ERR"));
        assert_eq!(run("max(1, 5, 3) + min(4, 2)"), "7");
        assert_eq!(run("max(missing, 3)"), "3");
        assert_eq!(run("list.map(value * 2).join(\",\")"), "2,4,6");
        assert_eq!(run("list.filter(value > 1 && index < 2).join(\",\")"), "2");
        assert_eq!(run("list.reduce(acc + value, 10)"), "16");
        assert_eq!(run("list.map(list.map(value + 1).length).join(\",\")"), "3,3,3");
        assert_eq!(run("[3, 1, 2, 1].unique().sort().join(\",\")"), "1,2,3");
        assert_eq!(run("[[1, 2], [3]].flat().length"), "3");
        assert_eq!(run("list.contains(2) && list.containsAny(9, 1) && !list.containsAll(1, 9)"), "true");
        assert_eq!(run("list(5).length + list([1, 2]).length"), "3");
        assert_eq!(run("[1,2,3][1]"), "2");
        assert_eq!(run("{a: 1, b: \"x\"}.b"), "x");
    }

    #[test]
    fn files_tags_links_and_this() {
        assert_eq!(run("file.name"), "a.md");
        assert_eq!(run("file.basename"), "a");
        assert_eq!(run("file.folder"), "Tasks");
        assert_eq!(run("file.path"), "Tasks/a.md");
        assert_eq!(run("file.ext"), "md");
        assert_eq!(run("file.hasTag(\"task\")"), "true");
        assert_eq!(run("file.hasTag(\"proj\")"), "true");
        assert_eq!(run("file.hasTag(\"pro\")"), "false");
        assert_eq!(run("file.hasTag(\"nope\", \"#task\")"), "true");
        assert_eq!(run("file.hasLink(link(\"Other\"))"), "true");
        assert_eq!(run("file.hasLink(\"Third\")"), "true");
        assert_eq!(run("file.hasLink(\"Missing\")"), "false");
        assert_eq!(run("file.inFolder(\"Tasks\")"), "true");
        assert_eq!(run("file.inFolder(\"Task\")"), "false");
        assert_eq!(run("file.hasProperty(\"status\")"), "true");
        assert_eq!(run("file.hasProperty(\"zzz\")"), "false");
        assert_eq!(run("file.asLink() == this.file.asLink()"), "true");
        assert_eq!(run("link(\"Dir/a\") == file.asLink()"), "true");
        assert_eq!(run("this.status"), "open");
        assert_eq!(run("note.status + note[\"n\"]"), "open3");
        assert_eq!(run("file.tags.length"), "2");
        assert_eq!(run("file.ctime.format(\"YYYY\") >= \"2000\""), "true");
        assert_eq!(run("file(\"nothing\").isEmpty()"), "true");
        assert_eq!(run("file.size"), "0");
    }

    #[test]
    fn formulas_recursion_and_errors() {
        let mut f = Formulas::new();
        f.insert("a".into(), parse("n * 2"));
        f.insert("b".into(), parse("formula.a + 1"));
        f.insert("loop1".into(), parse("formula.loop2"));
        f.insert("loop2".into(), parse("formula.loop1"));
        f.insert("broken".into(), parse("1 +"));
        f.insert("bad".into(), parse("n.foo()"));
        let n = note(vec![("n", V::Num(4.0))]);
        assert_eq!(run_with("formula.b", n.clone(), &f).unwrap().show(), "9");
        assert!(run_with("formula.loop1", n.clone(), &f).unwrap_err().contains("itself"));
        assert!(run_with("formula.broken", n.clone(), &f).unwrap_err().contains("formula broken"));
        assert!(run_with("formula.bad", n.clone(), &f).unwrap_err().contains("no method"));
        assert!(run_with("formula.nope", n, &f).unwrap_err().contains("no formula"));
    }

    #[test]
    fn syntax_errors_are_messages() {
        for src in ["", "1 +", "(1", "a.", "\"open", "1 $ 2", "if(", "[1, 2", "a b", "/open"] {
            assert!(parse(src).is_err(), "{src:?}");
        }
        assert!(parse(&"(".repeat(500)).is_err());
        // an unknown function or method is an evaluation error, not a panic
        assert!(run("nope(1)").starts_with("ERR unknown function"));
        assert!(run("n.nope()").starts_with("ERR"));
        assert!(run("1 < \"a\"").starts_with("ERR cannot compare"));
    }

    #[test]
    fn tasknotes_formulas_of_the_vault() {
        let mut f = Formulas::new();
        for (k, v) in [
            ("daysUntilDue", "if((due.isEmpty() == false), ((number(date(due)) - number(today())) / 86400000).floor(), null)"),
            ("dueIn", "if((formula.daysUntilDue) >= 1000, (\"\" + (formula.daysUntilDue)).replace(/\\B(?=(\\d{3})+(?!\\d))/g, \" \"), (\"\" + (formula.daysUntilDue)))"),
            ("tracked", "if(timeEntries, list(timeEntries).filter(value.endTime).map((number(date(value.endTime)) - number(date(value.startTime))) / 60000).reduce(acc + value, 0), 0)"),
            ("week", "date(due).format(\"YYYY-[W]WW\")"),
        ] {
            f.insert(k.into(), parse(v));
        }
        let entry = |s: &str, e: &str| V::Map(vec![("startTime".into(), V::Str(s.into())), ("endTime".into(), V::Str(e.into()))]);
        let n = note(vec![("due", V::Str("2026-05-12".into())), ("timeEntries", V::List(vec![entry("2026-05-10T10:00:00", "2026-05-10T10:30:00"), V::Map(vec![("startTime".into(), V::Str("2026-05-10T11:00:00".into()))])]))]);
        assert_eq!(run_with("formula.daysUntilDue", n.clone(), &f).unwrap().show(), "2");
        assert_eq!(run_with("formula.dueIn", n.clone(), &f).unwrap().show(), "2");
        assert_eq!(run_with("formula.tracked", n.clone(), &f).unwrap().show(), "30");
        assert_eq!(run_with("formula.week", n.clone(), &f).unwrap().show(), "2026-W20");
        let empty = note(vec![]);
        assert_eq!(run_with("formula.daysUntilDue", empty.clone(), &f).unwrap().show(), "");
        assert_eq!(run_with("formula.tracked", empty, &f).unwrap().show(), "0");
    }
}
