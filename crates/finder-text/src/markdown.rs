use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::hash::{Hash, Hasher};

use egui;

pub use crate::mermaid::{preload_fonts, replace_mermaid, MERMAID_THEMES};


/// How a table is drawn
#[derive(Clone, Copy, PartialEq)]
pub enum TableFit {
    /// its natural width, a scroll area if it is wider than the column
    Scroll,
    /// the cells wrap their text so that the table fits the column
    Reformat,
    /// the cells wrap their text so that the table fits the whole available width, out of the column
    FullWidth,
}

/// Which blocks of the text are not drawn as the rest of it
#[derive(Clone)]
pub struct Policies {
    pub table: TableFit,
    pub code_wide: bool,
    pub image_wide: bool,
    pub mermaid_wide: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Rst {
    Plain,
    Heading,
    Directive,
    Comment,
    Marker,
    Literal,
    Strong,
    Emph,
    Role,
    Link,
}

/// The spans of the inline markup of a line of reStructuredText: ``literal``, **strong**, *emphasis*,
/// :role:`text` and `link`_
fn rst_inline(line: &str) -> Vec<(usize, usize, Rst)> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let rest = &line[i..];
        let mut found = None;
        if rest.starts_with("``") {
            if let Some(e) = rest[2..].find("``") {
                found = Some((i + e + 4, Rst::Literal));
            }
        } else if rest.starts_with("**") {
            if let Some(e) = rest[2..].find("**") {
                found = Some((i + e + 4, Rst::Strong));
            }
        } else if b[i] == b':' {
            let name = rest[1..].bytes().take_while(|c| c.is_ascii_alphanumeric() || b"_.+-".contains(c)).count();
            if name > 0 && rest[1 + name..].starts_with(":`") {
                if let Some(e) = rest[name + 3..].find('`') {
                    found = Some((i + name + 3 + e + 1, Rst::Role));
                }
            }
        } else if b[i] == b'`' {
            if let Some(e) = rest[1..].find('`') {
                let mut end = i + e + 2;
                if line[end..].starts_with("__") {
                    end += 2;
                } else if line[end..].starts_with('_') {
                    end += 1;
                }
                found = Some((end, Rst::Link));
            }
        } else if b[i] == b'*' && b.get(i + 1).is_some_and(|c| !c.is_ascii_whitespace() && *c != b'*') {
            if let Some(e) = rest[1..].find('*') {
                if !rest[1..1 + e].ends_with(char::is_whitespace) && e > 0 {
                    found = Some((i + e + 2, Rst::Emph));
                }
            }
        }
        match found {
            Some((end, kind)) => {
                out.push((i, end, kind));
                i = end;
            }
            None => i += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

/// Colors a reStructuredText source: titles and their adornments, directives, comments and targets,
/// list markers, field names and the inline markup
fn rst_job(ui: &egui::Ui, text: &str) -> egui::text::LayoutJob {
    use egui::{text::LayoutJob, Color32, TextFormat};
    let dark = ui.visuals().dark_mode;
    let pick = |d: (u8, u8, u8), l: (u8, u8, u8)| {
        let c = if dark { d } else { l };
        Color32::from_rgb(c.0, c.1, c.2)
    };
    let color = |k: Rst| match k {
        Rst::Plain => ui.visuals().text_color(),
        Rst::Heading => pick((235, 180, 90), (150, 90, 0)),
        Rst::Directive => pick((200, 130, 225), (130, 40, 160)),
        Rst::Comment => ui.visuals().weak_text_color(),
        Rst::Marker => pick((100, 180, 230), (0, 100, 160)),
        Rst::Literal => pick((150, 200, 120), (40, 120, 40)),
        Rst::Strong => pick((240, 160, 120), (170, 60, 20)),
        Rst::Emph => pick((130, 200, 200), (0, 110, 110)),
        Rst::Role => pick((230, 200, 110), (130, 100, 0)),
        Rst::Link => pick((110, 160, 240), (20, 70, 190)),
    };
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let mut job = LayoutJob::default();
    let put = |job: &mut LayoutJob, s: &str, k: Rst| {
        if !s.is_empty() {
            job.append(s, 0.0, TextFormat::simple(font.clone(), color(k)));
        }
    };
    let adornment = |l: &str| {
        let t = l.trim_end();
        let first = t.chars().next();
        t.chars().count() >= 3 && first.is_some_and(|c| c.is_ascii_punctuation()) && t.chars().all(|c| Some(c) == first)
    };
    let lines: Vec<&str> = text.split('\n').collect();
    for (n, full) in lines.iter().enumerate() {
        let line = full.trim_end_matches('\r');
        let tail = &full[line.len()..];
        let indent = line.len() - line.trim_start().len();
        let body = &line[indent..];
        put(&mut job, &line[..indent], Rst::Plain);
        let next = lines.get(n + 1).map(|l| l.trim_end_matches('\r'));
        if adornment(body) && indent == 0 || (!body.is_empty() && indent == 0 && next.is_some_and(|l| adornment(l) && l.trim_end().chars().count() >= body.trim_end().chars().count().min(3)) && !adornment(body)) {
            put(&mut job, body, Rst::Heading);
        } else if let Some(after) = body.strip_prefix(".. ") {
            let name = after.find("::").filter(|e| after[..*e].bytes().all(|c| c.is_ascii_alphanumeric() || b"_-:+".contains(&c)));
            if let Some(e) = name {
                put(&mut job, &body[..3 + e + 2], Rst::Directive);
                for (a, z, k) in rst_segments(&after[e + 2..]) {
                    put(&mut job, &after[e + 2..][a..z], k);
                }
            } else if after.starts_with('_') || after.starts_with('[') {
                put(&mut job, body, Rst::Link);
            } else {
                put(&mut job, body, Rst::Comment);
            }
        } else {
            // a list marker, or a field name (:name:), then the inline markup
            let marker = if body.starts_with("- ") || body.starts_with("* ") || body.starts_with("+ ") || body.starts_with("• ") {
                body.chars().next().map_or(0, char::len_utf8)
            } else {
                let digits = body.bytes().take_while(u8::is_ascii_digit).count();
                if digits > 0 && (body[digits..].starts_with(". ") || body[digits..].starts_with(") ")) { digits + 1 } else { 0 }
            };
            let mut rest = body;
            if marker > 0 {
                put(&mut job, &body[..marker], Rst::Marker);
                rest = &body[marker..];
            } else if body.starts_with(':') && !body.starts_with(":`") {
                if let Some(e) = body[1..].find(':').filter(|e| body[1 + e + 1..].starts_with(' ') || body[1 + e + 1..].is_empty()) {
                    put(&mut job, &body[..e + 2], Rst::Marker);
                    rest = &body[e + 2..];
                }
            }
            for (a, z, k) in rst_segments(rest) {
                put(&mut job, &rest[a..z], k);
            }
        }
        put(&mut job, tail, Rst::Plain);
        if n + 1 < lines.len() {
            put(&mut job, "\n", Rst::Plain);
        }
    }
    job
}

/// The line cut in (start, end, kind) pieces that cover it, plain where there is no markup
fn rst_segments(line: &str) -> Vec<(usize, usize, Rst)> {
    let mut out = Vec::new();
    let mut at = 0;
    for (a, z, k) in rst_inline(line) {
        if a > at {
            out.push((at, a, Rst::Plain));
        }
        out.push((a, z, k));
        at = z;
    }
    if at < line.len() {
        out.push((at, line.len(), Rst::Plain));
    }
    out
}

/// The language given to the highlighter of egui_extras: a name or the extension of a file
fn highlight_language(language: &str) -> &str {
    match language.trim_start_matches('.').to_lowercase().as_str() {
        // no PowerShell in egui_extras: the shell one knows its comments, strings and $variables
        "ps1" | "psm1" | "psd1" | "powershell" | "pwsh" => "sh",
        "mjs" | "cjs" => "js",
        "pyw" => "py",
        _ => language.trim_start_matches('.'),
    }
}

pub use egui_md::{FloatingToc, NumberingState, TocItem};

/// The text size of a markdown text: 15 (egui-md's own, Claude's) at the app's default text size (14), and it
/// follows the text size the user chose in the settings.
pub fn text_size(ui: &egui::Ui) -> Option<f32> {
    Some(ui.style().text_styles[&egui::TextStyle::Body].size * 15.0 / 14.0 * text_scale().factor())
}

/// The size of the text of the notes chosen in the topbar: the sizes of egui-md (13, 15 and 18 for a text of 15)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextScale {
    Small,
    #[default]
    Normal,
    Large,
}

impl TextScale {
    pub const ALL: [TextScale; 3] = [TextScale::Small, TextScale::Normal, TextScale::Large];

    pub fn factor(self) -> f32 {
        match self {
            TextScale::Small => 13.0 / 15.0,
            TextScale::Normal => 1.0,
            TextScale::Large => 18.0 / 15.0,
        }
    }

    /// 0 small, 1 normal, 2 large (the value the app saves)
    pub fn from_u8(n: u8) -> TextScale {
        match n {
            0 => TextScale::Small,
            2 => TextScale::Large,
            _ => TextScale::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TextScale::Small => "Petites polices",
            TextScale::Normal => "Polices normales",
            TextScale::Large => "Grandes polices",
        }
    }
}

static TEXT_SCALE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// The size of the text of the notes (kept between two runs by the app)
pub fn text_scale() -> TextScale {
    TextScale::from_u8(TEXT_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

pub fn set_text_scale(scale: TextScale) {
    TEXT_SCALE.store(scale as u8, std::sync::atomic::Ordering::Relaxed);
}

thread_local! {
    /// the folded sections by key (the path of a note): the rank of their heading in the whole text
    static FOLDS: RefCell<std::collections::BTreeMap<String, std::collections::BTreeSet<usize>>> = RefCell::new(Default::default());
    /// where the numbering of the headings was after the last text shown or edited
    static NUMBERING_END: RefCell<NumberingState> = RefCell::new(NumberingState::default());
    /// the headings of the texts drawn since the last `toc_take`, with their place on the screen
    static TOC_ITEMS: RefCell<Vec<TocItem>> = RefCell::new(Vec::new());
}

/// The headings of the texts drawn (with `floating_toc`) since the last call, in order, with their place on the screen:
/// what `FloatingToc::show` takes for a note that is drawn in pieces
pub fn toc_take() -> Vec<TocItem> {
    TOC_ITEMS.with_borrow_mut(std::mem::take)
}

/// Where the numbering of the headings is after the last markdown text drawn (`show`, `edit`): the `numbering_start` of
/// the next piece of a text that is cut in pieces
pub fn numbering_end() -> NumberingState {
    NUMBERING_END.with_borrow(|n| n.clone())
}

/// The folded sections of every note, to keep between two runs: key (the path) -> ranks of the headings
pub fn folds_snapshot() -> std::collections::BTreeMap<String, Vec<usize>> {
    FOLDS.with_borrow(|f| f.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.clone(), v.iter().copied().collect())).collect())
}

/// Gives back what `folds_snapshot` told
pub fn folds_restore(folds: std::collections::BTreeMap<String, Vec<usize>>) {
    FOLDS.with_borrow_mut(|f| *f = folds.into_iter().map(|(k, v)| (k, v.into_iter().collect())).collect());
}

/// Today as egui-md wants it (`AAAA-MM-JJ`, local time): overdue tasks, the `✅` date of a task checked.
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// Before an editor of a text draws: what is kept for `key` is given to it, unless it has just been changed by the person
/// (`seen` is what the editor held at the last call). `start` is the rank of its first heading in the whole text (0 unless
/// the text is a piece that continues another).
pub fn folds_before(editor: &mut egui_md::MarkdownEditor, key: Option<&str>, start: usize, seen: &mut Vec<usize>) {
    let Some(key) = key else { return };
    let end = start + editor.heading_count();
    let wanted: Vec<usize> = FOLDS.with_borrow(|f| f.get(key).map(|s| s.range(start..end).copied().collect()).unwrap_or_default());
    let now = editor.folded_headings();
    if now == *seen && now != wanted {
        editor.set_folded_headings(&wanted);
        *seen = editor.folded_headings();
    }
}

/// After an editor of a text drew: what the person folded or unfolded is kept for `key`
pub fn folds_after(editor: &egui_md::MarkdownEditor, key: Option<&str>, start: usize, seen: &mut Vec<usize>) {
    let Some(key) = key else { return };
    let now = editor.folded_headings();
    if now == *seen {
        return;
    }
    let end = start + editor.heading_count();
    FOLDS.with_borrow_mut(|f| {
        let set = f.entry(key.to_owned()).or_default();
        set.retain(|i| *i < start || *i >= end);
        set.extend(now.iter().copied());
    });
    *seen = now;
}

/// What `show` takes: the options of `markdown()`, already checked
#[derive(Clone)]
pub struct MarkdownOptions {
    pub max_image_width: Option<usize>,
    pub default_width: Option<usize>,
    /// one of `MERMAID_THEMES`; None follows the theme of the ui
    pub mermaid_theme: Option<String>,
    pub scrollable: bool,
    pub id: String,
    /// a click on a link is also given to the system, which opens the browser
    pub open_links: bool,
    pub max_width: Option<f32>,
    /// 0 left, 0.5 center, 1 right
    pub align: f32,
    pub policies: Policies,
    /// the headings are numbered (1, 1.1, 1.2, 2...) in the margin; the text is not changed
    pub heading_numbers: bool,
    /// a chevron in the margin folds the section of a heading
    pub fold_sections: bool,
    /// a round button that opens the table of contents while the text is scrolled (only when `scrollable`)
    pub floating_toc: bool,
    /// this text continues the numbering of the one drawn before it (a note cut in pieces by its embeds): give
    /// `numbering_end()` of the last one
    pub numbering_start: NumberingState,
    /// where the folded sections of this text are kept between two frames and two runs (the path of the note): see
    /// `folds_snapshot` and `folds_restore`
    pub fold_key: Option<String>,
}

impl Default for MarkdownOptions {
    fn default() -> Self {
        MarkdownOptions {
            max_image_width: None,
            default_width: None,
            mermaid_theme: None,
            scrollable: false,
            id: "markdown".to_string(),
            open_links: true,
            max_width: None,
            align: 0.0,
            policies: Policies { table: TableFit::Scroll, code_wide: false, image_wide: false, mermaid_wide: false },
            heading_numbers: false,
            fold_sections: false,
            floating_toc: false,
            numbering_start: NumberingState::default(),
            fold_key: None,
        }
    }
}

/// One viewer of egui-md per text shown: parsing a document is not done at every frame.
struct Viewer {
    editor: egui_md::MarkdownEditor,
    /// the pass of the last frame that drew it, to drop the viewers of texts that are gone
    seen: u64,
    /// the folded sections the editor held at the last frame
    folds: Vec<usize>,
}

thread_local! {
    static VIEWERS: RefCell<HashMap<(String, u64), Viewer>> = RefCell::new(HashMap::new());
}

/// Shows a markdown text with egui-md, read only. Returns the url of the link clicked, if any.
pub fn show(ui: &mut egui::Ui, text: &str, options: &MarkdownOptions) -> Option<String> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    let key = (options.id.clone(), hasher.finish());
    let pass = ui.ctx().cumulative_pass_nr();

    let theme = options.mermaid_theme.clone();
    let max_width = options.max_width.filter(|w| *w > 0.0);
    let policies = &options.policies;
    let wide = egui_md::WideBlocks {
        table: policies.table == TableFit::FullWidth,
        code: policies.code_wide,
        image: policies.image_wide,
        mermaid: policies.mermaid_wide,
    };
    let table_overflow = match policies.table {
        TableFit::Scroll => egui_md::Overflow::Scroll,
        TableFit::Reformat | TableFit::FullWidth => egui_md::Overflow::Shrink,
    };

    let output = VIEWERS.with_borrow_mut(|viewers| {
        if viewers.len() > 64 {
            viewers.retain(|_, v| v.seen + 120 >= pass);
        }
        let viewer = viewers.entry(key).or_insert_with(|| {
            let mut editor = egui_md::MarkdownEditor::new(text);
            editor.set_slash_menu(false);
            editor.set_emoji_completion(false);
            Viewer { editor, seen: pass, folds: Vec::new() }
        });
        viewer.seen = pass;
        let editor = &mut viewer.editor;
        // the options are cheap to set, and the app may change them between two frames
        editor.set_max_width(max_width);
        editor.set_today(Some(&today()));
        editor.set_align(options.align);
        editor.set_default_width(options.default_width.map(|w| w as f32));
        editor.set_max_image_width(options.max_image_width.map(|w| w as f32));
        editor.set_wide_blocks(wide);
        editor.set_table_overflow(Some(table_overflow));
        editor.set_mermaid_theme(theme.as_deref());
        editor.set_heading_numbers(options.heading_numbers);
        editor.set_fold_sections(options.fold_sections);
        editor.set_floating_toc(options.floating_toc);
        editor.set_text_size(text_size(ui));
        editor.set_numbering_start(options.numbering_start.clone());
        if options.fold_sections {
            folds_before(editor, options.fold_key.as_deref(), options.numbering_start.count, &mut viewer.folds);
        }
        // a rendering that cannot be typed in (egui-md has no read-only mode): the static rendering, the links
        // found by their rectangles
        let mut draw = |ui: &mut egui::Ui| {
            let layout = editor.show_static(ui);
            let pointer = ui.input(|i| i.pointer.interact_pos());
            let over = pointer.and_then(|p| layout.links.iter().find(|l| l.rect.contains(p)));
            if let Some(link) = over {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if ui.input(|i| i.pointer.primary_clicked()) {
                    return Some(link.url.clone());
                }
            }
            None
        };
        let clicked = if options.scrollable {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| draw(ui)).inner
        } else {
            draw(ui)
        };
        if options.fold_sections {
            folds_after(editor, options.fold_key.as_deref(), options.numbering_start.count, &mut viewer.folds);
        }
        NUMBERING_END.with_borrow_mut(|n| *n = editor.numbering_end());
        if options.floating_toc && !options.scrollable {
            TOC_ITEMS.with_borrow_mut(|v| v.extend(editor.toc_items()));
        }
        clicked
    });

    let url = output?;
    if options.open_links {
        finder_style::links::open_link(ui.ctx(), &url);
    }
    Some(url)
}

/// What an app gives the markdown editor of [`edit`] to know its vault: does a note exist (the color of a link), the
/// text of a note to include, and how to draw an embedded `.vues`. All optional, set again at each frame.
#[derive(Default)]
pub struct EditHooks {
    pub exists: Option<Rc<dyn Fn(&str) -> Option<bool>>>,
    pub include: Option<Rc<dyn Fn(&str) -> Option<String>>>,
    /// draws a `![[x.vues]]` or a `![[x.vues#View]]` in its box: the file and the view asked
    pub vues: Option<Rc<dyn Fn(&mut egui::Ui, &Path, Option<&str>)>>,
    /// the headings are numbered in the margin, and their sections can be folded (kept under `fold_key`)
    pub heading_numbers: bool,
    pub fold_sections: bool,
    pub floating_toc: bool,
    pub fold_key: Option<String>,
    /// the width of the column of the text, in points (None: the whole width)
    pub max_width: Option<f32>,
}

/// What [`edit`] tells: the links clicked this frame (a click in the editor follows a link, the caret is placed in one by
/// a click only when it is already in it)
#[derive(Default, Debug)]
pub struct EditOutput {
    pub changed: bool,
    pub link: Option<String>,
    pub wikilink: Option<String>,
}

struct Wiki(Rc<dyn Fn(&str) -> Option<bool>>);
impl egui_md::WikiHost for Wiki {
    fn exists(&self, target: &str) -> Option<bool> {
        (self.0)(target)
    }
}

struct VuesHost(Rc<dyn Fn(&mut egui::Ui, &Path, Option<&str>)>);
impl egui_md::EmbedHost for VuesHost {
    fn handles(&self, ext: &str) -> bool {
        ext == "vues"
    }
    fn show(&self, ui: &mut egui::Ui, cx: &egui_md::EmbedCtx<'_>) {
        match cx.path.as_deref().filter(|p| p.is_file()) {
            Some(path) => (self.0)(ui, path, cx.section),
            None => {
                ui.label("Introuvable");
            }
        }
    }
}

struct Editing {
    editor: egui_md::MarkdownEditor,
    /// what the editor holds, as the app last saw it
    last: String,
    seen: u64,
    folds: Vec<usize>,
}

thread_local! {
    static EDITORS: RefCell<HashMap<String, Editing>> = RefCell::new(HashMap::new());
}

/// Edits a markdown text with egui-md (the Édition mode of a note): `text` is read and written (line ends as LF), `id`
/// tells two editors apart and keeps the caret, `doc_path` is the note (relative links and embeds start from its folder).
pub fn edit(ui: &mut egui::Ui, id: &str, text: &mut String, doc_path: Option<&Path>, hooks: EditHooks) -> EditOutput {
    let pass = ui.ctx().cumulative_pass_nr();
    EDITORS.with_borrow_mut(|all| {
        if all.len() > 16 {
            all.retain(|_, e| e.seen + 600 >= pass);
        }
        let entry = all.entry(id.to_owned()).or_insert_with(|| {
            let mut editor = egui_md::MarkdownEditor::new(text);
            if let Some(p) = doc_path {
                if let Some(dir) = p.parent() {
                    editor.set_base_dir(dir);
                }
                editor.set_document_path(p.to_path_buf());
            }
            Editing { editor, last: text.clone(), seen: pass, folds: Vec::new() }
        });
        entry.seen = pass;
        let editor = &mut entry.editor;
        if let Some(f) = hooks.exists {
            editor.set_wikilink_host(Wiki(f));
        }
        if let Some(f) = hooks.include {
            editor.set_include_resolver(move |name| f(name));
        }
        if let Some(f) = hooks.vues {
            editor.set_embed_host(VuesHost(f));
        }
        if *text != entry.last {
            // the text changed outside the editor (a reload after a conflict, the checks): it is given again
            editor.set_markdown(text);
            entry.last = text.clone();
        }
        editor.set_heading_numbers(hooks.heading_numbers);
        editor.set_fold_sections(hooks.fold_sections);
        editor.set_floating_toc(hooks.floating_toc);
        editor.set_text_size(text_size(ui));
        editor.set_max_width(hooks.max_width.filter(|w| *w > 0.0));
        // tasks as Obsidian's Tasks plugin: `✅ date` when checked, the next occurrence of a recurring one
        editor.set_task_tracking(true);
        editor.set_today(Some(&today()));
        // the task window of egui-md: a click on a pill (📅, 🔁…), « Modifier la tâche… » on a box, « Tâche… » in `/`
        editor.set_task_editor(true);
        if hooks.fold_sections {
            folds_before(editor, hooks.fold_key.as_deref(), 0, &mut entry.folds);
        }
        let out = editor.show(ui);
        if hooks.fold_sections {
            folds_after(editor, hooks.fold_key.as_deref(), 0, &mut entry.folds);
        }
        if out.changed {
            let typed = editor.to_markdown().replace("\r\n", "\n");
            entry.last = typed.clone();
            *text = typed;
        }
        EditOutput { changed: out.changed, link: out.link_clicked, wikilink: out.wikilink_clicked }
    })
}

/// Shows source code with syntax highlighting and line numbers, in a scroll area
pub fn code_view(ui: &mut egui::Ui, text: &str, language: &str, line_numbers: bool, id: &str) {

    let style = ui.style().clone();
    let theme = egui_extras::syntax_highlighting::CodeTheme::from_style(&style);
    // memoized by egui_extras: cheap to call at every frame
    let lang = language.trim_start_matches('.').to_lowercase();
    let mut job = if matches!(lang.as_str(), "rst" | "rest") {
        rst_job(ui, text)
    } else if matches!(lang.as_str(), "feature" | "gherkin") {
        crate::gherkin::job(ui, text)
    } else {
        egui_extras::syntax_highlighting::highlight(ui.ctx(), &style, &theme, text, highlight_language(language))
    };
    job.wrap.max_width = f32::INFINITY; // code is not wrapped: the area scrolls sideways

    egui::ScrollArea::both()
        .id_salt(id.to_owned())
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                if line_numbers {
                    let count = text.lines().count().max(1);
                    let numbers = (1..=count).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
                    let font = egui::TextStyle::Monospace.resolve(ui.style());
                    let color = ui.visuals().weak_text_color();
                    ui.add(egui::Label::new(egui::RichText::new(numbers).font(font).color(color)).selectable(false));
                    ui.add_space(8.0);
                }
                ui.add(egui::Label::new(job).selectable(true).extend());
            });
        });
}


#[cfg(test)]
mod rst_tests {
    use super::*;

    #[test]
    fn inline_markup_is_cut_without_panicking() {
        for line in ["``a`` **b** *c* :ref:`d` `e`_ é `é`__ ``", "* ", "**", ":x:`", "`", "é*é*é", ":é:`x`", "a ``b"] {
            let segs = rst_segments(line);
            let joined: String = segs.iter().map(|(a, z, _)| &line[*a..*z]).collect();
            assert_eq!(joined, line);
        }
        let kinds: Vec<_> = rst_segments("a ``b`` **c**").iter().map(|s| s.2 == Rst::Literal || s.2 == Rst::Strong).collect();
        assert_eq!(kinds, vec![false, true, false, true]);
    }
}


