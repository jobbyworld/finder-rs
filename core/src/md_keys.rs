//! What the keys do in a block of markdown that is typed in: Enter that goes on with a list, Tab that goes one level
//! down in a list, a box that is checked, the caret estimated from a click. Pure functions on a text and a caret (a
//! byte): the field applies what they return.

/// A new text for the block and where the caret goes (a character of the new text)
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub text: String,
    pub caret: usize,
}

/// What Enter does
#[derive(Clone, Debug, PartialEq)]
pub enum Enter {
    /// the key is left to the field (a new line in a code block, or with Shift)
    Default,
    /// the block changes: a new item, or the end of a list
    Edit(Edit),
    /// the block is cut in two: the text before the caret stays, the text after it is a block of its own
    Split { before: String, after: String },
}

/// The start of a list item or of a quote at the start of a line
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    /// the bytes of the indentation and of the marker, with the box if there is one
    pub len: usize,
    /// the same marker for the next item (`2.` after `1.`, an empty box after a checked one)
    pub next: String,
    /// the width the next level is indented by
    pub width: usize,
    /// the box, if the item has one: `[ ]` or `[x]`, at this byte of the line
    pub task: Option<(usize, bool)>,
}

/// The marker of `line`, None if it does not start a list item or a quote
pub fn marker(line: &str) -> Option<Marker> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let rest = &line[indent..];
    let (mark_len, next_mark): (usize, String) = if let Some(c) = rest.chars().next().filter(|c| matches!(c, '-' | '*' | '+')) {
        (c.len_utf8(), c.to_string())
    } else if rest.starts_with('>') {
        let after = if rest[1..].starts_with(' ') { 2 } else { 1 };
        return Some(Marker { len: indent + after, next: format!("{}> ", &line[..indent]), width: 2, task: None });
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 || !matches!(rest.as_bytes().get(digits), Some(b'.') | Some(b')')) {
            return None;
        }
        let n: u64 = rest[..digits].parse().ok()?;
        (digits + 1, format!("{}{}", n + 1, &rest[digits..digits + 1]))
    };
    // a space follows the marker
    if !rest[mark_len..].starts_with(' ') {
        return None;
    }
    let mut len = indent + mark_len + 1;
    let width = mark_len + 1;
    let mut task = None;
    let after = &line[len..];
    for (text, done) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
        if after.starts_with(text) {
            task = Some((len, done));
            len += text.len();
            break;
        }
    }
    let next = format!("{}{} {}", &line[..indent], next_mark, if task.is_some() { "[ ] " } else { "" });
    Some(Marker { len, next, width, task })
}

/// The bytes of the line of the caret, without its line break
fn line_range(text: &str, caret: usize) -> std::ops::Range<usize> {
    let caret = caret.min(text.len());
    let start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
    let end = text[caret..].find('\n').map_or(text.len(), |i| caret + i);
    start..end
}

/// Whether the caret is in a fenced code block that is not closed before it
pub fn in_code_fence(text: &str, caret: usize) -> bool {
    let before = &text[..caret.min(text.len())];
    before.lines().filter(|l| l.trim_start().starts_with("```") || l.trim_start().starts_with("~~~")).count() % 2 == 1
}

fn chars(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

/// Enter at the caret
pub fn enter(text: &str, caret: usize) -> Enter {
    if in_code_fence(text, caret) {
        return Enter::Default;
    }
    let range = line_range(text, caret);
    let line = &text[range.clone()];
    if let Some(m) = marker(line) {
        let content = line[m.len..].trim();
        let at_end = text[caret..range.end].trim().is_empty();
        if content.is_empty() && at_end {
            // an empty item: the list ends here
            let mut before = text[..range.start].trim_end().to_owned();
            if before.is_empty() {
                return Enter::Edit(Edit { text: String::new(), caret: 0 });
            }
            before.shrink_to_fit();
            return Enter::Split { before, after: String::new() };
        }
        // the caret is inside the marker: a plain new line
        if caret < range.start + m.len {
            return Enter::Default;
        }
        let mut new = String::with_capacity(text.len() + m.next.len() + 1);
        new.push_str(&text[..caret]);
        new.push('\n');
        new.push_str(&m.next);
        new.push_str(text[caret..].trim_start_matches(' '));
        return Enter::Edit(Edit { caret: chars(&new, caret + 1 + m.next.len()), text: new });
    }
    Enter::Split { before: text[..caret].trim_end().to_owned(), after: text[caret..].trim_start().to_owned() }
}

/// Tab (`outdent` false) or Shift+Tab at the caret: in a list the item goes one level down or up, elsewhere Tab
/// types two spaces
pub fn indent(text: &str, caret: usize, outdent: bool) -> Option<Edit> {
    let range = line_range(text, caret);
    let line = &text[range.clone()];
    match marker(line).filter(|_| !line.trim_start().starts_with('>')) {
        Some(m) => {
            if outdent {
                let remove = (line.len() - line.trim_start_matches(' ').len()).min(m.width);
                if remove == 0 {
                    return None;
                }
                let mut new = text.to_owned();
                new.replace_range(range.start..range.start + remove, "");
                Some(Edit { caret: chars(&new, caret.saturating_sub(remove).max(range.start)), text: new })
            } else {
                let mut new = text.to_owned();
                new.insert_str(range.start, &" ".repeat(m.width));
                Some(Edit { caret: chars(&new, caret + m.width), text: new })
            }
        }
        _ if outdent => None,
        _ => {
            let mut new = text.to_owned();
            new.insert_str(caret, "  ");
            Some(Edit { caret: chars(&new, caret + 2), text: new })
        }
    }
}

/// Command+Enter: the box of the item is checked or unchecked; an item with no box gets one
pub fn toggle_task(text: &str, caret: usize) -> Option<Edit> {
    let range = line_range(text, caret);
    let line = &text[range.clone()];
    let m = marker(line).filter(|_| !line.trim_start().starts_with('>'))?;
    let mut new = text.to_owned();
    match m.task {
        Some((at, done)) => new.replace_range(range.start + at + 1..range.start + at + 2, if done { " " } else { "x" }),
        None => new.insert_str(range.start + m.len, "[ ] "),
    }
    let caret = if m.task.is_none() && caret >= range.start + m.len { caret + 4 } else { caret };
    Some(Edit { caret: chars(&new, caret), text: new })
}

/// Backspace with the caret right after the marker of an item or a quote: the marker goes, and the line is plain text
pub fn backspace_in_marker(text: &str, caret: usize) -> Option<Edit> {
    let range = line_range(text, caret);
    let m = marker(&text[range.clone()])?;
    if caret != range.start + m.len {
        return None;
    }
    let mut new = text.to_owned();
    new.replace_range(range.start..range.start + m.len, "");
    Some(Edit { caret: chars(&new, range.start), text: new })
}

/// Where the caret goes (a character of `text`) for a click at (`x`, `y`) in the block drawn in a rectangle of the
/// width `width` and the height `height`: an estimate, since the drawn text has lost its marks and its line breaks.
/// `glyph` is the average width of a character.
pub fn caret_for_click(text: &str, x: f32, y: f32, height: f32, glyph: f32) -> usize {
    let lines: Vec<&str> = text.split('\n').collect();
    let fy = if height > 0.0 { (y / height).clamp(0.0, 0.999) } else { 0.0 };
    let index = ((fy * lines.len() as f32) as usize).min(lines.len() - 1);
    let before: usize = lines[..index].iter().map(|l| l.chars().count() + 1).sum();
    let in_line = ((x / glyph.max(1.0)).round().max(0.0) as usize).min(lines[index].chars().count());
    before + in_line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_marker_is_read_with_its_box_and_its_next() {
        assert_eq!(marker("- a").unwrap().next, "- ");
        assert_eq!(marker("  * a").unwrap().next, "  * ");
        assert_eq!(marker("9. a").unwrap().next, "10. ");
        assert_eq!(marker("3) a").unwrap().next, "4) ");
        let task = marker("- [x] fait").unwrap();
        assert_eq!((task.next.as_str(), task.task, task.len), ("- [ ] ", Some((2, true)), 6));
        assert_eq!(marker("> cité").unwrap().next, "> ");
        assert!(marker("texte").is_none());
        assert!(marker("-sans espace").is_none());
        assert!(marker("12 mois").is_none());
    }

    #[test]
    fn enter_in_a_list_goes_on_with_the_list() {
        let Enter::Edit(e) = enter("- un\n- deux", 11) else { panic!() };
        assert_eq!(e.text, "- un\n- deux\n- ");
        assert_eq!(e.caret, 14);
        let Enter::Edit(e) = enter("1. a\n2. b", 4) else { panic!() };
        assert_eq!(e.text, "1. a\n2. \n2. b");
        let Enter::Edit(e) = enter("- [ ] a", 7) else { panic!() };
        assert_eq!(e.text, "- [ ] a\n- [ ] ");
    }

    #[test]
    fn enter_on_an_empty_item_ends_the_list() {
        assert_eq!(enter("- a\n- ", 6), Enter::Split { before: "- a".into(), after: String::new() });
        assert_eq!(enter("- ", 2), Enter::Edit(Edit { text: String::new(), caret: 0 }));
    }

    #[test]
    fn enter_in_a_paragraph_cuts_the_block_at_the_caret() {
        assert_eq!(enter("Un deux trois", 6), Enter::Split { before: "Un deu".into(), after: "x trois".into() });
        assert_eq!(enter("# Titre", 7), Enter::Split { before: "# Titre".into(), after: String::new() });
    }

    #[test]
    fn enter_in_a_code_block_is_a_new_line() {
        assert_eq!(enter("```\nx = 1", 9), Enter::Default);
        assert!(matches!(enter("```\nx\n```\nsuite", 14), Enter::Split { .. }));
    }

    #[test]
    fn tab_moves_an_item_one_level_and_shift_tab_brings_it_back() {
        let e = indent("- a\n- b", 7, false).unwrap();
        assert_eq!(e.text, "- a\n  - b");
        let back = indent(&e.text, e.caret.min(e.text.len()), true).unwrap();
        assert_eq!(back.text, "- a\n- b");
        assert_eq!(indent("1. a", 4, false).unwrap().text, "   1. a");
        assert_eq!(indent("texte", 5, false).unwrap().text, "texte  ");
        assert!(indent("texte", 5, true).is_none());
    }

    #[test]
    fn a_box_is_checked_unchecked_or_added() {
        assert_eq!(toggle_task("- [ ] a", 7).unwrap().text, "- [x] a");
        assert_eq!(toggle_task("- [x] a", 3).unwrap().text, "- [ ] a");
        let added = toggle_task("- a", 3).unwrap();
        assert_eq!((added.text.as_str(), added.caret), ("- [ ] a", 7));
        assert!(toggle_task("texte", 2).is_none());
    }

    #[test]
    fn backspace_after_the_marker_takes_the_marker_away() {
        let e = backspace_in_marker("- a", 2).unwrap();
        assert_eq!((e.text.as_str(), e.caret), ("a", 0));
        assert!(backspace_in_marker("- a", 3).is_none());
        assert!(backspace_in_marker("texte", 0).is_none());
    }

    #[test]
    fn a_click_gives_a_caret_in_the_line_it_is_in() {
        assert_eq!(caret_for_click("une ligne", 0.0, 5.0, 20.0, 7.0), 0);
        assert_eq!(caret_for_click("une ligne", 700.0, 5.0, 20.0, 7.0), 9);
        assert_eq!(caret_for_click("a\nbcd", 14.0, 15.0, 20.0, 7.0), 4);
    }
}
