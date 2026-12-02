//! A block of markdown laid out for the field it is typed in: the text keeps its characters, and is styled as it looks
//! once drawn (a heading is big, `**bold**` is strong...). The marks of the syntax (`**`, `#`, `[`, `](url)`, backticks)
//! are hidden, and shown while the caret is in the element they belong to, like Obsidian does.
//!
//! [`spans`] says what each byte is (testable without a window), [`layout_job`] gives the `egui` layout of it.

use std::ops::Range;
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Galley, Stroke, Ui};
use pulldown_cmark::{Event, Options, Parser, Tag};

/// What a stretch of the text is
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    /// 1 to 6 for a heading
    pub heading: u8,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
    pub quote: bool,
    /// in a code block (fences included): fixed width
    pub code_block: bool,
    pub mark: Mark,
}

/// A character of the syntax
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mark {
    #[default]
    None,
    /// hidden unless the caret is in the element (its bytes)
    Hidden { from: usize, to: usize },
    /// always shown, faint (the marker of a list, the fence of a code block, a rule)
    Dim,
}

/// A stretch of the text and its style
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
}

fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_HEADING_ATTRIBUTES
}

/// What each byte of `text` is, in order, with no gap. Styles that meet are joined.
pub fn spans(text: &str) -> Vec<Span> {
    let mut styles = vec![Style::default(); text.len()];
    let paint = |styles: &mut Vec<Style>, r: Range<usize>, f: &dyn Fn(&mut Style)| {
        for s in styles.iter_mut().take(r.end.min(text.len())).skip(r.start) {
            f(s);
        }
    };
    let hide = |styles: &mut Vec<Style>, r: Range<usize>, element: Range<usize>| {
        for s in styles.iter_mut().take(r.end.min(text.len())).skip(r.start) {
            s.mark = Mark::Hidden { from: element.start, to: element.end };
        }
    };
    let dim = |styles: &mut Vec<Style>, r: Range<usize>| {
        for s in styles.iter_mut().take(r.end.min(text.len())).skip(r.start) {
            s.mark = Mark::Dim;
        }
    };
    let bytes = text.as_bytes();
    for (event, r) in Parser::new_ext(text, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let level = level as u8;
                paint(&mut styles, r.clone(), &|s| s.heading = level);
                if bytes.get(r.start) == Some(&b'#') {
                    let mut end = r.start;
                    while bytes.get(end) == Some(&b'#') {
                        end += 1;
                    }
                    while bytes.get(end) == Some(&b' ') {
                        end += 1;
                    }
                    hide(&mut styles, r.start..end, r.clone());
                }
            }
            Event::Start(Tag::Strong) => {
                paint(&mut styles, r.clone(), &|s| s.bold = true);
                if r.len() >= 4 {
                    hide(&mut styles, r.start..r.start + 2, r.clone());
                    hide(&mut styles, r.end - 2..r.end, r.clone());
                }
            }
            Event::Start(Tag::Emphasis) => {
                paint(&mut styles, r.clone(), &|s| s.italic = true);
                if r.len() >= 2 {
                    hide(&mut styles, r.start..r.start + 1, r.clone());
                    hide(&mut styles, r.end - 1..r.end, r.clone());
                }
            }
            Event::Start(Tag::Strikethrough) => {
                paint(&mut styles, r.clone(), &|s| s.strike = true);
                if r.len() >= 4 {
                    hide(&mut styles, r.start..r.start + 2, r.clone());
                    hide(&mut styles, r.end - 2..r.end, r.clone());
                }
            }
            Event::Code(_) => {
                paint(&mut styles, r.clone(), &|s| s.code = true);
                let open = bytes[r.start..r.end].iter().take_while(|b| **b == b'`').count();
                let close = bytes[r.start..r.end].iter().rev().take_while(|b| **b == b'`').count();
                if open > 0 && open + close < r.len() {
                    hide(&mut styles, r.start..r.start + open, r.clone());
                    hide(&mut styles, r.end - close..r.end, r.clone());
                }
            }
            Event::Start(Tag::Link { .. }) | Event::Start(Tag::Image { .. }) => {
                paint(&mut styles, r.clone(), &|s| s.link = true);
                let slice = &text[r.clone()];
                let lead = if slice.starts_with("![") { 2 } else if slice.starts_with('[') { 1 } else { 0 };
                if lead > 0 {
                    hide(&mut styles, r.start..r.start + lead, r.clone());
                    if let Some(at) = slice.rfind("](") {
                        hide(&mut styles, r.start + at..r.end, r.clone());
                    }
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                paint(&mut styles, r.clone(), &|s| s.quote = true);
                let mut at = r.start;
                for line in text[r.clone()].split_inclusive('\n') {
                    let trimmed = line.trim_start_matches(' ');
                    if trimmed.starts_with('>') {
                        let lead = line.len() - trimmed.len();
                        let after = if trimmed[1..].starts_with(' ') { 2 } else { 1 };
                        dim(&mut styles, at + lead..at + lead + after);
                    }
                    at += line.len();
                }
            }
            Event::Start(Tag::CodeBlock(_)) => {
                paint(&mut styles, r.clone(), &|s| s.code_block = true);
                // the fences are the first and the last line, when the block is fenced
                let slice = &text[r.clone()];
                if slice.starts_with("```") || slice.starts_with("~~~") {
                    let first = slice.find('\n').map_or(slice.len(), |i| i + 1);
                    dim(&mut styles, r.start..r.start + first);
                    let body = slice.trim_end_matches(['\n', '\r']);
                    if let Some(last) = body.rfind('\n') {
                        if body[last + 1..].starts_with("```") || body[last + 1..].starts_with("~~~") {
                            dim(&mut styles, r.start + last + 1..r.start + body.len());
                        }
                    }
                }
            }
            Event::Start(Tag::Item) => {
                // the marker of the item: `-`, `*`, `+` or `1.` and the space after it (and a task box)
                let slice = &text[r.clone()];
                let marker = slice.find(char::is_whitespace).map_or(0, |i| i + 1);
                dim(&mut styles, r.start..r.start + marker);
            }
            Event::Rule => dim(&mut styles, r),
            _ => {}
        }
    }
    let mut out: Vec<Span> = Vec::new();
    for (i, style) in styles.into_iter().enumerate() {
        match out.last_mut() {
            Some(last) if last.style == style => last.range.end = i + 1,
            _ => out.push(Span { range: i..i + 1, style }),
        }
    }
    // a span must end on a character: a style that changes inside one is moved to its end
    let mut fixed: Vec<Span> = Vec::new();
    for mut span in out {
        while !text.is_char_boundary(span.range.start) {
            span.range.start += 1;
        }
        while !text.is_char_boundary(span.range.end) {
            span.range.end += 1;
        }
        if span.range.is_empty() {
            continue;
        }
        match fixed.last_mut() {
            Some(last) if last.range.end > span.range.start => span.range.start = last.range.end,
            _ => {}
        }
        if !span.range.is_empty() {
            fixed.push(span);
        }
    }
    fixed
}

/// The sizes and the colors of the layout: from the style of the ui, or the ones of the app
#[derive(Clone, Debug)]
pub struct LayoutStyle {
    /// the size of the text of the body
    pub body: f32,
    /// the size of a heading of each level, from 1 to 6
    pub heading: [f32; 6],
    pub text: Color32,
    pub strong: Color32,
    pub weak: Color32,
    pub link: Color32,
    pub code_background: Color32,
}

impl LayoutStyle {
    /// The sizes of the text styles of the ui: a heading of level 1 is `Heading`, the deeper ones shrink to the body
    pub fn from_ui(ui: &Ui) -> Self {
        let body = ui.style().text_styles.get(&egui::TextStyle::Body).map_or(14.0, |f| f.size);
        let heading = ui.style().text_styles.get(&egui::TextStyle::Heading).map_or(body * 1.6, |f| f.size);
        let step = (heading - body) / 5.0;
        let mut sizes = [body; 6];
        for (i, s) in sizes.iter_mut().enumerate() {
            *s = (heading - step * i as f32).max(body);
        }
        let v = ui.visuals();
        LayoutStyle { body, heading: sizes, text: v.text_color(), strong: v.strong_text_color(), weak: v.weak_text_color(), link: v.hyperlink_color, code_background: v.code_bg_color }
    }
}

/// The layout of `text` for the field: styled as it looks drawn, the marks hidden unless the caret (a byte) is in their
/// element
pub fn layout_job(text: &str, caret: Option<usize>, style: &LayoutStyle, wrap_width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    for span in spans(text) {
        let s = span.style;
        let mut size = if s.heading > 0 { style.heading[(s.heading as usize - 1).min(5)] } else { style.body };
        let mut color = if s.heading > 0 || s.bold { style.strong } else { style.text };
        let mut format = TextFormat::default();
        let mut family = FontFamily::Proportional;
        if s.code || s.code_block {
            family = FontFamily::Monospace;
            format.background = style.code_background;
        }
        if s.link {
            color = style.link;
            format.underline = Stroke::new(1.0, style.link);
        }
        if s.quote {
            color = style.weak;
        }
        if s.strike {
            format.strikethrough = Stroke::new(1.0, color);
        }
        format.italics = s.italic;
        match s.mark {
            Mark::Dim => color = style.weak,
            Mark::Hidden { from, to } => {
                let near = caret.is_some_and(|c| c >= from && c <= to);
                if near {
                    color = style.weak;
                } else {
                    // no width, no color: the characters stay in the text, the caret goes through them
                    size = 0.1;
                    color = Color32::TRANSPARENT;
                    format.background = Color32::TRANSPARENT;
                    format.underline = Stroke::NONE;
                    format.strikethrough = Stroke::NONE;
                }
            }
            Mark::None => {}
        }
        format.font_id = FontId::new(size, family);
        format.color = color;
        job.append(&text[span.range], 0.0, format);
    }
    job
}

/// The galley of the field: what `TextEdit::layouter` gives back
pub fn galley(ui: &Ui, text: &str, caret: Option<usize>, style: &LayoutStyle, wrap_width: f32) -> Arc<Galley> {
    ui.fonts_mut(|f| f.layout_job(layout_job(text, caret, style, wrap_width)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<(&str, Style)> {
        spans(text).into_iter().map(|s| (&text[s.range], s.style)).collect()
    }

    #[test]
    fn a_heading_hides_its_hashes_and_is_big() {
        let k = kinds("## Titre");
        assert_eq!(k[0].0, "## ");
        assert!(matches!(k[0].1.mark, Mark::Hidden { .. }));
        assert_eq!((k[1].0, k[1].1.heading), ("Titre", 2));
    }

    #[test]
    fn bold_and_italic_hide_their_marks_and_the_text_between_is_styled() {
        let k = kinds("un **gras** et *penché*");
        let gras = k.iter().find(|(t, _)| *t == "gras").unwrap();
        assert!(gras.1.bold && gras.1.mark == Mark::None);
        let marks: Vec<&str> = k.iter().filter(|(_, s)| matches!(s.mark, Mark::Hidden { .. })).map(|(t, _)| *t).collect();
        assert_eq!(marks, ["**", "**", "*", "*"]);
        assert!(k.iter().find(|(t, _)| *t == "penché").unwrap().1.italic);
    }

    #[test]
    fn a_link_shows_its_text_and_hides_the_brackets_and_the_url() {
        let k = kinds("voir [la page](https://x.org) ici");
        let marks: Vec<&str> = k.iter().filter(|(_, s)| matches!(s.mark, Mark::Hidden { .. })).map(|(t, _)| *t).collect();
        assert_eq!(marks, ["[", "](https://x.org)"]);
        assert!(k.iter().find(|(t, _)| *t == "la page").unwrap().1.link);
    }

    #[test]
    fn inline_code_hides_its_backticks_and_a_list_keeps_its_marker_faint() {
        let k = kinds("- avec `code`");
        assert_eq!(k[0].0, "- ");
        assert_eq!(k[0].1.mark, Mark::Dim);
        assert!(k.iter().any(|(t, s)| *t == "`code`" || (*t == "code" && s.code)));
    }

    #[test]
    fn a_fenced_block_is_fixed_width_with_faint_fences() {
        let k = kinds("```py\nx = 1\n```");
        assert!(k.iter().all(|(_, s)| s.code_block));
        assert_eq!(k[0].1.mark, Mark::Dim);
        assert_eq!(k.last().unwrap().1.mark, Mark::Dim);
    }

    #[test]
    fn the_spans_cover_the_text_once_whatever_it_holds() {
        for text in ["", "é**à**ü", "# é\n\n> cité\n> encore", "[a](b)[c](d)", "*a **b** c*", "- [ ] case\n- [x] faite"] {
            let s = spans(text);
            let joined: String = s.iter().map(|s| &text[s.range.clone()]).collect();
            assert_eq!(joined, text, "{text:?}");
        }
    }

    #[test]
    fn the_marks_show_while_the_caret_is_in_their_element() {
        let style = LayoutStyle { body: 14.0, heading: [20.0; 6], text: Color32::WHITE, strong: Color32::WHITE, weak: Color32::GRAY, link: Color32::BLUE, code_background: Color32::BLACK };
        let hidden = layout_job("a **b** c", None, &style, 300.0);
        let shown = layout_job("a **b** c", Some(4), &style, 300.0);
        let stars = |job: &LayoutJob| job.sections.iter().filter(|s| job.text[s.byte_range.start.0..s.byte_range.end.0] == *"**").map(|s| s.format.font_id.size).collect::<Vec<_>>();
        assert_eq!(stars(&hidden), [0.1, 0.1]);
        assert_eq!(stars(&shown), [14.0, 14.0]);
    }
}
