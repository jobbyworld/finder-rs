//! Editing a `.base` file as text. [`apply`] turns a list of [`BaseEdit`] into the new text of the file by touching
//! **only the lines concerned**: the block of the key that changes is written again, every other line (the other keys,
//! the comments, the quoting, the formulas of the TaskNotes bases that are a thousand characters long, the options of
//! the plugin views that this model does not know) stays byte for byte, and so do the line endings. The result is
//! read again with [`Base::parse`]; a text that would not parse is refused.
//!
//! The same edits can be applied to the model ([`Base::apply_edit`]), which is what the view does at once so that its
//! toolbar shows the change before the app has written the file. [`validate`] reads a text and lists what is wrong
//! with its line and column (for a Source mode).
//!
//! The core writes no file: the apps get the edits from `base_view`, call [`apply`] on the text they have just
//! read, and write the result with their guarded write.

use crate::base::{Base, Filter, SortKey, View};
use crate::base_expr;
use crate::frontmatter::scalar;

/// A change of the configuration of a base. `view` is the index in the list of views.
#[derive(Clone, PartialEq, Debug)]
pub enum BaseEdit {
    /// the columns of a view, in order (an empty list forgets `order`: only the name is shown)
    SetOrder { view: usize, order: Vec<String> },
    SetSort { view: usize, sort: Vec<SortKey> },
    SetGroup { view: usize, group: Option<SortKey> },
    /// the filters of a view (None removes them)
    SetViewFilters { view: usize, filters: Option<Filter> },
    /// the filters of the whole base
    SetFilters { filters: Option<Filter> },
    SetLimit { view: usize, limit: Option<usize> },
    RenameView { view: usize, name: String },
    /// a new table (or cards, list) view at the end, showing the name of the notes
    AddView { kind: String, name: String },
    /// a copy right after the view, with a new name
    DuplicateView { view: usize, name: String },
    DeleteView { view: usize },
    /// the view goes to the place `to` (its index once moved)
    MoveView { view: usize, to: usize },
    /// `table`, `cards`, `list` (or the type of a plugin)
    SetViewType { view: usize, kind: String },
    /// the title of a column (`properties.<id>.displayName`); None forgets it
    SetDisplayName { id: String, name: Option<String> },
    /// adds or changes a formula; None deletes it
    SetFormula { name: String, expr: Option<String> },
    /// renames a formula and the places that name it (`formula.x` in the views and in the other formulas)
    RenameFormula { from: String, to: String },
}

/// Why an edit was refused
#[derive(Clone, PartialEq, Debug)]
pub enum EditError {
    NoView(usize),
    /// a layout of the file that this editor does not write into (a `views: [ ... ]` in flow style)
    Unsupported(String),
    InvalidName(String),
    Exists(String),
    Missing(String),
    /// the edited text does not read back as a base
    Invalid(String),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::NoView(i) => write!(f, "no view number {i}"),
            EditError::Unsupported(w) => write!(f, "cannot edit this layout of the file: {w}"),
            EditError::InvalidName(n) => write!(f, "{n:?} is not a valid name (letters, digits and _)"),
            EditError::Exists(n) => write!(f, "{n:?} already exists"),
            EditError::Missing(n) => write!(f, "{n:?} does not exist"),
            EditError::Invalid(m) => write!(f, "the edit gives a base that does not read back: {m}"),
        }
    }
}

impl std::error::Error for EditError {}

/// A formula name: letters, digits and `_`, not starting with a digit
pub fn valid_formula_name(name: &str) -> bool {
    let mut c = name.chars();
    c.next().is_some_and(|f| f.is_alphabetic() || f == '_') && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

// ---- the model

impl Base {
    /// Applies an edit to the model, as [`apply`] does to the text
    pub fn apply_edit(&mut self, edit: &BaseEdit) -> Result<(), EditError> {
        let check = |b: &Base, v: usize| if v < b.views.len() { Ok(()) } else { Err(EditError::NoView(v)) };
        match edit {
            BaseEdit::SetOrder { view, order } => {
                check(self, *view)?;
                self.views[*view].order = order.clone();
            }
            BaseEdit::SetSort { view, sort } => {
                check(self, *view)?;
                self.views[*view].sort = sort.clone();
            }
            BaseEdit::SetGroup { view, group } => {
                check(self, *view)?;
                self.views[*view].group_by = group.clone();
            }
            BaseEdit::SetViewFilters { view, filters } => {
                check(self, *view)?;
                self.views[*view].filters = filters.clone();
            }
            BaseEdit::SetFilters { filters } => self.filters = filters.clone(),
            BaseEdit::SetLimit { view, limit } => {
                check(self, *view)?;
                self.views[*view].limit = *limit;
            }
            BaseEdit::RenameView { view, name } => {
                check(self, *view)?;
                self.views[*view].name = name.clone();
            }
            BaseEdit::AddView { kind, name } => self.views.push(View { kind: kind.clone(), name: name.clone(), filters: None, order: vec!["file.name".into()], sort: vec![], group_by: None, limit: None, summaries: vec![], column_size: vec![] }),
            BaseEdit::DuplicateView { view, name } => {
                check(self, *view)?;
                let mut v = self.views[*view].clone();
                v.name = name.clone();
                self.views.insert(*view + 1, v);
            }
            BaseEdit::MoveView { view, to } => {
                check(self, *view)?;
                check(self, *to)?;
                let moved = self.views.remove(*view);
                self.views.insert(*to, moved);
            }
            BaseEdit::DeleteView { view } => {
                check(self, *view)?;
                self.views.remove(*view);
                if self.views.is_empty() {
                    // a base without views has one table
                    self.views.push(View { kind: "table".into(), name: "Table".into(), filters: None, order: vec![], sort: vec![], group_by: None, limit: None, summaries: vec![], column_size: vec![] });
                }
            }
            BaseEdit::SetViewType { view, kind } => {
                check(self, *view)?;
                self.views[*view].kind = kind.clone();
            }
            BaseEdit::SetDisplayName { id, name } => {
                self.display_names.retain(|(k, _)| k != id);
                if let Some(n) = name {
                    self.display_names.push((id.clone(), n.clone()));
                }
            }
            BaseEdit::SetFormula { name, expr } => {
                if !valid_formula_name(name) {
                    return Err(EditError::InvalidName(name.clone()));
                }
                match (self.formulas.iter().position(|(k, _)| k == name), expr) {
                    (Some(i), Some(e)) => self.formulas[i].1 = e.clone(),
                    (None, Some(e)) => self.formulas.push((name.clone(), e.clone())),
                    (Some(i), None) => {
                        self.formulas.remove(i);
                    }
                    (None, None) => {}
                }
            }
            BaseEdit::RenameFormula { from, to } => {
                if !valid_formula_name(to) {
                    return Err(EditError::InvalidName(to.clone()));
                }
                if !self.formulas.iter().any(|(k, _)| k == from) {
                    return Err(EditError::Missing(from.clone()));
                }
                if from != to && self.formulas.iter().any(|(k, _)| k == to) {
                    return Err(EditError::Exists(to.clone()));
                }
                let (old, new) = (format!("formula.{from}"), format!("formula.{to}"));
                let fix = |s: &str| replace_word(s, &old, &new);
                for (k, e) in self.formulas.iter_mut() {
                    if k == from {
                        *k = to.clone();
                    }
                    *e = fix(e);
                }
                self.display_names.iter_mut().for_each(|(k, _)| *k = fix(k));
                if let Some(f) = &self.filters {
                    self.filters = Some(map_filter(f, &fix));
                }
                for v in &mut self.views {
                    v.order.iter_mut().for_each(|x| *x = fix(x));
                    v.sort.iter_mut().for_each(|k| k.property = fix(&k.property));
                    if let Some(g) = &mut v.group_by {
                        g.property = fix(&g.property);
                    }
                    if let Some(f) = &v.filters {
                        v.filters = Some(map_filter(f, &fix));
                    }
                }
            }
        }
        Ok(())
    }
}

/// `s` with the identifier `old` (that is not followed by a letter, a digit or `_`) replaced, except inside a text
/// between quotes (`"formula.a"` is a text, not a reference)
pub(crate) fn replace_word(s: &str, old: &str, new: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < s.len() {
        let c = s[i..].chars().next().unwrap_or(' ');
        if let Some(q) = quote {
            out.push(c);
            i += c.len_utf8();
            if c == '\\' {
                if let Some(n) = s[i..].chars().next() {
                    out.push(n);
                    i += n.len_utf8();
                }
            } else if c == q {
                quote = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            out.push(c);
            i += 1;
            continue;
        }
        if s[i..].starts_with(old) {
            let after = &s[i + old.len()..];
            let boundary = after.chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
            let before_ok = s[..i].chars().last().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '.'));
            if boundary && before_ok {
                out.push_str(new);
                i += old.len();
                continue;
            }
        }
        out.push(c);
        i += c.len_utf8();
    }
    out
}

pub(crate) fn map_filter(f: &Filter, fix: &dyn Fn(&str) -> String) -> Filter {
    match f {
        Filter::Expr(s) => Filter::Expr(fix(s)),
        Filter::And(v) => Filter::And(v.iter().map(|c| map_filter(c, fix)).collect()),
        Filter::Or(v) => Filter::Or(v.iter().map(|c| map_filter(c, fix)).collect()),
        Filter::Not(v) => Filter::Not(v.iter().map(|c| map_filter(c, fix)).collect()),
    }
}

/// The edits that delete a formula and what names it: its `formula.x` is taken out of the columns, the sorts and the group of
/// every view, its title is forgotten, then the formula itself goes. Give them to [`apply`] in one batch
pub fn delete_formula_edits(base: &Base, name: &str) -> Vec<BaseEdit> {
    let id = format!("formula.{name}");
    let mut edits = vec![];
    for (i, v) in base.views.iter().enumerate() {
        if v.order.contains(&id) {
            edits.push(BaseEdit::SetOrder { view: i, order: v.order.iter().filter(|x| **x != id).cloned().collect() });
        }
        if v.sort.iter().any(|k| k.property == id) {
            edits.push(BaseEdit::SetSort { view: i, sort: v.sort.iter().filter(|k| k.property != id).cloned().collect() });
        }
        if v.group_by.as_ref().is_some_and(|g| g.property == id) {
            edits.push(BaseEdit::SetGroup { view: i, group: None });
        }
    }
    if base.display_names.iter().any(|(k, _)| *k == id) {
        edits.push(BaseEdit::SetDisplayName { id, name: None });
    }
    edits.push(BaseEdit::SetFormula { name: name.to_owned(), expr: None });
    edits
}

/// The edits of the places that name the formula `from` (views and filters) once it is called `to`; the formulas and the
/// keys of `properties` are renamed in place
fn rename_refs_edits(base: &Base, from: &str, to: &str) -> Vec<BaseEdit> {
    let (old, new) = (format!("formula.{from}"), format!("formula.{to}"));
    let fix = |s: &str| replace_word(s, &old, &new);
    let mut edits = vec![];
    if let Some(f) = &base.filters {
        let g = map_filter(f, &fix);
        if g != *f {
            edits.push(BaseEdit::SetFilters { filters: Some(g) });
        }
    }
    for (i, v) in base.views.iter().enumerate() {
        let order: Vec<String> = v.order.iter().map(|x| fix(x)).collect();
        if order != v.order {
            edits.push(BaseEdit::SetOrder { view: i, order });
        }
        let sort: Vec<SortKey> = v.sort.iter().map(|k| SortKey { property: fix(&k.property), descending: k.descending }).collect();
        if sort != v.sort {
            edits.push(BaseEdit::SetSort { view: i, sort });
        }
        if let Some(g) = &v.group_by {
            if fix(&g.property) != g.property {
                edits.push(BaseEdit::SetGroup { view: i, group: Some(SortKey { property: fix(&g.property), descending: g.descending }) });
            }
        }
        if let Some(f) = &v.filters {
            let g = map_filter(f, &fix);
            if g != *f {
                edits.push(BaseEdit::SetViewFilters { view: i, filters: Some(g) });
            }
        }
    }
    edits
}

// ---- lines

pub(crate) struct Doc {
    /// (text without its line ending, the line ending)
    pub(crate) lines: Vec<(String, String)>,
    pub(crate) eol: String,
    /// the text starts with a byte order mark: kept, and not part of the first key
    pub(crate) bom: bool,
}

impl Doc {
    pub(crate) fn parse(text: &str) -> Doc {
        let (bom, text) = match text.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let mut lines = vec![];
        for l in text.split_inclusive('\n') {
            let (t, e) = if let Some(s) = l.strip_suffix("\r\n") {
                (s, "\r\n")
            } else if let Some(s) = l.strip_suffix('\n') {
                (s, "\n")
            } else {
                (l, "")
            };
            lines.push((t.to_owned(), e.to_owned()));
        }
        let eol = lines.iter().find(|l| !l.1.is_empty()).map(|l| l.1.clone()).unwrap_or_else(|| "\n".to_owned());
        Doc { lines, eol, bom }
    }

    pub(crate) fn text(&self) -> String {
        let body: String = self.lines.iter().map(|(t, e)| format!("{t}{e}")).collect();
        if self.bom { format!("\u{feff}{body}") } else { body }
    }

    pub(crate) fn t(&self, i: usize) -> &str {
        &self.lines[i].0
    }

    pub(crate) fn splice(&mut self, start: usize, end: usize, new: Vec<String>) {
        let eol = self.eol.clone();
        self.lines.splice(start..end, new.into_iter().map(|t| (t, eol.clone())));
        let n = self.lines.len();
        for l in self.lines.iter_mut().take(n.saturating_sub(1)) {
            if l.1.is_empty() {
                l.1 = eol.clone();
            }
        }
    }
}

pub(crate) fn indent(s: &str) -> usize {
    s.len() - s.trim_start_matches(' ').len()
}

pub(crate) fn is_skip(s: &str) -> bool {
    let t = s.trim();
    t.is_empty() || t.starts_with('#')
}

/// The key at the start of `s` and the byte just after its colon
fn parse_key(s: &str) -> Option<(String, usize)> {
    let first = s.chars().next()?;
    if first == '"' || first == '\'' {
        let b = s.as_bytes();
        let mut i = 1;
        let mut key = String::new();
        while i < b.len() {
            if first == '"' && b[i] == b'\\' && i + 1 < b.len() {
                key.push(b[i + 1] as char);
                i += 2;
                continue;
            }
            if b[i] == first as u8 {
                if first == '\'' && b.get(i + 1) == Some(&b'\'') {
                    key.push('\'');
                    i += 2;
                    continue;
                }
                break;
            }
            let ch = s[i..].chars().next()?;
            key.push(ch);
            i += ch.len_utf8();
        }
        if i >= b.len() {
            return None;
        }
        let rest = &s[i + 1..];
        let spaces = rest.len() - rest.trim_start_matches(' ').len();
        let after = &rest[spaces..];
        if after.starts_with(':') && (after.len() == 1 || after[1..].starts_with([' ', '\t'])) {
            return Some((key, i + 1 + spaces + 1));
        }
        return None;
    }
    if first == '-' && (s.len() == 1 || s[1..].starts_with([' ', '\t'])) || first == '#' || first == ' ' {
        return None;
    }
    let mut from = 0;
    while let Some(p) = s[from..].find(':') {
        let at = from + p;
        let next = &s[at + 1..];
        if next.is_empty() || next.starts_with([' ', '\t']) {
            let key = s[..at].trim_end();
            return if key.is_empty() { None } else { Some((key.to_owned(), at + 1)) };
        }
        from = at + 1;
    }
    None
}

/// The key a line has at column `col`: a line indented by `col`, or the line of a list item (`  - key:`) whose key
/// starts at `col`
pub(crate) fn key_here(text: &str, col: usize) -> Option<(String, usize)> {
    if text.len() <= col || !text.is_char_boundary(col) {
        return None;
    }
    let pre = &text[..col];
    let plain = indent(text) == col;
    let dash = {
        let t = pre.trim_start_matches(' ');
        t.starts_with('-') && t.trim_start_matches('-').trim_matches(' ').is_empty() && indent(text) < col
    };
    if !(plain || dash) {
        return None;
    }
    parse_key(&text[col..]).map(|(k, e)| (k, e + col))
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct KeySpan {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) col: usize,
}

fn block_end(doc: &Doc, j: usize, col: usize, colon_end: usize, to: usize) -> usize {
    let empty = doc.t(j)[colon_end..].trim().is_empty() || doc.t(j)[colon_end..].trim_start().starts_with('#');
    let value = doc.t(j)[colon_end..].trim_start();
    // the lines of a `|` or `>` scalar are text, a `#` among them too
    let scalar = value.starts_with('|') || value.starts_with('>');
    let mut end = j + 1;
    for k in j + 1..to {
        let l = doc.t(k);
        if scalar && !l.trim().is_empty() && indent(l) > col {
            end = k + 1;
            continue;
        }
        if is_skip(l) {
            continue;
        }
        let ind = indent(l);
        let dash_here = l.len() > col && l[col..].starts_with('-') && (l.len() == col + 1 || l[col + 1..].starts_with(' '));
        if ind > col || (ind == col && empty && dash_here) {
            end = k + 1;
        } else {
            break;
        }
    }
    end
}

pub(crate) fn find_key(doc: &Doc, from: usize, to: usize, col: usize, key: &str) -> Option<KeySpan> {
    for j in from..to {
        if let Some((k, e)) = key_here(doc.t(j), col) {
            if k == key {
                return Some(KeySpan { start: j, end: block_end(doc, j, col, e, to), col });
            }
        }
    }
    None
}

pub(crate) fn top(doc: &Doc, key: &str) -> Option<KeySpan> {
    find_key(doc, 0, doc.lines.len(), 0, key)
}

/// The value on the line of a key (after the colon), without a comment
pub(crate) fn inline_value(doc: &Doc, span: &KeySpan) -> String {
    let l = doc.t(span.start);
    let Some((_, e)) = key_here(l, span.col) else { return String::new() };
    let v = l[e..].trim();
    if v.starts_with('#') { String::new() } else { v.to_owned() }
}

/// The column of the first line of the content of a block (what its children are indented by)
pub(crate) fn children_col(doc: &Doc, span: &KeySpan, default: usize) -> usize {
    (span.start + 1..span.end).map(|i| doc.t(i)).find(|l| !is_skip(l)).map(indent).unwrap_or(default)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Item {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) dash: usize,
    pub(crate) key_col: usize,
}

/// The views: the block of `views` and its items
pub(crate) fn view_items(doc: &Doc) -> Result<Option<(KeySpan, Vec<Item>)>, EditError> {
    let Some(span) = top(doc, "views") else { return Ok(None) };
    let inline = inline_value(doc, &span);
    if !inline.is_empty() {
        return if inline == "[]" || inline == "null" || inline == "~" { Ok(Some((span, vec![]))) } else { Err(EditError::Unsupported("views written in flow style".into())) };
    }
    let first = (span.start + 1..span.end).find(|&i| !is_skip(doc.t(i)));
    let Some(first) = first else { return Ok(Some((span, vec![]))) };
    let dash = indent(doc.t(first));
    let is_item = |l: &str| indent(l) == dash && l[dash..].starts_with('-') && (l.len() == dash + 1 || l[dash + 1..].starts_with(' '));
    if !is_item(doc.t(first)) {
        return Err(EditError::Unsupported("views is not a list".into()));
    }
    let starts: Vec<usize> = (first..span.end).filter(|&i| is_item(doc.t(i))).collect();
    let mut items = vec![];
    for (n, &s) in starts.iter().enumerate() {
        let mut end = starts.get(n + 1).copied().unwrap_or(span.end);
        // blank lines and the comments at the level of the dash go with what follows
        while end > s + 1 && (doc.t(end - 1).trim().is_empty() || (is_skip(doc.t(end - 1)) && indent(doc.t(end - 1)) <= dash)) {
            end -= 1;
        }
        // the comments indented under the last view, after its last key, are its own (a view added after it goes
        // below them)
        if n + 1 == starts.len() {
            while end < doc.lines.len() && doc.t(end).trim_start().starts_with('#') && indent(doc.t(end)) > dash {
                end += 1;
            }
        }
        let after = &doc.t(s)[dash + 1..];
        let key_col = dash + 1 + (after.len() - after.trim_start_matches(' ').len());
        if after.trim().starts_with('{') {
            return Err(EditError::Unsupported("a view written in flow style".into()));
        }
        items.push(Item { start: s, end, dash, key_col: if after.trim().is_empty() { dash + 2 } else { key_col } });
    }
    Ok(Some((span, items)))
}

pub(crate) fn item_key(doc: &Doc, item: &Item, key: &str) -> Option<KeySpan> {
    find_key(doc, item.start, item.end, item.key_col, key)
}

pub(crate) fn sp(n: usize) -> String {
    " ".repeat(n)
}

// ---- generated text

pub(crate) fn q(s: &str) -> String {
    scalar(s, false)
}

pub(crate) fn gen_list(ind: &str, key: &str, items: &[String]) -> Vec<String> {
    let mut v = vec![format!("{ind}{}:", q(key))];
    v.extend(items.iter().map(|i| format!("{ind}  - {}", q(i))));
    v
}

pub(crate) fn gen_sort(ind: &str, sort: &[SortKey]) -> Vec<String> {
    let mut v = vec![format!("{ind}sort:")];
    for s in sort {
        v.push(format!("{ind}  - property: {}", q(&s.property)));
        v.push(format!("{ind}    direction: {}", if s.descending { "DESC" } else { "ASC" }));
    }
    v
}

pub(crate) fn gen_group(ind: &str, g: &SortKey) -> Vec<String> {
    vec![format!("{ind}groupBy:"), format!("{ind}  property: {}", q(&g.property)), format!("{ind}  direction: {}", if g.descending { "DESC" } else { "ASC" })]
}

fn gen_items(ind: &str, children: &[Filter], out: &mut Vec<String>) {
    for c in children {
        match c {
            Filter::Expr(s) => out.push(format!("{ind}- {}", q(s))),
            other => {
                let (key, kids) = node(other);
                if kids.is_empty() {
                    out.push(format!("{ind}- {key}: []"));
                } else {
                    out.push(format!("{ind}- {key}:"));
                    gen_items(&format!("{ind}    "), kids, out);
                }
            }
        }
    }
}

fn node(f: &Filter) -> (&'static str, &[Filter]) {
    match f {
        Filter::And(v) => ("and", v),
        Filter::Or(v) => ("or", v),
        Filter::Not(v) => ("not", v),
        Filter::Expr(_) => ("and", &[]),
    }
}

pub(crate) fn gen_filters(ind: &str, f: &Filter) -> Vec<String> {
    match f {
        Filter::Expr(s) => vec![format!("{ind}filters: {}", q(s))],
        other => {
            let (key, kids) = node(other);
            let mut out = vec![format!("{ind}filters:")];
            if kids.is_empty() {
                out.push(format!("{ind}  {key}: []"));
            } else {
                out.push(format!("{ind}  {key}:"));
                gen_items(&format!("{ind}    "), kids, &mut out);
            }
            out
        }
    }
}

pub(crate) fn gen_view(d: usize, kind: &str, name: &str, order: &[String]) -> Vec<String> {
    let ind = sp(d);
    let mut v = vec![format!("{ind}- type: {}", q(kind)), format!("{ind}  name: {}", q(name))];
    if !order.is_empty() {
        v.extend(gen_list(&format!("{ind}  "), "order", order));
    }
    v
}

// ---- editing

pub(crate) fn set_item_key(doc: &mut Doc, view: usize, key: &str, new: Option<Vec<String>>) -> Result<(), EditError> {
    let (_, items) = view_items(doc)?.ok_or(EditError::NoView(view))?;
    let item = *items.get(view).ok_or(EditError::NoView(view))?;
    match (item_key(doc, &item, key), new) {
        (Some(s), Some(mut lines)) => {
            if s.start == item.start {
                // the first key is on the line of the dash: keep what precedes the key
                let prefix = doc.t(s.start)[..item.key_col].to_owned();
                lines[0] = format!("{prefix}{}", &lines[0][item.key_col..]);
            }
            doc.splice(s.start, s.end, lines);
        }
        (Some(s), None) => {
            if s.start == item.start {
                return Err(EditError::Unsupported(format!("{key} is the first key of its view")));
            }
            doc.splice(s.start, s.end, vec![]);
        }
        (None, Some(lines)) => doc.splice(item.end, item.end, lines),
        (None, None) => {}
    }
    Ok(())
}

pub(crate) fn insert_top(doc: &mut Doc, lines: Vec<String>, before: &[&str]) {
    let at = before.iter().filter_map(|k| top(doc, k)).map(|s| s.start).min();
    match at {
        Some(i) => doc.splice(i, i, lines),
        None => {
            let n = doc.lines.len();
            doc.splice(n, n, lines);
        }
    }
}

/// A top level key whose block is replaced (None removes it)
pub(crate) fn set_top(doc: &mut Doc, key: &str, new: Option<Vec<String>>, before: &[&str]) {
    match (top(doc, key), new) {
        (Some(s), n) => doc.splice(s.start, s.end, n.unwrap_or_default()),
        (None, Some(lines)) => insert_top(doc, lines, before),
        (None, None) => {}
    }
}

/// A child of a top level map (`formulas`, `properties`): `gen` writes it at the indentation it is given
pub(crate) fn set_top_child(doc: &mut Doc, top_key: &str, child: &str, gen: Option<&dyn Fn(&str) -> Vec<String>>, before: &[&str]) -> Result<(), EditError> {
    let Some(mut span) = top(doc, top_key) else {
        if let Some(g) = gen {
            let mut lines = vec![format!("{top_key}:")];
            lines.extend(g("  "));
            insert_top(doc, lines, before);
        }
        return Ok(());
    };
    let inline = inline_value(doc, &span);
    if !inline.is_empty() {
        if !matches!(inline.as_str(), "{}" | "null" | "~") {
            return Err(EditError::Unsupported(format!("{top_key} written in flow style")));
        }
        doc.splice(span.start, span.start + 1, vec![format!("{top_key}:")]);
        span = top(doc, top_key).ok_or_else(|| EditError::Unsupported(top_key.into()))?;
    }
    let col = children_col(doc, &span, 2);
    match (find_key(doc, span.start + 1, span.end, col, child), gen) {
        (Some(c), Some(g)) => doc.splice(c.start, c.end, g(&sp(col))),
        (Some(c), None) => {
            doc.splice(c.start, c.end, vec![]);
            drop_if_empty(doc, top_key);
        }
        (None, Some(g)) => doc.splice(span.end, span.end, g(&sp(col))),
        (None, None) => {}
    }
    Ok(())
}

pub(crate) fn drop_if_empty(doc: &mut Doc, top_key: &str) {
    if let Some(s) = top(doc, top_key) {
        if (s.start + 1..s.end).all(|i| is_skip(doc.t(i))) && inline_value(doc, &s).is_empty() {
            doc.splice(s.start, s.end, vec![]);
        }
    }
}

pub(crate) fn set_display_name(doc: &mut Doc, id: &str, name: Option<&str>) -> Result<(), EditError> {
    let existing = top(doc, "properties").and_then(|span| {
        let col = children_col(doc, &span, 2);
        find_key(doc, span.start + 1, span.end, col, id).map(|c| (span, col, c))
    });
    match (existing, name) {
        (Some((_, col, c)), Some(n)) => {
            let ccol = children_col(doc, &c, col + 2);
            match find_key(doc, c.start + 1, c.end, ccol, "displayName") {
                Some(d) => doc.splice(d.start, d.end, vec![format!("{}displayName: {}", sp(ccol), q(n))]),
                None => doc.splice(c.end, c.end, vec![format!("{}displayName: {}", sp(ccol), q(n))]),
            }
        }
        (Some((_, col, c)), None) => {
            let ccol = children_col(doc, &c, col + 2);
            if let Some(d) = find_key(doc, c.start + 1, c.end, ccol, "displayName") {
                doc.splice(d.start, d.end, vec![]);
                let c = find_key(doc, top(doc, "properties").map_or(0, |s| s.start + 1), doc.lines.len(), col, id);
                if let Some(c) = c {
                    if (c.start + 1..c.end).all(|i| is_skip(doc.t(i))) {
                        doc.splice(c.start, c.end, vec![]);
                    }
                }
                drop_if_empty(doc, "properties");
            }
        }
        (None, Some(n)) => {
            let gen = |ind: &str| vec![format!("{ind}{}:", q(id)), format!("{ind}  displayName: {}", q(n))];
            set_top_child(doc, "properties", id, Some(&gen), &["views"])?;
        }
        (None, None) => {}
    }
    Ok(())
}

pub(crate) fn rename_formula_text(doc: &mut Doc, from: &str, to: &str) -> Result<(), EditError> {
    let span = top(doc, "formulas").ok_or_else(|| EditError::Missing(from.into()))?;
    let col = children_col(doc, &span, 2);
    let c = find_key(doc, span.start + 1, span.end, col, from).ok_or_else(|| EditError::Missing(from.into()))?;
    if find_key(doc, span.start + 1, span.end, col, to).is_some() && from != to {
        return Err(EditError::Exists(to.into()));
    }
    let line = doc.t(c.start).to_owned();
    let (_, e) = key_here(&line, col).ok_or_else(|| EditError::Missing(from.into()))?;
    doc.lines[c.start].0 = format!("{}{}:{}", sp(col), q(to), &line[e..]);
    // the formulas that name it (not the texts between quotes), and the title of its column
    let (old, new) = (format!("formula.{from}"), format!("formula.{to}"));
    let span = top(doc, "formulas").ok_or_else(|| EditError::Missing(from.into()))?;
    for i in span.start + 1..span.end {
        if doc.t(i).contains(&old) {
            let fixed = replace_word(doc.t(i), &old, &new);
            doc.lines[i].0 = fixed;
        }
    }
    if let Some(props) = top(doc, "properties") {
        let pcol = children_col(doc, &props, 2);
        if let Some(k) = find_key(doc, props.start + 1, props.end, pcol, &old) {
            let line = doc.t(k.start).to_owned();
            if let Some((_, e)) = key_here(&line, pcol) {
                doc.lines[k.start].0 = format!("{}{}:{}", sp(pcol), q(&new), &line[e..]);
            }
        }
    }
    Ok(())
}

/// Applies the edits to the text of a `.base`, one after the other, and gives the new text. Only the lines of what
/// changes are written again. An error leaves the text as it was (nothing is returned).
pub fn apply(text: &str, edits: &[BaseEdit]) -> Result<String, EditError> {
    let mut doc = Doc::parse(text);
    for e in edits {
        apply_one(&mut doc, e)?;
        Base::parse(&doc.text()).map_err(EditError::Invalid)?;
    }
    Ok(doc.text())
}

pub(crate) fn apply_one(doc: &mut Doc, edit: &BaseEdit) -> Result<(), EditError> {
    let ind = |doc: &Doc, view: usize| -> Result<String, EditError> {
        let (_, items) = view_items(doc)?.ok_or(EditError::NoView(view))?;
        Ok(sp(items.get(view).ok_or(EditError::NoView(view))?.key_col))
    };
    match edit {
        BaseEdit::SetOrder { view, order } => {
            let i = ind(doc, *view)?;
            set_item_key(doc, *view, "order", if order.is_empty() { None } else { Some(gen_list(&i, "order", order)) })
        }
        BaseEdit::SetSort { view, sort } => {
            let i = ind(doc, *view)?;
            set_item_key(doc, *view, "sort", if sort.is_empty() { None } else { Some(gen_sort(&i, sort)) })
        }
        BaseEdit::SetGroup { view, group } => {
            let i = ind(doc, *view)?;
            set_item_key(doc, *view, "groupBy", group.as_ref().map(|g| gen_group(&i, g)))
        }
        BaseEdit::SetViewFilters { view, filters } => {
            let i = ind(doc, *view)?;
            set_item_key(doc, *view, "filters", filters.as_ref().map(|f| gen_filters(&i, f)))
        }
        BaseEdit::SetFilters { filters } => {
            set_top(doc, "filters", filters.as_ref().map(|f| gen_filters("", f)), &["formulas", "properties", "views"]);
            Ok(())
        }
        BaseEdit::SetLimit { view, limit } => {
            let i = ind(doc, *view)?;
            set_item_key(doc, *view, "limit", limit.map(|n| vec![format!("{i}limit: {n}")]))
        }
        BaseEdit::RenameView { view, name } => {
            let i = ind(doc, *view)?;
            set_item_key(doc, *view, "name", Some(vec![format!("{i}name: {}", q(name))]))
        }
        BaseEdit::SetViewType { view, kind } => {
            let i = ind(doc, *view)?;
            set_item_key(doc, *view, "type", Some(vec![format!("{i}type: {}", q(kind))]))
        }
        BaseEdit::AddView { kind, name } => {
            let order = vec!["file.name".to_owned()];
            match view_items(doc)? {
                None => {
                    let mut lines = vec!["views:".to_owned()];
                    lines.extend(gen_view(2, kind, name, &order));
                    insert_top(doc, lines, &[]);
                }
                Some((span, items)) => match items.last() {
                    Some(last) => {
                        let at = last.end;
                        doc.splice(at, at, gen_view(last.dash, kind, name, &order));
                    }
                    None => {
                        let mut lines = vec!["views:".to_owned()];
                        lines.extend(gen_view(2, kind, name, &order));
                        doc.splice(span.start, span.end, lines);
                    }
                },
            }
            Ok(())
        }
        BaseEdit::DuplicateView { view, name } => {
            let (_, items) = view_items(doc)?.ok_or(EditError::NoView(*view))?;
            let item = *items.get(*view).ok_or(EditError::NoView(*view))?;
            let mut copy: Vec<String> = (item.start..item.end).map(|i| doc.t(i).to_owned()).collect();
            let name_line = format!("{}name: {}", sp(item.key_col), q(name));
            // the copy gets its own `name`
            let mut tmp = Doc { lines: copy.iter().map(|l| (l.clone(), doc.eol.clone())).collect(), eol: doc.eol.clone(), bom: false };
            let probe = Item { start: 0, end: copy.len(), dash: item.dash, key_col: item.key_col };
            match item_key(&tmp, &probe, "name") {
                Some(s) if s.start == 0 => {
                    let prefix = tmp.t(0)[..item.key_col].to_owned();
                    tmp.splice(s.start, s.end, vec![format!("{prefix}name: {}", q(name))]);
                }
                Some(s) => tmp.splice(s.start, s.end, vec![name_line]),
                None => tmp.splice(copy.len(), copy.len(), vec![name_line]),
            }
            copy = tmp.lines.into_iter().map(|l| l.0).collect();
            doc.splice(item.end, item.end, copy);
            Ok(())
        }
        BaseEdit::MoveView { view, to } => {
            let (_, items) = view_items(doc)?.ok_or(EditError::NoView(*view))?;
            let item = *items.get(*view).ok_or(EditError::NoView(*view))?;
            let target = *items.get(*to).ok_or(EditError::NoView(*to))?;
            if view == to {
                return Ok(());
            }
            // the lines of the view, its comments included; the blank lines between the views stay where they are
            let block: Vec<String> = (item.start..item.end).map(|i| doc.t(i).to_owned()).collect();
            if to > view {
                doc.splice(target.end, target.end, block);
                doc.splice(item.start, item.end, vec![]);
            } else {
                doc.splice(item.start, item.end, vec![]);
                doc.splice(target.start, target.start, block);
            }
            Ok(())
        }
        BaseEdit::DeleteView { view } => {
            let (span, items) = view_items(doc)?.ok_or(EditError::NoView(*view))?;
            let item = *items.get(*view).ok_or(EditError::NoView(*view))?;
            if items.len() == 1 {
                doc.splice(span.start, span.end, vec!["views: []".to_owned()]);
            } else {
                doc.splice(item.start, item.end, vec![]);
            }
            Ok(())
        }
        BaseEdit::SetDisplayName { id, name } => set_display_name(doc, id, name.as_deref()),
        BaseEdit::SetFormula { name, expr } => {
            if !valid_formula_name(name) {
                return Err(EditError::InvalidName(name.clone()));
            }
            let gen = expr.as_ref().map(|e| {
                let (name, e) = (name.clone(), e.clone());
                move |ind: &str| vec![format!("{ind}{}: {}", q(&name), q(&e))]
            });
            set_top_child(doc, "formulas", name, gen.as_ref().map(|g| g as &dyn Fn(&str) -> Vec<String>), &["properties", "views"])
        }
        BaseEdit::RenameFormula { from, to } => {
            if !valid_formula_name(to) {
                return Err(EditError::InvalidName(to.clone()));
            }
            rename_formula_text(doc, from, to)?;
            // the views and the filters that name it
            let model = Base::parse(&doc.text()).map_err(EditError::Invalid)?;
            for e in rename_refs_edits(&model, from, to) {
                apply_one(doc, &e)?;
            }
            Ok(())
        }
    }
}

// ---- validation

/// What is wrong in a text, where
#[derive(Clone, PartialEq, Debug)]
pub struct BaseError {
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

/// Reads a text as a base and lists its errors: the YAML that does not parse (with the line and column the parser
/// gives), a formula or a filter that is not an expression (on the line of the formula, or the line that holds the
/// filter). An empty list is a base that reads
pub fn validate(text: &str) -> Vec<BaseError> {
    let mut errors = vec![];
    if let Err(e) = yaml_rust2::YamlLoader::load_from_str(text) {
        let m = e.marker();
        errors.push(BaseError { line: m.line().max(1), col: m.col() + 1, message: e.info().to_owned() });
        return errors;
    }
    let base = match Base::parse(text) {
        Ok(b) => b,
        Err(m) => return vec![BaseError { line: 1, col: 1, message: m }],
    };
    let doc = Doc::parse(text);
    let formulas = top(&doc, "formulas");
    for (name, src) in &base.formulas {
        if let Err(m) = base_expr::parse(src) {
            let line = formulas
                .and_then(|s| {
                    let col = children_col(&doc, &s, 2);
                    find_key(&doc, s.start + 1, s.end, col, name)
                })
                .map_or(1, |c| c.start + 1);
            errors.push(BaseError { line, col: 1, message: format!("formula {name}: {m}") });
        }
    }
    let mut conditions = vec![];
    base.filters.iter().for_each(|f| exprs(f, &mut conditions));
    for v in &base.views {
        v.filters.iter().for_each(|f| exprs(f, &mut conditions));
    }
    for src in conditions {
        if let Err(m) = base_expr::parse(&src) {
            let line = (0..doc.lines.len()).find(|&i| doc.t(i).contains(src.trim())).map_or(1, |i| i + 1);
            errors.push(BaseError { line, col: 1, message: format!("filter {src}: {m}") });
        }
    }
    errors
}

// ---- tests

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# my base\nfilters:\n  and:\n    - file.hasTag(\"task\")\nformulas:\n  # a comment\n  double: n * 2\n  long: 'if(a, \"b: c\", d)'\nproperties:\n  note.status:\n    displayName: Statut\n    size: 3\nviews:\n  - type: table\n    name: T\n    order:\n      - file.name\n      - status\n    sort:\n      - property: n\n        direction: DESC\n    showScheduled: true\n    limit: 5\n  # between\n  - type: cards\n    name: C\n    groupBy:\n      property: status\n      direction: ASC\n    calendarView: {a: 1}\nfuture: 1\n";

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_owned).collect()
    }

    /// (removed, added) lines, as multisets
    fn diff(a: &str, b: &str) -> (Vec<String>, Vec<String>) {
        let (mut la, mut lb) = (lines(a), lines(b));
        let mut removed = vec![];
        for l in la.drain(..) {
            match lb.iter().position(|x| *x == l) {
                Some(i) => {
                    lb.remove(i);
                }
                None => removed.push(l),
            }
        }
        (removed, lb)
    }

    fn check(text: &str, edit: BaseEdit) -> String {
        let out = apply(text, std::slice::from_ref(&edit)).unwrap_or_else(|e| panic!("{edit:?}: {e}"));
        let mut model = Base::parse(text).unwrap();
        model.apply_edit(&edit).unwrap();
        assert_eq!(Base::parse(&out).unwrap(), model, "{edit:?}\n{out}");
        out
    }

    #[test]
    fn each_edit_touches_only_its_lines_and_keeps_the_unknown_keys() {
        let key = |p: &str, d: bool| SortKey { property: p.into(), descending: d };
        let o = check(SAMPLE, BaseEdit::SetOrder { view: 0, order: vec!["file.name".into(), "n".into(), "formula.double".into()] });
        let (r, a) = diff(SAMPLE, &o);
        assert_eq!(r, ["      - status"]);
        assert_eq!(a, ["      - n", "      - formula.double"]);
        let o = check(SAMPLE, BaseEdit::SetSort { view: 0, sort: vec![key("status", false), key("n", true)] });
        let (_, a) = diff(SAMPLE, &o);
        assert!(a.iter().any(|l| l.contains("status")) && o.contains("showScheduled: true") && o.contains("calendarView: {a: 1}") && o.contains("# between"));
        let o = check(SAMPLE, BaseEdit::SetSort { view: 0, sort: vec![] });
        assert!(!o.contains("direction: DESC") && o.contains("limit: 5"));
        let o = check(SAMPLE, BaseEdit::SetGroup { view: 0, group: Some(key("status", true)) });
        assert!(o.contains("groupBy:\n      property: status\n      direction: DESC\n") || o.contains("    groupBy:"));
        let o = check(SAMPLE, BaseEdit::SetGroup { view: 1, group: None });
        assert!(!o.contains("groupBy") && o.contains("calendarView"));
        let o = check(SAMPLE, BaseEdit::SetLimit { view: 0, limit: Some(10) });
        assert_eq!(diff(SAMPLE, &o), (vec!["    limit: 5".into()], vec!["    limit: 10".into()]));
        let o = check(SAMPLE, BaseEdit::SetLimit { view: 1, limit: Some(3) });
        assert!(o.contains("    limit: 3\nfuture: 1"));
        let o = check(SAMPLE, BaseEdit::SetLimit { view: 0, limit: None });
        assert!(!o.contains("limit"));
        let f = Filter::And(vec![Filter::Expr("a == \"x\"".into()), Filter::Or(vec![Filter::Expr("b".into()), Filter::Expr("c: d".into())])]);
        let o = check(SAMPLE, BaseEdit::SetViewFilters { view: 1, filters: Some(f.clone()) });
        assert!(o.contains("        - or:\n            - b\n"));
        let o = check(SAMPLE, BaseEdit::SetFilters { filters: Some(f) });
        assert!(!o.contains("file.hasTag") && o.starts_with("# my base\nfilters:\n"));
        let o = check(SAMPLE, BaseEdit::SetFilters { filters: None });
        assert!(!o.contains("hasTag") && o.contains("formulas:"));
        check(SAMPLE, BaseEdit::SetViewFilters { view: 0, filters: Some(Filter::Expr("x".into())) });
        let o = check(SAMPLE, BaseEdit::RenameView { view: 0, name: "Nouveau: nom".into() });
        assert_eq!(diff(SAMPLE, &o).0, ["    name: T"]);
        let o = check(SAMPLE, BaseEdit::SetViewType { view: 0, kind: "list".into() });
        assert_eq!(diff(SAMPLE, &o), (vec!["  - type: table".into()], vec!["  - type: list".into()]));
        let o = check(SAMPLE, BaseEdit::SetViewType { view: 1, kind: "table".into() });
        assert!(o.contains("  - type: table\n    name: C"));
        let o = check(SAMPLE, BaseEdit::AddView { kind: "table".into(), name: "New".into() });
        assert!(o.contains("    calendarView: {a: 1}\n  - type: table\n    name: New\n    order:\n      - file.name\nfuture: 1"), "{o}");
        let o = check(SAMPLE, BaseEdit::DuplicateView { view: 0, name: "T copy".into() });
        assert!(o.matches("showScheduled: true").count() == 2 && o.contains("    name: T copy"));
        let o = check(SAMPLE, BaseEdit::DeleteView { view: 0 });
        assert!(!o.contains("showScheduled") && o.contains("  # between"));
        let o = check(SAMPLE, BaseEdit::SetDisplayName { id: "note.status".into(), name: Some("État".into()) });
        assert_eq!(diff(SAMPLE, &o), (vec!["    displayName: Statut".into()], vec!["    displayName: État".into()]));
        let o = check(SAMPLE, BaseEdit::SetDisplayName { id: "n".into(), name: Some("N".into()) });
        assert!(o.contains("  n:\n    displayName: N\nviews:"), "{o}");
        let o = check(SAMPLE, BaseEdit::SetDisplayName { id: "note.status".into(), name: None });
        assert!(o.contains("    size: 3") && !o.contains("Statut"));
        let o = check(SAMPLE, BaseEdit::SetFormula { name: "double".into(), expr: Some("n * 3".into()) });
        assert_eq!(diff(SAMPLE, &o), (vec!["  double: n * 2".into()], vec!["  double: n * 3".into()]));
        let o = check(SAMPLE, BaseEdit::SetFormula { name: "triple".into(), expr: Some("n * 3".into()) });
        assert!(o.contains("  triple: n * 3\nproperties:"));
        let o = check(SAMPLE, BaseEdit::SetFormula { name: "double".into(), expr: None });
        assert!(!o.contains("double") && o.contains("# a comment"));
        // a formula that needs quotes keeps its value
        let o = check(SAMPLE, BaseEdit::SetFormula { name: "q".into(), expr: Some("if(a, \"x: y\", 1) # z".into()) });
        let b = Base::parse(&o).unwrap();
        assert_eq!(b.formulas.last().unwrap().1, "if(a, \"x: y\", 1) # z");
    }

    #[test]
    fn rename_formula_follows_its_references() {
        let text = "formulas:\n  a: n * 2\n  b: formula.a + 1\n  c: formula.ab\nproperties:\n  formula.a:\n    displayName: A\nviews:\n  - type: table\n    name: T\n    order:\n      - formula.a\n      - formula.ab\n    sort:\n      - property: formula.a\n        direction: ASC\n";
        let o = check(text, BaseEdit::RenameFormula { from: "a".into(), to: "z".into() });
        assert!(o.contains("  z: n * 2") && o.contains("  b: formula.z + 1") && o.contains("  c: formula.ab") && o.contains("      - formula.z\n      - formula.ab"), "{o}");
        assert!(apply(text, &[BaseEdit::RenameFormula { from: "a".into(), to: "b".into() }]).is_err());
        assert!(apply(text, &[BaseEdit::RenameFormula { from: "q".into(), to: "r".into() }]).is_err());
        assert!(apply(text, &[BaseEdit::SetFormula { name: "bad name".into(), expr: Some("1".into()) }]).is_err());
    }

    #[test]
    fn bad_edits_are_errors_and_odd_layouts_work() {
        assert!(apply(SAMPLE, &[BaseEdit::SetLimit { view: 9, limit: None }]).is_err());
        assert!(apply("views: [{type: table}]\n", &[BaseEdit::SetLimit { view: 0, limit: Some(1) }]).is_err());
        // empty files, CRLF, no final newline, same-indent lists
        let o = apply("", &[BaseEdit::AddView { kind: "table".into(), name: "A".into() }]).unwrap();
        assert_eq!(o, "views:\n  - type: table\n    name: A\n    order:\n      - file.name\n");
        let o = apply("", &[BaseEdit::SetFormula { name: "x".into(), expr: Some("1 + 1".into()) }, BaseEdit::SetDisplayName { id: "x".into(), name: Some("X".into()) }]).unwrap();
        assert_eq!(o, "formulas:\n  x: 1 + 1\nproperties:\n  x:\n    displayName: X\n");
        let crlf = "views:\r\n  - type: table\r\n    name: T\r\n    order:\r\n    - a\r\n";
        let o = apply(crlf, &[BaseEdit::SetOrder { view: 0, order: vec!["a".into(), "b".into()] }]).unwrap();
        assert!(o.contains("\r\n") && !o.replace("\r\n", "").contains('\n'), "{o:?}");
        assert_eq!(Base::parse(&o).unwrap().views[0].order, ["a", "b"]);
        let o = apply("views:\n  - type: table\n    name: T", &[BaseEdit::SetLimit { view: 0, limit: Some(2) }]).unwrap();
        assert_eq!(o, "views:\n  - type: table\n    name: T\n    limit: 2\n");
        let o = apply("views:\n  - type: table\n", &[BaseEdit::DeleteView { view: 0 }]).unwrap();
        assert_eq!(o, "views: []\n");
        let o = apply("views: []\n", &[BaseEdit::AddView { kind: "list".into(), name: "L".into() }]).unwrap();
        assert!(Base::parse(&o).unwrap().views[0].kind == "list");
    }


    #[test]
    fn a_rename_follows_the_filters_and_leaves_the_texts_alone() {
        let text = "# formula.a stays in a comment\nfilters:\n  and:\n    - formula.a > 1\n    - 'note.t == \"formula.a\"'\nformulas:\n  a: n * 2\n  b: if(formula.a > 1, \"formula.a\", formula.a)\nproperties:\n  formula.a:\n    displayName: formula.a est ici\nviews:\n  - type: table\n    name: T\n    filters:\n      or:\n        - formula.a == 3\n    order:\n      - formula.a\n";
        let o = check(text, BaseEdit::RenameFormula { from: "a".into(), to: "z".into() });
        assert!(o.starts_with("# formula.a stays in a comment\n"), "{o}");
        assert!(o.contains("    - formula.z > 1") && o.contains("note.t == \"formula.a\"") && o.contains("  b: if(formula.z > 1, \"formula.a\", formula.z)"), "{o}");
        assert!(o.contains("  formula.z:\n    displayName: formula.a est ici") && o.contains("        - formula.z == 3") && o.contains("      - formula.z"), "{o}");
        // a batch that deletes a formula and what names it
        let b = Base::parse(text).unwrap();
        let edits = delete_formula_edits(&b, "a");
        let o = apply(text, &edits).unwrap();
        let after = Base::parse(&o).unwrap();
        assert!(after.formulas.iter().all(|(k, _)| k != "a") && after.display_names.is_empty() && after.views[0].order.is_empty());
    }

    #[test]
    fn comments_in_block_scalars_and_a_bom() {
        let text = "formulas:\n  a: |\n    n * 2\n    # not a comment\n  b: 1 + 1\nviews:\n  - type: table\n    name: T\n";
        let o = check(text, BaseEdit::SetFormula { name: "a".into(), expr: Some("n * 3".into()) });
        assert!(!o.contains("not a comment") && o.contains("  b: 1 + 1"), "{o}");
        let o = check(text, BaseEdit::SetFormula { name: "b".into(), expr: Some("2".into()) });
        assert!(o.contains("    # not a comment\n"), "{o}");
        let bom = "\u{feff}views:\n  - type: table\n    name: T\n";
        let o = apply(bom, &[BaseEdit::SetLimit { view: 0, limit: Some(3) }]).unwrap();
        assert!(o.starts_with("\u{feff}views:\n") && o.matches("views:").count() == 1 && o.ends_with("    limit: 3\n"), "{o:?}");
        let o = apply(bom, &[BaseEdit::SetFilters { filters: Some(Filter::Expr("a".into())) }]).unwrap();
        assert!(o.starts_with("\u{feff}filters: a\nviews:"), "{o:?}");
    }

    #[test]
    fn validate_gives_lines() {
        assert!(validate(SAMPLE).is_empty());
        let e = validate("views:\n  - type: table\n    name: [\n");
        assert_eq!(e.len(), 1);
        assert!(e[0].line >= 1 && !e[0].message.is_empty());
        let e = validate("formulas:\n  ok: 1\n  bad: 1 +\nviews:\n  - type: table\n    filters: a b\n");
        assert_eq!(e.len(), 2, "{e:?}");
        assert_eq!(e[0].line, 3);
        assert!(e[0].message.contains("formula bad"));
        assert_eq!(e[1].line, 6);
        assert_eq!(validate("- a\n")[0].line, 1);
    }

    /// Every edit kind on every view of every real base (strings only: the files are never written)
    #[test]
    fn every_edit_on_the_real_bases_changes_only_what_it_should() {
        // a vault with bases, given by the variable FINDER_TEST_VAULT (the test is skipped without it)
        let Ok(vault) = std::env::var("FINDER_TEST_VAULT") else { return };
        let dir = std::path::Path::new(&vault).join("TaskNotes").join("Views");
        let Ok(read) = std::fs::read_dir(dir) else { return };
        let mut count = 0;
        for f in read.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "base")) {
            let text = std::fs::read_to_string(f.path()).unwrap();
            let base = Base::parse(&text).unwrap();
            let long: Vec<&str> = text.lines().filter(|l| l.len() > 200).collect();
            let key = SortKey { property: "file.name".into(), descending: true };
            let mut edits: Vec<BaseEdit> = vec![
                BaseEdit::SetFilters { filters: Some(Filter::Expr("file.hasTag(\"x\")".into())) },
                BaseEdit::AddView { kind: "cards".into(), name: "Added".into() },
                BaseEdit::SetDisplayName { id: "file.name".into(), name: Some("Nom".into()) },
                BaseEdit::SetFormula { name: "zzNew".into(), expr: Some("1 + 1".into()) },
            ];
            if let Some((name, _)) = base.formulas.first() {
                edits.push(BaseEdit::SetFormula { name: name.clone(), expr: Some("1 + 1".into()) });
                edits.push(BaseEdit::RenameFormula { from: name.clone(), to: "renamedF".into() });
            }
            for view in 0..base.views.len() {
                edits.extend([
                    BaseEdit::SetOrder { view, order: vec!["file.name".into(), "status".into()] },
                    BaseEdit::SetSort { view, sort: vec![key.clone()] },
                    BaseEdit::SetGroup { view, group: Some(key.clone()) },
                    BaseEdit::SetGroup { view, group: None },
                    BaseEdit::SetViewFilters { view, filters: Some(Filter::And(vec![Filter::Expr("a".into()), Filter::Or(vec![Filter::Expr("b".into())])])) },
                    BaseEdit::SetLimit { view, limit: Some(7) },
                    BaseEdit::RenameView { view, name: "Renamed".into() },
                    BaseEdit::DuplicateView { view, name: "Dup".into() },
                    BaseEdit::DeleteView { view },
                    BaseEdit::SetViewType { view, kind: "list".into() },
                ]);
            }
            for edit in edits {
                let out = check(&text, edit.clone());
                let (removed, added) = diff(&text, &out);
                // the formulas of a thousand characters stay, unless the edit is about their line
                let formula_edit = matches!(edit, BaseEdit::SetFormula { .. } | BaseEdit::RenameFormula { .. });
                if !formula_edit {
                    for l in &long {
                        assert!(out.lines().any(|o| o == *l) || matches!(edit, BaseEdit::DeleteView { .. } | BaseEdit::SetViewFilters { .. } | BaseEdit::SetFilters { .. }), "{}: {edit:?} lost a long line", f.path().display());
                    }
                }
                // an edit of a formula changes one line (a rename also the lines that name it)
                if let BaseEdit::SetFormula { .. } = &edit {
                    assert!(removed.len() <= 1 && added.len() == 1, "{edit:?}: {removed:?}");
                }
                // no edit rewrites the whole file
                assert!(removed.len() + added.len() < text.lines().count(), "{}: {edit:?}", f.path().display());
                // the options of the plugin views survive the edits that are not about them
                if !matches!(edit, BaseEdit::DeleteView { .. } | BaseEdit::DuplicateView { .. }) {
                    for k in ["hideEmptyColumns", "showScheduled", "calendarView", "collapsedColumns"] {
                        assert_eq!(text.matches(k).count(), out.matches(k).count(), "{k} {edit:?}");
                    }
                }
            }
            count += 1;
        }
        assert!(count > 0);
    }
}
