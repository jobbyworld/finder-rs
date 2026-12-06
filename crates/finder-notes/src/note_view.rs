//! The body of a note drawn as Obsidian shows it, with its sub documents: the markdown of [`markdown::show`]
//! (the links `[[...]]` are links), each `![[...]]` in a framed box with a title that opens its source, in **read
//! only**. See [`crate::embed`] for what is an embed and how it is found.
//!
//! [`note_body`] draws and returns what the person clicked ([`OpenRequest`]: a note or a file to open, with the
//! heading or the block to go to); the app opens it. It writes nothing. What is drawn is resolved again at most
//! every [`NoteBodyOptions::refresh`] (and at once when the text, the path or the index change), so a change of
//! an embedded note on disk shows after a moment.
//!
//! Nothing is drawn by hand with a value of its own: the boxes are `Frame::group` of the theme, the titles are
//! links of the theme, a note that cannot be shown is a box on the faint fill with the weak text color.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Frame, Sense, Ui};

use crate::embed::{self, Chunk, LinkIndex, Target};
use crate::frontmatter;
use finder_text::markdown::{self, MarkdownOptions};

/// A note or a file to open
#[derive(Clone, PartialEq, Debug)]
pub struct OpenRequest {
    /// the file; None for a link that points at no file (the note does not exist yet: `name` is what to create)
    pub path: Option<PathBuf>,
    /// the target as written
    pub name: String,
    pub heading: Option<String>,
    pub block: Option<String>,
}

impl OpenRequest {
    /// The heading, or `^id` for a block, None for neither
    pub fn anchor(&self) -> Option<String> {
        self.heading.clone().or_else(|| self.block.as_ref().map(|b| format!("^{b}")))
    }
}

/// What [`note_body`] gives back
#[derive(Clone, PartialEq, Debug, Default)]
pub struct NoteBodyOutput {
    /// what was clicked this frame: the title of an embed, a double click on a box, an image, a link `[[...]]`
    pub opens: Vec<OpenRequest>,
    /// the links of the markdown (`https://...`) clicked this frame, for the app to open. Filled only when
    /// `open_links` is off: with `open_links` on the core opens the url itself (a new tab) and it is not listed, so
    /// that a click never opens twice
    pub urls: Vec<String>,
}

/// Draws a `.vues` in the box of its embed. Given the box's ui, the file, the view asked (`![[x.vues#View]]`) and the height
/// asked (`![[x.vues|400]]`: 400 points, `![[x.vues|auto]]`: 0, as tall as the content; None: the app decides)
pub type VuesRenderer = Box<dyn Fn(&mut Ui, &Path, Option<&str>, Option<u32>)>;

/// What [`note_body`] takes
pub struct NoteBodyOptions {
    /// tells two bodies with one state apart
    pub id: String,
    /// the markdown options (`open_links` is applied here: the links `[[...]]` are never given to the system)
    pub markdown: MarkdownOptions,
    /// how many notes can be embedded in one another
    pub max_depth: usize,
    /// how long the resolved embeds are kept before the files are read again
    pub refresh: Duration,
    /// the title of the box of a `.vues`: `Vues: name` is drawn with this word first
    pub vues_label: String,
    pub missing_text: String,
    pub circular_text: String,
    pub too_deep_text: String,
    /// draws a `.vues` in its box (the core has no rendering of its own for it: without one the box holds the link)
    pub vues_renderer: Option<VuesRenderer>,
}

impl NoteBodyOptions {
    pub fn new(id: impl Into<String>) -> Self {
        NoteBodyOptions {
            id: id.into(),
            markdown: MarkdownOptions::default(),
            max_depth: embed::MAX_DEPTH,
            refresh: Duration::from_millis(1000),
            vues_label: "Vues".into(),
            missing_text: "Not found".into(),
            circular_text: "Circular embed".into(),
            too_deep_text: "Too many levels".into(),
            vues_renderer: None,
        }
    }
}

/// What is kept between frames: the embeds resolved, for the text, the note and the index they were resolved for
#[derive(Default)]
pub struct NoteBodyState {
    key: u64,
    at: Option<Instant>,
    chunks: Vec<Chunk>,
    cache: embed::ReadCache,
}

impl NoteBodyState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets the embeds: the next frame reads the files again
    pub fn invalidate(&mut self) {
        self.at = None;
    }
}

fn key_of(body: &str, path: &Path, index: &dyn LinkIndex, o: &NoteBodyOptions) -> u64 {
    let mut h = DefaultHasher::new();
    body.hash(&mut h);
    path.hash(&mut h);
    index.generation().hash(&mut h);
    o.max_depth.hash(&mut h);
    h.finish()
}

fn file_uri(path: &Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    if p.starts_with('/') {
        format!("file://{p}")
    } else {
        format!("file:///{p}")
    }
}

struct Ctx<'a> {
    o: &'a NoteBodyOptions,
    out: NoteBodyOutput,
    /// the open asked by a double click on a box: the innermost box that has it
    double: Option<OpenRequest>,
    /// where the numbering of the headings is: the pieces of text of the note itself (not the embedded notes) go on
    /// with one numbering, whatever is embedded between them
    numbering: markdown::NumberingState,
    /// the chunks drawn are those of an embedded note: numbers go on, no chevrons (they belong to the note itself)
    nested: bool,
    /// the level of the last heading drawn: an embedded note hangs under it, its own levels are shifted by it
    level: usize,
    /// how much the levels of the chunks drawn are shifted (the level of the heading above the embed)
    shift: usize,
}

/// Shifts the ATX headings of `text` down by `shift` levels (at most 6) outside fenced code, and gives the level
/// of the last heading met (`last` when there is none)
fn shift_headings(text: &str, shift: usize, last: usize) -> (String, usize) {
    let mut out = String::with_capacity(text.len() + 16);
    let (mut fence, mut level) = (None::<char>, last);
    for line in text.split_inclusive('\n') {
        let t = line.trim_start_matches(' ');
        let indent = line.len() - t.len();
        if let Some(c) = t.chars().next().filter(|c| matches!(c, '`' | '~')) {
            if t.starts_with(&c.to_string().repeat(3)) && indent < 4 {
                fence = match fence { Some(f) if f == c => None, None => Some(c), f => f };
            }
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        let is_heading = fence.is_none() && indent < 4 && (1..=6).contains(&hashes) && t[hashes..].chars().next().is_none_or(|c| c.is_whitespace());
        if is_heading {
            let n = (hashes + shift).min(6);
            level = n;
            out.push_str(&line[..indent]);
            out.push_str(&"#".repeat(n));
            out.push_str(&t[hashes..]);
        } else {
            out.push_str(line);
        }
    }
    (out, level)
}

fn open_note(path: &Path, anchor: &Target) -> OpenRequest {
    OpenRequest { path: Some(path.to_owned()), name: anchor.name.clone(), heading: anchor.heading.clone(), block: anchor.block.clone() }
}

fn open_file(path: &Path) -> OpenRequest {
    OpenRequest { path: Some(path.to_owned()), name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), heading: None, block: None }
}

/// A box with a title: the title is a link, a double click on the box asks for `open`
fn framed(ui: &mut Ui, cx: &mut Ctx, title: &str, open: OpenRequest, content: impl FnOnce(&mut Ui, &mut Ctx)) {
    let inner = Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if ui.link(title).clicked() {
            cx.out.opens.push(open.clone());
        }
        content(ui, cx);
    });
    let hovered = ui.ctx().pointer_hover_pos().is_some_and(|p| inner.response.rect.contains(p));
    if hovered && cx.double.is_none() && ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary)) {
        cx.double = Some(open);
    }
}

/// A box that says what could not be shown, on the faint fill, in the weak color
fn notice(ui: &mut Ui, name: &str, reason: &str) {
    Frame::group(ui.style()).fill(ui.visuals().faint_bg_color).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(format!("{name}  ({reason})")).color(ui.visuals().weak_text_color()));
    });
}

/// A link without a scheme (`other.md`, `../x/y.md#part`, `#part`): a path, not an address for the system
pub fn is_relative_link(url: &str) -> bool {
    let head = url.split(['/', '#', '?']).next().unwrap_or("");
    !url.is_empty() && !url.starts_with("//") && !head.contains(':')
}

fn draw_markdown(ui: &mut Ui, cx: &mut Ctx, text: &str, from: &Path, index: &dyn LinkIndex) {
    if text.trim().is_empty() {
        return;
    }
    let (shifted, level) = shift_headings(text, cx.shift, cx.level);
    cx.level = level;
    let linked = embed::linkify(&shifted);
    let mut options = cx.o.markdown.clone();
    // a link `[[...]]` is not a url for the system: the click is read here
    options.open_links = false;
    if cx.nested {
        // the numbers go on inside the embedded notes; the chevrons and the table of contents stay with the note itself
        options.fold_sections = false;
        options.floating_toc = false;
    }
    options.numbering_start = cx.numbering.clone();
    let shown = markdown::show(ui, &linked, &options);
    cx.numbering = markdown::numbering_end();
    let Some(url) = shown else { return };
    match embed::wiki_target(&url) {
        Some(t) => {
            let path = if t.name.is_empty() { Some(from.to_owned()) } else { index.resolve(&t.name, Some(from)) };
            cx.out.opens.push(OpenRequest { path, name: t.name, heading: t.heading, block: t.block });
        }
        None if is_relative_link(&url) => {
            // `[text](other.md#part)`: a file next to the note, opened like a link `[[...]]`; it may not exist
            let (file, anchor) = url.split_once('#').unwrap_or((&url, ""));
            let file = file.split('?').next().unwrap_or("").replace("%20", " ");
            let path = from.parent().map(|d| d.join(&file)).filter(|p| !file.is_empty() && p.exists());
            let heading = (!anchor.is_empty()).then(|| anchor.replace('-', " "));
            cx.out.opens.push(OpenRequest { path: path.or_else(|| (file.is_empty()).then(|| from.to_owned())), name: file, heading, block: None });
        }
        None => {
            // one rule: the core opens the url (`open_links`) OR gives it to the app in `urls`, never both
            if cx.o.markdown.open_links {
                finder_style::links::open_link(ui.ctx(), &url);
            } else {
                cx.out.urls.push(url);
            }
        }
    }
}

/// Draws `content` in the same column as the text: the `max_width` of the markdown options, placed by its `align`
fn in_column(ui: &mut Ui, cx: &mut Ctx, content: impl FnOnce(&mut Ui, &mut Ctx)) {
    let (avail, align) = (ui.available_width(), cx.o.markdown.align.clamp(0.0, 1.0));
    match cx.o.markdown.max_width.filter(|w| *w < avail) {
        Some(w) => {
            ui.horizontal_top(|ui| {
                ui.add_space((avail - w) * align);
                ui.vertical(|ui| {
                    ui.set_width(w);
                    content(ui, cx);
                });
            });
        }
        None => content(ui, cx),
    }
}

fn draw_chunks(ui: &mut Ui, cx: &mut Ctx, chunks: &[Chunk], from: &Path, index: &dyn LinkIndex) {
    for (n, chunk) in chunks.iter().enumerate() {
        ui.push_id(n, |ui| match chunk {
            Chunk::Markdown(text) => draw_markdown(ui, cx, text, from, index),
            Chunk::Note { target, path, title, chunks } => in_column(ui, cx, |ui, cx| {
                framed(ui, cx, title, open_note(path, target), |ui, cx| {
                    let outer = std::mem::replace(&mut cx.nested, true);
                    // the embedded note hangs under the heading above it
                    // its numbers are a subtree: the numbering of the note goes on as if it was not there (as in Édition)
                    let (shift, level, numbering) = (cx.shift, cx.level, cx.numbering.clone());
                    cx.shift = level;
                    draw_chunks(ui, cx, chunks, path, index);
                    (cx.shift, cx.level, cx.numbering) = (shift, level, numbering);
                    cx.nested = outer;
                });
            }),
            Chunk::Image { path, width, height, alt } => {
                egui_extras::install_image_loaders(ui.ctx());
                let mut image = egui::Image::new(file_uri(path)).sense(Sense::click());
                image = match (width, height) {
                    (Some(w), Some(h)) => image.fit_to_exact_size(egui::vec2(*w as f32, *h as f32)),
                    (Some(w), None) => image.fit_to_exact_size(egui::vec2(*w as f32, 100_000.0)),
                    // the height is not bounded: the default size of an image is the room left in
                    // the ui, which is 0 high below the first screen, and an svg of 0x0 fails
                    // no size asked: the natural size (an SVG at the size it declares, not stretched to the column), at
                    // most the column wide; the height is bounded by a large number, not by what is left of the ui
                    _ => image.fit_to_original_size(1.0).max_size(egui::vec2(ui.available_width(), 100_000.0)),
                };
                let response = ui.add(image);
                let response = match alt {
                    Some(alt) => response.on_hover_text(alt),
                    None => response,
                };
                if response.clicked() {
                    cx.out.opens.push(open_file(path));
                }
            }
            Chunk::File { path, name, .. } => {
                if ui.link(name).clicked() {
                    cx.out.opens.push(open_file(path));
                }
            }
            Chunk::Vues { path, name, section, height } => {
                let title = match section {
                    Some(s) => format!("{}: {} › {}", cx.o.vues_label, name, s),
                    None => format!("{}: {}", cx.o.vues_label, name),
                };
                in_column(ui, cx, |ui, cx| {
                    framed(ui, cx, &title, open_file(path), |ui, cx| {
                        if let Some(render) = &cx.o.vues_renderer {
                            render(ui, path, section.as_deref(), *height);
                        }
                    });
                });
            }
            Chunk::Circular { name } => notice(ui, name, &cx.o.circular_text),
            Chunk::Missing { name } => notice(ui, name, &cx.o.missing_text),
            Chunk::TooDeep { name, .. } => notice(ui, name, &cx.o.too_deep_text),
        });
    }
}

/// Draws the body of the note `path` (`text` is the whole file: the front matter is not drawn) with its embeds
/// and returns what was clicked. `index` finds the targets of the embeds and of the links.
pub fn note_body(ui: &mut Ui, state: &mut NoteBodyState, text: &str, path: &Path, index: &dyn LinkIndex, o: &NoteBodyOptions) -> NoteBodyOutput {
    let body = frontmatter::split(text).body;
    let key = key_of(body, path, index, o);
    let stale = state.at.is_none_or(|at| at.elapsed() >= o.refresh);
    if state.key != key || stale {
        let chunks = embed::resolve_cached(body, path, index, o.max_depth, &embed::read_text, &mut state.cache);
        // what changed on disk shows now, and the next look is later
        if state.key != key || state.chunks != chunks {
            ui.ctx().request_repaint();
        }
        state.chunks = chunks;
        state.key = key;
        state.at = Some(Instant::now());
    }
    ui.ctx().request_repaint_after(o.refresh);
    let mut cx = Ctx { o, out: NoteBodyOutput::default(), double: None, numbering: Default::default(), nested: false, level: 0, shift: 0 };
    ui.push_id(("finder-note-body", &o.id), |ui| draw_chunks(ui, &mut cx, &state.chunks, path, index));
    if let Some(open) = cx.double.take() {
        if !cx.out.opens.contains(&open) {
            cx.out.opens.push(open);
        }
    }
    cx.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embed::FileIndex;

    fn run_frame(ctx: &egui::Context, state: &mut NoteBodyState, text: &str, index: &FileIndex) -> NoteBodyOutput {
        let mut out = NoteBodyOutput::default();
        let o = NoteBodyOptions::new("t");
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 400.0))), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            out = note_body(ui, state, text, Path::new("/v/a.md"), index, &o);
        });
        output.textures_delta.clear();
        out
    }

    #[test]
    fn embedded_headings_hang_under_the_heading_above() {
        let (t, last) = shift_headings("# A\n```\n# no\n```\n## B\n#tag\n", 2, 0);
        assert_eq!(t, "### A\n```\n# no\n```\n#### B\n#tag\n");
        assert_eq!(last, 4);
        assert_eq!(shift_headings("# A\n", 9, 0).0, "###### A\n");
    }

    #[test]
    fn draws_a_body_with_missing_circular_and_links_without_panicking() {
        let ctx = egui::Context::default();
        let index = FileIndex::from_files(vec!["/v/a.md".into(), "/v/x.pdf".into()]);
        let mut state = NoteBodyState::new();
        let text = "---\nk: v\n---\n# T\n[[a]] et [[nope|alias]]\n![[a]]\n![[absent]]\n![[x.pdf]]\n";
        for _ in 0..3 {
            let out = run_frame(&ctx, &mut state, text, &index);
            assert!(out.opens.is_empty());
        }
        assert!(state.chunks.iter().any(|c| matches!(c, Chunk::Circular { .. })));
        assert!(state.chunks.iter().any(|c| matches!(c, Chunk::Missing { .. })));
        assert!(state.chunks.iter().any(|c| matches!(c, Chunk::File { pdf: true, .. })));
    }

    /// Draws `text` and clicks at `at` on the second frame; gives the output of that frame and the urls egui was
    /// asked to open
    fn click(text: &str, at: egui::Pos2, open_links: bool) -> (NoteBodyOutput, Vec<String>) {
        let ctx = egui::Context::default();
        let index = FileIndex::new();
        let mut state = NoteBodyState::new();
        let mut o = NoteBodyOptions::new("t");
        o.markdown.open_links = open_links;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 400.0));
        let mut result = (NoteBodyOutput::default(), Vec::new());
        let frames = [vec![egui::Event::PointerMoved(at)], vec![egui::Event::PointerMoved(at), egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }], vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }]];
        for (n, events) in frames.into_iter().enumerate() {
            let input = egui::RawInput { screen_rect: Some(screen), events, time: Some(n as f64 * 0.1), ..Default::default() };
            let mut out = NoteBodyOutput::default();
            let mut output = ctx.run_ui(input, |ui| {
                out = note_body(ui, &mut state, text, Path::new("/v/a.md"), &index, &o);
            });
            output.textures_delta.clear();
            let opened: Vec<String> = output.platform_output.commands.iter().filter_map(|c| if let egui::OutputCommand::OpenUrl(u) = c { Some(u.url.clone()) } else { None }).collect();
            if !out.urls.is_empty() || !opened.is_empty() {
                result = (out, opened);
            }
        }
        result
    }

    #[test]
    fn a_link_without_a_scheme_is_a_path() {
        for url in ["app.md", "../x/y.md#part", "#part", "dir/a b.md", "a.md?x=1"] {
            assert!(is_relative_link(url), "{url}");
        }
        for url in ["https://x.org", "mailto:a@b.c", "file:///a.md", "//cdn.x/y", "", "tel:1"] {
            assert!(!is_relative_link(url), "{url}");
        }
    }

    #[test]
    fn a_bare_url_and_a_markdown_link_are_clickable_once() {
        for (text, url) in [
            ("https://exemple.com/page", "https://exemple.com/page"),
            ("[le site](https://exemple.com/m)", "https://exemple.com/m"),
        ] {
            let at = egui::pos2(20.0, 12.0);
            // the core opens it and does not list it
            let (out, opened) = click(text, at, true);
            assert_eq!(opened, vec![url.to_owned()], "{text}");
            assert!(out.urls.is_empty(), "{text}");
            // the app opens it: listed once, not opened by the core
            let (out, opened) = click(text, at, false);
            assert_eq!(out.urls, vec![url.to_owned()], "{text}");
            assert!(opened.is_empty(), "{text}");
        }
        // in code nothing is a link
        let (out, opened) = click("`https://exemple.com`", egui::pos2(20.0, 12.0), true);
        assert!(out.urls.is_empty() && opened.is_empty());
    }
    /// Scans the window with real options (centered column, scroll area) for a click that follows a link
    fn scan(text: &str, tweak: impl Fn(&mut NoteBodyOptions)) -> usize {
        let mut hits = 0;
        for y in [10, 25, 40, 55] {
            for x in (300..700).step_by(50) {
                let at = egui::pos2(x as f32, y as f32);
                let ctx = egui::Context::default();
                let index = FileIndex::new();
                let mut state = NoteBodyState::new();
                let mut o = NoteBodyOptions::new("t");
                o.markdown.open_links = false;
                o.markdown.max_width = Some(820.0);
                o.markdown.align = 0.5;
                tweak(&mut o);
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
                let ev = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                let frames = [vec![egui::Event::PointerMoved(at)], vec![egui::Event::PointerMoved(at)], vec![ev(true)], vec![ev(false)]];
                for (n, events) in frames.into_iter().enumerate() {
                    let input = egui::RawInput { screen_rect: Some(screen), events, time: Some(n as f64 * 0.1), ..Default::default() };
                    let mut out = NoteBodyOutput::default();
                    let mut full = ctx.run_ui(input, |ui| {
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            out = note_body(ui, &mut state, text, Path::new("/v/a.md"), &index, &o);
                        });
                    });
                    full.textures_delta.clear();
                    if !out.urls.is_empty() {
                        hits += 1;
                    }
                }
            }
        }
        hits
    }

    #[test]
    fn links_are_clickable_in_the_real_layout() {
        let para = "Un paragraphe avec un [lien](https://exemple.com/m) au milieu, et https://exemple.org ensuite.\n";
        let table = "| a | b |\n|---|---|\n| [lien](https://exemple.com/t) | https://exemple.org |\n";
        assert!(scan(para, |_| {}) > 0);
        assert!(scan(table, |_| {}) > 0);
    }
}
