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
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Frame, Sense, Ui};

use crate::base_view::{base_view, BaseViewOptions, BaseViewState};
use crate::embed::{self, Chunk, Target, VaultIndex};
use crate::frontmatter;
use crate::markdown::{self, MarkdownOptions};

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

/// Draws a `.base` in the box of its embed instead of the built-in [`base_view`]. Given the box's ui and the file
pub type BaseRenderer = Box<dyn Fn(&mut Ui, &Path)>;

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
    /// the title of the box of a base: `Base: name` is drawn with this word first
    pub base_label: String,
    pub missing_text: String,
    pub circular_text: String,
    pub too_deep_text: String,
    /// draws a base in its box instead of the built-in rendering ([`base_view`], read only: the cells are not edited
    /// in an embed)
    pub base_renderer: Option<BaseRenderer>,
    /// the options of the built-in rendering of a base: its texts, the height of the table (360 points), how often the
    /// notes are looked at. `editable` is always off in an embed and the `id` is the one of the embed
    pub base: BaseViewOptions,
}

impl NoteBodyOptions {
    pub fn new(id: impl Into<String>) -> Self {
        NoteBodyOptions {
            id: id.into(),
            markdown: MarkdownOptions::default(),
            max_depth: embed::MAX_DEPTH,
            refresh: Duration::from_millis(1000),
            base_label: "Base".into(),
            missing_text: "Not found".into(),
            circular_text: "Circular embed".into(),
            too_deep_text: "Too many levels".into(),
            base_renderer: None,
            base: BaseViewOptions { editable: false, configurable: false, max_height: Some(360.0), ..BaseViewOptions::new("embed") },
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
    /// the bases drawn in the embeds (by note and base)
    bases: HashMap<String, BaseViewState>,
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

fn key_of(body: &str, path: &Path, index: &VaultIndex, o: &NoteBodyOptions) -> u64 {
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
    bases: &'a mut HashMap<String, BaseViewState>,
    out: NoteBodyOutput,
    /// the open asked by a double click on a box: the innermost box that has it
    double: Option<OpenRequest>,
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

fn draw_markdown(ui: &mut Ui, cx: &mut Ctx, text: &str, from: &Path, index: &VaultIndex) {
    if text.trim().is_empty() {
        return;
    }
    let linked = embed::linkify(text);
    let mut options = cx.o.markdown.clone();
    // a link `[[...]]` is not a url for the system: the click is read here
    options.open_links = false;
    // the numbers and the table of contents were made once for the whole note, in `note_body`
    options.number_headings = None;
    options.toc = false;
    let Some(url) = markdown::show(ui, &linked, &options) else { return };
    match embed::wiki_target(&url) {
        Some(t) => {
            let path = if t.name.is_empty() { Some(from.to_owned()) } else { index.resolve(&t.name, Some(from)).map(Path::to_owned) };
            cx.out.opens.push(OpenRequest { path, name: t.name, heading: t.heading, block: t.block });
        }
        None => {
            // one rule: the core opens the url (`open_links`) OR gives it to the app in `urls`, never both
            if cx.o.markdown.open_links {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
            } else {
                cx.out.urls.push(url);
            }
        }
    }
}

fn draw_chunks(ui: &mut Ui, cx: &mut Ctx, chunks: &[Chunk], from: &Path, index: &VaultIndex) {
    for (n, chunk) in chunks.iter().enumerate() {
        ui.push_id(n, |ui| match chunk {
            Chunk::Markdown(text) => draw_markdown(ui, cx, text, from, index),
            Chunk::Note { target, path, title, chunks } => {
                framed(ui, cx, title, open_note(path, target), |ui, cx| draw_chunks(ui, cx, chunks, path, index));
            }
            Chunk::Image { path, width, height, alt } => {
                egui_extras::install_image_loaders(ui.ctx());
                let mut image = egui::Image::new(file_uri(path)).sense(Sense::click());
                image = match (width, height) {
                    (Some(w), Some(h)) => image.fit_to_exact_size(egui::vec2(*w as f32, *h as f32)),
                    (Some(w), None) => image.fit_to_exact_size(egui::vec2(*w as f32, 100_000.0)),
                    _ => image.max_width(ui.available_width()),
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
            Chunk::Base { path, name } => {
                let title = format!("{}: {}", cx.o.base_label, name);
                framed(ui, cx, &title, open_file(path), |ui, cx| {
                    if let Some(render) = &cx.o.base_renderer {
                        render(ui, path);
                        return;
                    }
                    // `this` of the formulas is the note that holds the embed
                    let key = format!("{}|{}", from.display(), path.display());
                    let mut options: BaseViewOptions = cx.o.base.clone();
                    options.editable = false;
                    options.configurable = false;
                    options.id = key.clone();
                    let state = cx.bases.entry(key).or_default();
                    let out = base_view(ui, state, path, Some(from), index, &options);
                    for open in out.opens {
                        if !cx.out.opens.contains(&open) {
                            cx.out.opens.push(open);
                        }
                    }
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
pub fn note_body(ui: &mut Ui, state: &mut NoteBodyState, text: &str, path: &Path, index: &VaultIndex, o: &NoteBodyOptions) -> NoteBodyOutput {
    // the headings are numbered and the `[TOC]` made for the whole note, before it is cut around its embeds
    let prepare = crate::md_outline::Prepare { number: o.markdown.number_headings, toc: o.markdown.toc, toc_depth: o.markdown.toc_depth };
    let prepared = markdown::prepared_text(frontmatter::split(text).body, &prepare);
    let body = prepared.as_str();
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
    let mut cx = Ctx { o, bases: &mut state.bases, out: NoteBodyOutput::default(), double: None };
    ui.push_id(("pyegui-note-body", &o.id), |ui| draw_chunks(ui, &mut cx, &state.chunks, path, index));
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

    fn run_frame(ctx: &egui::Context, state: &mut NoteBodyState, text: &str, index: &VaultIndex) -> NoteBodyOutput {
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
    fn draws_a_body_with_missing_circular_and_links_without_panicking() {
        let ctx = egui::Context::default();
        let index = VaultIndex::from_files(Path::new("/v"), vec!["/v/a.md".into(), "/v/x.pdf".into()]);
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
        let index = VaultIndex::new();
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

    #[test]
    fn a_base_embed_is_drawn_read_only_with_this_as_the_note() {
        let root = std::env::temp_dir().join(format!("pyegui-notebase-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".obsidian")).unwrap();
        std::fs::write(root.join("host.md"), "---
k: v
---
![[t.base]]
").unwrap();
        std::fs::write(root.join("other.md"), "---
status: open
---
[[host]]
").unwrap();
        std::fs::write(root.join("t.base"), "filters:
  and:
    - file.hasLink(this.file)
views:
  - type: table
    name: T
    order: [file.name, status]
").unwrap();
        let index = VaultIndex::scan(&root);
        let ctx = egui::Context::default();
        let mut state = NoteBodyState::new();
        let host = root.join("host.md");
        let text = std::fs::read_to_string(&host).unwrap();
        let o = NoteBodyOptions::new("t");
        for n in 0..300 {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 500.0))), time: Some(n as f64 * 0.1), ..Default::default() };
            let mut out = NoteBodyOutput::default();
            let mut output = ctx.run_ui(input, |ui| {
                out = note_body(ui, &mut state, &text, &host, &index, &o);
            });
            output.textures_delta.clear();
            assert!(out.opens.is_empty());
            if state.bases.values().any(|b| b.result().is_some_and(|r| r.row_count() > 0)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let base = state.bases.values().next().expect("a base state");
        // `this` is host.md: only the note that links to it is a row
        let result = base.result().expect("result");
        assert_eq!(result.groups[0].rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["other"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
