//! The properties of a markdown note: the YAML block between two `---` lines at the top of the file, as the
//! "Properties" of Obsidian keep them.
//!
//! - [`split`] cuts a text into the front matter and the body.
//! - [`read`] lists the keys with their values ([`Value`]: empty, text, number, boolean, date, datetime, list of
//!   texts), the line range of each key and what is wrong with the YAML. The values are read by `yaml-rust2`
//!   (YAML 1.2, no serde: the markers and the errors are what the notes need; `serde_yaml` is archived), one key
//!   at a time, so a key that is badly written does not hide the others.
//! - [`apply`] changes a key, adds, removes or renames one, **by editing lines**: only the lines of that key are
//!   written again; the comments, the blank lines, the order of the other keys, the line endings (LF or CRLF)
//!   and the body stay as they were, byte for byte.
//! - [`PropType`] and [`read_types`] give the type of a property (`<vault>/.obsidian/types.json`) with a fallback
//!   on the type of the value.
//!
//! No file is read or written here except `read_types`: the caller reads the note, calls [`apply`] and writes
//! the text it gets back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use yaml_rust2::{Yaml, YamlLoader};

/// What a key holds
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Value {
    /// `key:` with nothing after it (or `null`, `~`)
    #[default]
    Empty,
    Text(String),
    Number(f64),
    Bool(bool),
    /// `2024-01-31`
    Date(String),
    /// `2024-01-31T10:30` (seconds and a zone are kept as written)
    DateTime(String),
    /// a list of texts, in block (`- a`) or in flow (`[a, b]`) style
    List(Vec<String>),
    /// something this model does not edit (a map, a list of lists): the text of the key as written
    Other(String),
}

impl Value {
    /// The value as the text of a one line editor
    pub fn to_text(&self) -> String {
        match self {
            Value::Empty => String::new(),
            Value::Text(s) | Value::Date(s) | Value::DateTime(s) | Value::Other(s) => s.clone(),
            Value::Number(n) => format_number(*n),
            Value::Bool(b) => b.to_string(),
            Value::List(items) => items.join(", "),
        }
    }

    /// The value as a list: a text is split on commas (`tags: a, b`), an empty value is an empty list
    pub fn to_list(&self) -> Vec<String> {
        match self {
            Value::List(items) => items.clone(),
            Value::Empty => vec![],
            Value::Text(s) => s.split(',').map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect(),
            other => vec![other.to_text()],
        }
    }
}

fn format_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// How a list is written
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum ListStyle {
    #[default]
    Block,
    /// `[a, b]`
    Flow,
}

/// One key of the front matter
#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub key: String,
    pub value: Value,
    /// the first line of the key, counted from the first line after the opening `---`
    pub line: usize,
    /// one past the last line of the key (the list items, the lines of a long text)
    pub end: usize,
    /// the key is already above (the second one is ignored by Obsidian)
    pub duplicate: bool,
    pub style: ListStyle,
    /// byte length of the key as written, with its quotes and its colon
    key_len: usize,
    /// the indentation of the items of a block list
    indent: String,
}

/// What `read` found
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Frontmatter {
    /// the text starts with a front matter (an opening and a closing `---`)
    pub present: bool,
    pub entries: Vec<Entry>,
    /// the YAML does not parse: the message (with the line), or "not a mapping". The keys that could be read are
    /// listed anyway
    pub error: Option<String>,
}

impl Frontmatter {
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }

    pub fn is_valid(&self) -> bool {
        self.error.is_none()
    }
}

// ---- lines

fn content(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

fn eol_of(line: &str) -> &str {
    if line.ends_with("\r\n") {
        "\r\n"
    } else if line.ends_with('\n') {
        "\n"
    } else {
        ""
    }
}

fn split_lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// The index of the closing fence, if the text opens with a front matter
fn closing_fence(lines: &[&str]) -> Option<usize> {
    let first = lines.first()?;
    if content(first).trim_start_matches('\u{feff}').trim_end() != "---" {
        return None;
    }
    (1..lines.len()).find(|&i| matches!(content(lines[i]).trim_end(), "---" | "..."))
}

/// A text cut in two
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Split<'a> {
    /// the YAML between the two fences (with its line endings), None when the text has no front matter
    pub front: Option<&'a str>,
    /// what follows the closing fence (all the text when there is no front matter)
    pub body: &'a str,
}

/// Cuts a text into the front matter and the body. The front matter is the lines between a first line `---` and the
/// next line `---` (or `...`); a `---` in the body is not looked at. Without a closing fence there is no front matter.
pub fn split(text: &str) -> Split<'_> {
    let lines = split_lines(text);
    match closing_fence(&lines) {
        None => Split { front: None, body: text },
        Some(close) => {
            let start = lines[0].len();
            let end: usize = lines[..close].iter().map(|l| l.len()).sum();
            let body_start: usize = lines[..=close].iter().map(|l| l.len()).sum();
            Split { front: Some(&text[start..end]), body: &text[body_start..] }
        }
    }
}

// ---- reading

/// The key at the start of a line and the byte offset just after its colon
fn key_of(line: &str) -> Option<(String, usize)> {
    let c = line.chars().next()?;
    if matches!(c, ' ' | '\t' | '#') || (c == '-' && (line.len() == 1 || line[1..].starts_with([' ', '\t']))) {
        return None;
    }
    if c == '"' || c == '\'' {
        let bytes = line.as_bytes();
        let mut i = 1;
        let mut key = String::new();
        while i < bytes.len() {
            if c == '"' && bytes[i] == b'\\' && i + 1 < bytes.len() {
                key.push(match bytes[i + 1] {
                    b'n' => '\n',
                    b't' => '\t',
                    other => other as char,
                });
                i += 2;
                continue;
            }
            if bytes[i] == c as u8 {
                if c == '\'' && bytes.get(i + 1) == Some(&b'\'') {
                    key.push('\'');
                    i += 2;
                    continue;
                }
                break;
            }
            let ch = line[i..].chars().next()?;
            key.push(ch);
            i += ch.len_utf8();
        }
        if i >= bytes.len() {
            return None;
        }
        let rest = &line[i + 1..];
        let spaces = rest.len() - rest.trim_start_matches(' ').len();
        let after = &rest[spaces..];
        if !after.starts_with(':') || !(after.len() == 1 || after[1..].starts_with([' ', '\t'])) {
            return None;
        }
        return Some((key, i + 1 + spaces + 1));
    }
    let mut from = 0;
    while let Some(pos) = line[from..].find(':') {
        let at = from + pos;
        let next = &line[at + 1..];
        if next.is_empty() || next.starts_with([' ', '\t']) {
            let key = line[..at].trim_end();
            return if key.is_empty() { None } else { Some((key.to_owned(), at + 1)) };
        }
        from = at + 1;
    }
    None
}

/// `2024-01-31`
pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    // bytes, not slices of the text: a value with an accent (`Évaluation`) has no boundary at 4
    b.len() == 10 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[5..7].iter().all(u8::is_ascii_digit) && b[7] == b'-' && b[8..10].iter().all(u8::is_ascii_digit)
}

/// `2024-01-31T10:30`, with optional seconds, fraction and zone
pub fn is_datetime(s: &str) -> bool {
    let b = s.as_bytes();
    s.len() >= 16
        && s.is_char_boundary(10)
        && is_date(&s[..10])
        && matches!(b[10], b'T' | b' ')
        && b[11..13].iter().all(u8::is_ascii_digit)
        && b[13] == b':'
        && b[14..16].iter().all(u8::is_ascii_digit)
        && b[16..].iter().all(|c| c.is_ascii_digit() || matches!(c, b':' | b'.' | b'Z' | b'+' | b'-'))
}

fn scalar_text(y: &Yaml) -> Option<String> {
    Some(match y {
        Yaml::String(s) | Yaml::Real(s) => s.clone(),
        Yaml::Integer(i) => i.to_string(),
        Yaml::Boolean(b) => b.to_string(),
        Yaml::Null => String::new(),
        _ => return None,
    })
}

fn value_of(y: &Yaml, quoted: bool, raw: &str) -> Value {
    match y {
        Yaml::Null => Value::Empty,
        Yaml::Boolean(b) => Value::Bool(*b),
        Yaml::Integer(i) => Value::Number(*i as f64),
        Yaml::Real(s) => s.parse().map(Value::Number).unwrap_or_else(|_| Value::Text(s.clone())),
        Yaml::String(s) if !quoted && is_datetime(s) => Value::DateTime(s.clone()),
        Yaml::String(s) if !quoted && is_date(s) => Value::Date(s.clone()),
        Yaml::String(s) => Value::Text(s.clone()),
        Yaml::Array(items) => {
            let texts: Option<Vec<String>> = items.iter().map(scalar_text).collect();
            match texts {
                Some(t) => Value::List(t),
                None => Value::Other(raw.to_owned()),
            }
        }
        _ => Value::Other(raw.to_owned()),
    }
}

/// Reads the keys of the front matter of a text
pub fn read(text: &str) -> Frontmatter {
    let lines = split_lines(text);
    let Some(close) = closing_fence(&lines) else { return Frontmatter::default() };
    let front = &lines[1..close];
    let mut fm = Frontmatter { present: true, ..Default::default() };

    // the whole block: is it a YAML mapping?
    let whole: String = front.concat();
    if !whole.trim().is_empty() {
        match YamlLoader::load_from_str(&whole) {
            Err(e) => fm.error = Some(e.to_string()),
            Ok(docs) => {
                if !matches!(docs.first(), Some(Yaml::Hash(_)) | None) {
                    fm.error = Some("the properties are not a mapping".to_owned());
                }
            }
        }
    }

    let mut i = 0;
    while i < front.len() {
        let line = content(front[i]);
        let Some((key, colon_end)) = key_of(line) else {
            i += 1;
            continue;
        };
        // the key goes on while the lines are blank, indented or a `- item`; the blank lines at its end are not its own
        let mut last = i;
        let mut j = i + 1;
        while j < front.len() {
            let l = content(front[j]);
            if l.trim().is_empty() {
                j += 1;
            } else if l.starts_with([' ', '\t']) || l == "-" || l.starts_with("- ") {
                last = j;
                j += 1;
            } else {
                break;
            }
        }
        let end = last + 1;
        let block: String = front[i..end].concat();
        let after = line[colon_end..].trim_start();
        let quoted = after.starts_with(['"', '\'']);
        let style = if after.starts_with('[') { ListStyle::Flow } else { ListStyle::Block };
        let indent = front[i + 1..end].iter().map(|l| content(l)).find(|l| !l.trim().is_empty()).map(|l| l[..l.len() - l.trim_start().len()].to_owned()).unwrap_or_else(|| "  ".to_owned());
        let value = match YamlLoader::load_from_str(&block) {
            Ok(docs) => match docs.first() {
                Some(Yaml::Hash(h)) => h.iter().next().map(|(_, v)| value_of(v, quoted, block.trim_end())).unwrap_or_default(),
                _ => Value::Text(after.to_owned()),
            },
            // a key that does not parse: its text, to see it and to be able to replace it
            Err(_) => Value::Text(after.to_owned()),
        };
        let duplicate = fm.entries.iter().any(|e| e.key == key);
        fm.entries.push(Entry { key, value, line: i, end, duplicate, style, key_len: colon_end, indent });
        i = end;
    }
    fm
}

// ---- writing

/// An edit of one key
#[derive(Clone, PartialEq, Debug)]
pub enum Edit {
    /// the value of a key, which is added at the end of the properties when it is not there
    Set { key: String, value: Value },
    /// the key and its lines, wherever they are (all of them when it is written twice)
    Remove { key: String },
    /// the name of a key (its value stays as written); fails when the new name is already used
    Rename { from: String, to: String },
}

/// Why an edit was refused
#[derive(Clone, PartialEq, Debug)]
pub enum EditError {
    MissingKey(String),
    KeyExists(String),
    /// `Value::Other` is shown, not written
    Unsupported,
    EmptyKey,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::MissingKey(k) => write!(f, "no property named {k:?}"),
            EditError::KeyExists(k) => write!(f, "the property {k:?} already exists"),
            EditError::Unsupported => write!(f, "this value cannot be written"),
            EditError::EmptyKey => write!(f, "a property needs a name"),
        }
    }
}

impl std::error::Error for EditError {}

fn needs_quotes(s: &str, flow: bool) -> bool {
    if s.is_empty() || s != s.trim() || s.chars().any(|c| c.is_control()) {
        return true;
    }
    let first = s.chars().next().unwrap_or(' ');
    if "-?:,[]{}#&*!|>'\"%@`".contains(first) {
        return true;
    }
    if s.contains(": ") || s.contains(" #") || s.ends_with(':') || (flow && s.contains([',', '[', ']', '{', '}'])) {
        return true;
    }
    let lower = s.to_lowercase();
    if matches!(lower.as_str(), "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "~") {
        return true;
    }
    s.parse::<f64>().is_ok() || is_date(s) || is_datetime(s) || s.starts_with("0x") || s.starts_with("0o")
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A text as it is written in YAML: plain when it reads back as the same text, else quoted
pub fn scalar(s: &str, flow: bool) -> String {
    if needs_quotes(s, flow) {
        quote(s)
    } else {
        s.to_owned()
    }
}

/// The lines of a key (each ends with `eol`). `head` is the key with its colon.
fn render(head: &str, value: &Value, style: ListStyle, indent: &str, eol: &str) -> Result<String, EditError> {
    Ok(match value {
        Value::Empty => format!("{head}{eol}"),
        Value::Text(s) => format!("{head} {}{eol}", scalar(s, false)),
        Value::Number(n) => format!("{head} {}{eol}", format_number(*n)),
        Value::Bool(b) => format!("{head} {b}{eol}"),
        Value::Date(s) | Value::DateTime(s) => format!("{head} {s}{eol}"),
        Value::List(items) if items.is_empty() => format!("{head}{eol}"),
        Value::List(items) if style == ListStyle::Flow => {
            let items: Vec<String> = items.iter().map(|i| scalar(i, true)).collect();
            format!("{head} [{}]{eol}", items.join(", "))
        }
        Value::List(items) => {
            let mut out = format!("{head}{eol}");
            for item in items {
                out.push_str(&format!("{indent}- {}{eol}", scalar(item, false)));
            }
            out
        }
        Value::Other(_) => return Err(EditError::Unsupported),
    })
}

/// The name of a key as it is written
fn key_text(key: &str) -> String {
    let plain = !key.is_empty() && key == key.trim() && !key.chars().any(|c| c.is_control()) && !key.contains(": ") && !key.ends_with(':') && !key.contains(" #") && !"-?:,[]{}#&*!|>'\"%@`".contains(key.chars().next().unwrap_or(' '));
    if plain {
        key.to_owned()
    } else {
        quote(key)
    }
}

/// Applies edits to a text, one after the other, and returns the new text. Only the lines of the keys that change
/// are written again. Without a front matter, a `Set` makes one at the top of the text.
pub fn apply(text: &str, edits: &[Edit]) -> Result<String, EditError> {
    let mut text = text.to_owned();
    for edit in edits {
        text = apply_one(&text, edit)?;
    }
    Ok(text)
}

fn apply_one(text: &str, edit: &Edit) -> Result<String, EditError> {
    let lines = split_lines(text);
    let close = closing_fence(&lines);
    let fm = read(text);
    // the line ending of the properties: the one of the opening fence, LF when the text is one line
    let eol = lines.first().map(|l| eol_of(l)).filter(|e| !e.is_empty()).unwrap_or("\n");
    let join = |parts: &[&str]| parts.concat();
    match edit {
        Edit::Set { key, value } => {
            if key.trim().is_empty() {
                return Err(EditError::EmptyKey);
            }
            if let Some(e) = fm.get(key) {
                if e.value == *value {
                    return Ok(text.to_owned());
                }
                let first = lines[1 + e.line];
                let head = content(first)[..e.key_len].to_owned();
                let style = if matches!(value, Value::List(_)) && e.style == ListStyle::Flow && matches!(e.value, Value::List(_)) { ListStyle::Flow } else { ListStyle::Block };
                let new = render(&head, value, style, &e.indent, eol)?;
                let (a, b) = (1 + e.line, 1 + e.end);
                return Ok(format!("{}{}{}", join(&lines[..a]), new, join(&lines[b..])));
            }
            let new = render(&format!("{}:", key_text(key)), value, ListStyle::Block, "  ", eol)?;
            match close {
                Some(close) => Ok(format!("{}{}{}", join(&lines[..close]), new, join(&lines[close..]))),
                None => {
                    let bom = if text.starts_with('\u{feff}') { "\u{feff}" } else { "" };
                    Ok(format!("{bom}---{eol}{new}---{eol}{}", &text[bom.len()..]))
                }
            }
        }
        Edit::Remove { key } => {
            let mut ranges: Vec<(usize, usize)> = fm.entries.iter().filter(|e| e.key == *key).map(|e| (1 + e.line, 1 + e.end)).collect();
            if ranges.is_empty() {
                return Ok(text.to_owned());
            }
            ranges.sort();
            let mut out = String::new();
            let mut i = 0;
            for (a, b) in ranges {
                out.push_str(&join(&lines[i..a]));
                i = b;
            }
            out.push_str(&join(&lines[i..]));
            Ok(out)
        }
        Edit::Rename { from, to } => {
            if to.trim().is_empty() {
                return Err(EditError::EmptyKey);
            }
            let e = fm.get(from).ok_or_else(|| EditError::MissingKey(from.clone()))?;
            if from == to {
                return Ok(text.to_owned());
            }
            if fm.get(to).is_some() {
                return Err(EditError::KeyExists(to.clone()));
            }
            let at = 1 + e.line;
            let renamed = format!("{}:{}", key_text(to), &lines[at][e.key_len..]);
            Ok(format!("{}{}{}", join(&lines[..at]), renamed, join(&lines[at + 1..])))
        }
    }
}

// ---- types

/// The type of a property, as the "Properties" of Obsidian name them
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PropType {
    Text,
    /// a list of texts
    MultiText,
    Number,
    Checkbox,
    Date,
    DateTime,
    Tags,
    Aliases,
}

impl PropType {
    pub const ALL: [PropType; 8] = [PropType::Text, PropType::MultiText, PropType::Number, PropType::Checkbox, PropType::Date, PropType::DateTime, PropType::Tags, PropType::Aliases];

    /// The name in `types.json`
    pub fn name(self) -> &'static str {
        match self {
            PropType::Text => "text",
            PropType::MultiText => "multitext",
            PropType::Number => "number",
            PropType::Checkbox => "checkbox",
            PropType::Date => "date",
            PropType::DateTime => "datetime",
            PropType::Tags => "tags",
            PropType::Aliases => "aliases",
        }
    }

    pub fn parse(name: &str) -> Option<PropType> {
        PropType::ALL.into_iter().find(|t| t.name() == name)
    }

    /// a list of texts
    pub fn is_list(self) -> bool {
        matches!(self, PropType::MultiText | PropType::Tags | PropType::Aliases)
    }
}

/// The types of a `types.json` (`{"types": {"status": "text", ...}}`); a name or a file that is wrong gives none
pub fn parse_types(json: &str) -> HashMap<String, PropType> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return HashMap::new() };
    let Some(map) = v.get("types").and_then(|t| t.as_object()) else { return HashMap::new() };
    map.iter().filter_map(|(k, t)| Some((k.clone(), PropType::parse(t.as_str()?)?))).collect()
}

/// The types of a vault: `<vault>/.obsidian/types.json`, none when it is missing
pub fn read_types(vault: &Path) -> HashMap<String, PropType> {
    std::fs::read_to_string(vault.join(".obsidian").join("types.json")).map(|s| parse_types(&s)).unwrap_or_default()
}

/// The vault of a note: the nearest folder above it that has a `.obsidian` folder
pub fn find_vault(note: &Path) -> Option<PathBuf> {
    note.ancestors().skip(1).find(|d| d.join(".obsidian").is_dir()).map(|d| d.to_path_buf())
}

/// The type of a key: the one of `types.json`; else `tags`, `aliases` and `cssclasses` have theirs; else the type of the
/// value (a list, a number, a boolean, a date, a datetime, a text)
pub fn type_of(types: &HashMap<String, PropType>, key: &str, value: &Value) -> PropType {
    if let Some(t) = types.get(key) {
        return *t;
    }
    match key {
        "tags" => return PropType::Tags,
        "aliases" => return PropType::Aliases,
        "cssclasses" => return PropType::MultiText,
        _ => {}
    }
    match value {
        Value::List(_) => PropType::MultiText,
        Value::Number(_) => PropType::Number,
        Value::Bool(_) => PropType::Checkbox,
        Value::Date(_) => PropType::Date,
        Value::DateTime(_) => PropType::DateTime,
        _ => PropType::Text,
    }
}

/// A JSON object read with its keys in the order of the file (serde_json sorts them without `preserve_order`, which would
/// change the order of every JSON of the workspace)
struct Ordered(Vec<(String, serde_json::Value)>);

impl<'de> serde::Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(f, "an object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut m: A) -> Result<Ordered, A::Error> {
                let mut out = Vec::new();
                while let Some(entry) = m.next_entry::<String, serde_json::Value>()? {
                    out.push(entry);
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_map(V)
    }
}

/// The text of a `types.json` with the type of a key set (or removed with None). The order of the types is kept (a
/// new one goes last) and so are the other entries of the file (written after `types`, in alphabetical order); two
/// spaces of indentation.
pub fn types_set(json: &str, key: &str, ty: Option<PropType>) -> String {
    #[derive(serde::Deserialize)]
    struct Root {
        types: Ordered,
    }
    let mut types: Vec<(String, serde_json::Value)> = serde_json::from_str::<Root>(json).map(|r| r.types.0).unwrap_or_default();
    let mut others: serde_json::Map<String, serde_json::Value> = match serde_json::from_str::<serde_json::Value>(json) {
        Ok(serde_json::Value::Object(m)) => m,
        _ => Default::default(),
    };
    others.remove("types");
    let new = ty.map(|t| serde_json::Value::String(t.name().to_owned()));
    match (types.iter().position(|(k, _)| k == key), new) {
        (Some(i), Some(v)) => types[i].1 = v,
        (Some(i), None) => {
            types.remove(i);
        }
        (None, Some(v)) => types.push((key.to_owned(), v)),
        (None, None) => {}
    }
    let quote = |s: &str| serde_json::to_string(s).unwrap_or_default();
    let mut out = String::from("{\n  \"types\": {");
    for (n, (k, v)) in types.iter().enumerate() {
        out.push_str(if n == 0 { "\n" } else { ",\n" });
        out.push_str(&format!("    {}: {}", quote(k), serde_json::to_string(v).unwrap_or_default()));
    }
    out.push_str(if types.is_empty() { "}" } else { "\n  }" });
    for (k, v) in &others {
        let pretty = serde_json::to_string_pretty(v).unwrap_or_default().replace('\n', "\n  ");
        out.push_str(&format!(",\n  {}: {}", quote(k), pretty));
    }
    out.push_str("\n}");
    out
}

/// A value in the shape of another type (what Obsidian does when the type of a property changes): a list becomes its
/// items joined, a text a list of one item, a text that is not a number an empty value...
pub fn convert(value: &Value, ty: PropType) -> Value {
    if matches!(value, Value::Empty | Value::Other(_)) {
        return value.clone();
    }
    match ty {
        PropType::Text => Value::Text(value.to_text()),
        t if t.is_list() => Value::List(value.to_list()),
        PropType::Number => match value {
            Value::Number(_) => value.clone(),
            Value::Bool(b) => Value::Number(*b as u8 as f64),
            _ => value.to_text().trim().parse().map(Value::Number).unwrap_or(Value::Empty),
        },
        PropType::Checkbox => match value {
            Value::Bool(_) => value.clone(),
            Value::Number(n) => Value::Bool(*n != 0.0),
            _ => Value::Bool(matches!(value.to_text().trim().to_lowercase().as_str(), "true" | "yes" | "on" | "1" | "oui")),
        },
        PropType::Date => match value {
            Value::Date(_) => value.clone(),
            Value::DateTime(s) => Value::Date(s[..10].to_owned()),
            _ => {
                let t = value.to_text();
                if is_date(t.trim()) { Value::Date(t.trim().to_owned()) } else { Value::Empty }
            }
        },
        PropType::DateTime => match value {
            Value::DateTime(_) => value.clone(),
            Value::Date(s) => Value::DateTime(format!("{s}T00:00")),
            _ => {
                let t = value.to_text();
                if is_datetime(t.trim()) { Value::DateTime(t.trim().to_owned()) } else { Value::Empty }
            }
        },
        _ => value.clone(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_value_with_accents_is_no_date_and_does_not_panic() {
        for t in ["Évaluation", "Évaluation 1", "2024-01-3é", "2024-01-31T1é:30:00", "é"] {
            assert!(!is_date(t) && !is_datetime(t), "{t}");
        }
        assert!(is_date("2024-01-31") && is_datetime("2024-01-31T10:30:00Z"));
    }

    use super::*;

    const NOTE: &str = "---\ntags:\n  - encours\ncssclasses:\naliases:\nrelu: true\n# a comment\ntest:\n  - un\n  - deux\n\ntitle: \"Hello: world\"\nsize: 12\nwhen: 2024-01-31\nflow: [a, b c, \"d, e\"]\n---\nBody with --- inside\n---\nand more\n";

    fn set(text: &str, key: &str, value: Value) -> String {
        apply(text, &[Edit::Set { key: key.into(), value }]).unwrap()
    }

    #[test]
    fn split_stops_at_the_first_closing_fence_and_keeps_the_body_with_its_dashes() {
        let s = split(NOTE);
        assert!(s.front.unwrap().starts_with("tags:\n"));
        assert!(s.front.unwrap().ends_with("[a, b c, \"d, e\"]\n"));
        assert_eq!(s.body, "Body with --- inside\n---\nand more\n");
    }

    #[test]
    fn no_front_matter_means_the_whole_text_is_the_body() {
        for t in ["", "Hello\n---\nx: 1\n---\n", "---\nunclosed: 1\nbody\n", " ---\na: 1\n---\n"] {
            assert_eq!(split(t), Split { front: None, body: t });
            assert!(!read(t).present);
        }
    }

    #[test]
    fn reads_every_kind_of_value() {
        let fm = read(NOTE);
        assert!(fm.present && fm.is_valid(), "{:?}", fm.error);
        let v = |k: &str| fm.get(k).unwrap().value.clone();
        assert_eq!(v("tags"), Value::List(vec!["encours".into()]));
        assert_eq!(v("cssclasses"), Value::Empty);
        assert_eq!(v("aliases"), Value::Empty);
        assert_eq!(v("relu"), Value::Bool(true));
        assert_eq!(v("test"), Value::List(vec!["un".into(), "deux".into()]));
        assert_eq!(v("title"), Value::Text("Hello: world".into()));
        assert_eq!(v("size"), Value::Number(12.0));
        assert_eq!(v("when"), Value::Date("2024-01-31".into()));
        assert_eq!(v("flow"), Value::List(vec!["a".into(), "b c".into(), "d, e".into()]));
        assert_eq!(fm.get("flow").unwrap().style, ListStyle::Flow);
        // the blank line after the list is not part of the key
        let t = fm.get("test").unwrap();
        assert_eq!((t.line, t.end), (6, 9));
    }

    #[test]
    fn a_quoted_date_is_a_text_and_a_datetime_is_read() {
        let fm = read("---\na: \"2024-01-31\"\nb: 2024-01-31T10:30\nc: 2024-01-31T10:30:15Z\n---\n");
        assert_eq!(fm.get("a").unwrap().value, Value::Text("2024-01-31".into()));
        assert_eq!(fm.get("b").unwrap().value, Value::DateTime("2024-01-31T10:30".into()));
        assert_eq!(fm.get("c").unwrap().value, Value::DateTime("2024-01-31T10:30:15Z".into()));
    }

    #[test]
    fn invalid_yaml_is_reported_and_the_good_keys_are_still_listed() {
        let t = "---\nok: 1\nbad: [a, b\nnext: 2\n---\nbody\n";
        let fm = read(t);
        assert!(fm.present);
        assert!(fm.error.is_some());
        assert_eq!(fm.get("ok").unwrap().value, Value::Number(1.0));
        assert!(fm.get("next").is_some());
        // and it can be edited by lines all the same
        assert_eq!(set(t, "ok", Value::Number(2.0)), "---\nok: 2\nbad: [a, b\nnext: 2\n---\nbody\n");
    }

    #[test]
    fn a_text_that_is_not_a_mapping_is_an_error() {
        let fm = read("---\n- a\n- b\n---\n");
        assert!(fm.present && fm.entries.is_empty() && fm.error.is_some());
    }

    #[test]
    fn duplicate_keys_are_flagged_and_the_first_is_edited() {
        let t = "---\na: 1\nb: 2\na: 3\n---\n";
        let fm = read(t);
        assert!(!fm.entries[0].duplicate && fm.entries[2].duplicate);
        assert_eq!(set(t, "a", Value::Number(9.0)), "---\na: 9\nb: 2\na: 3\n---\n");
        assert_eq!(apply(t, &[Edit::Remove { key: "a".into() }]).unwrap(), "---\nb: 2\n---\n");
    }

    #[test]
    fn setting_the_same_value_gives_back_the_same_text() {
        for (k, v) in [("size", Value::Number(12.0)), ("relu", Value::Bool(true)), ("flow", Value::List(vec!["a".into(), "b c".into(), "d, e".into()])), ("cssclasses", Value::Empty)] {
            assert_eq!(set(NOTE, k, v), NOTE);
        }
    }

    #[test]
    fn changing_a_key_rewrites_only_its_lines() {
        let out = set(NOTE, "test", Value::List(vec!["un".into(), "trois".into(), "quatre".into()]));
        assert_eq!(out, NOTE.replace("  - un\n  - deux\n", "  - un\n  - trois\n  - quatre\n"));
        let out = set(NOTE, "size", Value::Number(3.5));
        assert_eq!(out, NOTE.replace("size: 12", "size: 3.5"));
        // a flow list stays a flow list; an empty key gets its value
        assert_eq!(set(NOTE, "flow", Value::List(vec!["x".into()])), NOTE.replace("flow: [a, b c, \"d, e\"]", "flow: [x]"));
        assert_eq!(set(NOTE, "cssclasses", Value::List(vec!["wide".into()])), NOTE.replace("cssclasses:\n", "cssclasses:\n  - wide\n"));
        // a list that becomes a text takes one line
        assert_eq!(set(NOTE, "test", Value::Text("x".into())), NOTE.replace("test:\n  - un\n  - deux\n", "test: x\n"));
    }

    #[test]
    fn texts_that_would_read_back_differently_are_quoted() {
        let out = set("---\n---\n", "a", Value::Text("true".into()));
        assert_eq!(out, "---\na: \"true\"\n---\n");
        for text in ["12", "2024-01-31", "a: b", "# x", "[[Note]]", " pad", "line\nbreak", "it's \"q\"", "", "- x", "null", "@at"] {
            let out = set("---\n---\n", "k", Value::Text(text.into()));
            assert_eq!(read(&out).get("k").unwrap().value, Value::Text(text.into()), "{text:?} written as {out:?}");
        }
        for item in ["a, b", "[[x]]", "x: y", "plain"] {
            for style in ["block", "flow"] {
                let base = if style == "flow" { "---\nk: [z]\n---\n" } else { "---\nk:\n  - z\n---\n" };
                let out = set(base, "k", Value::List(vec![item.into(), "z".into()]));
                assert_eq!(read(&out).get("k").unwrap().value, Value::List(vec![item.into(), "z".into()]), "{item:?} {style}: {out:?}");
            }
        }
    }

    #[test]
    fn a_new_key_goes_at_the_end_of_the_properties() {
        let out = set(NOTE, "status", Value::Text("open".into()));
        assert_eq!(out, NOTE.replace("flow: [a, b c, \"d, e\"]\n---\n", "flow: [a, b c, \"d, e\"]\nstatus: open\n---\n"));
        assert_eq!(set("---\n---\nbody", "a", Value::Bool(false)), "---\na: false\n---\nbody");
        let out = set("---\nx: 1\n\n---\nbody", "a", Value::List(vec!["u".into()]));
        assert_eq!(out, "---\nx: 1\n\na:\n  - u\n---\nbody");
    }

    #[test]
    fn a_note_without_properties_gets_them_on_top() {
        assert_eq!(set("Hello\n", "tags", Value::List(vec!["a".into()])), "---\ntags:\n  - a\n---\nHello\n");
        assert_eq!(set("", "a", Value::Number(1.0)), "---\na: 1\n---\n");
        assert_eq!(set("\u{feff}Hi\r\n", "a", Value::Number(1.0)), "\u{feff}---\r\na: 1\r\n---\r\nHi\r\n");
    }

    #[test]
    fn remove_takes_the_lines_of_the_key_only() {
        let out = apply(NOTE, &[Edit::Remove { key: "test".into() }]).unwrap();
        assert_eq!(out, NOTE.replace("test:\n  - un\n  - deux\n", ""));
        assert_eq!(apply(NOTE, &[Edit::Remove { key: "nope".into() }]).unwrap(), NOTE);
        let out = apply("---\na: 1\n---\n", &[Edit::Remove { key: "a".into() }]).unwrap();
        assert_eq!(out, "---\n---\n");
    }

    #[test]
    fn rename_changes_the_name_and_nothing_else() {
        let out = apply(NOTE, &[Edit::Rename { from: "test".into(), to: "essai".into() }]).unwrap();
        assert_eq!(out, NOTE.replace("test:\n", "essai:\n"));
        let out = apply("---\n\"a b\": 1 # keep\n---\n", &[Edit::Rename { from: "a b".into(), to: "c: d".into() }]).unwrap();
        assert_eq!(out, "---\n\"c: d\": 1 # keep\n---\n");
        assert_eq!(apply(NOTE, &[Edit::Rename { from: "test".into(), to: "size".into() }]), Err(EditError::KeyExists("size".into())));
        assert_eq!(apply(NOTE, &[Edit::Rename { from: "zz".into(), to: "y".into() }]), Err(EditError::MissingKey("zz".into())));
    }

    #[test]
    fn comments_and_the_order_of_the_other_keys_stay() {
        let t = "---\n# top\na: 1 # trailing\n\n# before b\nb:\n  - x # item\nc: 3\n---\n";
        let out = set(t, "b", Value::List(vec!["y".into()]));
        assert_eq!(out, "---\n# top\na: 1 # trailing\n\n# before b\nb:\n  - y\nc: 3\n---\n");
        let out = set(t, "c", Value::Number(4.0));
        assert_eq!(out, t.replace("c: 3", "c: 4"));
    }

    #[test]
    fn crlf_is_kept_on_every_line_that_is_written() {
        let t = "---\r\ntags:\r\n  - a\r\nx: 1\r\n---\r\nBody\r\n";
        let out = set(t, "tags", Value::List(vec!["a".into(), "b".into()]));
        assert_eq!(out, "---\r\ntags:\r\n  - a\r\n  - b\r\nx: 1\r\n---\r\nBody\r\n");
        let out = set(t, "new", Value::Bool(true));
        assert_eq!(out, "---\r\ntags:\r\n  - a\r\nx: 1\r\nnew: true\r\n---\r\nBody\r\n");
        let out = apply(t, &[Edit::Remove { key: "x".into() }, Edit::Rename { from: "tags".into(), to: "t".into() }]).unwrap();
        assert_eq!(out, "---\r\nt:\r\n  - a\r\n---\r\nBody\r\n");
        let fm = read(t);
        assert_eq!(fm.get("x").unwrap().value, Value::Number(1.0));
        assert_eq!(split(t).body, "Body\r\n");
    }

    #[test]
    fn list_items_at_the_same_column_as_the_key_are_read_and_the_indent_is_kept() {
        let t = "---\ntags:\n- a\n- b\nz: 1\n---\n";
        let fm = read(t);
        assert_eq!(fm.get("tags").unwrap().value, Value::List(vec!["a".into(), "b".into()]));
        assert_eq!(set(t, "tags", Value::List(vec!["a".into(), "c".into()])), "---\ntags:\n- a\n- c\nz: 1\n---\n");
        let t4 = "---\ntags:\n    - a\n---\n";
        assert_eq!(set(t4, "tags", Value::List(vec!["b".into()])), "---\ntags:\n    - b\n---\n");
    }

    #[test]
    fn a_long_text_and_a_map_are_kept_as_one_key() {
        let t = "---\nnote: |\n  line one\n\n  line two\nmap:\n  a: 1\nz: 1\n---\n";
        let fm = read(t);
        assert_eq!(fm.get("note").unwrap().value, Value::Text("line one\n\nline two\n".into()));
        assert!(matches!(fm.get("map").unwrap().value, Value::Other(_)));
        assert_eq!(fm.get("z").unwrap().line, 6);
        assert_eq!(set(t, "z", Value::Number(2.0)), t.replace("z: 1", "z: 2"));
        assert_eq!(apply(t, &[Edit::Set { key: "map".into(), value: Value::Other("x".into()) }]), Err(EditError::Unsupported));
    }

    #[test]
    fn the_types_of_the_vault_with_the_fallback_on_the_value() {
        let types = parse_types(r#"{"types": {"aliases": "aliases", "cssclasses": "multitext", "done": "checkbox", "weird": "nope"}}"#);
        assert_eq!(types.len(), 3);
        assert_eq!(type_of(&types, "done", &Value::Empty), PropType::Checkbox);
        assert_eq!(type_of(&types, "tags", &Value::Empty), PropType::Tags);
        assert_eq!(type_of(&types, "n", &Value::Number(1.0)), PropType::Number);
        assert_eq!(type_of(&types, "l", &Value::List(vec![])), PropType::MultiText);
        assert_eq!(type_of(&types, "d", &Value::DateTime("2024-01-01T10:00".into())), PropType::DateTime);
        assert_eq!(type_of(&types, "t", &Value::Text("x".into())), PropType::Text);
        assert!(parse_types("not json").is_empty());
    }

    #[test]
    fn types_json_is_updated_keeping_the_other_entries() {
        let json = r#"{"types": {"a": "text"}, "other": 1}"#;
        let out = types_set(json, "b", Some(PropType::Date));
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["types"]["a"], "text");
        assert_eq!(v["types"]["b"], "date");
        assert_eq!(v["other"], 1);
        assert_eq!(parse_types(&types_set(&out, "a", None)).len(), 1);
        // the order of the types is kept, a new one goes last
        let ordered = r#"{"types": {"zeta": "text", "alpha": "date", "mid": "number"}}"#;
        let out = types_set(ordered, "alpha", Some(PropType::Tags));
        let keys: Vec<usize> = ["zeta", "alpha", "mid"].iter().map(|k| out.find(k).unwrap()).collect();
        assert!(keys[0] < keys[1] && keys[1] < keys[2], "{out}");
        let out = types_set(&out, "beta", Some(PropType::Text));
        assert!(out.find("mid").unwrap() < out.find("beta").unwrap());
        assert_eq!(parse_types(&types_set("", "x", Some(PropType::Number)))["x"], PropType::Number);
    }

    #[test]
    fn a_value_changes_shape_with_its_type() {
        assert_eq!(convert(&Value::List(vec!["a".into(), "b".into()]), PropType::Text), Value::Text("a, b".into()));
        assert_eq!(convert(&Value::Text("a, b".into()), PropType::Tags), Value::List(vec!["a".into(), "b".into()]));
        assert_eq!(convert(&Value::Text("12".into()), PropType::Number), Value::Number(12.0));
        assert_eq!(convert(&Value::Text("x".into()), PropType::Number), Value::Empty);
        assert_eq!(convert(&Value::Text("yes".into()), PropType::Checkbox), Value::Bool(true));
        assert_eq!(convert(&Value::DateTime("2024-01-31T10:00".into()), PropType::Date), Value::Date("2024-01-31".into()));
        assert_eq!(convert(&Value::Date("2024-01-31".into()), PropType::DateTime), Value::DateTime("2024-01-31T00:00".into()));
    }

    #[test]
    fn the_test_vault_reads_and_a_no_op_keeps_every_note_identical() {
        let vault = Path::new("/Users/ubiqus/Documents/Obsidian Vault");
        if !vault.is_dir() {
            return;
        }
        let types = read_types(vault);
        assert_eq!(types.get("tags"), Some(&PropType::Tags));
        for note in ["Bienvenue.md", "créez un lien.md", "Ranger/Test de sous document.md"] {
            let path = vault.join(note);
            assert_eq!(find_vault(&path).as_deref(), Some(vault));
            let text = std::fs::read_to_string(&path).unwrap();
            let fm = read(&text);
            assert!(fm.present && fm.is_valid(), "{note}: {:?}", fm.error);
            let edits: Vec<Edit> = fm.entries.iter().map(|e| Edit::Set { key: e.key.clone(), value: e.value.clone() }).collect();
            assert_eq!(apply(&text, &edits).unwrap(), text, "{note}");
        }
    }
}
