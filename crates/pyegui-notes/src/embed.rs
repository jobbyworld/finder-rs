//! The sub documents of Obsidian: `![[note]]`, `![[note#Heading]]`, `![[note#^block]]`, `![[image.png|300]]`, in
//! **read only**, and the links `[[note]]`, `[[note|alias]]`, `[[note#Heading]]`.
//!
//! - [`parse`] cuts the body of a note into pieces of markdown and embeds, in order; [`links`] lists the links. A
//!   `![[...]]` in a fenced code block or in inline code is not an embed (see [`code_mask`]).
//! - [`VaultIndex`] knows the files of a vault by name (no folder, no `.md`, no case, no accents), like Obsidian:
//!   with two files of one name the nearest to the current file wins, and a target with a folder (`dir/note`) is
//!   accepted. It is built from a folder ([`VaultIndex::scan`]) or from a list of files, and read again with
//!   [`VaultIndex::refresh`].
//! - [`section`] and [`block`] cut a note: from a heading to the next heading of the same level or above, or the
//!   paragraph or list item that ends with `^id` (headings in code blocks are ignored).
//! - [`resolve`] turns a body into [`Chunk`]s: markdown, embedded notes (resolved again, to a depth of
//!   [`MAX_DEPTH`], with a chain of the notes being embedded so that a cycle stops), images, files, bases, and the
//!   embeds that cannot be shown (missing, circular, too deep). A PDF is never drawn: it is a link to the file. A
//!   `.base` is a [`Chunk::Base`] that the app draws itself (see `note_view::NoteBodyOptions::base_renderer`).
//! - [`body_with_front`] puts an edited body back under the front matter the note had.
//!
//! No file is written here. The files read are the notes that are embedded (`resolve` with [`read_text`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::frontmatter;

/// How many folders down a vault is walked
pub const MAX_SCAN_DEPTH: usize = 16;
/// How many files an index keeps
pub const MAX_SCAN_ENTRIES: usize = 20_000;

/// The default depth of the embeds of embeds
pub const MAX_DEPTH: usize = 5;

// ---- text without accents or case

/// A name as the index compares it: lower case, without accents, and the same whether the accents are single
/// characters (NFC) or a letter and a combining mark (NFD, what some file systems give)
pub fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
            'ñ' | 'ń' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' => 'o',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
            'ý' | 'ÿ' => 'y',
            'š' | 'ś' => 's',
            'ž' | 'ź' | 'ż' => 'z',
            other => other,
        })
        .collect()
}

// ---- code

/// For each byte of `text`, whether it is in a fenced code block (the fences included), in an indented code block
/// (4 spaces or a tab, after a blank line, not in a list) or in inline code on one line. What is in code is not an
/// embed, not a link and not a url.
pub fn code_mask(text: &str) -> Vec<bool> {
    let mut mask = vec![false; text.len()];
    let mut fence: Option<(char, usize)> = None;
    let mut at = 0;
    // indented code: the line before is blank (or this is the first), the last block started is not a list item
    let mut prev_blank = true;
    let mut in_list = false;
    let mut code_open = false;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let body = line.trim_end_matches(['\n', '\r']);
        let indent = body.len() - body.trim_start_matches(' ').len();
        let rest = &body[indent..];
        let run = |c: char| rest.chars().take_while(|x| *x == c).count();
        if let Some((c, n)) = fence {
            prev_blank = false;
            code_open = false;
            for m in &mut mask[start..at] {
                *m = true;
            }
            if indent < 4 && run(c) >= n && rest.trim_start_matches(c).trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if body.trim().is_empty() {
            prev_blank = true;
            continue;
        }
        let indented = indent >= 4 || body.starts_with('\t');
        if indented {
            if code_open || (prev_blank && !in_list) {
                code_open = true;
                for m in &mut mask[start..at] {
                    *m = true;
                }
                prev_blank = false;
                continue;
            }
        } else {
            code_open = false;
            if is_list_item(body) {
                in_list = true;
            } else if prev_blank {
                in_list = false;
            }
        }
        prev_blank = false;
        if indent < 4 {
            for c in ['`', '~'] {
                let n = run(c);
                if n >= 3 && !(c == '`' && rest[n..].contains('`')) {
                    fence = Some((c, n));
                    for m in &mut mask[start..at] {
                        *m = true;
                    }
                    break;
                }
            }
            if fence.is_some() {
                continue;
            }
        }
        // inline code: a run of backticks up to the next run of the same length, on the line
        let bytes = body.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'`' {
                i += 1;
                continue;
            }
            let n = bytes[i..].iter().take_while(|b| **b == b'`').count();
            let mut j = i + n;
            let mut closing = None;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let m = bytes[j..].iter().take_while(|b| **b == b'`').count();
                    if m == n {
                        closing = Some(j + m);
                        break;
                    }
                    j += m;
                } else {
                    j += 1;
                }
            }
            match closing {
                Some(end) => {
                    for m in &mut mask[start + i..start + end] {
                        *m = true;
                    }
                    i = end;
                }
                None => i += n,
            }
        }
    }
    mask
}

// ---- links and embeds

/// What a link or an embed points at: `name#Heading`, `name#^block`
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Target {
    /// the note or file as written (a folder and an extension are allowed); empty for `[[#Heading]]` (this note)
    pub name: String,
    pub heading: Option<String>,
    pub block: Option<String>,
}

impl Target {
    /// `name`, `name#Heading` or `name#^block`, as written
    pub fn text(&self) -> String {
        let mut s = self.name.clone();
        if let Some(h) = &self.heading {
            s.push('#');
            s.push_str(h);
        } else if let Some(b) = &self.block {
            s.push_str("#^");
            s.push_str(b);
        }
        s
    }

    /// The anchor as the apps are given it: the heading, `^id` for a block, None for none
    pub fn anchor(&self) -> Option<String> {
        self.heading.clone().or_else(|| self.block.as_ref().map(|b| format!("^{b}")))
    }
}

/// `![[target|...]]`
#[derive(Clone, PartialEq, Debug)]
pub struct Embed {
    pub target: Target,
    /// `|300` or `|300x200`: the size of an image
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// the text after the bar when it is not a size
    pub alt: Option<String>,
    /// byte range of `![[...]]` in the text
    pub range: (usize, usize),
}

/// `[[target]]`, `[[target|alias]]`
#[derive(Clone, PartialEq, Debug)]
pub struct WikiLink {
    pub target: Target,
    pub alias: Option<String>,
    /// byte range of `[[...]]` in the text
    pub range: (usize, usize),
}

impl WikiLink {
    /// What the link shows: the alias, else the target (`note > Heading`)
    pub fn label(&self) -> String {
        match &self.alias {
            Some(a) if !a.is_empty() => a.clone(),
            _ => label_of(&self.target),
        }
    }
}

fn label_of(t: &Target) -> String {
    match (&t.heading, &t.block) {
        (Some(h), _) if t.name.is_empty() => h.clone(),
        (Some(h), _) => format!("{} > {}", t.name, h),
        (None, Some(_)) if t.name.is_empty() => String::new(),
        (None, Some(_)) => t.name.clone(),
        _ => t.name.clone(),
    }
}

/// A piece of a body
#[derive(Clone, PartialEq, Debug)]
pub enum Piece {
    Text(String),
    Embed(Embed),
}

struct Token {
    start: usize,
    end: usize,
    embed: bool,
    target: Target,
    /// what follows the first bar
    extra: Option<String>,
}

fn parse_target(inner: &str) -> (Target, Option<String>) {
    // a bar written `\|` (in a table) is a bar
    let (head, extra) = match inner.find('|') {
        Some(i) => (inner[..i].trim_end_matches('\\'), Some(inner[i + 1..].to_owned())),
        None => (inner, None),
    };
    let (name, anchor) = match head.find('#') {
        Some(i) => (&head[..i], Some(&head[i + 1..])),
        None => (head, None),
    };
    let mut target = Target { name: name.trim().to_owned(), ..Target::default() };
    if let Some(a) = anchor {
        let a = a.trim();
        // `note#Heading#^block` keeps the block
        if let Some(b) = a.strip_prefix('^') {
            target.block = Some(b.trim().to_owned());
        } else if let Some((h, b)) = a.split_once("#^") {
            target.heading = Some(h.trim().to_owned());
            target.block = Some(b.trim().to_owned());
        } else if !a.is_empty() {
            target.heading = Some(a.to_owned());
        }
    }
    (target, extra)
}

fn scan(text: &str) -> Vec<Token> {
    let mask = code_mask(text);
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] != b'[' || bytes[i + 1] != b'[' || mask[i] {
            i += 1;
            continue;
        }
        let line_end = text[i..].find('\n').map_or(text.len(), |n| i + n);
        let Some(close) = text[i + 2..line_end].find("]]") else {
            i += 2;
            continue;
        };
        let inner = &text[i + 2..i + 2 + close];
        let end = i + 2 + close + 2;
        if inner.trim().is_empty() || inner.contains("[[") {
            i += 2;
            continue;
        }
        let embed = i > 0 && bytes[i - 1] == b'!' && !mask[i - 1];
        let (target, extra) = parse_target(inner);
        out.push(Token { start: if embed { i - 1 } else { i }, end, embed, target, extra });
        i = end;
    }
    out
}

fn parse_size(s: &str) -> Option<(u32, Option<u32>)> {
    let s = s.trim();
    match s.split_once(['x', 'X']) {
        Some((w, h)) => Some((w.parse().ok()?, Some(h.parse().ok()?))),
        None => Some((s.parse().ok()?, None)),
    }
}

/// Cuts a body into markdown and embeds, in order. The texts between the embeds are kept as they are (an embed
/// leaves no blank line behind), the empty ones are dropped.
pub fn parse(body: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut at = 0;
    for t in scan(body).into_iter().filter(|t| t.embed) {
        if t.start > at {
            pieces.push(Piece::Text(body[at..t.start].to_owned()));
        }
        let (mut width, mut height, mut alt) = (None, None, None);
        for part in t.extra.as_deref().unwrap_or("").split('|') {
            if let Some((w, h)) = parse_size(part) {
                width = Some(w);
                height = h;
            } else if !part.trim().is_empty() && alt.is_none() {
                alt = Some(part.trim().to_owned());
            }
        }
        pieces.push(Piece::Embed(Embed { target: t.target, width, height, alt, range: (t.start, t.end) }));
        at = t.end;
    }
    if at < body.len() {
        pieces.push(Piece::Text(body[at..].to_owned()));
    }
    pieces
}

/// The links `[[...]]` of a text (not the embeds), in order
pub fn links(text: &str) -> Vec<WikiLink> {
    scan(text)
        .into_iter()
        .filter(|t| !t.embed)
        .map(|t| {
            let alias = t.extra.map(|e| e.trim().to_owned()).filter(|e| !e.is_empty());
            WikiLink { target: t.target, alias, range: (t.start, t.end) }
        })
        .collect()
}

fn pct_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The scheme of the markdown links that [`linkify`] writes for the links `[[...]]`
pub const WIKI_SCHEME: &str = "pyegui-wiki:";

/// The text with each link `[[target|alias]]` written as a markdown link `[alias](pyegui-wiki:...)` (what is in
/// code is left alone), so that the markdown viewer shows it and gives its url back when it is clicked; read the
/// url with [`wiki_target`]
pub fn linkify(text: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for l in links(text) {
        out.push_str(&text[at..l.range.0]);
        let label = l.label().replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]");
        let label = if label.is_empty() { "#".to_owned() } else { label };
        out.push_str(&format!("[{label}]({WIKI_SCHEME}{})", pct_encode(&l.target.text())));
        at = l.range.1;
    }
    out.push_str(&text[at..]);
    autolink(&out)
}

/// The text with each bare url (`https://...`, `http://...`, `www...`, `mailto:...`) written as `[url](url)`, as
/// Obsidian shows it. Left alone: code (fenced or inline), the links `[a](url)` and their label, the images
/// `![](url)`, the autolinks `<url>`, a url in an attribute (`href="..."`); the punctuation that ends a sentence
/// (`.`, `,`, `)`...) is not part of the url.
pub fn autolink(text: &str) -> String {
    // (the url stops at a `|`: `|https://x|` in a table keeps its bars)
    let mask = code_mask(text);
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize; // `[` open on the text: a label
    let mut i = 0;
    let mut last = 0;
    while i < text.len() {
        let c = text[i..].chars().next().unwrap();
        let n = c.len_utf8();
        if mask[i] {
            i += n;
            continue;
        }
        match c {
            '\\' => {
                i += n + text[i + n..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            // a `[` that is not closed on its line does not hold back the rest of the text
            '\n' => depth = 0,
            '[' if is_reference_definition(text, i) => {
                // `[a]: https://x` is the definition of a reference, not a text
                i += text[i..].find('\n').unwrap_or(text.len() - i);
                continue;
            }
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                // `](target)`: the target is not text
                if text[i + 1..].starts_with('(') {
                    let mut d = 0;
                    let mut j = i + 1;
                    for (k, ch) in text[i + 1..].char_indices() {
                        match ch {
                            '(' => d += 1,
                            ')' => {
                                d -= 1;
                                if d == 0 {
                                    j = i + 1 + k;
                                    break;
                                }
                            }
                            '\n' => break,
                            _ => {}
                        }
                    }
                    i = j.max(i + 1);
                    continue;
                }
            }
            _ => {}
        }
        let rest = &text[i..];
        let start = ["https://", "http://", "mailto:", "www."]
            .iter()
            .any(|p| rest.len() >= p.len() && rest.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes()));
        let prev = text[..i].chars().next_back();
        if depth == 0 && start && prev.is_none_or(|p| !p.is_alphanumeric() && !matches!(p, '<' | '"' | '\'' | '=' | '/' | '@' | '.' | '-' | '_')) {
            let mut end = i + rest.find(|ch: char| ch.is_whitespace() || matches!(ch, '<' | '>' | '|')).unwrap_or(rest.len());
            // the end of a sentence or of a group is not the url
            loop {
                let u = &text[i..end];
                let Some(l) = u.chars().next_back() else { break };
                let strip = match l {
                    '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | '*' | '_' | ']' | '}' => true,
                    ')' => u.matches(')').count() > u.matches('(').count(),
                    _ => false,
                };
                if !strip {
                    break;
                }
                end -= l.len_utf8();
            }
            let u = &text[i..end];
            // a scheme or `www.` alone is not a link
            let scheme_only = u.ends_with("//") || u.len() <= 4 || u.eq_ignore_ascii_case("mailto:");
            if end > i && !scheme_only {
                out.push_str(&text[last..i]);
                let label = u.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]").replace('_', "\\_").replace('*', "\\*");
                let target = if u[..4].eq_ignore_ascii_case("www.") { format!("https://{u}") } else { u.to_owned() };
                out.push_str(&format!("[{label}]({target})"));
                last = end;
                i = end;
                continue;
            }
        }
        i += n;
    }
    out.push_str(&text[last..]);
    out
}

/// `[label]: target` at the start of a line (up to 3 spaces before), `at` being the `[`
fn is_reference_definition(text: &str, at: usize) -> bool {
    let line_start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let before = &text[line_start..at];
    if before.len() > 3 || !before.bytes().all(|b| b == b' ') {
        return false;
    }
    let rest = &text[at + 1..];
    let line = rest.split('\n').next().unwrap_or("");
    line.find(']').is_some_and(|close| close > 0 && !line[..close].contains('[') && line[close + 1..].starts_with(':'))
}

/// The target of a url written by [`linkify`], None for another url
pub fn wiki_target(url: &str) -> Option<Target> {
    let rest = url.strip_prefix(WIKI_SCHEME)?;
    Some(parse_target(&pct_decode(rest)).0)
}

// ---- the index of a vault

/// The files of a vault by name
#[derive(Clone, Debug, Default)]
pub struct VaultIndex {
    root: Option<PathBuf>,
    files: Vec<PathBuf>,
    /// the path of each file, folded, with `/`, relative to the root
    rels: Vec<String>,
    /// folded file name (`note.md`, `photo.png`) and, for the notes, folded name without `.md`, to files
    names: HashMap<String, Vec<usize>>,
    generation: u64,
    vault: bool,
    truncated: bool,
    scanned: Option<std::time::Instant>,
}

impl VaultIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// The index of the files under `root`. A vault (a folder with a `.obsidian` folder) is walked down, up to
    /// [`MAX_SCAN_DEPTH`] folders and [`MAX_SCAN_ENTRIES`] files (see [`VaultIndex::truncated`]); the folders that
    /// start with a dot, `.obsidian` and `.trash` among them, are not walked. Any other folder is not a vault: only
    /// the files directly in it are indexed, so that a note in `~/Documents` does not walk the whole disk.
    pub fn scan(root: &Path) -> Self {
        let mut index = VaultIndex::default();
        index.set_root(root);
        index
    }

    /// An index of these files (paths under `root`), for an app that already has the list (a file watcher) and
    /// for tests
    pub fn from_files(root: &Path, files: Vec<PathBuf>) -> Self {
        let mut index = VaultIndex { root: Some(root.to_owned()), ..Default::default() };
        index.set_files(files);
        index
    }

    /// Walks `root` and builds the index again
    pub fn set_root(&mut self, root: &Path) {
        self.root = Some(root.to_owned());
        self.refresh();
    }

    /// Walks the root again (after files were added, renamed or removed). Without a root it does nothing. The
    /// `generation` changes only if the list of files changed
    pub fn refresh(&mut self) {
        let Some(root) = self.root.clone() else { return };
        self.vault = root.join(".obsidian").is_dir();
        let mut walker = Walker { files: Vec::new(), max_depth: if self.vault { MAX_SCAN_DEPTH } else { 0 }, truncated: false };
        walker.walk(&root, 0);
        self.truncated = walker.truncated;
        self.scanned = Some(std::time::Instant::now());
        self.set_files(walker.files);
    }

    /// [`refresh`](Self::refresh), unless the last walk was less than `min_interval` ago (1.5 s is what the apps
    /// use): for a caller that asks at every change of the folder. Returns whether it walked
    pub fn refresh_throttled(&mut self, min_interval: std::time::Duration) -> bool {
        if self.scanned.is_some_and(|t| t.elapsed() < min_interval) {
            return false;
        }
        self.refresh();
        true
    }

    /// The root is a vault (it has a `.obsidian` folder), so the whole tree was walked
    pub fn is_vault(&self) -> bool {
        self.vault
    }

    /// The walk stopped at [`MAX_SCAN_ENTRIES`] files: some files are not in the index
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Replaces the list of files
    pub fn set_files(&mut self, mut files: Vec<PathBuf>) {
        files.sort();
        if files == self.files && self.generation > 0 {
            return;
        }
        let root = self.root.clone();
        self.rels = files
            .iter()
            .map(|f| {
                let rel = root.as_ref().and_then(|r| f.strip_prefix(r).ok()).unwrap_or(f);
                fold(&rel.to_string_lossy().replace('\\', "/"))
            })
            .collect();
        self.names.clear();
        for (i, f) in files.iter().enumerate() {
            let Some(name) = f.file_name().map(|n| fold(&n.to_string_lossy())) else { continue };
            if name.ends_with(".md") {
                self.names.entry(name[..name.len() - 3].to_owned()).or_default().push(i);
            }
            self.names.entry(name).or_default().push(i);
        }
        self.files = files;
        self.generation += 1;
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Changes at each scan: what is cached from the index is stale when it changes
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The file a link `name` of the note `from` points at: the name without folder and extension for a note
    /// (`Note`), with its extension for another file (`photo.png`, `Sans titre.base`), a folder allowed
    /// (`dir/note`). Case and accents do not count. Of several files, the nearest to `from` (the most folders in
    /// common, then the shortest path)
    pub fn resolve(&self, name: &str, from: Option<&Path>) -> Option<&Path> {
        let q = fold(name.trim()).replace('\\', "/");
        let q = q.trim_start_matches('/');
        if q.is_empty() {
            return None;
        }
        let mut found: Vec<usize> = if q.contains('/') {
            let a = format!("/{q}");
            let b = format!("/{q}.md");
            (0..self.files.len())
                .filter(|&i| {
                    let r = &self.rels[i];
                    r == q || *r == format!("{q}.md") || r.ends_with(&a) || r.ends_with(&b)
                })
                .collect()
        } else {
            self.names.get(q).cloned().unwrap_or_default()
        };
        found.sort_unstable();
        found.dedup();
        found.into_iter().min_by_key(|&i| self.distance(i, from)).map(|i| self.files[i].as_path())
    }

    /// Lower is nearer: (negative common folders, folders, path)
    fn distance(&self, i: usize, from: Option<&Path>) -> (i64, usize, String) {
        let rel = &self.rels[i];
        let depth = rel.matches('/').count();
        let common = match (from, &self.root) {
            (Some(from), root) => {
                let from_rel = root.as_ref().and_then(|r| from.strip_prefix(r).ok()).unwrap_or(from);
                let from_rel = fold(&from_rel.to_string_lossy().replace('\\', "/"));
                let a: Vec<&str> = from_rel.split('/').collect();
                let b: Vec<&str> = rel.split('/').collect();
                let dirs = a.len().saturating_sub(1).min(b.len().saturating_sub(1));
                (0..dirs).take_while(|&k| a[k] == b[k]).count() as i64
            }
            _ => 0,
        };
        (-common, depth, rel.clone())
    }
}

struct Walker {
    files: Vec<PathBuf>,
    max_depth: usize,
    truncated: bool,
}

impl Walker {
    fn walk(&mut self, dir: &Path, depth: usize) {
        let Ok(read) = std::fs::read_dir(dir) else { return };
        for entry in read.flatten() {
            if self.files.len() >= MAX_SCAN_ENTRIES {
                self.truncated = true;
                return;
            }
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            match entry.file_type() {
                Ok(t) if t.is_dir() => {
                    if depth < self.max_depth {
                        self.walk(&path, depth + 1);
                    }
                }
                Ok(t) if t.is_file() => self.files.push(path),
                // a link: followed when it is a file
                Ok(_) if path.is_file() => self.files.push(path),
                _ => {}
            }
        }
    }
}

// ---- extraction

fn lines_of(text: &str) -> Vec<(usize, &str)> {
    let mut at = 0;
    text.split_inclusive('\n')
        .map(|l| {
            let start = at;
            at += l.len();
            (start, l.trim_end_matches(['\n', '\r']))
        })
        .collect()
}

/// `(level, title)` of an ATX heading line
fn heading_of(line: &str) -> Option<(usize, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let level = rest.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let after = &rest[level..];
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    Some((level, after.trim().trim_end_matches('#').trim_end()))
}

/// The section of `body` under the heading `heading` (case and accents do not count): the heading line and what
/// follows up to the next heading of the same level or above. A heading in a code block is not one. With a path
/// `A#B` the last title is looked for. None when there is no such heading.
pub fn section(body: &str, heading: &str) -> Option<String> {
    let want = fold(heading.rsplit('#').next().unwrap_or(heading).trim());
    let mask = code_mask(body);
    let lines = lines_of(body);
    let is_heading = |(start, line): &(usize, &str)| -> Option<(usize, String)> {
        let at = start + (line.len() - line.trim_start_matches(' ').len());
        if mask.get(at).copied().unwrap_or(false) {
            return None;
        }
        heading_of(line).map(|(l, t)| (l, fold(t)))
    };
    let (first, level) = lines.iter().enumerate().find_map(|(i, l)| match is_heading(l) {
        Some((level, title)) if title == want => Some((i, level)),
        _ => None,
    })?;
    let last = lines[first + 1..]
        .iter()
        .position(|l| matches!(is_heading(l), Some((lv, _)) if lv <= level))
        .map_or(lines.len(), |p| first + 1 + p);
    let text: Vec<&str> = lines[first..last].iter().map(|(_, l)| *l).collect();
    Some(text.join("\n").trim_end().to_owned())
}

/// `id` of a line that ends with ` ^id`, and the line without the marker
fn block_marker(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_end();
    let at = t.rfind('^')?;
    let id = &t[at + 1..];
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    if at > 0 && !t[..at].ends_with([' ', '\t']) {
        return None;
    }
    Some((id, t[..at].trim_end()))
}

fn is_list_item(line: &str) -> bool {
    let t = line.trim_start();
    let mut chars = t.chars();
    match chars.next() {
        Some('-' | '*' | '+') => chars.next().is_some_and(|c| c == ' ' || c == '\t'),
        Some(c) if c.is_ascii_digit() => {
            let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
            let rest = &t[digits..];
            (rest.starts_with(". ") || rest.starts_with(") ")) && digits < 10
        }
        _ => false,
    }
}

fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

/// The block of `body` that ends with the marker `^id`: the paragraph, or the list item with its sub items; the
/// marker alone on a line after a blank line is the block above it. The marker is not in the result. A marker in a
/// code block is not one.
pub fn block(body: &str, id: &str) -> Option<String> {
    let id = id.trim().trim_start_matches('^');
    let mask = code_mask(body);
    let lines = lines_of(body);
    let i = lines.iter().position(|(start, line)| {
        !mask.get(*start).copied().unwrap_or(false) && block_marker(line).is_some_and(|(found, _)| found == id)
    })?;
    let (_, marker_line) = lines[i];
    let (_, before) = block_marker(marker_line)?;
    let blank = |l: &str| l.trim().is_empty();
    let masked = |k: usize| mask.get(lines[k].0).copied().unwrap_or(false);
    let mut out: Vec<String>;
    if before.trim().is_empty() {
        // the marker alone: the block above (after one blank line, if any)
        let mut end = i;
        while end > 0 && blank(lines[end - 1].1) {
            end -= 1;
        }
        if end == 0 {
            return None;
        }
        let mut start = end - 1;
        while start > 0 && !blank(lines[start - 1].1) && !masked(start - 1) {
            start -= 1;
        }
        out = lines[start..end].iter().map(|(_, l)| (*l).to_owned()).collect();
    } else if is_list_item(before) {
        let base = indent_of(before);
        let mut end = i + 1;
        while end < lines.len() && !blank(lines[end].1) && indent_of(lines[end].1) > base {
            end += 1;
        }
        out = lines[i..end].iter().map(|(_, l)| (*l).to_owned()).collect();
        out[0] = before.to_owned();
    } else {
        let mut start = i;
        while start > 0
            && !blank(lines[start - 1].1)
            && !masked(start - 1)
            && heading_of(lines[start - 1].1).is_none()
        {
            start -= 1;
        }
        out = lines[start..=i].iter().map(|(_, l)| (*l).to_owned()).collect();
        *out.last_mut()? = before.to_owned();
    }
    Some(out.join("\n"))
}

// ---- resolution

/// What an embed became
#[derive(Clone, PartialEq, Debug)]
pub enum Chunk {
    Markdown(String),
    /// an embedded note (or a section or a block of it), its content resolved again
    Note { target: Target, path: PathBuf, title: String, chunks: Vec<Chunk> },
    Image { path: PathBuf, width: Option<u32>, height: Option<u32>, alt: Option<String> },
    /// a PDF (`pdf` is true) or another file: drawn as a link to the file
    File { path: PathBuf, name: String, pdf: bool },
    /// a `.base`: the frame "Base: name", to be drawn by the app (the rendering of the bases is not here)
    Base { path: PathBuf, name: String },
    /// the note is already being embedded above this one
    Circular { name: String },
    /// no such file, heading or block
    Missing { name: String },
    /// more than the depth allowed
    TooDeep { name: String, path: PathBuf },
}

/// Reads a text file; None if it cannot be read
pub fn read_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn ext_of(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn is_image(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "avif")
}

fn stem_of(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// How much a resolution may read: the notes embedded (every expansion counts, also of a note read before) and
/// the bytes of their text. Beyond it the embeds that are left become [`Chunk::TooDeep`]
pub const MAX_EMBED_FILES: usize = 200;
pub const MAX_EMBED_BYTES: usize = 2_000_000;

/// The texts of the notes read by [`resolve_cached`], kept with the modification time of their file: a file that
/// did not change is not read again by the next resolution. Keep one per view
#[derive(Default)]
pub struct ReadCache {
    files: HashMap<PathBuf, (Option<std::time::SystemTime>, Option<String>)>,
}

impl ReadCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn get(&mut self, path: &Path, read: &dyn Fn(&Path) -> Option<String>) -> Option<String> {
        let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if mtime.is_some() {
            if let Some((t, text)) = self.files.get(path) {
                if *t == mtime {
                    return text.clone();
                }
            }
        }
        let text = read(path);
        if mtime.is_some() {
            self.files.insert(path.to_owned(), (mtime, text.clone()));
        }
        text
    }

    /// Forgets every text
    pub fn clear(&mut self) {
        self.files.clear();
    }
}

struct Budget {
    files: usize,
    bytes: usize,
}

/// Turns the body of the note `from` into chunks: the markdown as it is, each `![[...]]` resolved in `index`.
/// `max_depth` is how many notes can be embedded in one another (`MAX_DEPTH`); `read` gives the text of a note.
/// At most [`MAX_EMBED_FILES`] notes and [`MAX_EMBED_BYTES`] bytes are read.
pub fn resolve(body: &str, from: &Path, index: &VaultIndex, max_depth: usize, read: &dyn Fn(&Path) -> Option<String>) -> Vec<Chunk> {
    resolve_cached(body, from, index, max_depth, read, &mut ReadCache::new())
}

/// [`resolve`] with a [`ReadCache`] that is kept between the resolutions
pub fn resolve_cached(body: &str, from: &Path, index: &VaultIndex, max_depth: usize, read: &dyn Fn(&Path) -> Option<String>, cache: &mut ReadCache) -> Vec<Chunk> {
    let mut chain = vec![(from.to_owned(), String::new())];
    let mut budget = Budget { files: 0, bytes: 0 };
    resolve_in(body, from, index, 0, max_depth, &mut chain, read, cache, &mut budget)
}

#[allow(clippy::too_many_arguments)]
fn resolve_in(
    body: &str,
    from: &Path,
    index: &VaultIndex,
    depth: usize,
    max_depth: usize,
    chain: &mut Vec<(PathBuf, String)>,
    read: &dyn Fn(&Path) -> Option<String>,
    cache: &mut ReadCache,
    budget: &mut Budget,
) -> Vec<Chunk> {
    let mut out = Vec::new();
    for piece in parse(body) {
        let embed = match piece {
            Piece::Text(t) => {
                out.push(Chunk::Markdown(t));
                continue;
            }
            Piece::Embed(e) => e,
        };
        let shown = embed.target.text();
        let this_note = embed.target.name.is_empty();
        let path = if this_note { Some(from.to_owned()) } else { index.resolve(&embed.target.name, Some(from)).map(Path::to_owned) };
        let Some(path) = path else {
            out.push(Chunk::Missing { name: shown });
            continue;
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = ext_of(&path);
        if is_image(&ext) {
            out.push(Chunk::Image { path, width: embed.width, height: embed.height, alt: embed.alt });
        } else if ext == "pdf" {
            out.push(Chunk::File { path, name, pdf: true });
        } else if ext == "base" {
            out.push(Chunk::Base { path, name: stem_of(&path_name(&name)) });
        } else if ext != "md" && !ext.is_empty() {
            out.push(Chunk::File { path, name, pdf: false });
        } else {
            let key = (path.clone(), embed.target.anchor().unwrap_or_default());
            if chain.contains(&key) {
                out.push(Chunk::Circular { name: shown });
                continue;
            }
            if depth + 1 > max_depth || budget.files >= MAX_EMBED_FILES || budget.bytes >= MAX_EMBED_BYTES {
                out.push(Chunk::TooDeep { name: shown, path });
                continue;
            }
            // this note: the text being resolved is the body given; another: the file
            let text = if this_note { Some(body.to_owned()) } else { cache.get(&path, read).map(|t| frontmatter::split(&t).body.to_owned()) };
            let content = text.and_then(|t| match (&embed.target.heading, &embed.target.block) {
                (Some(h), _) => section(&t, h),
                (None, Some(b)) => block(&t, b),
                _ => Some(t),
            });
            let Some(content) = content else {
                out.push(Chunk::Missing { name: shown });
                continue;
            };
            budget.files += 1;
            budget.bytes += content.len();
            chain.push(key);
            let chunks = resolve_in(&content, &path, index, depth + 1, max_depth, chain, read, cache, budget);
            chain.pop();
            let title = match embed.target.anchor() {
                Some(a) => format!("{} > {}", stem_of(&path), a),
                None => stem_of(&path),
            };
            out.push(Chunk::Note { target: embed.target, path, title, chunks });
        }
    }
    out
}

fn path_name(name: &str) -> PathBuf {
    PathBuf::from(name)
}

// ---- the name of a note to create

const NAME_FORBIDDEN: &str = "\\:*?\"<>|#^[]";
const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

fn reserved(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").trim_end().to_uppercase();
    RESERVED.contains(&stem.as_str())
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

/// The name of a note to create, from the target of a link (`Note`, `dossier/Note`, `Note.md`): `(folder, file)`
/// with the folder as written with `/` (None when there is none) and the file with its `.md`. The characters a file
/// name cannot have (`\ : * ? " < > | # ^ [ ]` and the control characters) are dropped, a space or dot at the end
/// of a part too. None (refused) for a name that is empty or `.md` alone, a part that is `.` or `..`, or a name
/// that Windows reserves (CON, PRN, AUX, NUL, COM1-9, LPT1-9, with or without an extension).
///
/// It only cleans the name: the caller puts the folder under the vault, keeps the result under it (links
/// followed) and never writes over a file.
pub fn sanitize_note_name(name: &str) -> Option<(Option<String>, String)> {
    let raw: Vec<String> = name.replace('\\', "/").split('/').map(|p| p.trim().to_owned()).collect();
    if raw.iter().any(|p| p == ".." || p == ".") {
        return None;
    }
    let mut parts: Vec<String> = raw
        .into_iter()
        .filter(|p| !p.is_empty())
        .map(|p| p.chars().filter(|c| !NAME_FORBIDDEN.contains(*c) && (*c as u32) >= 32).collect::<String>().trim().trim_end_matches(['.', ' ']).to_owned())
        .filter(|p| !p.is_empty())
        .collect();
    let mut file = parts.pop()?;
    if file.to_lowercase().ends_with(".md") {
        file.truncate(file.len() - 3);
        file = file.trim_end_matches(['.', ' ']).to_owned();
    }
    if file.is_empty() || parts.iter().chain([&file]).any(|p| reserved(p)) {
        return None;
    }
    file.push_str(".md");
    Some(((!parts.is_empty()).then(|| parts.join("/")), file))
}

// ---- writing a body back

/// The text of a note with its body replaced: the front matter of `original` as it is (byte for byte, the line
/// endings too) followed by `new_body`. A note that uses CRLF keeps it: the line endings of a `new_body` that has
/// none but LF are written CRLF. A note without front matter is `new_body` alone.
///
/// Nothing is written here. The app that saves the text keeps the guards of the properties: read the file twice
/// and write nothing if the two reads differ, write nothing if the file reads empty, write through a temporary
/// file next to the note, and bind the pending change to the path of its note.
pub fn body_with_front(original: &str, new_body: &str) -> String {
    let split = frontmatter::split(original);
    let head = &original[..original.len() - split.body.len()];
    let crlf = original.contains("\r\n");
    let body = if crlf && !new_body.contains("\r\n") { new_body.replace('\n', "\r\n") } else { new_body.to_owned() };
    let mut out = String::with_capacity(head.len() + body.len() + 2);
    out.push_str(head);
    if split.front.is_some() && !head.is_empty() && !head.ends_with('\n') && !body.is_empty() {
        out.push_str(if crlf { "\r\n" } else { "\n" });
    }
    out.push_str(&body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn embeds(body: &str) -> Vec<Embed> {
        parse(body).into_iter().filter_map(|p| if let Piece::Embed(e) = p { Some(e) } else { None }).collect()
    }

    #[test]
    fn parses_the_forms_of_an_embed() {
        let e = embeds("a ![[n]] b ![[n#Titre]] ![[n#^b1]] ![[img.png|300]] ![[img.png|300x200]] ![[img.png|alt|120]]");
        assert_eq!(e.len(), 6);
        assert_eq!(e[0].target, Target { name: "n".into(), ..Default::default() });
        assert_eq!(e[1].target.heading.as_deref(), Some("Titre"));
        assert_eq!(e[2].target.block.as_deref(), Some("b1"));
        assert_eq!((e[3].width, e[3].height), (Some(300), None));
        assert_eq!((e[4].width, e[4].height), (Some(300), Some(200)));
        assert_eq!((e[5].width, e[5].alt.as_deref()), (Some(120), Some("alt")));
    }

    #[test]
    fn pieces_keep_the_order_and_the_text() {
        let p = parse("avant\n![[a]]\napres ![[b]]");
        assert_eq!(p.len(), 4);
        assert_eq!(p[0], Piece::Text("avant\n".into()));
        assert!(matches!(&p[1], Piece::Embed(e) if e.target.name == "a"));
        assert_eq!(p[2], Piece::Text("\napres ".into()));
        assert!(parse("").is_empty());
    }

    #[test]
    fn no_embed_in_code() {
        let body = "```\n![[a]]\n```\n`![[b]]` ![[c]]\n``x ![[d]] ``\n~~~md\n![[e]]\n~~~\n![[f]]";
        let names: Vec<String> = embeds(body).into_iter().map(|e| e.target.name).collect();
        assert_eq!(names, ["c", "f"]);
        assert_eq!(links("`[[a]]` [[b]]").len(), 1);
    }

    #[test]
    fn links_with_alias_and_anchor() {
        let l = links("voir [[Note|le texte]], [[Note#Titre]], [[#Ici]] et ![[Embed]] [[ ]] [[a\nb]]");
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].alias.as_deref(), Some("le texte"));
        assert_eq!(l[0].label(), "le texte");
        assert_eq!(l[1].target.heading.as_deref(), Some("Titre"));
        assert_eq!(l[1].label(), "Note > Titre");
        assert_eq!(l[2].target.name, "");
        assert_eq!(l[2].label(), "Ici");
    }

    #[test]
    fn autolink_bare_urls_only() {
        let t = autolink("Voir https://exemple.com/a_b, puis (http://x.org/p) et www.exemple.fr. Fin https://y.io/z).");
        assert_eq!(
            t,
            "Voir [https://exemple.com/a\\_b](https://exemple.com/a_b), puis ([http://x.org/p](http://x.org/p)) et [www.exemple.fr](https://www.exemple.fr). Fin [https://y.io/z](https://y.io/z))."
        );
        for same in [
            "[a](https://x.org) et ![i](https://x.org/i.png) et <https://x.org>",
            "`https://x.org` et\n```\nhttps://x.org\n```\n",
            "[voir https://x.org](https://x.org) <a href=\"https://x.org\">",
            "https:// seul et www. seul",
        ] {
            assert_eq!(autolink(same), same);
        }
        assert!(linkify("[[n]] https://x.org").ends_with("[https://x.org](https://x.org)"));
    }

    #[test]
    fn autolink_edge_cases() {
        // (a) a table keeps its bars
        assert_eq!(autolink("|https://x.org|b|"), "|[https://x.org](https://x.org)|b|");
        assert_eq!(autolink("| a | https://x.org/p |"), "| a | [https://x.org/p](https://x.org/p) |");
        // (b) a reference definition is left alone, the text after it is not
        let def = "[a]: https://x.org\n  [b]: <https://y.org> \"t\"\nvoir https://z.org";
        assert_eq!(autolink(def), "[a]: https://x.org\n  [b]: <https://y.org> \"t\"\nvoir [https://z.org](https://z.org)");
        // (c) an open `[` stops at the end of its line
        assert_eq!(autolink("un [crochet ouvert\nhttps://x.org"), "un [crochet ouvert\n[https://x.org](https://x.org)");
    }

    #[test]
    fn indented_code_is_code() {
        let t = "texte\n\n    ![[a]] [[b]] https://x.org\n    suite\n\n\tune tabulation [[c]]\n\n[[d]] fin";
        let m = code_mask(t);
        let at = |s: &str| t.find(s).unwrap();
        assert!(m[at("![[a]]")] && m[at("suite")] && m[at("[[c]]")]);
        assert!(!m[at("[[d]]")] && !m[at("texte")]);
        assert_eq!(embeds(t).len(), 0);
        assert_eq!(links(t).len(), 1);
        assert_eq!(autolink(t), t);
        // a blank line inside the block, a list and a paragraph that continues are not code
        let t = "    a\n\n    b [[x]]\n\n- item\n\n    suite de l'item [[y]]\n\npara\n    continue [[z]]\n";
        let names: Vec<String> = links(t).into_iter().map(|l| l.target.name).collect();
        assert_eq!(names, ["y", "z"]);
    }

    #[test]
    fn note_names_are_cleaned_or_refused() {
        let ok = |n: &str| sanitize_note_name(n);
        assert_eq!(ok("Ma note"), Some((None, "Ma note.md".into())));
        assert_eq!(ok("Ma note.MD"), Some((None, "Ma note.md".into())));
        assert_eq!(ok("dossier/sous\\Note"), Some((Some("dossier/sous".into()), "Note.md".into())));
        assert_eq!(ok("a:b*c?\"d<e>f|g#h^i[j]k"), Some((None, "abcdefghijk.md".into())));
        assert_eq!(ok("fin.. "), Some((None, "fin.md".into())));
        assert_eq!(ok(" /a//b "), Some((Some("a".into()), "b.md".into())));
        for bad in ["", "  ", ".md", " .MD", "..", ".", "a/../b", "./a", "a/..", "?*", "CON", "con.md", "Nul.txt", "COM1", "lpt9", "a/AUX/b", "PRN.x"] {
            assert_eq!(ok(bad), None, "{bad:?}");
        }
        assert!(ok("COM0").is_some() && ok("COM10").is_some() && ok("CONSOLE").is_some());
    }

    #[test]
    fn a_vault_is_walked_down_and_a_plain_folder_is_not() {
        let dir = std::env::temp_dir().join(format!("pyegui-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("plain/sub")).unwrap();
        std::fs::create_dir_all(dir.join("vault/.obsidian")).unwrap();
        std::fs::create_dir_all(dir.join("vault/a/b")).unwrap();
        std::fs::write(dir.join("plain/n.md"), "x").unwrap();
        std::fs::write(dir.join("plain/sub/deep.md"), "x").unwrap();
        std::fs::write(dir.join("vault/a/b/deep.md"), "x").unwrap();
        let plain = VaultIndex::scan(&dir.join("plain"));
        assert!(!plain.is_vault() && !plain.truncated());
        assert_eq!(plain.len(), 1);
        let vault = VaultIndex::scan(&dir.join("vault"));
        assert!(vault.is_vault());
        assert!(vault.resolve("deep", None).is_some());
        // nothing changed: the same generation, and a walk too soon is skipped
        let mut vault = vault;
        let g = vault.generation();
        vault.refresh();
        assert_eq!(vault.generation(), g);
        assert!(!vault.refresh_throttled(std::time::Duration::from_secs(60)));
        assert!(vault.refresh_throttled(std::time::Duration::ZERO));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_embeds_of_a_resolution_are_budgeted() {
        // a note that embeds the next one ten times, 6 levels: 10^k expansions without a budget
        let mut notes: Vec<(String, String)> = (0..6).map(|i| (format!("n{i}.md"), format!("{}", format!("![[n{}]]\n", i + 1).repeat(10)))).collect();
        notes.push(("n6.md".into(), "fin".into()));
        let refs: Vec<(&str, &str)> = notes.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let c = run(&refs, "n0.md", 8);
        fn count(c: &[Chunk]) -> (usize, usize) {
            c.iter().fold((0, 0), |(n, d), c| match c {
                Chunk::Note { chunks, .. } => { let (a, b) = count(chunks); (n + 1 + a, d + b) }
                Chunk::TooDeep { .. } => (n, d + 1),
                _ => (n, d),
            })
        }
        let (notes_read, cut) = count(&c);
        assert_eq!(notes_read, MAX_EMBED_FILES);
        assert!(cut > 0);
    }

    #[test]
    fn linkify_and_back() {
        let t = linkify("a [[Ma note#Un titre|alias]] b ``[[x]]`` ![[e]]");
        assert!(t.starts_with("a [alias](pyegui-wiki:"));
        assert!(t.contains("``[[x]]`` ![[e]]"));
        let url = t.split('(').nth(1).unwrap().split(')').next().unwrap();
        let target = wiki_target(url).unwrap();
        assert_eq!((target.name.as_str(), target.heading.as_deref()), ("Ma note", Some("Un titre")));
        assert!(wiki_target("https://x.org").is_none());
        let acc = wiki_target(&format!("{WIKI_SCHEME}{}", pct_encode("créez#^b-1"))).unwrap();
        assert_eq!((acc.name.as_str(), acc.block.as_deref()), ("créez", Some("b-1")));
    }

    fn index(files: &[&str]) -> VaultIndex {
        VaultIndex::from_files(Path::new("/v"), files.iter().map(|f| PathBuf::from(format!("/v/{f}"))).collect())
    }

    fn found(i: &VaultIndex, name: &str, from: &str) -> Option<String> {
        i.resolve(name, Some(Path::new(&format!("/v/{from}")))).map(|p| p.strip_prefix("/v").unwrap().to_string_lossy().into_owned())
    }

    #[test]
    fn index_names_case_accents_and_extensions() {
        let i = index(&["Ranger/Test de sous document.md", "créez un lien.md", "Sans titre.base", "img/Photo.PNG", "doc.pdf"]);
        assert_eq!(found(&i, "test DE sous document", "x.md").as_deref(), Some("Ranger/Test de sous document.md"));
        assert_eq!(found(&i, "Creez un lien", "x.md").as_deref(), Some("créez un lien.md"));
        // NFD: a letter and a combining accent
        assert_eq!(found(&i, "cre\u{301}ez un lien", "x.md").as_deref(), Some("créez un lien.md"));
        assert_eq!(found(&i, "créez un lien.md", "x.md").as_deref(), Some("créez un lien.md"));
        assert_eq!(found(&i, "Sans titre.base", "x.md").as_deref(), Some("Sans titre.base"));
        assert_eq!(found(&i, "Sans titre", "x.md"), None);
        assert_eq!(found(&i, "photo.png", "x.md").as_deref(), Some("img/Photo.PNG"));
        assert_eq!(found(&i, "doc.pdf", "x.md").as_deref(), Some("doc.pdf"));
        assert_eq!(found(&i, "absent", "x.md"), None);
        assert_eq!(found(&i, "", "x.md"), None);
    }

    #[test]
    fn index_duplicates_take_the_nearest_and_a_path_is_accepted() {
        let i = index(&["a/Note.md", "b/Note.md", "b/sub/Note.md", "Note.md", "c/x.md", "b/y.md"]);
        assert_eq!(found(&i, "note", "b/y.md").as_deref(), Some("b/Note.md"));
        assert_eq!(found(&i, "note", "a/z.md").as_deref(), Some("a/Note.md"));
        assert_eq!(found(&i, "note", "b/sub/z.md").as_deref(), Some("b/sub/Note.md"));
        // nothing in common: the shortest path
        assert_eq!(found(&i, "note", "c/x.md").as_deref(), Some("Note.md"));
        assert_eq!(found(&i, "b/sub/note", "a/z.md").as_deref(), Some("b/sub/Note.md"));
        assert_eq!(found(&i, "SUB/note.md", "a/z.md").as_deref(), Some("b/sub/Note.md"));
        assert_eq!(found(&i, "zz/note", "a/z.md"), None);
    }

    #[test]
    fn index_scan_and_refresh_on_disk() {
        let dir = std::env::temp_dir().join(format!("pyegui-embed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".obsidian")).unwrap();
        std::fs::create_dir_all(dir.join("d")).unwrap();
        std::fs::write(dir.join("d/a.md"), "x").unwrap();
        std::fs::write(dir.join(".obsidian/hidden.md"), "x").unwrap();
        let mut i = VaultIndex::scan(&dir);
        assert_eq!(i.len(), 1);
        assert!(i.resolve("hidden", None).is_none());
        let g = i.generation();
        std::fs::write(dir.join("b.md"), "x").unwrap();
        i.refresh();
        assert_eq!(i.len(), 2);
        assert!(i.generation() > g);
        assert!(i.resolve("b", None).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    const DOC: &str = "intro\n# A\ntexte a\n## A1\nsous\n```\n# pas un titre\n```\nencore\n## A2\nautre\n# B\ntexte b\n";

    #[test]
    fn section_goes_to_the_next_heading_of_the_same_level_or_above() {
        assert_eq!(section(DOC, "A").unwrap(), "# A\ntexte a\n## A1\nsous\n```\n# pas un titre\n```\nencore\n## A2\nautre");
        assert_eq!(section(DOC, "a1").unwrap(), "## A1\nsous\n```\n# pas un titre\n```\nencore");
        assert_eq!(section(DOC, "B").unwrap(), "# B\ntexte b");
        assert_eq!(section(DOC, "pas un titre"), None);
        assert_eq!(section(DOC, "Absent"), None);
        assert_eq!(section(DOC, "A#A2").unwrap(), "## A2\nautre");
        assert_eq!(section("# Été\nx", "ete").unwrap(), "# Été\nx");
    }

    #[test]
    fn block_paragraph_list_item_and_marker_alone() {
        let body = "# T\n\npremier\nparagraphe ^p1\n\n- un\n- deux ^l2\n  - fils\n  - fils 2\n- trois\n\n> citation\n\n^q1\n\n```\nx ^code\n```\n";
        assert_eq!(block(body, "p1").unwrap(), "premier\nparagraphe");
        assert_eq!(block(body, "^p1").unwrap(), "premier\nparagraphe");
        assert_eq!(block(body, "l2").unwrap(), "- deux\n  - fils\n  - fils 2");
        assert_eq!(block(body, "q1").unwrap(), "> citation");
        assert_eq!(block(body, "code"), None);
        assert_eq!(block(body, "nope"), None);
        assert_eq!(block("a ^x1\n", "x1").unwrap(), "a");
        assert_eq!(block("un^x1\n", "x1"), None);
    }

    /// An in-memory vault
    fn vault(notes: &[(&str, &str)]) -> (VaultIndex, HashMap<PathBuf, String>) {
        let names: Vec<&str> = notes.iter().map(|n| n.0).collect();
        let map = notes.iter().map(|(n, t)| (PathBuf::from(format!("/v/{n}")), (*t).to_owned())).collect();
        (index(&names), map)
    }

    fn run(notes: &[(&str, &str)], from: &str, max: usize) -> Vec<Chunk> {
        let (i, map) = vault(notes);
        let read = |p: &Path| map.get(p).cloned();
        let text = map[&PathBuf::from(format!("/v/{from}"))].clone();
        resolve(frontmatter::split(&text).body, Path::new(&format!("/v/{from}")), &i, max, &read)
    }

    #[test]
    fn embeds_notes_sections_and_blocks_without_front_matter() {
        let c = run(
            &[("a.md", "![[b]]\n![[b#Deux]]\n![[b#^id]]"), ("b.md", "---\ntags: [x]\n---\n# Un\ntexte\n# Deux\nsuite ^id\n")],
            "a.md",
            MAX_DEPTH,
        );
        let notes: Vec<&Chunk> = c.iter().filter(|c| matches!(c, Chunk::Note { .. })).collect();
        assert_eq!(notes.len(), 3);
        let Chunk::Note { chunks, title, .. } = notes[0] else { unreachable!() };
        assert_eq!(title, "b");
        assert_eq!(chunks, &vec![Chunk::Markdown("# Un\ntexte\n# Deux\nsuite ^id\n".into())]);
        let Chunk::Note { chunks, title, .. } = notes[1] else { unreachable!() };
        assert_eq!(title, "b > Deux");
        assert_eq!(chunks, &vec![Chunk::Markdown("# Deux\nsuite ^id".into())]);
        let Chunk::Note { chunks, .. } = notes[2] else { unreachable!() };
        assert_eq!(chunks, &vec![Chunk::Markdown("suite".into())]);
    }

    #[test]
    fn a_cycle_is_cut() {
        let c = run(&[("a.md", "![[b]]"), ("b.md", "x ![[a]]")], "a.md", MAX_DEPTH);
        let Chunk::Note { chunks, .. } = &c[0] else { panic!("{c:?}") };
        assert!(chunks.contains(&Chunk::Circular { name: "a".into() }), "{chunks:?}");
        let c = run(&[("a.md", "![[a]]")], "a.md", MAX_DEPTH);
        assert_eq!(c, vec![Chunk::Circular { name: "a".into() }]);
        // a section of itself is not a cycle until it contains itself
        let c = run(&[("a.md", "# T\nx\n# U\n![[#T]]")], "a.md", MAX_DEPTH);
        assert!(matches!(&c[1], Chunk::Note { chunks, .. } if matches!(chunks[0], Chunk::Markdown(_))));
    }

    #[test]
    fn missing_target_heading_or_block() {
        let c = run(&[("a.md", "![[nope]] ![[b#Absent]] ![[b#^zz]]"), ("b.md", "# T\n")], "a.md", MAX_DEPTH);
        let missing: Vec<&Chunk> = c.iter().filter(|c| matches!(c, Chunk::Missing { .. })).collect();
        assert_eq!(missing.len(), 3);
        assert_eq!(missing[0], &Chunk::Missing { name: "nope".into() });
        assert_eq!(missing[1], &Chunk::Missing { name: "b#Absent".into() });
        assert_eq!(missing[2], &Chunk::Missing { name: "b#^zz".into() });
    }

    #[test]
    fn depth_is_limited() {
        let notes: Vec<(String, String)> = (0..8).map(|i| (format!("n{i}.md"), format!("niveau {i} ![[n{}]]", i + 1))).collect();
        let refs: Vec<(&str, &str)> = notes.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let mut depth = 0;
        let mut chunks = run(&refs, "n0.md", 3);
        loop {
            let Some(Chunk::Note { chunks: inner, .. }) = chunks.iter().find(|c| matches!(c, Chunk::Note { .. })).cloned() else {
                break;
            };
            depth += 1;
            chunks = inner;
        }
        assert_eq!(depth, 3);
        assert!(matches!(chunks.last(), Some(Chunk::TooDeep { name, .. }) if name == "n4"), "{chunks:?}");
    }

    #[test]
    fn pdf_is_a_link_images_and_bases_are_chunks() {
        let c = run(
            &[("a.md", "![[x.pdf]]\n![[p.png|300]]\n![[Sans titre.base]]\n![[f.zip]]"), ("x.pdf", ""), ("p.png", ""), ("Sans titre.base", ""), ("f.zip", "")],
            "a.md",
            MAX_DEPTH,
        );
        let kinds: Vec<&Chunk> = c.iter().filter(|c| !matches!(c, Chunk::Markdown(_))).collect();
        assert_eq!(kinds[0], &Chunk::File { path: "/v/x.pdf".into(), name: "x.pdf".into(), pdf: true });
        assert_eq!(kinds[1], &Chunk::Image { path: "/v/p.png".into(), width: Some(300), height: None, alt: None });
        assert_eq!(kinds[2], &Chunk::Base { path: "/v/Sans titre.base".into(), name: "Sans titre".into() });
        assert_eq!(kinds[3], &Chunk::File { path: "/v/f.zip".into(), name: "f.zip".into(), pdf: false });
    }

    #[test]
    fn body_with_front_keeps_the_front_matter_and_crlf() {
        let lf = "---\ntags: [a]\n---\nancien\n";
        assert_eq!(body_with_front(lf, "nouveau\n"), "---\ntags: [a]\n---\nnouveau\n");
        let crlf = "---\r\ntags: [a]\r\n# c\r\n---\r\nancien\r\n";
        assert_eq!(body_with_front(crlf, "un\ndeux\n"), "---\r\ntags: [a]\r\n# c\r\n---\r\nun\r\ndeux\r\n");
        assert_eq!(body_with_front(crlf, "un\r\ndeux\n"), "---\r\ntags: [a]\r\n# c\r\n---\r\nun\r\ndeux\n");
        assert_eq!(body_with_front("sans\nfront\n", "autre\n"), "autre\n");
        assert_eq!(body_with_front("a\r\nb\r\n", "x\ny"), "x\r\ny");
        assert_eq!(body_with_front("", "x"), "x");
        // the closing fence is the last line, with no line ending
        assert_eq!(body_with_front("---\na: 1\n---", "corps"), "---\na: 1\n---\ncorps");
        assert_eq!(body_with_front("---\na: 1\n---", ""), "---\na: 1\n---");
        // a body that is split and put back is the same text
        let s = frontmatter::split(crlf);
        assert_eq!(body_with_front(crlf, s.body), crlf);
    }

    #[test]
    fn the_notes_of_the_test_vault() {
        let vault = Path::new("/Users/ubiqus/Documents/Obsidian Vault");
        if !vault.exists() {
            return;
        }
        let index = VaultIndex::scan(vault);
        let note = vault.join("Ranger/Test de sous document.md");
        let text = std::fs::read_to_string(&note).unwrap();
        let c = resolve(frontmatter::split(&text).body, &note, &index, MAX_DEPTH, &read_text);
        assert!(matches!(&c[0], Chunk::Base { name, .. } if name == "Sans titre"), "{c:?}");
        let note = vault.join("créez un lien.md");
        let text = std::fs::read_to_string(&note).unwrap();
        let l = links(frontmatter::split(&text).body);
        assert_eq!(l[0].target.name, "Test de sous document");
        assert_eq!(index.resolve(&l[0].target.name, Some(&note)).unwrap(), vault.join("Ranger/Test de sous document.md"));
    }
}
