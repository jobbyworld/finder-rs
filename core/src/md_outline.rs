//! The outline of a markdown text: its headings, their numbers, a table of contents.
//!
//! Nothing is written to the file: the numbers and the table of contents are put in the text that is *drawn*
//! (`prepare`). Every heading also gets an id (`{#slug}`), which `egui_commonmark` scrolls to when a link
//! `#slug` is clicked, or when the app asks for it (`MarkdownOptions::scroll_to`).

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// A heading of the text
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    /// 1 to 6
    pub level: u8,
    /// the text shown, with no markup
    pub text: String,
    /// the number (`1.2.3`) when the headings are numbered, else empty
    pub number: String,
    /// the id the heading is reached by (`#slug`): the one the text gives (`{#id}`), else made from the text
    pub slug: String,
    /// the line of the heading in the text (from 0)
    pub line: usize,
    /// the bytes of the heading in the text
    range: Range<usize>,
    /// the id written in the text
    explicit: Option<String>,
    /// the source of the heading text, markup included
    source: String,
}

impl Heading {
    /// Where the heading starts in the text (a byte)
    pub fn start(&self) -> usize {
        self.range.start
    }

    /// The heading as one line of markdown to draw: its number if it has one, its id, whatever its first form
    /// (setext, closed with `#`...)
    pub fn line(&self) -> String {
        let numbered = if self.number.is_empty() { self.source.clone() } else { format!("{} {}", self.number, self.source) };
        format!("{} {} {{#{}}}", "#".repeat(self.level as usize), numbered, self.slug)
    }
}

/// A block at the top level of a markdown text: a paragraph, a heading, a list, a code block, a quote, a table...
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// its bytes in the text, with no line break at its end
    pub range: Range<usize>,
}

/// The blocks of the text at its top level, in order. What is between them (blank lines) belongs to none.
pub fn blocks(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut push = |range: Range<usize>| {
        let end = range.start + text[range.clone()].trim_end_matches(['\n', '\r']).len();
        out.push(Block { range: range.start..end });
    };
    for (event, range) in Parser::new_ext(text, parser_options()).into_offset_iter() {
        match event {
            Event::Start(_) => {
                if depth == 0 {
                    start = range.start;
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    push(start..range.end);
                }
            }
            Event::Rule if depth == 0 => push(range),
            _ => {}
        }
    }
    out
}

/// Whether a line is one that asks for the table of contents (`[TOC]`...)
pub fn is_toc_marker(text: &str) -> bool {
    is_toc_line(text)
}

/// The headings to number: from `min_level` to `max_level`, the first one being numbered `1`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumberOptions {
    pub min_level: u8,
    pub max_level: u8,
}

impl Default for NumberOptions {
    fn default() -> Self {
        NumberOptions { min_level: 1, max_level: 6 }
    }
}

/// What `prepare` does to the text
#[derive(Clone, Debug, Default)]
pub struct Prepare {
    pub number: Option<NumberOptions>,
    /// replace `[TOC]`, `[[_TOC_]]` and `<!-- toc -->` by the table of contents
    pub toc: bool,
    /// the deepest level of the table of contents
    pub toc_depth: Option<u8>,
}

fn level_number(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn parser_options() -> Options {
    Options::ENABLE_HEADING_ATTRIBUTES | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS | Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH
}

/// The id of a heading made from its text, like GitHub does: lower case, letters and digits kept, the spaces and
/// dashes made one dash, the rest left out
pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if (c == ' ' || c == '-' || c == '_') && !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "section".to_string()
    } else {
        out
    }
}

/// The source of the text of a heading: no `#`, no closing `#`, no `{#id}`
fn heading_source(raw: &str, has_id: bool) -> String {
    let mut first = raw.trim_end();
    // a setext heading: the text is every line but the underline
    if !first.starts_with('#') {
        if let Some(at) = first.rfind('\n') {
            first = &first[..at];
        }
        first = first.trim();
    } else {
        first = first.trim_start_matches('#').trim_start();
    }
    let mut s = first.trim_end().to_string();
    if has_id {
        if let Some(at) = s.rfind('{') {
            s.truncate(at);
        }
    }
    let t = s.trim_end().trim_end_matches('#');
    // `# title #` closes with spaces then #s; `C#` has no space before the #
    if t.len() < s.trim_end().len() && t.ends_with(' ') {
        s = t.trim_end().to_string();
    }
    s.trim().to_string()
}

/// The headings of the text, outside the code blocks and the front matter, with their ids (no number yet)
pub fn headings(text: &str) -> Vec<Heading> {
    let mut out: Vec<Heading> = Vec::new();
    let mut open: Option<(u8, Range<usize>, Option<String>, String)> = None;
    let mut starts = vec![0usize];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    for (event, range) in Parser::new_ext(text, parser_options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, id, .. }) => {
                open = Some((level_number(level), range, id.map(|i| i.to_string()), String::new()));
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some((_, _, _, plain)) = open.as_mut() {
                    plain.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, _, _, plain)) = open.as_mut() {
                    plain.push(' ');
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, range, explicit, plain)) = open.take() {
                    let line = starts.partition_point(|s| *s <= range.start).saturating_sub(1);
                    let source = heading_source(&text[range.clone()], explicit.is_some());
                    out.push(Heading {
                        level,
                        text: plain.trim().to_string(),
                        number: String::new(),
                        slug: String::new(),
                        line,
                        range,
                        explicit,
                        source,
                    });
                }
            }
            _ => {}
        }
    }
    // the ids: the ones of the text first, so that a made one never takes them
    let mut used: std::collections::HashSet<String> = out.iter().filter_map(|h| h.explicit.clone()).collect();
    for h in out.iter_mut() {
        if let Some(id) = &h.explicit {
            h.slug = id.clone();
            continue;
        }
        let base = slugify(&h.text);
        let mut slug = base.clone();
        let mut n = 0;
        while used.contains(&slug) {
            n += 1;
            slug = format!("{base}-{n}");
        }
        used.insert(slug.clone());
        h.slug = slug;
    }
    out
}

/// Gives the numbers: `1`, `1.1`, `1.2`, `2`... for the levels `min_level` to `max_level`. A level that is skipped
/// counts as `0` (`1.0.1`)
pub fn number(headings: &mut [Heading], options: NumberOptions) {
    let (min, max) = (options.min_level.clamp(1, 6), options.max_level.clamp(1, 6));
    let mut counters = [0u32; 7];
    for h in headings.iter_mut() {
        if h.level < min || h.level > max {
            h.number.clear();
            continue;
        }
        let depth = (h.level - min) as usize;
        counters[depth] += 1;
        for c in counters.iter_mut().skip(depth + 1) {
            *c = 0;
        }
        h.number = counters[..=depth].iter().map(|c| c.to_string()).collect::<Vec<_>>().join(".");
    }
}

/// The table of contents as a markdown list of links to the ids. The numbers are the ones of the headings.
pub fn toc_markdown(headings: &[Heading], depth: Option<u8>) -> String {
    let deepest = depth.unwrap_or(6);
    let shown: Vec<&Heading> = headings.iter().filter(|h| h.level <= deepest).collect();
    let Some(top) = shown.iter().map(|h| h.level).min() else { return String::new() };
    let mut out = String::new();
    // a level jumps at most one deeper than the one before it, or the list breaks
    let mut stack: Vec<u8> = Vec::new();
    for h in shown {
        while stack.last().is_some_and(|l| *l >= h.level) {
            stack.pop();
        }
        stack.push(h.level);
        let indent = (stack.len() - 1).min((h.level - top) as usize);
        let label = if h.number.is_empty() { h.text.clone() } else { format!("{} {}", h.number, h.text) };
        let label = label.replace('[', "\\[").replace(']', "\\]");
        out.push_str(&format!("{}- [{}](#{})\n", "  ".repeat(indent), label, h.slug));
    }
    out
}

/// The byte ranges of the code blocks, where a `[TOC]` stays what it is
fn code_ranges(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = None;
    for (event, range) in Parser::new_ext(text, parser_options()).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let _ = matches!(kind, CodeBlockKind::Fenced(_));
                start = Some(range.start);
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(s) = start.take() {
                    out.push(s..range.end);
                }
            }
            _ => {}
        }
    }
    out
}

fn is_toc_line(line: &str) -> bool {
    matches!(line.trim().to_lowercase().as_str(), "[toc]" | "[[_toc_]]" | "[[toc]]" | "<!-- toc -->" | "<!--toc-->")
}

/// The text to draw: the headings get their number and their id, the `[TOC]` lines their table of contents. The
/// text is returned as it is when there is nothing to do and the ids are not wanted.
pub fn prepare(text: &str, options: &Prepare) -> String {
    let mut hs = headings(text);
    if let Some(n) = options.number {
        number(&mut hs, n);
    }
    // the edits, from the end of the text to its start
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for h in &hs {
        let hashes = "#".repeat(h.level as usize);
        let numbered = if h.number.is_empty() { h.source.clone() } else { format!("{} {}", h.number, h.source) };
        let mut line = format!("{hashes} {numbered} {{#{}}}", h.slug);
        // the heading is a whole block: its range ends with its line break, which is kept
        let raw = &text[h.range.clone()];
        let tail = raw.len() - raw.trim_end_matches(['\n', '\r']).len();
        if tail > 0 {
            line.push_str(&raw[raw.len() - tail..]);
        }
        edits.push((h.range.clone(), line));
    }
    if options.toc {
        let toc = toc_markdown(&hs, options.toc_depth);
        let code = code_ranges(text);
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            let range = at..at + line.len();
            at += line.len();
            if is_toc_line(line) && !code.iter().any(|c| c.start <= range.start && range.start < c.end) {
                // a blank line on each side: the list is a block of its own
                edits.push((range, format!("\n{toc}\n")));
            }
        }
    }
    if edits.is_empty() {
        return text.to_string();
    }
    edits.sort_by_key(|e| e.0.start);
    let mut out = String::with_capacity(text.len() + 64 * edits.len());
    let mut at = 0;
    for (range, new) in edits {
        if range.start < at {
            continue;
        }
        out.push_str(&text[at..range.start]);
        out.push_str(&new);
        at = range.end;
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "---\ntitle: x\n# not a heading\n---\n\n# Intro\n\ntext\n\n## Détails {#det}\n\n```\n# in code\n[TOC]\n```\n\n## Détails\n\n### Fin ###\n\nSetext\n------\n";

    #[test]
    fn the_headings_skip_code_and_front_matter() {
        let hs = headings(DOC);
        let names: Vec<&str> = hs.iter().map(|h| h.text.as_str()).collect();
        assert_eq!(names, ["Intro", "Détails", "Détails", "Fin", "Setext"]);
        assert_eq!(hs[0].line, 5);
    }

    #[test]
    fn the_ids_are_the_ones_of_the_text_or_made_and_never_twice() {
        let hs = headings(DOC);
        let slugs: Vec<&str> = hs.iter().map(|h| h.slug.as_str()).collect();
        assert_eq!(slugs, ["intro", "det", "détails", "fin", "setext"]);
        let twice = headings("# A\n\n# A\n\n# A\n");
        assert_eq!(twice.iter().map(|h| h.slug.as_str()).collect::<Vec<_>>(), ["a", "a-1", "a-2"]);
    }

    #[test]
    fn the_numbers_follow_the_levels() {
        let mut hs = headings("# A\n## B\n## C\n### D\n# E\n#### F\n");
        number(&mut hs, NumberOptions::default());
        let n: Vec<&str> = hs.iter().map(|h| h.number.as_str()).collect();
        assert_eq!(n, ["1", "1.1", "1.2", "1.2.1", "2", "2.0.0.1"]);
        number(&mut hs, NumberOptions { min_level: 2, max_level: 3 });
        let n: Vec<&str> = hs.iter().map(|h| h.number.as_str()).collect();
        assert_eq!(n, ["", "1", "2", "2.1", "", ""]);
    }

    #[test]
    fn prepare_numbers_adds_the_ids_and_keeps_the_rest() {
        let text = "# Titre\n\nCorps\n\n## Sous **titre**\n";
        let out = prepare(text, &Prepare { number: Some(NumberOptions::default()), ..Prepare::default() });
        assert_eq!(out, "# 1 Titre {#titre}\n\nCorps\n\n## 1.1 Sous **titre** {#sous-titre}\n");
        // done again on the result, the numbers are not added twice, since the text drawn is not the one kept
        let again = prepare(text, &Prepare::default());
        assert_eq!(again, "# Titre {#titre}\n\nCorps\n\n## Sous **titre** {#sous-titre}\n");
    }

    #[test]
    fn the_toc_replaces_its_lines_outside_the_code_only() {
        let text = "# A\n\n[TOC]\n\n## B\n\n```\n[TOC]\n```\n\n<!-- toc -->\n";
        let out = prepare(text, &Prepare { toc: true, ..Prepare::default() });
        assert_eq!(out.matches("- [A](#a)").count(), 2);
        assert!(out.contains("  - [B](#b)"));
        assert!(out.contains("```\n[TOC]\n```"), "the one in the code stays");
    }

    #[test]
    fn a_setext_heading_and_a_closed_one_are_written_again_as_atx() {
        let out = prepare("Setext\n------\n\n### Fin ###\n", &Prepare::default());
        assert_eq!(out, "## Setext {#setext}\n\n### Fin {#fin}\n");
    }

    #[test]
    fn the_blocks_of_the_top_level_have_no_line_break_at_their_end() {
        let text = "# T\n\npara one\nsecond line\n\n- a\n- b\n\n```\ncode\n\nmore\n```\n\n---\n\n> quote\n";
        let got: Vec<&str> = blocks(text).iter().map(|b| &text[b.range.clone()]).collect();
        assert_eq!(got, ["# T", "para one\nsecond line", "- a\n- b", "```\ncode\n\nmore\n```", "---", "> quote"]);
    }

    #[test]
    fn a_heading_is_one_line_of_markdown_with_its_number_and_its_id() {
        let mut hs = headings("Setext\n======\n");
        number(&mut hs, NumberOptions::default());
        assert_eq!(hs[0].line(), "# 1 Setext {#setext}");
        assert_eq!(hs[0].start(), 0);
    }

    #[test]
    fn a_text_without_headings_is_given_back() {
        assert_eq!(prepare("juste du texte\n", &Prepare { toc: true, ..Prepare::default() }), "juste du texte\n");
    }
}
