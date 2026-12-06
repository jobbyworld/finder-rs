//! The window: sidebar, toolbar, the folder in the middle, a preview on the right and a status bar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, Key, Modifiers, RichText};
use finder_widgets::icons;
use finder_style::style;
use finder_files::transfer::Transfer;
use finder_files::watcher::{default_core, expand, lock, Core, Entry};
use serde::{Deserialize, Serialize};

use crate::actions;
use crate::dock::{self, Pane};
use crate::glyphs;
use finder_files::path::{breadcrumb, combo, BreadcrumbOptions, ComboOptions};
use crate::model::{self, History, SortKey, ViewState};
use crate::tagstore::{How, TagStore};
use crate::tagsui;
use crate::terminals::{self, Terminals};
use finder_notes::note_view::OpenRequest;
use crate::viewer::{self, Viewer};
use crate::views::{self, Views};

const STATE_KEY: &str = "finder-state";
const MACOS_BACKDROP_MODES: &[(&str, &str)] = &[
    ("liquid_glass", "Glass"),
    ("liquid_glass_clear", "Glass clear"),
    ("vibrancy", "Vibrancy"),
];
const WINDOWS_BACKDROP_MODES: &[(&str, &str)] = &[
    ("mica", "Mica"),
    ("mica_light", "Mica clair"),
    ("mica_dark", "Mica sombre"),
    ("tabbed", "Tabbed"),
    ("tabbed_light", "Tabbed clair"),
    ("tabbed_dark", "Tabbed sombre"),
    ("acrylic", "Acrylique"),
    ("blur", "Flou"),
];

pub const ACCENTS: [(&str, Color32); 4] = [
    ("Bleu", Color32::from_rgb(59, 130, 246)),
    ("Violet", Color32::from_rgb(139, 92, 246)),
    ("Vert", Color32::from_rgb(34, 197, 94)),
    ("Orange", Color32::from_rgb(249, 115, 22)),
];

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    List,
    Icons,
    Tree,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

/// The look of one theme (light or dark), as the user chose it in the panel: the values of the shell (`shell.*`: the
/// background, the tint, the effects, the window shadow, the buttons of the window) by the name of the keyword of
/// `finder_shell::shell::FIELDS`, and the rules of the boxes by region (`layout.<region>.*`: margin, outline_shown,
/// outline_width, outline_color, rounding, sheet, gap, inner_margin). What is not chosen comes from the style sheet.
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub shell: std::collections::BTreeMap<String, serde_json::Value>,
    pub regions: std::collections::BTreeMap<String, std::collections::BTreeMap<String, serde_json::Value>>,
    /// the color of the texts of the interface in this theme, as `#rrggbb` (None: the one of the style)
    pub text: Option<String>,
    /// "Image" was chosen and no picture is given yet
    #[serde(skip)]
    pub image_wanted: bool,
}

impl Look {
    /// The shell values the user chose, as tokens
    fn shell_tokens(&self) -> finder_shell::shell::ShellTokens {
        let mut tokens = finder_shell::shell::ShellTokens::default();
        for (key, value) in &self.shell {
            if let Some(path) = finder_shell::shell::field_of_kwarg(key) {
                let _ = tokens.set(path, value);
            }
        }
        tokens
    }

    /// The rules of a region the user chose, as layout tokens
    fn region_tokens(values: &std::collections::BTreeMap<String, serde_json::Value>) -> finder_shell::layout::Tokens {
        let number = |key: &str| values.get(key).and_then(|v| v.as_f64()).map(|v| v as f32);
        let color = |key: &str| values.get(key).and_then(|v| v.as_str()).and_then(finder_notes::property_set::parse_hex_loose).map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a));
        finder_shell::layout::Tokens {
            gap: number("gap"),
            margin: number("margin").map(|m| egui::Margin::same(m.round().clamp(0.0, 127.0) as i8)),
            rounding: number("rounding"),
            outline: finder_shell::sheet::OutlineParts { width: number("outline_width"), color: color("outline_color"), shown: values.get("outline_shown").and_then(|v| v.as_bool()) },
            opacity: None,
            inner_margin: number("inner_margin"),
            sheet: color("sheet"),
        }
    }
}

/// The default visuals of a theme (what the outline of the tabs needs: the theme and the stroke of the framework)
fn visuals_of(dark: bool) -> egui::Visuals {
    if dark { egui::Visuals::dark() } else { egui::Visuals::light() }
}

fn is_image(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"))
}

/// The font files installed (.ttf and .otf) by name, sorted: the choices of the fonts of the app
fn installed_fonts() -> &'static [(String, PathBuf)] {
    static FONTS: std::sync::OnceLock<Vec<(String, PathBuf)>> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let mut folders = vec![PathBuf::from("/Library/Fonts"), PathBuf::from("/System/Library/Fonts"), PathBuf::from("/System/Library/Fonts/Supplemental")];
        folders.push(PathBuf::from("/usr/share/fonts"));
        folders.push(PathBuf::from(r"C:\Windows\Fonts"));
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            folders.push(home.join("Library/Fonts"));
            folders.push(home.join(".local/share/fonts"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            folders.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
        }
        let mut found = Vec::new();
        let mut pending: Vec<(PathBuf, u8)> = folders.into_iter().map(|f| (f, 0)).collect();
        while let Some((folder, depth)) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&folder) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if depth < 2 {
                        pending.push((path, depth + 1));
                    }
                    continue;
                }
                let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
                if matches!(ext.as_deref(), Some("ttf" | "otf")) {
                    if let Some(stem) = path.file_stem().and_then(|n| n.to_str()) {
                        found.push((stem.to_owned(), path));
                    }
                }
            }
        }
        found.sort_by_key(|(name, _)| name.to_lowercase());
        found.dedup_by(|a, b| a.0 == b.0);
        found
    })
}

/// The native backdrop put behind the window when the glass is on
fn backdrop_name() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("liquid_glass")
    } else if cfg!(target_os = "windows") {
        Some("acrylic")
    } else {
        None
    }
}

/// What is kept between two runs
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    folder: Option<PathBuf>,
    view: ViewMode,
    theme: ThemeChoice,
    accent: usize,
    sort_key: SortKey,
    ascending: bool,
    show_sidebar: bool,
    show_dock: bool,
    show_terminal: bool,
    terminal_opacity: f32,
    /// the font files chosen for the interface and for the terminal (None: the default ones)
    font_ui: Option<PathBuf>,
    font_terminal: Option<PathBuf>,
    /// the size of the texts of the interface (the body, 14 by default) and of the terminal (13)
    font_size: f32,
    terminal_font_size: f32,
    file_name_font_size: Option<f32>,
    tab_title_font_size: Option<f32>,
    section_font_size: Option<f32>,
    breadcrumb_font_size: Option<f32>,
    info_font_size: Option<f32>,
    /// the side of the icons of the list view (16 by default)
    list_icon_size: Option<f32>,
    tree_icon_size: Option<f32>,
    /// the side of the icons of the icon view (56 by default)
    pub icon_view_size: Option<f32>,
    /// the widths of the columns of the list and of the tree, by view and column key
    column_widths: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f32>>,
    /// the meta properties shown as columns (ids of `meta_defs`)
    meta_columns: Vec<i64>,
    /// the columns hidden with the settings of the header, by view and column key
    hidden_columns: std::collections::BTreeMap<String, Vec<String>>,
    /// the properties already seen: a new one is hidden in the views until the settings show it
    meta_seen: Vec<i64>,
    /// the look of the light theme and of the dark theme, kept apart
    looks: [Look; 2],
    /// an accent chosen with the color picker
    accent_custom: Option<[u8; 3]>,
    show_hidden: bool,
    /// Windows: the folders in the blue of the Finder, not the yellow of the Explorer
    blue_folders: bool,
    /// reload the style sheet when its file changes
    watch_sheet: bool,
    dock: Option<String>,
    open_folders: Vec<PathBuf>,
    /// the sections of the sidebar that are folded (Favoris, Emplacements, Étiquettes)
    closed_sections: Vec<String>,
    /// what the indexation of a folder leaves out
    index_ignore: crate::indexignore::IgnoreRules,
    /// the style sheet (a name of `assets/style_sheets`, "" for none; nothing saved: `finder`)
    sheet_name: Option<String>,
    /// the headings of the notes are numbered, their sections can be folded, and the sections folded by note (the rank of
    /// their heading)
    heading_numbers: bool,
    fold_sections: bool,
    floating_toc: bool,
    /// the notes are drawn in a column of 640 points, and what is wider (tables, code) scrolls instead of shrinking
    narrow_column: bool,
    scroll_overflow: bool,
    /// the bar of tabs is shown for a dock that holds one folder only
    always_show_tabs: bool,
    note_folds: std::collections::BTreeMap<String, Vec<usize>>,
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            folder: None,
            view: ViewMode::List,
            theme: ThemeChoice::System,
            accent: 0,
            sort_key: SortKey::Name,
            ascending: true,
            show_sidebar: true,
            show_dock: true,
            show_terminal: true,
            terminal_opacity: 0.2,
            font_ui: None,
            font_terminal: None,
            font_size: 14.0,
            terminal_font_size: 13.0,
            file_name_font_size: None,
            tab_title_font_size: None,
            section_font_size: None,
            breadcrumb_font_size: None,
            info_font_size: None,
            list_icon_size: None,
            tree_icon_size: None,
            icon_view_size: None,
            column_widths: Default::default(),
            meta_columns: Vec::new(),
            hidden_columns: Default::default(),
            meta_seen: Vec::new(),
            looks: Default::default(),
            accent_custom: None,
            show_hidden: false,
            blue_folders: !cfg!(target_os = "macos"),
            watch_sheet: false,
            dock: None,
            open_folders: Vec::new(),
            closed_sections: Vec::new(),
            index_ignore: Default::default(),
            sheet_name: None,
            heading_numbers: false,
            fold_sections: false,
            floating_toc: false,
            narrow_column: false,
            scroll_overflow: false,
            always_show_tabs: false,
            note_folds: Default::default(),
        }
    }
}

/// How the tree of the tags works: a click shows the items of the tag (sidebar), or puts the tag on the selection (pane)
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TagTreeMode {
    Filter,
    Pick,
}

pub struct FinderApp {
    core: Arc<Mutex<Core>>,
    pub history: History,
    pub view: ViewMode,
    pub theme: ThemeChoice,
    pub accent: usize,
    pub sort_key: SortKey,
    pub ascending: bool,
    show_sidebar: bool,
    show_dock: bool,
    show_terminal: bool,
    pub terminal_opacity: f32,
    pub font_ui: Option<PathBuf>,
    pub font_terminal: Option<PathBuf>,
    pub font_size: f32,
    pub terminal_font_size: f32,
    file_name_font_size: Option<f32>,
    tab_title_font_size: Option<f32>,
    section_font_size: Option<f32>,
    breadcrumb_font_size: Option<f32>,
    info_font_size: Option<f32>,
    /// the side of the icons of the list view (16 by default)
    list_icon_size: Option<f32>,
    tree_icon_size: Option<f32>,
    /// the side of the icons of the icon view (56 by default)
    pub icon_view_size: Option<f32>,
    pub column_widths: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f32>>,
    pub meta_columns: Vec<i64>,
    pub meta_seen: Vec<i64>,
    pub looks: [Look; 2],
    /// the look of the panel of the appearance: the groups folded, the filter
    appearance_set: finder_notes::property_set::PropertySetState,
    /// the name of the style sheet the Appearance panel writes, and what happened at the last write
    save_name: String,
    save_status: String,
    pub accent_custom: Option<[u8; 3]>,
    /// the style sheet in use (a name of `assets/style_sheets`, "" for none)
    pub sheet: String,
    /// reload the style sheet when its file changes, and the file's date at the last look
    watch_sheet: bool,
    sheet_modified: Option<std::time::SystemTime>,
    sheet_checked: f64,
    /// the theme the style was last built for (the sheet gives values for each theme)
    applied_dark: Option<bool>,
    title: String,
    /// a window opened by the first one: it has no native backdrop and closes on its own
    secondary: bool,
    /// the other windows, drawn after this one
    windows: Vec<(egui::ViewportId, Box<FinderApp>)>,
    pub new_window: Option<PathBuf>,
    window_serial: u64,
    #[cfg(target_os = "macos")]
    native: Option<finder_shell::window::NativeWindow>,
    /// the blur, contrast and saturation given to the native backdrop of a second window
    #[cfg(target_os = "macos")]
    native_filter: Option<(u32, f32, f32)>,
    corners_applied: bool,
    /// the keyboard goes back to the view (after a navigation, a search field that is still focused lets it go)
    focus_view: bool,
    custom_titlebar: bool,
    terminals: Terminals,
    pub show_hidden: bool,
    blue_folders: bool,
    closed_sections: std::collections::BTreeSet<String>,
    pub search: String,
    /// the items shown at the last frame, in their order (what the views show: filters and sort included)
    pub items: Vec<Entry>,
    /// the views of the folder (list, icons, tree): the file views of the finder crates
    pub views: Views,
    pub open_folders: std::collections::BTreeSet<PathBuf>,
    pub selected: HashSet<PathBuf>,
    /// the breadcrumb of the bottom bar is a field being typed in (it keeps the focus)
    pub path_editing: bool,
    /// ⌘L: the field of the breadcrumb is to open at the next frame
    pub path_edit_request: bool,
    pub preview_text: Option<(PathBuf, String)>,
    /// copied or cut paths (true: cut)
    pub clipboard: Option<(Vec<PathBuf>, bool)>,
    pub transfer: Transfer,
    /// a move waits here for its files, to select them
    pasted_cut: bool,
    rename: Option<(PathBuf, String)>,
    confirm_delete: Option<Vec<PathBuf>>,
    /// the tag asked to be deleted (its name, until the answer)
    confirm_tag_delete: Option<(i64, String)>,
    /// the name of the tag being edited in the title of its view (the tag, the text)
    tag_title: Option<(i64, String)>,
    /// the action palette: (query, highlighted row)
    palette: Option<(String, usize)>,
    /// the palette shows the tree of the tags (the page that slides in) and its highlighted row
    palette_tags: bool,
    palette_cursor: usize,
    /// what is typed in the field of the page of the tags (a name or a path a/b/c)
    palette_tag_query: String,
    /// the Base SQL pane
    pub sql: crate::sqlpane::SqlState,
    pub notice: Option<String>,
    /// the note a link points at, asked to create: nothing is created before the person confirms
    pub note_create: Option<NoteCreate>,
    /// the walk of "Indexer le dossier" running in a thread: the folder, the count so far, the result when done
    indexing: Option<(PathBuf, Arc<crate::tagstore::IndexProgress>, Arc<Mutex<Option<Option<usize>>>>)>,
    dock: Option<egui_tiles::Tree<Pane>>,
    /// what the system told about the disk, newest last
    pub activity: std::collections::VecDeque<String>,
    select_after: Vec<PathBuf>,
    pub tags: Option<TagStore>,
    pub search_state: crate::search::Search,
    pub index_search: crate::indexsearch::IndexSearch,
    /// how many items the Récents pane asks for
    pub recent_limit: usize,
    pub tag_filter: Option<i64>,
    /// the search or creation field of the tags pane
    pub tags_query: String,
    /// the tags folded in the tree of the sidebar
    tag_state: finder_notes::tag_tree::TagTreeState<i64>,
    pub meta: crate::metaui::MetaUi,
    /// the properties, their values and what they resolve to for the rows shown, until the store changes
    pub meta_cache: std::cell::RefCell<crate::metaui::MetaCache>,
    /// what the cells of the property columns changed, applied once the view is drawn
    pub meta_edits: std::cell::RefCell<Vec<crate::metaui::MetaEdit>>,
    /// a pane to show, asked while the dock was being drawn (a click on the icon of a column)
    pub pending_pane: Option<Pane>,
    /// what the indexation leaves out, and the window that edits it (the text of the entry being typed)
    pub index_ignore: crate::indexignore::IgnoreRules,
    pub index_ignore_edit: Option<String>,
    /// the tags of the rows shown, by path, until the store changes
    tag_cache: std::cell::RefCell<(u64, std::collections::HashMap<PathBuf, std::rc::Rc<Vec<(Color32, String, How)>>>)>,
    /// the tag paths of the rows shown, and the tags of the store with their colors, until the store changes
    tag_paths_cache: std::cell::RefCell<(u64, std::collections::HashMap<PathBuf, std::rc::Rc<tagsui::RowTags>>)>,
    library_cache: std::cell::RefCell<(u64, std::rc::Rc<tagsui::Library>)>,
    /// what the widget of the tags changed in the cells of the rows, applied once the view is drawn
    pub tag_edits: std::cell::RefCell<Vec<tagsui::TagEdit>>,
    opened_cache: std::cell::RefCell<(u64, std::collections::HashMap<String, f64>)>,
    opened_loaded: std::cell::Cell<bool>,
    /// every tag, read once per version of the store (not once per row)
    all_tags: std::cell::RefCell<(u64, Vec<crate::tagstore::Tag>)>,
    tag_counts: std::cell::RefCell<(u64, std::collections::HashMap<i64, usize>)>,
    /// the favorites of the sidebar as drawn at the last frame: their ids, the middle of their rows, the
    /// area of the section (where a folder can be dropped to add one)
    fav_ids: Vec<i64>,
    fav_rows: Vec<f32>,
    fav_rect: Option<egui::Rect>,
    /// the place (an index among the rows) where a favorite being moved, or a folder being dragged over, goes
    fav_insert: Option<usize>,
    /// the favorite being moved with the mouse
    fav_drag: Option<i64>,
    viewer: Option<Viewer>,
    /// the tabs of folders that are not shown: their state, by number of tab
    parked_tabs: std::collections::HashMap<u64, TabState>,
    /// the number of the tab whose state is in the fields above
    current_tab: u64,
    next_tab: u64,
    /// a folder asked to open in a new tab while the dock was drawn (the dock is taken out then)
    new_tab: Option<PathBuf>,
    /// the tab of folder that has the focus: the last one clicked (its tab or its content). Its number, `None` before
    /// the first click. The toolbar and the actions follow it when several tabs are shown at once (a split)
    focus_tab: Option<u64>,
    /// the tab whose folder or file is the context of the window: the toolbar, the breadcrumb and the panes of the dock
    /// (Aperçu, Propriétés...) read it. It is the focused tab, and what a central pane draws is put back after it
    active_tab: u64,
    /// the widget that had the keyboard focus in each tab (an editor, a field), given back when the tab is shown again
    tab_focus: std::collections::HashMap<u64, egui::Id>,
    /// the tabs drawn in the last frame and in this one: a tab that was not shown gets its focus back
    tabs_drawn: (std::collections::HashSet<u64>, std::collections::HashSet<u64>),
#[cfg(feature = "pdf")]
    preview_pdf: Option<(PathBuf, finder_pdf::pdf_view::PdfDocument)>,
}

/// What the path bar shows (`path_bar_path` of finder.py): the file open in the viewer if it still exists, else the
/// selected item (one only), else the folder
fn path_bar_path(viewer: Option<&Path>, selected: &[PathBuf], folder: &Path, exists: impl Fn(&Path) -> bool) -> PathBuf {
    match (viewer, selected) {
        (Some(file), _) if exists(file) => file.to_path_buf(),
        (_, [one]) => one.clone(),
        _ => folder.to_path_buf(),
    }
}

/// The content of a new `.vues` (same text as finder.py)
const NEW_VUES: &str = "# Vues : un modèle à corriger (un tableau, un calendrier et un kanban sur les fichiers de ce dossier)\n# Le format est décrit dans docs/vues-format.md\nversion: 1\ntarget:\n  roots: [\".\"]       # le dossier de ce fichier ; \"~/Documents\" ou un chemin absolu marchent aussi\n  kind: files        # files, folders ou all\n  recursive: false   # true : avec les sous-dossiers\n  # filters: 'file.ext == \"pdf\"'\nviews:\n  - type: table\n    name: Tableau\n    order: [file.name, file.ext, file.size, file.mtime]\n    sort:\n      - property: file.mtime\n        direction: desc\n    # groupBy:\n    #   property: file.ext\n  - type: calendar\n    name: Calendrier\n    date: file.mtime\n  - type: kanban\n    name: Kanban\n    # column: meta.Statut   # une propriété à choix, créée dans le panneau Propriétés\n";

#[cfg(test)]
mod path_bar_tests {
    use super::*;

    #[test]
    fn the_new_vues_template_reads_and_has_its_three_views() {
        assert!(finder_notes::vues::validate(NEW_VUES).is_empty());
        let v = finder_notes::vues::Vues::parse(NEW_VUES).unwrap();
        assert_eq!(v.views.len(), 3);
        assert!(NEW_VUES.ends_with("Propriétés\n") && !NEW_VUES.contains('\r'));
    }

    #[test]
    fn the_path_bar_shows_the_viewer_then_the_selection_then_the_folder() {
        let folder = Path::new("/v");
        let (a, b) = (PathBuf::from("/v/a.md"), PathBuf::from("/v/b.md"));
        let all = |_: &Path| true;
        assert_eq!(path_bar_path(Some(&a), &[b.clone()], folder, all), a);
        assert_eq!(path_bar_path(None, &[b.clone()], folder, all), b);
        assert_eq!(path_bar_path(None, &[a.clone(), b.clone()], folder, all), folder);
        assert_eq!(path_bar_path(None, &[], folder, all), folder);
        // the file of the viewer is gone: the selection, else the folder
        let gone = |p: &Path| p != Path::new("/v/a.md");
        assert_eq!(path_bar_path(Some(&a), &[b.clone()], folder, gone), b);
        assert_eq!(path_bar_path(Some(&a), &[], folder, gone), folder);
    }
}

/// The space between the modes of a note and the views of the files in the topbar (`note_modes_gap` of the sheet)
const NOTE_MODES_GAP: f32 = 8.0;

/// The question of a link to a note that does not exist
pub struct NoteCreate {
    pub file: PathBuf,
    pub name: String,
    /// the note the link is in (its vault is the one to walk again)
    pub from: PathBuf,
    /// the dialog has not been drawn yet: the button that confirms takes the focus
    pub fresh: bool,
}

/// What belongs to a tab of folder: the folder and its history, the views, the selection, the search
/// and the file open instead of the folder. The state of the tab shown is in the fields of the app, the
/// others are parked here and swapped in when their tab is shown
pub struct TabState {
    history: History,
    view: ViewMode,
    sort_key: SortKey,
    ascending: bool,
    search: String,
    items: Vec<Entry>,
    views: Views,
    open_folders: std::collections::BTreeSet<PathBuf>,
    selected: HashSet<PathBuf>,
    tag_filter: Option<i64>,
    viewer: Option<Viewer>,
}

impl FinderApp {
    /// The state of a new tab on a folder
    fn new_tab_state(&self, folder: PathBuf) -> TabState {
        TabState {
            views: Views::new(&self.core, &folder, self.show_hidden),
            history: History::new(folder),
            view: self.view,
            sort_key: self.sort_key,
            ascending: self.ascending,
            search: String::new(),
            items: Vec::new(),
            open_folders: Default::default(),
            selected: HashSet::new(),
            tag_filter: None,
            viewer: None,
        }
    }

    /// Puts the selected items among the favorites, or the item shown (the file of the viewer, else the
    /// folder) when nothing is selected
    pub fn add_favorites(&mut self) {
        let mut paths = self.selected_paths();
        if paths.is_empty() {
            paths.push(self.viewer_path().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf()));
        }
        if let Some(store) = &mut self.tags {
            for path in paths {
                store.add_favorite(&path);
            }
        }
    }

    /// Asks for a folder in a new tab, next to the one shown: it opens at the start of the next frame
    pub fn open_in_new_tab(&mut self, folder: PathBuf) {
        self.new_tab = Some(folder);
    }

    /// What a new tab or window opens: the item selected when it can be shown (a folder, or a file the
    /// viewer reads: markdown, PDF, image, text), else the folder that holds it; nothing selected, the item
    /// shown now (the file of the viewer, else the folder)
    pub fn new_target(&self) -> PathBuf {
        match self.selected_paths().into_iter().next() {
            Some(path) if path.is_dir() => path,
            Some(path) if viewer::can_view(&path) => path,
            Some(path) => path.parent().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf()),
            None => self.viewer_path().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf()),
        }
    }

    fn make_new_tab(&mut self, target: PathBuf) {
        // a file opens in the viewer of the new tab, in the folder that holds it
        let (folder, file) = if target.is_file() {
            (target.parent().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf()), Some(target))
        } else {
            (target, None)
        };
        let id = self.next_tab;
        self.next_tab += 1;
        let mut state = self.new_tab_state(folder);
        if let Some(file) = file {
            state.viewer = Viewer::open(&file, &self.core);
        }
        self.parked_tabs.insert(id, state);
        let after = self.current_tab;
        if let Some(tree) = self.dock.as_mut() {
            dock::add_central(tree, id, after);
        }
        self.show_dock = true;
    }

    /// Puts the state of the tab `id` in the fields of the app, the state that was there is parked
    pub fn swap_tab(&mut self, id: u64) {
        if id == self.current_tab {
            return;
        }
        let Some(mut state) = self.parked_tabs.remove(&id) else { return };
        std::mem::swap(&mut self.history, &mut state.history);
        std::mem::swap(&mut self.view, &mut state.view);
        std::mem::swap(&mut self.sort_key, &mut state.sort_key);
        std::mem::swap(&mut self.ascending, &mut state.ascending);
        std::mem::swap(&mut self.search, &mut state.search);
        std::mem::swap(&mut self.items, &mut state.items);
        std::mem::swap(&mut self.views, &mut state.views);
        std::mem::swap(&mut self.open_folders, &mut state.open_folders);
        std::mem::swap(&mut self.selected, &mut state.selected);
        std::mem::swap(&mut self.tag_filter, &mut state.tag_filter);
        std::mem::swap(&mut self.viewer, &mut state.viewer);
        self.parked_tabs.insert(self.current_tab, state);
        self.current_tab = id;
    }

    /// A tab is closed: its state is dropped (the one shown is replaced by another tab first)
    pub fn close_tab(&mut self, id: u64) {
        if id == self.current_tab {
            if let Some(&other) = self.parked_tabs.keys().min() {
                self.swap_tab(other);
            }
        }
        self.parked_tabs.remove(&id);
    }

    /// The tab `n` has the focus (a click on its tab or in its content)
    pub fn focus_tab(&mut self, n: u64) {
        if self.focus_tab != Some(n) {
            self.focus_tab = Some(n);
            self.active_tab = n;
        }
    }

    /// The state of the window is the one of the active tab again (a central pane put its own in the fields of the app)
    pub fn restore_active_tab(&mut self) {
        self.swap_tab(self.active_tab);
    }

    /// What the tab `n` does with the keyboard focus while its content is drawn by `draw`: the widget that had it is given
    /// back when the tab comes back (a tab hidden draws nothing, so egui forgets its focus), and what takes it is kept
    pub fn with_tab_focus(&mut self, ctx: &egui::Context, n: u64, rect: egui::Rect, draw: impl FnOnce(&mut Self)) {
        let was_drawn = self.tabs_drawn.0.contains(&n);
        self.tabs_drawn.1.insert(n);
        let before = ctx.memory(|m| m.focused());
        if !was_drawn && self.focus_tab == Some(n) && before.is_none() {
            if let Some(id) = self.tab_focus.get(&n).copied() {
                ctx.memory_mut(|m| m.request_focus(id));
            }
        }
        let before = ctx.memory(|m| m.focused());
        draw(self);
        // a press inside the pane makes it the tab that has the focus, even on an empty place
        let pressed = ctx.input(|i| i.pointer.any_pressed()) && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| rect.contains(p));
        if pressed {
            self.focus_tab(n);
            ctx.request_repaint();
        }
        let after = ctx.memory(|m| m.focused());
        if after.is_some() && after != before {
            self.tab_focus.insert(n, after.unwrap());
            self.focus_tab(n);
        }
    }

    /// The frame starts: the tabs drawn in the last one are known
    pub fn begin_tabs_frame(&mut self) {
        self.tabs_drawn.0 = std::mem::take(&mut self.tabs_drawn.1);
    }

    /// The tab shows a file (in the viewer) and not its folder
    pub fn tab_has_file(&self, id: u64) -> bool {
        if id == self.current_tab {
            self.viewer.is_some()
        } else {
            self.parked_tabs.get(&id).is_some_and(|t| t.viewer.is_some())
        }
    }

    /// The title of a tab: its folder, or its file
    pub fn tab_title(&self, id: u64) -> String {
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Finder".into());
        if id == self.current_tab {
            return self.viewer_path().map(name).unwrap_or_else(|| name(self.folder()));
        }
        match self.parked_tabs.get(&id) {
            Some(t) => t.viewer.as_ref().map(|v| name(&v.path)).unwrap_or_else(|| name(t.history.current())),
            None => String::new(),
        }
    }

    pub fn new(cc: &eframe::CreationContext<'_>, start: Option<PathBuf>, custom_titlebar: bool) -> Self {
        // the system fonts of the diagrams are loaded on a thread now, not on the first note that has one
        finder_text::markdown::preload_fonts();
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let mut saved: Saved = cc
            .storage
            .and_then(|s| s.get_string(STATE_KEY))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        crate::notes::set_heading_numbers(saved.heading_numbers);
        crate::notes::set_fold_sections(saved.fold_sections);
        crate::notes::set_floating_toc(saved.floating_toc);
        crate::notes::set_narrow_column(saved.narrow_column);
        crate::notes::set_scroll_overflow(saved.scroll_overflow);
        dock::set_always_show_tabs(saved.always_show_tabs);
        finder_text::markdown::folds_restore(std::mem::take(&mut saved.note_folds));
        // FINDER_SHEET tries a sheet without choosing it in the panel
        if let Ok(name) = std::env::var("FINDER_SHEET") {
            saved.sheet_name = Some(name);
        }
        // FINDER_THEME=light|dark|system, to compare a theme without changing the saved one
        match std::env::var("FINDER_THEME").as_deref() {
            Ok("light") => saved.theme = ThemeChoice::Light,
            Ok("dark") => saved.theme = ThemeChoice::Dark,
            Ok("system") => saved.theme = ThemeChoice::System,
            _ => {}
        }
        cc.egui_ctx.set_fonts(fonts(terminals::nerd_font().as_deref(), saved.font_ui.as_deref(), saved.font_terminal.as_deref()));
        Self::build(&cc.egui_ctx, saved, start, custom_titlebar)
    }

    /// Another window of the app: its own folder, view and selection, the look of this one, no
    /// terminal and no dock
    pub fn new_window(&self, ctx: &egui::Context, target: PathBuf) -> Self {
        // a file opens in the viewer of the new window, in the folder that holds it
        let (folder, file) = if target.is_file() {
            (target.parent().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf()), Some(target))
        } else {
            (target, None)
        };
        let saved = Saved {
            view: self.view,
            theme: self.theme,
            accent: self.accent,
            looks: self.looks.clone(),
            accent_custom: self.accent_custom,
            show_hidden: self.show_hidden,
            blue_folders: self.blue_folders,
            sheet_name: Some(self.sheet.clone()),
            show_dock: false,
            show_terminal: false,
            terminal_opacity: self.terminal_opacity,
            font_ui: self.font_ui.clone(),
            font_terminal: self.font_terminal.clone(),
            font_size: self.font_size,
            terminal_font_size: self.terminal_font_size,
            file_name_font_size: self.file_name_font_size,
            tab_title_font_size: self.tab_title_font_size,
            section_font_size: self.section_font_size,
            breadcrumb_font_size: self.breadcrumb_font_size,
            info_font_size: self.info_font_size,
            list_icon_size: self.list_icon_size,
            tree_icon_size: self.tree_icon_size,
            icon_view_size: self.icon_view_size,
            column_widths: self.column_widths.clone(),
            meta_columns: self.meta_columns.clone(),
            meta_seen: self.meta_seen.clone(),
            hidden_columns: self.views.hidden_columns(),
            ..Saved::default()
        };
        let mut app = Self::build(ctx, saved, Some(folder), false);
        app.secondary = true;
        if let Some(file) = file {
            app.viewer = Viewer::open(&file, &self.core);
        }
        app
    }

    fn build(ctx: &egui::Context, saved: Saved, start: Option<PathBuf>, custom_titlebar: bool) -> Self {
        // without a `shell.background` of the user or of the sheet, the native glass of the system (if there is one)
        if let Some(name) = backdrop_name() {
            finder_shell::shell::update_rules(|rules| {
                rules.background.get_or_insert_with(|| finder_shell::shell::Background::Backdrop(name.to_owned()));
            });
        }
        let font_path = terminals::nerd_font();
        let home = home();
        let folder = start
            .map(|p| expand(&p))
            .filter(|p| is_dir_within(p, 1.5))
            .or(saved.folder.filter(|p| is_dir_within(p, 1.5)))
            .unwrap_or(home);
        let folder_for_terminal = folder.clone();
        finder_widgets::icons::set_blue(saved.blue_folders);
        // the icon of the .vues files, instead of the generic one
        finder_widgets::icons::set_extension_icon("vues", Some(include_bytes!("../../assets/app_icon/vues.svg").to_vec()));
        let sheet = saved.sheet_name.clone().unwrap_or_else(|| "finder".to_owned());
        crate::sheets::set_current(&sheet);
        let core = default_core();
        let mut views = Views::new(&core, &folder, saved.show_hidden);
        views.set_column_widths(&saved.column_widths);
        views.set_hidden_columns(&saved.hidden_columns);
        views.open_in_tree(&saved.open_folders);
        let mut app = FinderApp {
            core,
            history: History::new(folder),
            view: saved.view,
            theme: saved.theme,
            accent: saved.accent.min(ACCENTS.len() - 1),
            sort_key: saved.sort_key,
            ascending: saved.ascending,
            show_sidebar: saved.show_sidebar,
            show_dock: saved.show_dock,
            show_terminal: saved.show_terminal,
            terminal_opacity: saved.terminal_opacity.clamp(0.0, 1.0),
            font_ui: saved.font_ui,
            font_terminal: saved.font_terminal,
            font_size: saved.font_size.clamp(9.0, 24.0),
            terminal_font_size: saved.terminal_font_size.clamp(8.0, 30.0),
            file_name_font_size: saved.file_name_font_size.filter(|v| v.is_finite()).map(|v| v.clamp(8.0, 24.0)),
            tab_title_font_size: saved.tab_title_font_size.filter(|v| v.is_finite()).map(|v| v.clamp(8.0, 24.0)),
            section_font_size: saved.section_font_size.filter(|v| v.is_finite()).map(|v| v.clamp(8.0, 24.0)),
            breadcrumb_font_size: saved.breadcrumb_font_size.filter(|v| v.is_finite()).map(|v| v.clamp(8.0, 24.0)),
            info_font_size: saved.info_font_size.filter(|v| v.is_finite()).map(|v| v.clamp(8.0, 18.0)),
            list_icon_size: saved.list_icon_size.filter(|v| v.is_finite()).map(|v| v.clamp(12.0, 64.0)),
            tree_icon_size: saved.tree_icon_size.filter(|v| v.is_finite()).map(|v| v.clamp(12.0, 64.0)),
            icon_view_size: saved.icon_view_size.filter(|v| v.is_finite()).map(|v| v.clamp(16.0, 256.0)),
            column_widths: saved.column_widths.clone(),
            meta_columns: saved.meta_columns.clone(),
            meta_seen: saved.meta_seen.clone(),
            looks: saved.looks,
            watch_sheet: saved.watch_sheet,
            sheet_modified: None,
            sheet_checked: 0.0,
            appearance_set: Default::default(),
            save_name: String::new(),
            save_status: String::new(),
            accent_custom: saved.accent_custom,
            sheet,
            applied_dark: None,
            title: String::new(),
            secondary: false,
            windows: Vec::new(),
            new_window: None,
            window_serial: 0,
            #[cfg(target_os = "macos")]
            native: None,
            #[cfg(target_os = "macos")]
            native_filter: None,
            corners_applied: false,
            focus_view: false,
            custom_titlebar,
            terminals: Terminals::new(&folder_for_terminal, font_path.as_deref()),
            show_hidden: saved.show_hidden,
            blue_folders: saved.blue_folders,
            closed_sections: saved.closed_sections.iter().cloned().collect(),
            search: String::new(),
            items: Vec::new(),
            views,
            open_folders: saved.open_folders.into_iter().collect(),
            selected: HashSet::new(),
            path_editing: false,
            path_edit_request: false,
            preview_text: None,
            clipboard: None,
            transfer: Transfer::new(),
            pasted_cut: false,
            rename: None,
            confirm_delete: None,
            confirm_tag_delete: None,
            tag_title: None,
            palette: None,
            palette_tags: false,
            palette_cursor: 0,
            palette_tag_query: String::new(),
            sql: Default::default(),
            notice: None,
            note_create: None,
            indexing: None,
            dock: Some(dock::restore(saved.dock.as_deref())),
            activity: Default::default(),
            select_after: Vec::new(),
            tags: TagStore::open(None).ok(),
            search_state: Default::default(),
            index_search: Default::default(),
            recent_limit: crate::tagsui::RECENT_PAGE,
            tag_filter: None,
            tags_query: String::new(),
            tag_state: Default::default(),
            meta: Default::default(),
            meta_cache: Default::default(),
            meta_edits: Default::default(),
            pending_pane: None,
            index_ignore: saved.index_ignore.clone(),
            index_ignore_edit: None,
            tag_cache: Default::default(),
            tag_paths_cache: Default::default(),
            library_cache: Default::default(),
            tag_edits: Default::default(),
            opened_cache: Default::default(),
            opened_loaded: Default::default(),
            all_tags: Default::default(),
            tag_counts: Default::default(),
            fav_ids: Vec::new(),
            fav_rows: Vec::new(),
            fav_rect: None,
            fav_insert: None,
            fav_drag: None,
            viewer: None,
            parked_tabs: Default::default(),
            current_tab: 0,
            next_tab: 1,
            new_tab: None,
            focus_tab: None,
            active_tab: 0,
            tab_focus: Default::default(),
            tabs_drawn: Default::default(),
            #[cfg(feature = "pdf")]
            preview_pdf: None,
        };
        app.apply_theme(ctx);
        app
    }

    #[allow(dead_code)]
    pub fn dock_tree(&mut self) -> &mut Option<egui_tiles::Tree<Pane>> {
        &mut self.dock
    }

    pub fn folder(&self) -> &Path {
        self.history.current()
    }

    pub fn go(&mut self, folder: PathBuf) {
        if is_dir_within(&folder, 1.5) {
            self.leave();
            self.history.visit(folder);
            self.after_navigation();
            self.history.remember(None); // the viewer is closed there
        }
    }

    /// Records the folder and everything it contains in the database, in a thread (one walk at a time);
    /// the result goes to the Activités pane
    pub fn index_folder(&mut self, folder: PathBuf) {
        if self.indexing.is_some() {
            self.activity.push_back("Indexation déjà en cours".into());
            return;
        }
        let progress = Arc::new(crate::tagstore::IndexProgress::default());
        let result = Arc::new(Mutex::new(None));
        self.activity.push_back(format!("Indexation de {}…", folder.display()));
        let (p, r, f, rules) = (progress.clone(), result.clone(), folder.clone(), self.index_ignore.clone());
        std::thread::spawn(move || {
            let n = crate::tagstore::index_tree(None, &f, &rules, &p);
            *r.lock().unwrap() = Some(n);
        });
        self.indexing = Some((folder, progress, result));
    }

    /// Called at each frame: reports the end of the walk
    pub fn is_indexing(&self) -> bool {
        self.indexing.is_some()
    }

    /// The folder being indexed and how far the walk is, for the Activités pane
    pub fn index_progress(&self) -> Option<(&Path, &crate::tagstore::IndexProgress)> {
        self.indexing.as_ref().map(|(folder, progress, _)| (folder.as_path(), progress.as_ref()))
    }

    /// Stops the walk at the next folder
    pub fn cancel_indexing(&self) {
        if let Some((_, progress, _)) = &self.indexing {
            progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn poll_indexing(&mut self, ctx: &egui::Context) {
        let Some((folder, progress, result)) = &self.indexing else { return };
        let cancelled = progress.cancel.load(std::sync::atomic::Ordering::Relaxed);
        let done = *result.lock().unwrap();
        match done {
            Some(n) => {
                let text = match n {
                    Some(n) => format!("Indexation terminée : nombre de fichiers indexés : {n} (dans {})", folder.display()),
                    None if cancelled => format!("Indexation de {} annulée", folder.display()),
                    None => format!("Indexation de {} impossible", folder.display()),
                };
                self.activity.push_back(text);
                self.indexing = None;
                // the folders are known now: the rules read their names
                if n.is_some() {
                    self.apply_meta_rules_notice();
                }
            }
            None => ctx.request_repaint_after(std::time::Duration::from_millis(250)),
        }
    }

    /// Applies the rules of the properties and says in the activity what they wrote
    pub fn apply_meta_rules_notice(&mut self) {
        let Some(store) = self.tags.as_mut() else { return };
        if store.meta_rules().is_empty() {
            return;
        }
        let (written, unknown) = store.apply_meta_rules();
        self.activity.push_back(format!("Règles des propriétés : {written} valeur(s) écrite(s)"));
        if !unknown.is_empty() {
            self.activity.push_back(format!("Règles des propriétés : propriété inconnue : {}", unknown.join(", ")));
        }
    }

    fn after_navigation(&mut self) {
        // leaving a tag view: going to a folder shows the folder
        self.tag_filter = None;
        self.viewer = None;
        self.selected.clear();
        self.search.clear();
        self.focus_view = true;
        // navigation records the folder and its files in the database, in a thread: the window never waits for it
        if self.tags.is_some() {
            let folder = self.folder().to_path_buf();
            std::thread::spawn(move || {
                crate::tagstore::index_children(None, &folder);
            });
        }
    }

    /// The markdown file to export: the one selected, else the one open in the central view
    #[cfg(feature = "pdf")]
    pub fn markdown_target(&self) -> Option<PathBuf> {
        let is_md = |p: &Path| p.extension().is_some_and(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "md" | "markdown"));
        if self.selected.len() == 1 {
            if let Some(p) = self.selected_paths().into_iter().next().filter(|p| is_md(p)) {
                return Some(p);
            }
        }
        self.viewer.as_ref().map(|v| v.path.clone()).filter(|p| is_md(p))
    }

    /// Opens a folder here, a file with the application of the system
    pub fn open(&mut self, path: &Path) {
        if let Some(store) = self.tags.as_mut() {
            store.opened(path);
        }
        if path.is_dir() && !path.extension().is_some_and(|x| x == "app") {
            self.go(path.to_path_buf());
        } else if let Some(viewer) = Viewer::open(path, &self.core) {
            self.viewer = Some(viewer);
        } else {
            open_with_system(path);
        }
    }

    /// What "Ouvrir avec l'app système" opens: the selected item (a file with its default
    /// application, a folder in the file manager), else the current folder
    pub fn system_target(&self) -> Option<PathBuf> {
        let target = self.viewer_path().map(Path::to_path_buf).or_else(|| self.selected_paths().into_iter().next()).unwrap_or_else(|| self.folder().to_path_buf());
        target.exists().then_some(target)
    }

    pub fn open_in_system(&self) {
        if let Some(path) = self.viewer_path() {
            open_with_system(path);
            return;
        }
        for path in self.selected_paths() {
            open_with_system(&path);
        }
        if self.selected.is_empty() {
            open_with_system(self.folder());
        }
    }

    /// The outline of the tabs and panes: the "edge" of the style sheet (the one outline of every box), the stroke of
    /// the framework without a sheet
    pub fn outline(&self, visuals: &egui::Visuals, active: bool) -> (f32, egui::Color32) {
        let kind = if active { "active" } else { "inactive" };
        let chosen = self.looks[visuals.dark_mode as usize].regions.get("dock");
        let width = chosen.and_then(|r| r.get(&format!("tab_{kind}_width"))).and_then(|v| v.as_f64()).map(|v| v as f32);
        let color = chosen
            .and_then(|r| r.get(&format!("tab_{kind}_color")))
            .and_then(|v| v.as_str())
            .and_then(finder_notes::property_set::parse_hex_loose)
            .map(|[r, g, b, a]| egui::Color32::from_rgba_unmultiplied(r, g, b, a));
        let (base_width, base_color) = self.base_outline(visuals, active);
        (width.unwrap_or(base_width), color.unwrap_or(base_color))
    }

    /// The outline without the choice of the user: `tabs.active_stroke` / `tabs.inactive_stroke` of the style sheet, else
    /// the "edge" of the sheet (the one outline of every box), the stroke of the framework without a sheet
    fn base_outline(&self, visuals: &egui::Visuals, active: bool) -> (f32, egui::Color32) {
        let tokens = finder_widgets::tabs::tokens(visuals.dark_mode, false);
        if let Some(stroke) = if active { tokens.active_stroke } else { tokens.inactive_stroke } {
            return (stroke.width, stroke.color);
        }
        if crate::sheets::current().is_some() {
            crate::sheets::stroke("edge", visuals.dark_mode)
        } else {
            let s = visuals.widgets.noninteractive.bg_stroke;
            (s.width, s.color)
        }
    }

    pub fn accent_color(&self) -> egui::Color32 {
        // the primary color of the style sheet (`app.accent`) comes first
        if let Some(color) = crate::sheets::color("accent", self.applied_dark.unwrap_or(true)) {
            return egui::Color32::from_rgb(color.r(), color.g(), color.b());
        }
        self.accent_custom.map(|[r, g, b]| egui::Color32::from_rgb(r, g, b)).unwrap_or(ACCENTS[self.accent].1)
    }

    /// The theme shown: the one chosen, or the one of the system
    pub fn shown_dark(&self, ctx: &egui::Context) -> bool {
        match self.theme {
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
            ThemeChoice::System => ctx.system_theme().map_or_else(|| ctx.global_style().visuals.dark_mode, |t| t == egui::Theme::Dark),
        }
    }

    pub fn apply_theme(&mut self, ctx: &egui::Context) {
        ctx.set_theme(match self.theme {
            ThemeChoice::System => egui::ThemePreference::System,
            ThemeChoice::Light => egui::ThemePreference::Light,
            ThemeChoice::Dark => egui::ThemePreference::Dark,
        });
        let accent = self.accent_color();
        let shown = self.shown_dark(ctx);
        self.applied_dark = Some(shown);
        // the opacity of each glass is its own setting, whatever is behind
        let mode = Some(style::GlassMode::Full);
        // the glass levels of the style sheet (for the theme shown), else those of the framework
        let levels = style::GlassLevels {
            scale: crate::sheets::try_number("glass_opacity", shown).unwrap_or(style::GlassLevels::DEFAULT.scale),
            central: crate::sheets::try_number("glass_central", shown).or(style::GlassLevels::DEFAULT.central),
            dock: crate::sheets::try_number("glass_dock", shown).or(style::GlassLevels::DEFAULT.dock),
            sidebar: crate::sheets::try_number("glass_sidebar", shown).or(style::GlassLevels::DEFAULT.sidebar),
            bars: crate::sheets::try_number("glass_bars", shown).or(style::GlassLevels::DEFAULT.bars),
            ..style::GlassLevels::DEFAULT
        };
        if let Ok(mut state) = style::THEME.lock() {
            *state = style::ThemeState { accent: Some(accent), glass: mode, levels, tint: None };
        }
        // the base style: the accent and the glass
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let mut s = style::default_style(theme);
            match mode {
                Some(mode) => style::modern_glass_style(&mut s, None, accent, mode, levels),
                None => style::accent_style(&mut s, accent),
            }
            ctx.set_style_of(theme, s);
        }
        // the tokens of the style sheet, over the accent and the glass (it resets what a previous one gave)
        crate::sheets::apply(ctx);
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let mut s = (*ctx.style_of(theme)).clone();
            // the size of the texts of the interface: every size of the style follows the body one (14)
            let scale = self.font_size / 14.0;
            if (scale - 1.0).abs() > 0.001 {
                for font in s.text_styles.values_mut() {
                    font.size *= scale;
                }
            }
            if let Some([r, g, b, _]) = self.looks[(theme == egui::Theme::Dark) as usize].text.as_deref().and_then(finder_notes::property_set::parse_hex_loose) {
                s.visuals.override_text_color = Some(Color32::from_rgb(r, g, b));
            }
            ctx.set_style_of(theme, s);
        }
        self.terminals.apply_sheet();
        dock::apply_dock_defaults();
        self.apply_user_look(shown);
        for dark in [false, true] {
            if let Some(size) = self.file_name_font_size {
                finder_files::files::update_name_size(dark, Some(size));
            }
            if let Some(size) = self.tab_title_font_size {
                finder_widgets::tabs::update_tokens(dark, false, |t| t.font_size = Some(size));
                finder_widgets::tabs::update_tokens(dark, true, |t| t.font_size = Some(size));
            }
            if let Some(size) = self.section_font_size {
                finder_widgets::section::update_tokens(dark, |t| t.font_size = Some(size));
            }
            if let Some(size) = self.breadcrumb_font_size {
                finder_files::path::update_breadcrumb_size(dark, Some(size));
            }
            if let Some(size) = self.list_icon_size {
                finder_files::files::update_list_icon_size(dark, Some(size));
            }
            if let Some(size) = self.tree_icon_size {
                finder_files::files::update_tree_icon_size(dark, Some(size));
            }
        }
    }

    /// What the user chose for the shell and for the boxes in this theme goes to the core (the style sheet gives the rest)
    fn apply_user_look(&self, dark: bool) {
        let look = &self.looks[dark as usize];
        finder_shell::shell::set_user(look.shell_tokens());
        finder_shell::layout::with_rules(|rules| {
            rules.active = true;
            rules.regions = look.regions.iter().map(|(name, values)| (name.clone(), Look::region_tokens(values))).collect();
        });
        if let Some(dock) = look.regions.get("dock") {
            let radius = dock.get("tab_radius").and_then(|value| value.as_f64()).map(|value| value as f32);
            let outline = dock.get("tab_outline").and_then(|value| value.as_str()).and_then(finder_widgets::tabs::TabOutline::parse);
            finder_widgets::tabs::update_tokens(dark, false, |tokens| {
                if let Some(radius) = radius {
                    tokens.radius = Some(radius);
                }
                if let Some(outline) = outline {
                    tokens.outline = Some(outline);
                }
            });
        }
    }

    /// The items the views show: made from their paths, kept while they and the listings stay the
    /// same. What was asked to select (a new folder, a pasted file) is selected once it is shown
    pub fn set_items(&mut self, ctx: &egui::Context, shown: Vec<PathBuf>) {
        let core = self.core.clone();
        let Some(items) = self.views.items(ctx, &core, shown) else { return };
        self.items = items;
        if !self.select_after.is_empty() {
            let wanted: HashSet<PathBuf> = self.select_after.iter().cloned().collect();
            let found: Vec<PathBuf> = self.items.iter().filter(|e| wanted.contains(&e.path)).map(|e| e.path.clone()).collect();
            if let Some(first) = found.first().cloned() {
                self.select_after.clear();
                self.selected = found.into_iter().collect();
                self.views.scroll_to(&first);
            }
        }
    }

    pub fn set_tag_filter(&mut self, tag: Option<i64>) {
        self.tag_filter = tag;
        self.selected.clear();
    }

    /// Goes to the folder of an item and selects it
    pub fn reveal_path(&mut self, path: &Path) {
        if path.is_dir() {
            self.set_tag_filter(None);
            self.go(path.to_path_buf());
            return;
        }
        if let Some(parent) = path.parent() {
            self.set_tag_filter(None);
            if parent != self.folder() {
                self.go(parent.to_path_buf());
            }
            self.select_after = vec![path.to_path_buf()];
        }
    }

    /// The tags of an item to draw: the color, the name and where the tag comes from. Kept until the store changes
    pub fn row_tags(&self, path: &Path) -> std::rc::Rc<Vec<(Color32, String, How)>> {
        let Some(store) = &self.tags else { return Default::default() };
        let mut cache = self.tag_cache.borrow_mut();
        if cache.0 != store.version {
            *cache = (store.version, Default::default());
        }
        if let Some(found) = cache.1.get(path) {
            return found.clone();
        }
        let effective = store.effective(path);
        let mut known = self.all_tags.borrow_mut();
        // the version is kept plus one: the first value is 0, "never read"
        if known.0 != store.version + 1 {
            *known = (store.version + 1, store.all());
        }
        let all = &known.1;
        let mut tags: Vec<(Color32, String, How)> = all
            .iter()
            .filter_map(|t| effective.get(&t.id).map(|how| (tagsui::parse_color(&t.color), t.name.clone(), *how)))
            .collect();
        tags.sort_by_key(|(_, _, how)| match how { How::Own => 0, How::Folder => 1, How::Parent => 2 });
        let value = std::rc::Rc::new(tags);
        cache.1.insert(path.to_path_buf(), value.clone());
        value
    }

    /// Every tag of the store as a path, with the colors of its levels (read once per version of the store)
    pub fn library(&self) -> std::rc::Rc<tagsui::Library> {
        let Some(store) = &self.tags else { return Default::default() };
        let mut cache = self.library_cache.borrow_mut();
        // the version is kept plus one: the first value is 0, "never read"
        if cache.0 != store.version + 1 {
            *cache = (store.version + 1, std::rc::Rc::new(tagsui::Library::read(&store.all())));
        }
        cache.1.clone()
    }

    /// The tags of an item as paths, its own then those of its folders (the parents of tags are left out)
    pub fn row_tag_paths(&self, path: &Path) -> std::rc::Rc<tagsui::RowTags> {
        let Some(store) = &self.tags else { return Default::default() };
        {
            let mut cache = self.tag_paths_cache.borrow_mut();
            if cache.0 != store.version {
                *cache = (store.version, Default::default());
            }
            if let Some(found) = cache.1.get(path) {
                return found.clone();
            }
        }
        let library = self.library();
        let effective = store.effective(path);
        let mut found: Vec<(&i64, &How)> = effective.iter().filter(|(_, how)| **how != How::Parent).collect();
        found.sort_by_key(|(id, how)| (**how != How::Own, library.order(**id)));
        let row = tagsui::RowTags {
            paths: found.iter().filter_map(|(id, _)| library.path(**id)).collect(),
            inherited: found.iter().filter(|(_, how)| **how == How::Folder).filter_map(|(id, _)| library.path(**id)).collect(),
        };
        let value = std::rc::Rc::new(row);
        self.tag_paths_cache.borrow_mut().1.insert(path.to_path_buf(), value.clone());
        value
    }

    /// A property that was never seen before is hidden in the views (the old `meta_columns` keep the ones that
    /// were shown): the settings of the header show it
    fn hide_new_properties(&mut self) {
        let defs = self.meta_defs();
        let new: Vec<_> = defs.iter().filter(|d| !self.meta_seen.contains(&d.id)).cloned().collect();
        if new.is_empty() {
            return;
        }
        let keys: Vec<String> = new.iter().filter(|d| !self.meta_columns.contains(&d.id)).map(|d| crate::metaui::column_key(d)).collect();
        self.views.hide_columns(&keys);
        self.meta_seen.extend(new.iter().map(|d| d.id));
    }

    pub fn opened_at(&self, path: &Path) -> Option<std::time::SystemTime> {
        let store = self.tags.as_ref()?;
        let mut cache = self.opened_cache.borrow_mut();
        // reloaded when the store changed (not when it is empty: an empty one would be read at every row of every frame)
        if cache.0 != store.version || !self.opened_loaded.get() {
            *cache = (store.version, store.opened_dates());
            self.opened_loaded.set(true);
        }
        cache.1.get(&crate::tagstore::key(path)).map(|t| std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(*t))
    }

    /// The file shown in the central viewer
    pub fn viewer_path(&self) -> Option<&Path> {
        self.viewer.as_ref().map(|v| v.path.as_path())
    }

    /// The items selected in the `.vues` shown in the viewer, the ones that still exist (empty when another file is shown)
    pub fn vues_selection(&self) -> Vec<PathBuf> {
        self.viewer.as_ref().map(|v| v.vues_selection()).unwrap_or_default().into_iter().filter(|p| p.exists()).collect()
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.items.iter().filter(|e| self.selected.contains(&e.path)).map(|e| e.path.clone()).collect()
    }

    pub fn select_all(&mut self) {
        self.selected = self.items.iter().map(|e| e.path.clone()).collect();
    }

    pub fn back(&mut self) {
        self.leave();
        self.history.back();
        self.arrive();
    }

    pub fn forward(&mut self) {
        self.leave();
        self.history.forward();
        self.arrive();
    }

    /// The stop of the history is left: what is typed in the note shown is written (the guards of the notes), and
    /// the stop keeps the file shown and its place, to come back to
    fn leave(&mut self) {
        if let Some(v) = self.viewer.as_mut() {
            v.finish();
        }
        let state = self.viewer.as_ref().map(Viewer::view_state);
        self.history.remember(state);
    }

    /// A stop of the history is reached: its folder is shown, and the file the viewer showed there (a note gone is
    /// left out, the stop stays on its folder, with a line in the activities)
    fn arrive(&mut self) {
        if self.history.skip_missing(|p| p.exists()) {
            self.activity.push_back("Note introuvable : dossier affiché".into());
        }
        self.after_navigation();
        if let Some(view) = self.history.current_view().cloned() {
            self.show_view(&view);
        }
    }

    /// Opens the file of a stop of the history in the viewer, selected in its folder
    fn show_view(&mut self, view: &ViewState) {
        if let Some(mut viewer) = Viewer::open(&view.path, &self.core) {
            viewer.restore(view);
            self.viewer = Some(viewer);
            self.select_after = vec![view.path.clone()];
        }
    }

    /// What a click on a link or on the title of a box of a note asks: the file opens (a note, a source, an image, a
    /// PDF) and the step goes into the history, the missing note is offered to be created
    fn open_request(&mut self, request: OpenRequest, new_tab: bool) {
        match request.path {
            // ⌘ held: the link, or the item of a view, opens in a new tab (a file or a folder)
            Some(path) if new_tab && path.exists() => self.open_in_new_tab(path),
            Some(path) => self.follow(&path),
            None => self.ask_create(&request.name),
        }
    }

    /// The file a link points at is shown, in its folder, selected; one that the viewer cannot show stays selected
    pub fn follow(&mut self, path: &Path) {
        if !path.exists() {
            return;
        }
        if path.is_dir() {
            self.go(path.to_path_buf()); // a folder is opened: its files are shown
            return;
        }
        let Some(folder) = path.parent().map(Path::to_path_buf) else { return };
        if viewer::can_view(path) {
            self.leave();
            if self.history.visit_view(folder, ViewState::new(path.to_path_buf())) {
                self.after_navigation();
                if let Some(view) = self.history.current_view().cloned() {
                    self.show_view(&view);
                }
            }
        } else {
            self.reveal_path(path);
        }
    }

    /// A line for the note shown (under its properties), else a notice
    fn note_say(&mut self, line: String) {
        if !self.viewer.as_mut().is_some_and(|v| v.say(line.clone())) {
            self.notice = Some(line);
        }
    }

    fn ask_create(&mut self, name: &str) {
        let Some(from) = self.viewer_path().map(Path::to_path_buf) else { return };
        match crate::notelinks::create_target(name, &from) {
            Err(problem) => self.note_say(format!("« {name} » : {problem}")),
            Ok(file) if file.exists() => self.follow(&file), // never written over: it is opened
            Ok(file) => self.note_create = Some(NoteCreate { file, name: name.to_owned(), from, fresh: true }),
        }
    }

    /// Creates the empty note (never over a file), walks its vault again and opens it
    fn create_note(&mut self, ask: NoteCreate) {
        if let Err(error) = crate::notelinks::create(&ask.file) {
            self.note_say(format!("Note non créée : {error}"));
            return;
        }
        crate::notelinks::refresh(&ask.from, &self.core);
        self.follow(&ask.file);
    }

    fn create_modal(&mut self, ctx: &egui::Context) {
        let Some(mut ask) = self.note_create.take() else { return };
        let mut keep = true;
        let mut yes = false;
        let first = ask.fresh;
        ask.fresh = false;
        let modal = glyphs::modal(ctx, "create-note").show(ctx, |ui| {
            ui.set_width(420.0);
            if glyphs::modal_title(ui, &format!("Créer la note « {} » ?", ask.name)) {
                keep = false;
            }
            ui.label(format!("Dossier : {}", ask.file.parent().map(|p| p.display().to_string()).unwrap_or_default()));
            ui.label(format!("Fichier : {}", ask.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
            ui.horizontal(|ui| {
                if ui.button("Annuler").clicked() {
                    keep = false;
                }
                let create = ui.button("Créer");
                if first {
                    create.request_focus();
                }
                if create.clicked() || (create.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))) {
                    yes = true;
                }
            });
        });
        if modal.should_close() || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            keep = false;
        }
        if yes {
            self.create_note(ask);
        } else if keep {
            self.note_create = Some(ask);
        }
    }

    pub fn parent(&mut self) {
        if let Some(p) = self.folder().parent().map(Path::to_path_buf) {
            self.go(p);
        }
    }

    pub fn toggle_sidebar(&mut self) {
        self.show_sidebar = !self.show_sidebar;
    }

    /// Terminal actions: the shell follows the folder shown (toggle)
    #[cfg(feature = "terminal")]
    pub fn toggle_follow_terminal(&mut self) {
        self.terminals.follow = !self.terminals.follow;
    }

    /// Terminal actions: `cd` to the folder shown
    #[cfg(feature = "terminal")]
    pub fn terminal_cd_here(&mut self) {
        let folder = self.folder().to_path_buf();
        self.terminals.cd_here(&folder);
    }

    #[cfg(feature = "terminal")]
    pub fn restart_shell(&mut self) {
        let folder = self.folder().to_path_buf();
        self.terminals.restart_shell(&folder);
    }

    #[cfg(feature = "terminal")]
    pub fn restart_python(&mut self) {
        self.terminals.python.restart(None);
    }

    #[cfg(feature = "terminal")]
    pub fn toggle_terminal(&mut self) {
        self.show_terminal = !self.show_terminal;
    }

    pub fn toggle_dock(&mut self) {
        self.show_dock = !self.show_dock;
    }

    pub fn new_folder(&mut self) {
        let path = actions::unique_folder(self.folder());
        match std::fs::create_dir(&path) {
            Ok(()) => {
                self.select_after = vec![path.clone()];
                self.start_rename(path);
            }
            Err(e) => self.notice = Some(format!("Impossible de créer le dossier: {e}")),
        }
    }

    /// A new empty markdown note in the current folder (never over a file), selected, its renaming starts
    pub fn new_note(&mut self) {
        let folder = self.folder().to_path_buf();
        // `create_new` never writes over a file made since the name was chosen: the next name is tried
        for _ in 0..1000 {
            let path = actions::unique_note(&folder);
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => {
                    self.select_after = vec![path.clone()];
                    self.start_rename(path);
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    self.notice = Some(format!("Impossible de créer la note: {e}"));
                    return;
                }
            }
        }
    }

    /// Makes `folder` an Obsidian vault: an empty `.obsidian` folder, the only thing the notes and the bases look for
    /// (links, embeds and bases then see the whole tree instead of the files of the folder only)
    pub fn make_vault(&mut self, folder: &Path) {
        if let Err(e) = std::fs::create_dir(folder.join(".obsidian")) {
            self.notice = Some(format!("Impossible de créer le coffre: {e}"));
            return;
        }
        // an index of this folder made before was not a vault (its direct files only): walk it again now
        crate::notelinks::refresh(&folder.join("x"), &self.core);
    }

    /// A new `.vues` in `folder` (Vues.vues, Vues 2.vues... never over a file), opened in the viewer
    pub fn make_vues(&mut self, folder: &Path) {
        for n in 1..1000 {
            let name = if n == 1 { "Vues.vues".to_owned() } else { format!("Vues {n}.vues") };
            let file = folder.join(name);
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&file).and_then(|mut f| std::io::Write::write_all(&mut f, NEW_VUES.as_bytes())) {
                Ok(()) => {
                    self.follow(&file);
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    self.notice = Some(format!("Impossible de créer la vue: {e}"));
                    return;
                }
            }
        }
    }

    /// A new folder in the current folder holding the selected items, then its renaming starts
    pub fn group_selection(&mut self) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let folder = actions::unique_named(self.folder(), "dossier avec éléments");
        if let Err(e) = std::fs::create_dir(&folder) {
            self.notice = Some(format!("Impossible de créer le dossier: {e}"));
            return;
        }
        let mut failed = Vec::new();
        for path in &paths {
            let Some(name) = path.file_name() else { continue };
            if let Err(e) = std::fs::rename(path, folder.join(name)) {
                failed.push(format!("{}: {e}", name.to_string_lossy()));
            }
        }
        if !failed.is_empty() {
            self.notice = Some(format!("Déplacement impossible: {}", failed.join(", ")));
        }
        self.select_after = vec![folder.clone()];
        self.start_rename(folder);
    }

    pub fn start_rename(&mut self, path: PathBuf) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.rename = Some((path, name));
    }

    pub fn ask_delete(&mut self) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        // the trash keeps the files: no question
        self.delete(paths);
    }

    /// Shift+Delete: asks, then removes for good (no trash)
    pub fn ask_delete_for_good(&mut self) {
        let paths = self.selected_paths();
        if !paths.is_empty() {
            self.confirm_delete = Some(paths);
        }
    }

    /// The item that gets the selection once `paths` are gone: the one after the last of them in the list, else
    /// the one before the first
    fn select_next_after(&mut self, paths: &[PathBuf]) {
        let shown: Vec<PathBuf> = self.items.iter().map(|e| e.path.clone()).collect();
        let next = crate::model::next_after(&shown, paths);
        self.selected.clear();
        if let Some(next) = next {
            self.selected.insert(next);
        }
    }

    fn delete_for_good(&mut self, paths: Vec<PathBuf>) {
        self.select_next_after(&paths);
        for path in paths {
            let removed = match std::fs::symlink_metadata(&path) {
                Ok(m) if m.is_dir() => std::fs::remove_dir_all(&path),
                Ok(_) => std::fs::remove_file(&path),
                Err(e) => Err(e),
            };
            if let Err(e) = removed {
                self.notice = Some(format!("{}: {e}", path.display()));
            }
        }
    }

    fn delete(&mut self, paths: Vec<PathBuf>) {
        self.select_next_after(&paths);
        for path in paths {
            if let Err(e) = actions::trash(&path) {
                self.notice = Some(format!("{}: {e}", path.display()));
            }
        }
    }

    /// Copy or cut of the selection: in the clipboard of the system (the files can be pasted in the
    /// Finder or the Explorer), and kept here too, for the systems that have none for files
    pub fn copy_files(&mut self, cut: bool) {
        let paths = self.selected_paths();
        finder_widgets::clipboard::write_files(&paths, cut);
        self.clipboard = Some((paths, cut));
    }

    /// Paste: the files of the clipboard of the system (copied here or by another program), else the
    /// list kept here. A cut moves them
    pub fn paste(&mut self) {
        let (system, system_cut) = finder_widgets::clipboard::read_files();
        let (paths, cut) = if system.is_empty() {
            let Some(held) = self.clipboard.clone() else { return };
            held
        } else {
            (system, system_cut)
        };
        let folder = self.folder().to_path_buf();
        self.transfer.start(paths, folder, cut);
        if cut {
            self.pasted_cut = true;
        }
    }

    /// The end of the transfers: the new items are selected, the failures shown
    fn poll_transfer(&mut self) {
        let done = self.transfer.finished();
        if !done.is_empty() {
            if self.pasted_cut && self.transfer.running() == 0 {
                // the moved files are now at their new place: the clipboard keeps them as a copy
                let moved: Vec<PathBuf> = done.iter().map(|(_, target)| target.clone()).collect();
                finder_widgets::clipboard::write_files(&moved, false);
            }
            self.select_after = done.into_iter().filter(|(folder, _)| folder == self.folder()).map(|(_, target)| target).collect();
            if self.pasted_cut && self.transfer.running() == 0 {
                self.clipboard = None;
                self.pasted_cut = false;
            }
        }
        if let Some(error) = self.transfer.errors().into_iter().next() {
            self.notice = Some(error);
        }
    }

    /// Files dropped on the window are copied or moved into the folder shown, by the rules of the file
    /// managers (same disk: move, Option/Ctrl copies; two disks: copy, Cmd/Shift moves)
    fn drops(&mut self, ctx: &egui::Context) {
        let hovered = finder_shell::native_dnd::hovered_files(ctx);
        let dropped = finder_shell::native_dnd::dropped_files(ctx);
        // the keys held now, from the system: the window gets no key event while files are dragged
        let held = finder_shell::native_dnd::held_modifiers().unwrap_or_else(|| {
            let m = ctx.input(|i| i.modifiers);
            (m.shift, m.ctrl, m.alt, m.command)
        });
        // over the favorites of the sidebar: the folders are added there
        if self.favorites_drop(ctx, &hovered, &dropped) {
            return;
        }
        // a folder of the view under the pointer takes the files, else the folder shown
        let folder = self.views.drop_target(self.view).unwrap_or_else(|| self.folder().to_path_buf());
        if !hovered.is_empty() {
            let operation = finder_files::transfer::drop_operation_for(held, &hovered, &folder);
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop-hint")));
            let screen = ctx.content_rect();
            painter.rect_filled(screen, 0.0, Color32::from_black_alpha(110));
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                format!("Déposer pour {} dans « {} »", if operation == "move" { "déplacer" } else { "copier" }, folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                egui::FontId::proportional(20.0),
                Color32::WHITE,
            );
        }
        if !dropped.is_empty() {
            let operation = finder_files::transfer::drop_operation_for(held, &dropped, &folder);
            // an item already in this folder is not moved onto itself
            let sources: Vec<PathBuf> = dropped.into_iter().filter(|p| !(operation == "move" && p.parent() == Some(folder.as_path()))).collect();
            self.transfer.start(sources, folder, operation == "move");
        }
    }

    /// The folders watched now, with their pinned state
    pub fn watched_folders(&self) -> Vec<(PathBuf, bool)> {
        lock(&self.core).watched_list()
    }

    /// Pins a watched folder (kept even when no view shows it) or unpins it
    pub fn set_pinned_folder(&self, path: &std::path::Path, pinned: bool) {
        lock(&self.core).pin(path, pinned);
    }

    /// Stops watching a folder (a view that still shows it watches it again)
    pub fn unwatch_folder(&self, path: &std::path::Path) {
        lock(&self.core).unwatch(path);
    }

    fn poll_activity(&mut self) {
        for e in lock(&self.core).take_events() {
            if e.kind.starts_with("Access") {
                continue;
            }
            let names = e.paths.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect::<Vec<_>>().join(", ");
            self.activity.push_back(format!("{}  {}  {}", chrono::Local::now().format("%H:%M:%S"), e.kind, names));
            if self.activity.len() > 300 {
                self.activity.pop_front();
            }
        }
    }

    /// The window of what the indexation leaves out: the hidden entries, then the list of names and paths
    fn index_ignore_modal(&mut self, ctx: &egui::Context) {
        let Some(mut typed) = self.index_ignore_edit.take() else { return };
        let mut close = false;
        let mut remove: Option<usize> = None;
        let mut add = false;
        crate::glyphs::modal(ctx, "index-ignore").show(ctx, |ui| {
            ui.set_width(420.0);
            if glyphs::modal_title(ui, "Dossiers ignorés par l'indexation") {
                close = true;
            }
            ui.weak("Un nom (sans la casse, avec * au début ou à la fin : *.app, cache*) ou un chemin complet (tout ce qu'il contient).");
            ui.add_space(6.0);
            ui.checkbox(&mut self.index_ignore.hidden, "Ignorer les éléments cachés (dont le nom commence par un point)");
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                for (i, name) in self.index_ignore.names.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if glyphs::button(ui, glyphs::CLOSE, 12.0, false, "Retirer").clicked() {
                            remove = Some(i);
                        }
                        ui.label(name);
                    });
                }
                if self.index_ignore.names.is_empty() {
                    ui.weak("Aucun dossier dans la liste");
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let edit = ui.add(egui::TextEdit::singleline(&mut typed).hint_text("Ajouter un nom ou un chemin").desired_width(280.0));
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button("Ajouter").clicked() || enter) && !typed.trim().is_empty() {
                    add = true;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Valeurs par défaut").clicked() {
                    self.index_ignore = Default::default();
                }
                if ui.button("Fermer").clicked() {
                    close = true;
                }
            });
        });
        if let Some(i) = remove {
            self.index_ignore.names.remove(i);
        }
        if add {
            self.index_ignore.add(&typed);
            typed.clear();
        }
        if !close && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.index_ignore_edit = Some(typed);
        }
    }

    fn modals(&mut self, ctx: &egui::Context) {
        crate::metaui::modal(self, ctx);
        self.create_modal(ctx);
        crate::metaui::rules_modal(self, ctx);
        self.index_ignore_modal(ctx);
        if let Some((path, mut name)) = self.rename.take() {
            let mut keep = true;
            let mut apply = false;
            crate::glyphs::modal(ctx, "rename").show(ctx, |ui| {
                ui.set_width(320.0);
                if glyphs::modal_title(ui, "Renommer") {
                    keep = false;
                }
                let edit = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
                if !edit.has_focus() && !edit.lost_focus() {
                    edit.request_focus();
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Annuler").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        keep = false;
                    }
                    if ui.button("Renommer").clicked() || (edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                        apply = true;
                    }
                });
            });
            if apply {
                let target = path.with_file_name(name.trim());
                if name.trim().is_empty() || name.contains(['/', '\\']) {
                    self.notice = Some("Nom invalide".into());
                } else if target != path {
                    match std::fs::rename(&path, &target) {
                        Ok(()) => self.select_after = vec![target],
                        Err(e) => self.notice = Some(format!("Impossible de renommer: {e}")),
                    }
                }
            } else if keep {
                self.rename = Some((path, name));
            }
        }
        if let Some((id, name)) = self.confirm_tag_delete.take() {
            let mut keep = true;
            let mut yes = false;
            crate::glyphs::modal(ctx, "delete-tag").show(ctx, |ui| {
                ui.set_width(360.0);
                if glyphs::modal_title(ui, "Supprimer l'étiquette ?") {
                    keep = false;
                }
                ui.label(format!("« {name} » est retirée de tous les éléments. Les fichiers et les sous-étiquettes sont conservés."));
                ui.horizontal(|ui| {
                    if ui.button("Annuler").clicked() {
                        keep = false;
                    }
                    let delete = ui.button(RichText::new("Supprimer").color(crate::sheets::color("danger", ui.visuals().dark_mode).unwrap_or(Color32::RED)));
                    // the button that confirms has the focus when the window opens: Enter validates, Tab goes to Annuler
                    let id = egui::Id::unique("delete-focus");
                    if !ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
                        delete.request_focus();
                        ctx.data_mut(|d| d.insert_temp(id, true));
                    }
                    if delete.clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                        yes = true;
                    }
                });
            });
            if yes {
                if let Some(store) = self.tags.as_mut() {
                    store.delete(id);
                }
                self.set_tag_filter(None);
            } else if keep {
                self.confirm_tag_delete = Some((id, name));
            }
        }
        if let Some(paths) = self.confirm_delete.take() {
            let mut keep = true;
            let mut yes = false;
            let modal = crate::glyphs::modal(ctx, "delete").show(ctx, |ui| {
                ui.set_width(340.0);
                if glyphs::modal_title(ui, "Supprimer définitivement ?") {
                    keep = false;
                }
                ui.label(format!("{} élément(s) seront supprimés, sans corbeille.", paths.len()));
                ui.horizontal(|ui| {
                    if ui.button("Annuler").clicked() {
                        keep = false;
                    }
                    let delete = ui.button(RichText::new("Supprimer").color(crate::sheets::color("danger", ui.visuals().dark_mode).unwrap_or(Color32::RED)));
                    // the button that confirms has the focus when the window opens: Enter validates, Tab goes to Annuler
                    let id = egui::Id::unique("delete-focus");
                    if !ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
                        delete.request_focus();
                        ctx.data_mut(|d| d.insert_temp(id, true));
                    }
                    if delete.clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                        yes = true;
                    }
                });
            });
            if modal.should_close() || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                keep = false;
            }
            if yes || !keep {
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("delete-focus"), false));
            }
            if yes {
                self.delete_for_good(paths);
            } else if keep {
                self.confirm_delete = Some(paths);
            }
        }
        self.palette_modal(ctx);
        self.poll_indexing(ctx);
        if let Some(text) = self.notice.clone() {
            let mut close = false;
            glyphs::modal(ctx, "notice").show(ctx, |ui| {
                glyphs::modal_visuals(ui);
                ui.set_width(340.0);
                ui.label(text);
                if ui.button("OK").clicked() {
                    close = true;
                }
            });
            if close {
                self.notice = None;
            }
        }
    }

    /// The palette: a search field over the enabled actions (case and accents ignored), the arrows
    /// choose, Enter runs on the current selection, Escape closes
    /// Opens the palette (a right click does too: it replaces the context menu)
    pub fn open_palette(&mut self) {
        if self.palette.is_none() {
            self.palette = Some((String::new(), 0));
            self.palette_tags = false;
            self.palette_cursor = 0;
            self.palette_tag_query.clear();
        }
    }

    /// The palette: the actions to search and run, and the entry "Étiquettes", a page that slides in with the
    /// tree of the tags, each with a box to check for the selected items. Up and Down move, Enter or Space
    /// checks, Left or Backspace goes back, Esc closes the whole popup
    fn palette_modal(&mut self, ctx: &egui::Context) {
        let page_id = egui::Id::unique("palette-page");
        let Some((mut query, mut index)) = self.palette.take() else {
            // closed: everything is reset, so that the next opening (a key, a right click) starts on the main
            // page, with empty fields, and does not slide
            self.palette_tags = false;
            self.palette_cursor = 0;
            self.palette_tag_query.clear();
            ctx.animate_bool_with_time(page_id, false, 0.0);
            return;
        };
        let slide = ctx.animate_bool_with_time_and_easing(page_id, self.palette_tags, 0.22, egui::emath::easing::cubic_out);
        let on_tags = self.palette_tags;
        let needle = crate::search::fold(query.trim());
        let mut rows: Vec<Option<usize>> = Vec::new(); // None: the entry of the tags
        if crate::search::fold("Étiquettes").contains(&needle) || "tags".contains(&needle) {
            rows.push(None);
        }
        rows.extend(actions::ACTIONS.iter().enumerate().filter(|(_, a)| (a.enabled)(self) && crate::search::fold(a.label).contains(&needle)).map(|(i, _)| i).map(Some));
        // the rows of the page of the tags: the tags (the tree, or what the field finds), and the
        // creation of what the field holds when it does not exist yet
        enum TagItem {
            Tag(usize),
            Create(Vec<String>),
        }
        let parts = tagsui_split(&self.palette_tag_query);
        let (tags, can_create): (Vec<(crate::tagstore::Tag, Vec<String>)>, bool) = match &self.tags {
            Some(store) if slide > 0.0 || on_tags => {
                if parts.is_empty() {
                    (self.tag_list().into_iter().map(|t| (t, Vec::new())).collect(), false)
                } else {
                    (store.matching(&parts).into_iter().map(|t| { let path = store.tag_path(t.id); (t, path) }).collect(), store.can_create(&parts))
                }
            }
            _ => (Vec::new(), false),
        };
        let mut items: Vec<TagItem> = Vec::new();
        items.extend((0..tags.len()).map(TagItem::Tag));
        if can_create {
            items.push(TagItem::Create(parts.clone()));
        }
        let selection = self.selected_paths();
        let owned: Vec<_> = match &self.tags {
            Some(store) if slide > 0.0 || on_tags => selection.iter().map(|p| store.own(p)).collect(),
            _ => Vec::new(),
        };
        let state_of = |id: i64| -> u8 {
            let have = owned.iter().filter(|o| o.contains(&id)).count();
            if owned.is_empty() || have == 0 { 0 } else if have == owned.len() { 2 } else { 1 }
        };
        self.palette_cursor = self.palette_cursor.min(items.len().saturating_sub(1));
        let typing = !self.palette_tag_query.is_empty();
        let (down, up, enter, escape, left, right, space, backspace) = ctx.input_mut(|i| {
            let n = Modifiers::NONE;
            let both = on_tags;
            (
                i.consume_key(n, Key::ArrowDown),
                i.consume_key(n, Key::ArrowUp),
                i.consume_key(n, Key::Enter),
                i.consume_key(n, Key::Escape),
                both && !typing && i.consume_key(n, Key::ArrowLeft),
                !on_tags && query.is_empty() && i.consume_key(n, Key::ArrowRight),
                both && !typing && i.consume_key(n, Key::Space),
                both && !typing && i.consume_key(n, Key::Backspace),
            )
        });
        let mut close = escape;
        let mut chosen: Option<usize> = None;
        let mut open_tags = false;
        let mut toggled: Option<(i64, bool)> = None;
        let mut create: Option<Vec<String>> = None;
        if on_tags {
            if down {
                self.palette_cursor = (self.palette_cursor + 1).min(items.len().saturating_sub(1));
            }
            if up {
                self.palette_cursor = self.palette_cursor.saturating_sub(1);
            }
            if left || backspace {
                self.palette_tags = false;
            }
            if enter || (space && !typing) {
                match items.get(self.palette_cursor) {
                    Some(TagItem::Tag(k)) => {
                        let tag = &tags[*k].0;
                        if !selection.is_empty() {
                            toggled = Some((tag.id, state_of(tag.id) != 2));
                        }
                    }
                    Some(TagItem::Create(parts)) => create = Some(parts.clone()),
                    None => {}
                }
            }
        } else {
            index = index.min(rows.len().saturating_sub(1));
            if down {
                index = (index + 1).min(rows.len().saturating_sub(1));
            }
            if up {
                index = index.saturating_sub(1);
            }
            if enter || right {
                match rows.get(index) {
                    Some(None) => open_tags = true,
                    Some(Some(i)) if enter => chosen = Some(*i),
                    _ => {}
                }
            }
        }
        let shortcuts: Vec<String> = rows.iter().map(|r| r.and_then(|i| actions::ACTIONS[i].shortcut.as_ref().map(|s| ctx.format_shortcut(s))).unwrap_or_default()).collect();
        let accent = self.accent_color();
        let page_size = egui::vec2(460.0, 360.0);
        let mut cursor = self.palette_cursor;
        let mut tag_query = self.palette_tag_query.clone();
        let mut go_back = false;
        // the palette has the rounding of the dialogs and the fill of the popups (as finder.py)
        let dark = ctx.global_style().visuals.dark_mode;
        let (hover_fill, item_round) = (crate::sheets::color("hover_fill", dark).unwrap_or_default(), crate::sheets::number("item_rounding", dark));
        let select_fill = crate::sheets::select_fill(accent, dark);
        let palette_frame = {
            let mut style = (*ctx.global_style()).clone();
            finder_style::popup_style::apply(&mut style, finder_style::popup_style::Kind::Window);
            let frame = egui::Frame::popup(&style);
            crate::sheets::try_number("dialog_rounding", dark).map_or(frame, |r| frame.corner_radius(r))
        };
        let response = egui::Modal::new(egui::Id::unique("palette")).frame(palette_frame).show(ctx, |ui| {
            ui.set_width(page_size.x);
            let (area, _) = ui.allocate_exact_size(page_size, egui::Sense::hover());
            // the main page leaves to the left while the tags come in from the right, and back
            if slide < 1.0 {
                let mut page = ui.new_child(egui::UiBuilder::new().max_rect(area.translate(egui::vec2(-slide * area.width(), 0.0))));
                page.set_clip_rect(area);
                let edit = page.add(egui::TextEdit::singleline(&mut query).hint_text("Rechercher une action…").desired_width(f32::INFINITY));
                if !on_tags && !edit.has_focus() {
                    edit.request_focus();
                }
                if edit.changed() {
                    index = 0;
                }
                page.add_space(4.0);
                if rows.is_empty() {
                    page.weak("Aucune action");
                }
                egui::ScrollArea::vertical().max_height(page_size.y - 40.0).show(&mut page, |ui| {
                    for (row, entry) in rows.iter().enumerate() {
                        let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
                        if row == index && !on_tags {
                            ui.painter().rect_filled(rect, item_round, select_fill);
                            if down || up {
                                ui.scroll_to_rect(rect, None);
                            }
                        } else if r.hovered() {
                            ui.painter().rect_filled(rect, item_round, hover_fill);
                        }
                        let color = ui.visuals().text_color();
                        let (icon, label) = match entry {
                            None => ("tag", "Étiquettes"),
                            Some(i) => (actions::ACTIONS[*i].icon, actions::ACTIONS[*i].label),
                        };
                        glyphs::image(glyphs::by_name(icon), 16.0, color).paint_at(ui, egui::Rect::from_center_size(rect.left_center() + egui::vec2(18.0, 0.0), egui::vec2(16.0, 16.0)));
                        ui.painter().text(rect.left_center() + egui::vec2(34.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), color);
                        let right_text = if entry.is_none() { "›" } else { shortcuts[row].as_str() };
                        ui.painter().text(rect.right_center() - egui::vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, right_text, egui::FontId::proportional(12.0), ui.visuals().weak_text_color());
                        if r.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                            index = row;
                        }
                        if r.clicked() {
                            match entry {
                                None => open_tags = true,
                                Some(i) => chosen = Some(*i),
                            }
                        }
                    }
                });
            }
            if slide > 0.0 {
                let mut page = ui.new_child(egui::UiBuilder::new().max_rect(area.translate(egui::vec2((1.0 - slide) * area.width(), 0.0))));
                page.set_clip_rect(area);
                page.horizontal(|ui| {
                    ui.set_min_width(area.width() - 8.0);
                    if glyphs::button(ui, glyphs::CHEVRON_LEFT, 14.0, false, "Retour (←)").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        go_back = true;
                    }
                    ui.label(RichText::new("Étiquettes").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(RichText::new("↑↓  Espace : cocher  ←  Échap").small());
                    });
                });
                let edit = page.add(egui::TextEdit::singleline(&mut tag_query).hint_text("Chercher ou créer une étiquette (a/b/c)").desired_width(f32::INFINITY));
                if on_tags && !edit.has_focus() {
                    edit.request_focus();
                }
                if edit.changed() {
                    cursor = 0;
                }
                if selection.is_empty() {
                    page.weak("Aucun élément sélectionné : les cases sont inactives");
                }
                egui::ScrollArea::vertical().max_height(page_size.y - 84.0).show(&mut page, |ui| {
                    let highlighted = cursor;
                    let row = |ui: &mut egui::Ui, n: usize, depth: usize, glyph: glyphs::Glyph, tint: Color32, label: &str, state: Option<u8>| {
                        let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
                        if n == highlighted {
                            ui.painter().rect_filled(rect, item_round, select_fill);
                            if down || up {
                                ui.scroll_to_rect(rect, None);
                            }
                        } else if r.hovered() {
                            ui.painter().rect_filled(rect, item_round, hover_fill);
                        }
                        let x = rect.left() + 10.0 + depth as f32 * 18.0;
                        let text_x;
                        if let Some(state) = state {
                            let name = ["checkbox-off", "checkbox-mixed", "checkbox-on"][state as usize];
                            let box_tint = if state > 0 { accent } else { ui.visuals().weak_text_color() };
                            glyphs::image(glyphs::by_name(name), 16.0, box_tint).paint_at(ui, egui::Rect::from_center_size(egui::pos2(x + 8.0, rect.center().y), egui::vec2(16.0, 16.0)));
                            ui.painter().circle_filled(egui::pos2(x + 30.0, rect.center().y), 5.0, tint);
                            text_x = x + 42.0;
                        } else {
                            glyphs::image(glyph, 16.0, tint).paint_at(ui, egui::Rect::from_center_size(egui::pos2(x + 8.0, rect.center().y), egui::vec2(16.0, 16.0)));
                            text_x = x + 26.0;
                        }
                        let color = if state.is_some() && selection.is_empty() { ui.visuals().weak_text_color() } else { ui.visuals().text_color() };
                        ui.painter().text(egui::pos2(text_x, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), color);
                        r
                    };
                    for (n, item) in items.iter().enumerate() {
                        match item {
                            TagItem::Tag(k) => {
                                let (tag, path) = &tags[*k];
                                let state = state_of(tag.id);
                                // the tree when nothing is typed, else the full path of what is found
                                let (depth, label) = if parts.is_empty() { (tag.depth, tag.name.clone()) } else { (0, path.join(" / ")) };
                                if row(ui, n, depth, glyphs::by_name("dot"), tagsui::parse_color(&tag.color), &label, Some(state)).clicked() {
                                    cursor = n;
                                    if !selection.is_empty() {
                                        toggled = Some((tag.id, state != 2));
                                    }
                                }
                            }
                            TagItem::Create(new_parts) => {
                                let label = format!("Créer « {} »  ↵", new_parts.join(" / "));
                                if row(ui, n, 0, glyphs::FOLDER_ENTER, accent, &label, None).clicked() {
                                    cursor = n;
                                    create = Some(new_parts.clone());
                                }
                            }
                        }
                    }
                    if items.is_empty() {
                        ui.weak("Aucune étiquette");
                    }
                });
            }
        });
        self.palette_cursor = cursor;
        self.palette_tag_query = tag_query;
        if open_tags {
            self.palette_tags = true;
            self.palette_cursor = 0;
            self.palette_tag_query.clear();
        }
        if let Some(parts) = create {
            // the new tag is put on the selection, and the field is emptied for the next one
            if let Some(store) = self.tags.as_mut() {
                if let Some(leaf) = store.create_path(&parts) {
                    for path in &selection {
                        store.tag(path, leaf);
                    }
                }
            }
            self.palette_tag_query.clear();
            self.palette_cursor = 0;
        }
        if go_back {
            self.palette_tags = false;
        }
        if let Some((tag, on)) = toggled {
            if let Some(store) = self.tags.as_mut() {
                for path in &selection {
                    if on {
                        store.tag(path, tag)
                    } else {
                        store.untag(path, tag)
                    }
                }
            }
        }
        if response.should_close() {
            close = true;
        }
        if let Some(i) = chosen {
            (actions::ACTIONS[i].run)(self, ctx);
        } else if !close {
            self.palette = Some((query, index));
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        // for the checks of the look: FINDER_OPEN=/path/note.md opens a file in the viewer
        if let Some(file) = std::env::var_os("FINDER_OPEN") {
            if ctx.cumulative_frame_nr() == 20 {
                self.open(Path::new(&file));
            }
        }
        // for the checks of the notes: the mode (FINDER_NOTE_MODE=edit|source), a text typed in the body
        // (FINDER_TYPE), a link followed (FINDER_FOLLOW=path), a missing note asked (FINDER_CREATE=name), back and
        // forward (FINDER_BACK, FINDER_FORWARD)
        let frame = ctx.cumulative_frame_nr();
        if frame == 25 {
            if let (Some(mode), Some(v)) = (std::env::var("FINDER_NOTE_MODE").ok().or(Some(String::new())), self.viewer.as_mut()) {
                let mut view = v.view_state();
                view.mode = if mode == "edit" { crate::model::NoteMode::Edit } else if mode == "source" { crate::model::NoteMode::Source } else { view.mode };
                if let Some(y) = std::env::var("FINDER_SCROLL").ok().and_then(|y| y.parse().ok()) {
                    view.scroll = y;
                }
                v.restore(&view);
            }
        }
        if frame == 30 {
            if let Some(path) = std::env::var_os("FINDER_SELECT") {
                self.selected = [PathBuf::from(path)].into_iter().collect();
            }
        }
        if frame == 40 {
            if let (Some(text), Some(v)) = (std::env::var("FINDER_TYPE").ok(), self.viewer.as_mut()) {
                v.type_for_checks(&text);
            }
        }
        if frame == 45 {
            if let Some(path) = std::env::var_os("FINDER_FOLLOW") {
                self.follow(Path::new(&path));
            }
            if let Ok(name) = std::env::var("FINDER_CREATE") {
                self.ask_create(&name);
            }
        }
        if frame == 60 && std::env::var_os("FINDER_BACK").is_some() {
            self.back();
        }
        if frame == 70 && std::env::var_os("FINDER_FORWARD").is_some() {
            self.forward();
        }
        // for the checks of the look (FINDER_SHOT): the first tag shown
        if std::env::var_os("FINDER_TAGHEADER").is_some() && ctx.cumulative_frame_nr() == 20 {
            if let Some(tag) = self.tag_list().first() {
                self.set_tag_filter(Some(tag.id));
            }
        }
        // for the checks of the look: the window of the properties or of the rules opened by itself
        if let Some(window) = std::env::var_os("FINDER_META") {
            static OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            ctx.request_repaint();
            if ctx.cumulative_frame_nr() >= 20 && !OPENED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                if window == "rules" {
                    self.meta.rules = Some(crate::metaui::RulesUi::new(self.folder().to_string_lossy().into_owned()));
                } else {
                    self.meta.manager = Some(crate::metaui::Manager::default());
                }
            }
        }
        // for the checks of the look (FINDER_SHOT): the palette opened by itself
        if let Some(page) = std::env::var_os("FINDER_PALETTE") {
            if ctx.cumulative_frame_nr() == 20 {
                self.palette = Some((String::new(), 0));
                self.palette_tags = page == "tags";
                if let Some(q) = std::env::var_os("FINDER_TAGQUERY") {
                    self.palette_tag_query = q.to_string_lossy().into_owned();
                }
            }
        }
        if self.palette.is_none() && self.rename.is_none() && self.confirm_delete.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::P)) {
            self.palette = Some((String::new(), 0));
            return;
        }
        if ctx.text_edit_focused() || terminals::focused(ctx) || self.rename.is_some() || self.confirm_delete.is_some() || self.palette.is_some() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
            self.palette = Some((String::new(), 0));
            return;
        }
        actions::run_shortcuts(self, ctx);
        // a file open in the viewer: Backspace closes it, like Escape (it does not go up a folder)
        if self.viewer.is_some() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace) | i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.viewer = None;
            }
            return;
        }
        // Delete puts the selection in the trash
        // on Windows egui-winit turns Shift+Delete into a Cut event (the old cut key of the system) and the key
        // itself is not seen: a cut with Shift and no Ctrl is Shift+Delete
        let shift_delete = ctx.input_mut(|i| {
            let key = i.consume_key(Modifiers::SHIFT, Key::Delete);
            let cut = i.modifiers.shift && !i.modifiers.command && i.events.iter().any(|e| matches!(e, egui::Event::Cut));
            if cut {
                i.events.retain(|e| !matches!(e, egui::Event::Cut));
            }
            key || cut
        });
        if !self.selected.is_empty() && shift_delete {
            self.ask_delete_for_good();
            return;
        }
        if !self.selected.is_empty() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete)) {
            self.ask_delete();
            return;
        }
        // the arrows, Enter and the letters are read by the views
        let (parent, clear) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Backspace), i.consume_key(Modifiers::NONE, Key::Escape)));
        if parent {
            self.parent();
        }
        if clear {
            self.selected.clear();
            self.search.clear();
        }
    }

    pub fn dock_shown(&self) -> bool {
        self.show_dock
    }

    pub fn terminals_shown(&self) -> bool {
        cfg!(feature = "terminal") && self.show_terminal
    }

    /// A terminal pane of the dock
    pub fn terminal_pane(&mut self, ui: &mut egui::Ui, shell: bool) {
        let opacity = self.terminal_opacity;
        self.terminals.shell.font_size = self.terminal_font_size;
        self.terminals.python.font_size = self.terminal_font_size;
        if shell {
            self.terminals.shell_ui(ui, opacity);
        } else {
            self.terminals.python_ui(ui, opacity);
        }
    }

    /// The Properties of the notes open in this window (all its tabs) are written: the window closes
    pub fn finish_notes(&mut self) {
        if let Some(v) = self.viewer.as_mut() {
            v.finish();
        }
        for tab in self.parked_tabs.values_mut() {
            if let Some(v) = tab.viewer.as_mut() {
                v.finish();
            }
        }
        for (_, window) in self.windows.iter_mut() {
            window.finish_notes();
        }
    }

    /// The central pane of the dock, with no title: the file open in the viewer, else the folder
    pub fn central_pane(&mut self, ui: &mut egui::Ui) {
        if let Some(line) = viewer::take_left_messages().pop() {
            self.notice = Some(line);
        }
        if let Some(mut viewer) = self.viewer.take() {
            let shown = viewer::show(&mut viewer, ui, &self.core);
            if shown.db_written {
                if let Some(store) = self.tags.as_mut() {
                    store.changed();
                }
            }
            if !shown.close {
                self.viewer = Some(viewer);
            }
            let new_tab = ui.input(|i| i.modifiers.command);
            for request in shown.opens {
                self.open_request(request, new_tab);
            }
            return;
        }
        self.tag_header(ui);
        views::show(self, ui);
    }

    /// The toggle of the sidebar, just on the right of the window buttons
    fn sidebar_button(&mut self, ui: &mut egui::Ui) {
        let glyph = glyphs::by_name(if self.show_sidebar { "sidebar-open" } else { "sidebar-closed" });
        if glyphs::button(ui, glyph, 18.0, false, "Afficher / masquer la sidebar (⌘B)").clicked() {
            self.show_sidebar = !self.show_sidebar;
        }
    }

    /// The top band, like the toolbar of examples/finder.py: the navigation and the name of the
    /// folder at the left, the free space moves the window, the view, the search, the terminal and
    /// the panes at the right (each group in a segmented control)
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let outer = ui.max_rect();
        let band = egui::Rect::from_min_size(outer.min, egui::vec2(outer.width(), TOP_H));
        let row = band.width();
        let search_width = (row - TOOLBAR_FIXED).min(SEARCH_WIDTH);
        let mut show_search = search_width >= SEARCH_MIN;
        let show_view = row >= TOOLBAR_FIXED - 120.0;
        // what the right part takes, to keep the name of the folder out of it
        // the modes of a note, left of the views of the files (only while a markdown note is open)
        let note_mode = self.viewer.as_ref().and_then(Viewer::note_mode);
        // a base has the Vue and Source modes only
        let base_open = self.viewer.as_ref().is_some_and(Viewer::is_base);
        let modes_gap = crate::sheets::try_number("note_modes_gap", ui.visuals().dark_mode).unwrap_or(NOTE_MODES_GAP);
        let right_of = |search: bool| 2.0 * 34.0 + 12.0 + if note_mode.is_some() { (if base_open { 2.0 } else { 3.0 }) * 32.0 + modes_gap } else { 0.0 } + if search { search_width + 8.0 } else { 0.0 } + if show_view { 3.0 * 32.0 + 8.0 } else { 0.0 };
        let height = band.height();
        ui.spacing_mut().interact_size.y = glyphs::CONTROL_H;
        ui.allocate_ui_with_layout(egui::vec2(row, height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            // the room of the window buttons is kept by the shell when the sidebar is hidden
            if !self.show_sidebar {
                self.sidebar_button(ui);
                ui.add_space(6.0);
            }
            let parent = self.folder().parent().map(Path::to_path_buf);
            let reading = self.viewer.is_some();
            let nav = glyphs::segmented(ui, "nav", 16.0, &[
                glyphs::Cell { glyph: glyphs::CHEVRON_LEFT, on: false, enabled: self.history.can_back(), tip: "Précédent (⌘[)" },
                glyphs::Cell { glyph: glyphs::CHEVRON_RIGHT, on: false, enabled: self.history.can_forward(), tip: "Suivant (⌘])" },
                if reading {
                    // in the viewer the button that goes up a folder closes the file
                    glyphs::Cell { glyph: glyphs::CLOSE, on: false, enabled: true, tip: "Fermer (Échap)" }
                } else {
                    glyphs::Cell { glyph: glyphs::CHEVRON_UP, on: false, enabled: parent.is_some(), tip: "Dossier parent (⌘↑)" }
                },
            ]);
            match nav.clicked {
                Some(0) => self.back(),
                Some(1) => self.forward(),
                Some(2) if reading => self.viewer = None,
                Some(2) => {
                    if let Some(p) = parent {
                        self.go(p);
                    }
                }
                _ => {}
            }
            ui.add_space(8.0);
            let system = glyphs::segmented(ui, "system", 16.0, &[
                glyphs::Cell { glyph: glyphs::OPEN, on: false, enabled: self.system_target().is_some(), tip: "Ouvrir avec l'app système (fichier : app par défaut ; dossier : Finder, Explorer…)" },
            ]);
            if system.clicked.is_some() {
                self.open_in_system();
            }
            ui.add_space(8.0);
            // the search is hidden as soon as the whole combo of the folder no longer fits
            if show_search {
                let folder = self.viewer_path().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf());
                let name = folder.file_name().map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into_owned());
                let text = ui.painter().layout_no_wrap(name, egui::FontId::proportional(15.0), egui::Color32::WHITE).size().x;
                let natural = text + 6.0 + 16.0 + 6.0 + 6.0 + 12.0 + 6.0 + 8.0;
                if ui.available_width() - right_of(true) < natural {
                    show_search = false;
                }
            }
            let room = (ui.available_width() - right_of(show_search)).max(60.0);
            self.folder_name(ui, room);
            // the right part, from the edge: the terminal and the panes, the search, the view
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                // the terminal toggle only exists with the feature `terminal`
                let dock_cell = usize::from(cfg!(feature = "terminal"));
                let mut cells = Vec::new();
                #[cfg(feature = "terminal")]
                cells.push(glyphs::cell(glyphs::TERMINAL, self.show_terminal, "Terminal (⌘T)"));
                cells.push(glyphs::cell(glyphs::by_name(if self.show_dock { "dock-open" } else { "dock-closed" }), false, "Afficher / masquer les volets (⌘J, clic droit : gérer)"));
                let toggles = glyphs::segmented(ui, "panes", 18.0, &cells);
                match toggles.clicked {
                    Some(i) if i == dock_cell => self.show_dock = !self.show_dock,
                    Some(_) => self.show_terminal = !self.show_terminal,
                    _ => {}
                }
                egui::Popup::context_menu(&toggles.responses[dock_cell])
                    .style(finder_style::style::menu_style())
                    .show(|ui| {
                        if ui.checkbox(&mut self.show_dock, "Afficher / Masquer").clicked() {
                            ui.close();
                        }
                        ui.separator();
                        if let Some(tree) = self.dock.as_mut() {
                            dock::menu(tree, ui);
                        }
                    });
                ui.add_space(8.0);
                if show_search {
                    ui.add(egui::TextEdit::singleline(&mut self.search).id(egui::Id::unique("search-field")).hint_text("Rechercher").align(egui::Align2::LEFT_CENTER).desired_width(search_width));
                    ui.add_space(8.0);
                }
                if show_view {
                    let views = glyphs::segmented(ui, "view", 16.0, &[
                        glyphs::cell(glyphs::TREE, self.view == ViewMode::Tree, "Arbre (⌘1)"),
                        glyphs::cell(glyphs::LIST, self.view == ViewMode::List, "Liste (⌘2)"),
                        glyphs::cell(glyphs::GRID, self.view == ViewMode::Icons, "Icônes (⌘3)"),
                    ]);
                    match views.clicked {
                        Some(0) => self.view = ViewMode::Tree,
                        Some(1) => self.view = ViewMode::List,
                        Some(2) => self.view = ViewMode::Icons,
                        _ => {}
                    }
                    if note_mode.is_some() {
                        ui.add_space(modes_gap);
                    }
                }
                if let Some(current) = note_mode {
                    use crate::model::NoteMode;
                    let mut cells = vec![glyphs::cell(glyphs::by_name("eye"), current == NoteMode::Render, "Vue")];
                    if !base_open {
                        cells.push(glyphs::cell(glyphs::by_name("pencil"), current == NoteMode::Edit, "Édition"));
                    }
                    cells.push(glyphs::cell(glyphs::by_name("code"), current == NoteMode::Source, "Source"));
                    let modes = glyphs::segmented(ui, "note-modes", 16.0, &cells);
                    // the click only asks: the viewer applies it at the start of its frame
                    let all = if base_open { vec![NoteMode::Render, NoteMode::Source] } else { vec![NoteMode::Render, NoteMode::Edit, NoteMode::Source] };
                    let wanted = modes.clicked.map(|i| all[i]);
                    if let (Some(mode), Some(v)) = (wanted, self.viewer.as_mut()) {
                        v.requested = Some(mode);
                    }
                }
            });
        });
    }

    /// The name of the folder with its icon, in a combo: a click opens the list of its parent folders
    fn folder_name(&mut self, ui: &mut egui::Ui, room: f32) {
        // the name of the folder, or of the file in the viewer
        let folder = self.viewer_path().map(Path::to_path_buf).unwrap_or_else(|| self.folder().to_path_buf());
        let options = ComboOptions { size: 15.0, max_width: Some(room), ..Default::default() };
        let out = combo(ui, &folder, &options);
        for (path, response) in out.hits {
            egui::Popup::context_menu(&response)
                .style(finder_style::style::menu_style())
                .show(|ui| self.path_menu(ui, &path));
        }
        if let Some(path) = out.clicked {
            self.go(PathBuf::from(path));
        }
    }

    /// The menu of a folder of the path bar or of the title
    fn path_menu(&mut self, ui: &mut egui::Ui, path: &str) {
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string());
        ui.label(RichText::new(name).strong());
        ui.separator();
        if ui.button("Ouvrir").clicked() {
            self.path_go(Path::new(path));
            ui.close();
        }
        if ui.button("Copier le chemin").clicked() {
            ui.ctx().copy_text(path.to_string());
            ui.close();
        }
    }

    /// The bottom band: the path at the left, at the right the count, the theme and the look
    fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        let row = ui.max_rect();
        let height = BOTTOM_H;
        ui.spacing_mut().interact_size.y = glyphs::CONTROL_H;
        let right_width = 380.0_f32.min(row.width() * 0.5);
        ui.allocate_ui_with_layout(egui::vec2(row.width(), height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let left = egui::vec2((row.width() - right_width).max(60.0), height);
            ui.allocate_ui_with_layout(left, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                self.path_bar(ui);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.theme_control(ui);
                ui.add_space(4.0);
                self.status_bar(ui);
            });
        });
    }

    /// Light, dark or the system theme, and the settings of the look: the four cells of one segmented
    /// control, the last one opens the popup of the appearance
    fn theme_control(&mut self, ui: &mut egui::Ui) {
        let before = self.theme;
        // the panel is not a popup of egui (only one is open at a time: the picker of a color would close
        // it): it stays open until the gear or its cross is clicked
        let open_id = egui::Id::unique("appearance-open");
        let mut open = ui.ctx().data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        // for the checks of the look (FINDER_SHOT): the panel opened by itself
        if std::env::var_os("FINDER_APPEARANCE").is_some() && ui.ctx().cumulative_frame_nr() == 20 {
            open = true;
        }
        let choice = glyphs::segmented(ui, "theme", 14.0, &[
            glyphs::cell(glyphs::SUN, self.theme == ThemeChoice::Light, "Clair (⌘7)"),
            glyphs::cell(glyphs::MOON, self.theme == ThemeChoice::Dark, "Sombre (⌘8)"),
            glyphs::cell(glyphs::THEME_SYSTEM, self.theme == ThemeChoice::System, "Thème du système (⌘9)"),
            glyphs::cell(glyphs::GEAR, open, if open { "" } else { "Apparence" }),
        ]);
        match choice.clicked {
            Some(0) => self.theme = ThemeChoice::Light,
            Some(1) => self.theme = ThemeChoice::Dark,
            Some(2) => self.theme = ThemeChoice::System,
            _ => {}
        }
        if before != self.theme {
            self.apply_theme(ui.ctx());
        }
        let gear = &choice.responses[3];
        let mut open = open ^ gear.clicked();
        if open {
            let pos = egui::pos2(gear.rect.right(), gear.rect.top() - 8.0);
            egui::Area::new(egui::Id::unique("appearance-panel"))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::RIGHT_BOTTOM)
                .fixed_pos(pos)
                .show(ui.ctx(), |ui| {
                    glyphs::popup_frame(ui.ctx()).show(ui, |ui| {
                        glyphs::modal_visuals(ui);
                        ui.horizontal(|ui| {
                            if glyphs::button(ui, glyphs::CLOSE, 12.0, false, "Fermer").clicked() {
                                open = false;
                            }
                            ui.label(RichText::new("Apparence").heading());
                        });
                        ui.separator();
                        self.appearance_menu(ui);
                    });
                });
        }
        ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
    }

    /// The popup of the appearance: a property set with a group for each subject (the accent, the fonts, then for
    /// the theme shown the background; light and dark are kept apart; the rest is the style sheet). A
    /// property is added to the panel by adding a row to `appearance_rows` and its change to `apply_appearance`
    pub fn appearance_menu(&mut self, ui: &mut egui::Ui) {
        use finder_notes::property_set::{property_set, PropertySetOptions};
        // wider and in a smaller text, like the panel of finder.py (set_text_scale(0.85))
        ui.set_width(460.0);
        let appearance_style = ui.style().clone();
        finder_style::style::scale_text(ui, 0.85);
        let dark = ui.visuals().dark_mode;
        let rows = self.appearance_rows(dark, &appearance_style);
        let mut options = PropertySetOptions::new(egui::Id::unique("appearance-set"));
        options.key = if dark { "dark" } else { "light" }.to_owned();
        options.description = false;
        options.default_group = "Général".to_owned();
        options.grouped_label = "Par groupe".to_owned();
        options.alphabetical_label = "A–Z".to_owned();
        options.filter_hint = "Filtrer".to_owned();
        options.empty_text = "Aucune propriété".to_owned();
        options.row_height = 28.0;
        let mut changes = Vec::new();
        // as tall as the window allows (the title of the popup and the margins taken off)
        let height = (ui.ctx().content_rect().height() - 140.0).max(200.0);
        egui::ScrollArea::vertical().id_salt("appearance-scroll").min_scrolled_height(height).max_height(height).auto_shrink([false, false]).show(ui, |ui| {
            changes = property_set(ui, &mut self.appearance_set, &rows, &options);
        });
        for change in changes {
            self.apply_appearance(ui, dark, change);
        }
    }

    fn appearance_rows(&self, dark: bool, style: &egui::Style) -> Vec<finder_notes::property_set::Property> {
        use finder_notes::property_set::{to_hex, Kind, PropOption, Property};
        let look = &self.looks[dark as usize];
        let theme = if dark { "thème sombre" } else { "thème clair" };
        let mut rows: Vec<Property> = Vec::new();
        let mut add = |id: &str, name: &str, group: &str, kind: Kind, value: String, description: &str| {
            let mut p = Property::new(id, name, kind);
            p.group = group.to_owned();
            p.value = value;
            p.description = description.to_owned();
            rows.push(p);
        };
        let range = |min: f64, max: f64| Kind::Range { min, max, integer: true };
        add("accent", "Accent", "Général", Kind::Color { alpha: false }, to_hex(self.accent_color(), false), "La couleur de la sélection, des liens et des onglets actifs");
        if cfg!(windows) {
            add("blue", "Dossiers bleus", "Général", Kind::Bool, if self.blue_folders { "1" } else { "0" }.to_owned(), "Les dossiers de Windows dans le bleu du Finder, pas dans le jaune de l'Explorateur");
        }
        #[cfg(feature = "terminal")]
        add("terminal.show", "Afficher le terminal", "Général", Kind::Bool, if self.show_terminal { "1" } else { "0" }.to_owned(), "");
        // the notes (markdown): kept between two runs
        let on = |b: bool| if b { "1" } else { "0" }.to_owned();
        add("notes.numbers", "Numéroter les titres", "Notes", Kind::Bool, on(crate::notes::heading_numbers()), "Les numéros (1, 1.1, 1.2...) sont dans la marge, le texte de la note n'est pas modifié");
        add("notes.fold", "Sections repliables", "Notes", Kind::Bool, on(crate::notes::fold_sections()), "Un chevron dans la marge replie la section d'un titre");
        add("notes.narrow", "Colonne 640 px", "Notes", Kind::Bool, on(crate::notes::narrow_column()), "Le texte des notes est dans une colonne de 640 points, centrée");
        add("notes.scroll", "Défiler si ça dépasse", "Notes", Kind::Bool, on(crate::notes::scroll_overflow()), "Un tableau ou un bloc plus large que la colonne défile sur le côté au lieu de se réduire");
        add("dock.tabs", "Barre d'onglets toujours visible", "Général", Kind::Bool, on(dock::always_show_tabs()), "Montre la barre d'onglets même pour un seul dossier ou fichier, pour le repérer et le glisser vers une division");
        add("notes.toc", "Sommaire flottant", "Notes", Kind::Bool, on(crate::notes::floating_toc()), "Une pastille ronde apparaît quand on défile et ouvre la table des matières");
        // the style sheets (tokens of both themes and the look of the app, see assets/style_sheets)
        let sheets = crate::sheets::names();
        if !sheets.is_empty() {
            let mut options = vec![PropOption { id: "-".into(), label: "Aucune".into(), color: None }];
            options.extend(sheets.iter().map(|n| PropOption { id: n.clone(), label: n.clone(), color: None }));
            let mut p = Property::new("sheet", "Feuille de style", Kind::Choice { options, multiple: false, open: false });
            p.group = "Général".to_owned();
            p.selected = vec![if self.sheet.is_empty() { "-".to_owned() } else { self.sheet.clone() }];
            p.description = "Les jetons de style d'un fichier de assets/style_sheets: couleurs, coins, popups, marges des boutons".to_owned();
            rows.push(p);
        }
        // the fonts: one for the interface, one for the terminal
        let installed = installed_fonts();
        let mut options = vec![PropOption { id: "0".into(), label: "Par défaut".into(), color: None }];
        options.extend(installed.iter().enumerate().map(|(i, (name, _))| PropOption { id: (i + 1).to_string(), label: name.clone(), color: None }));
        let chosen = |font: &Option<PathBuf>| font.as_ref().and_then(|p| installed.iter().position(|(_, f)| f == p)).map_or(0, |i| i + 1);
        let mut font_row = |id: &str, name: &str, font: &Option<PathBuf>| {
            let mut p = Property::new(id, name, Kind::Choice { options: options.clone(), multiple: false, open: false });
            p.group = "Polices".to_owned();
            p.selected = vec![chosen(font).to_string()];
            rows.push(p);
        };
        font_row("font.ui", "Police", &self.font_ui);
        #[cfg(feature = "terminal")]
        font_row("font.terminal", "Terminal", &self.font_terminal);
        {
            let current = self.looks[dark as usize].text.clone().unwrap_or_else(|| finder_notes::property_set::to_hex(style.visuals.text_color(), false));
            let mut p = Property::new("font.text_color", &format!("Couleur du texte ({theme})"), Kind::Color { alpha: false });
            p.group = "Polices".to_owned();
            p.value = current;
            p.description = "La couleur de tous les textes de l'interface dans ce thème".to_owned();
            rows.push(p);
        }
        let mut size_row = |id: &str, name: &str, value: f32, min: f64, max: f64| {
            let mut p = Property::new(id, name, range(min, max));
            p.group = "Polices".to_owned();
            p.value = format!("{}", value.round() as i64);
            p.unit = " pt".to_owned();
            rows.push(p);
        };
        size_row("font.ui_size", "Taille générale", self.font_size, 9.0, 24.0);
        #[cfg(feature = "terminal")]
        size_row("font.terminal_size", "Taille du terminal", self.terminal_font_size, 8.0, 30.0);
        let body_size = egui::TextStyle::Body.resolve(style).size;
        let file_name_size = self.file_name_font_size.or(finder_files::files::name_size(dark)).unwrap_or(body_size);
        let tab_title_size = self
            .tab_title_font_size
            .or(finder_widgets::tabs::tokens(dark, false).font_size)
            .unwrap_or_else(|| egui::TextStyle::Small.resolve(style).size);
        let section_size = self
            .section_font_size
            .or(finder_widgets::section::tokens(dark).font_size)
            .unwrap_or_else(|| finder_widgets::section::look(style).font_size);
        let breadcrumb_size = self.breadcrumb_font_size.or(finder_files::path::breadcrumb_size(dark)).unwrap_or(body_size);
        let info_size = self.info_font_size.unwrap_or(body_size);
        size_row("font.files_size", "Noms de fichiers et dossiers", file_name_size, 8.0, 24.0);
        size_row("font.tabs_size", "Titres des onglets", tab_title_size, 8.0, 24.0);
        size_row("font.sections_size", "Sections de la barre latérale", section_size, 8.0, 24.0);
        size_row("font.breadcrumb_size", "Fil d’Ariane", breadcrumb_size, 8.0, 24.0);
        size_row("font.info_size", "Informations des barres inférieures", info_size, 8.0, 18.0);
        let mut icon_rows = |id: &str, name: &str, value: f32, min: f64, max: f64| {
            let mut p = Property::new(id, name, range(min, max));
            p.group = "Fichiers".to_owned();
            p.value = format!("{}", value.round() as i64);
            p.unit = " px".to_owned();
            rows.push(p);
        };
        icon_rows("files.tree_icon_size", "Icônes de l’arbre", self.tree_icon_size.unwrap_or_else(|| finder_files::files::tree_icon_size(dark)), 12.0, 64.0);
        icon_rows("files.list_icon_size", "Icônes de la liste", self.list_icon_size.unwrap_or_else(|| finder_files::files::list_icon_size(dark)), 12.0, 64.0);
        icon_rows("files.icon_view_size", "Icônes de la vue en icônes", self.icon_view_size.unwrap_or(crate::views::ICON_SIZE), 16.0, 256.0);
        // the shell and the boxes of the theme shown, with the names of the tokens (the same rows as examples/finder.py)
        let shell = finder_shell::shell::effective(dark);
        let back = format!("Fond ({theme})");
        let (kind, current) = match &shell.background {
            finder_shell::shell::Background::Backdrop(name) => ("backdrop", name.clone()),
            finder_shell::shell::Background::Image(_) => ("image", "image".to_owned()),
            finder_shell::shell::Background::None => ("none", "none".to_owned()),
        };
        let (kind, current) = if look.image_wanted && kind != "image" { ("image", "image".to_owned()) } else { (kind, current) };
        let backdrop_modes = if cfg!(target_os = "macos") {
            MACOS_BACKDROP_MODES
        } else if cfg!(target_os = "windows") {
            WINDOWS_BACKDROP_MODES
        } else {
            &[]
        };
        let mut modes: Vec<PropOption> = backdrop_modes
            .iter()
            .map(|(id, label)| PropOption { id: (*id).into(), label: (*label).into(), color: None })
            .collect();
        modes.push(PropOption { id: "image".into(), label: "Image".into(), color: None });
        modes.push(PropOption { id: "none".into(), label: "Aucun".into(), color: None });
        let mut p = Property::new("shell.background", "Fond", Kind::Choice { options: modes, multiple: false, open: false });
        p.group = back.clone();
        p.selected = vec![current];
        p.description = "shell.background : la vitre du système, une image ou rien".to_owned();
        rows.push(p);
        let add = |rows: &mut Vec<Property>, id: &str, name: &str, group: &str, kind: Kind, value: String, description: &str| {
            let mut p = Property::new(id, name, kind);
            p.group = group.to_owned();
            p.value = value;
            p.description = description.to_owned();
            rows.push(p);
        };
        if kind == "image" {
            let path = match &shell.background {
                finder_shell::shell::Background::Image(path) => path.clone(),
                _ => String::new(),
            };
            add(&mut rows, "shell.image", "Image", &back, Kind::Text, path, "Le chemin d'une image (shell.background)");
            if let Some(chosen) = self.selected.iter().next().filter(|p| is_image(p)) {
                let name = chosen.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                add(&mut rows, "shell.pick", "Utiliser la sélection", &back, Kind::Action { label: name }, String::new(), "");
            }
        }
        let tint = shell.tint.unwrap_or(Color32::TRANSPARENT);
        add(&mut rows, "shell.effect.tint", "Teinte", &back, Kind::Color { alpha: true }, to_hex(tint, true), "shell.effect.tint : un voile sous le contenu, son opacité est sa force");
        let float = |min: f64, max: f64| Kind::Range { min, max, integer: false };
        for (key, name, min, max, value) in [
            ("opacity", "Opacité", 0.0, 1.0, shell.opacity),
            ("blur", "Flou", 0.0, 40.0, shell.blur),
            ("luminance", "Luminance", 0.0, 3.0, shell.luminance),
            ("contrast", "Contraste", 0.0, 2.0, shell.contrast),
            ("saturation", "Saturation", 0.0, 2.0, shell.saturation),
            ("transparency", "Transparence des boîtes", 0.0, 1.0, shell.transparency),
        ] {
            add(&mut rows, &format!("shell.effect.{key}"), name, &back, float(min, max), format!("{value:.2}"), &format!("shell.effect.{key}"));
        }
        add(&mut rows, "shell.window_shadow", "Ombre de la fenêtre", &back, Kind::Bool, if shell.window_shadow { "1" } else { "0" }.to_owned(), "shell.window_shadow");
        add(&mut rows, "shell.controls.offset.x", "Boutons de fenêtre: x", &back, range(-20.0, 40.0), format!("{:.0}", shell.controls_offset.x), "shell.controls.offset");
        add(&mut rows, "shell.controls.offset.y", "Boutons de fenêtre: y", &back, range(-10.0, 20.0), format!("{:.0}", shell.controls_offset.y), "shell.controls.offset");
        // the boxes: one set of rows for the sidebar and the two bars, shown from the sidebar
        let boxes = format!("Boîtes ({theme})");
        let side = finder_shell::layout::resolve_for("sidebar", Some(dark));
        let margin_of = |r: &finder_shell::layout::Resolved| r.margin.map_or(r.gap, |m| f32::from(m.left.max(m.right).max(m.top).max(m.bottom)));
        let hex = |c: Color32| to_hex(c, true);
        add(&mut rows, "box.margin", "Marge", &boxes, range(0.0, 40.0), format!("{:.0}", margin_of(&side)), "layout.<région>.margin");
        add(&mut rows, "box.outline_shown", "Trait visible", &boxes, Kind::Bool, if side.outline_parts.shown != Some(false) { "1" } else { "0" }.to_owned(), "layout.<région>.outline_shown");
        add(&mut rows, "box.outline_width", "Épaisseur du trait", &boxes, float(0.0, 8.0), format!("{:.1}", side.outline.width), "layout.<région>.outline_width");
        add(&mut rows, "box.rounding", "Rayon", &boxes, range(0.0, 40.0), format!("{:.0}", side.rounding), "layout.<région>.rounding");
        add(&mut rows, "box.outline_color", "Couleur du trait", &boxes, Kind::Color { alpha: true }, hex(side.outline.color), "layout.<région>.outline_color");
        let sheet_of = |region: &str| finder_shell::layout::resolve_for(region, Some(dark)).sheet_set(dark).unwrap_or(Color32::TRANSPARENT);
        add(&mut rows, "sheet.sidebar", "Fond de la barre latérale", &boxes, Kind::Color { alpha: true }, hex(sheet_of("sidebar")), "layout.sidebar.sheet");
        add(&mut rows, "sheet.bars", "Fond des barres", &boxes, Kind::Color { alpha: true }, hex(sheet_of("topbar")), "layout.topbar.sheet, layout.bottombar.sheet");
        let dock_group = format!("Dock ({theme})");
        let dock = finder_shell::layout::resolve_for("dock", Some(dark));
        let dock_look = look.regions.get("dock");
        add(&mut rows, "dock.margin", "Marge autour du dock", &dock_group, range(0.0, 40.0), format!("{:.0}", margin_of(&dock)), "layout.dock.margin");
        add(&mut rows, "dock.gap", "Écart entre les panes", &dock_group, range(0.0, 20.0), format!("{:.0}", dock.gap), "layout.dock.gap");
        add(&mut rows, "dock.rounding", "Rayon des panes du dock", &dock_group, range(0.0, 40.0), format!("{:.0}", dock.rounding), "layout.dock.rounding : rayon commun des panes");
        add(&mut rows, "dock.inner_margin", "Marge intérieure du pane", &dock_group, range(0.0, 30.0), format!("{:.0}", dock.inner_margin), "layout.dock.inner_margin : espace entre le contour et le contenu (padding)");
        let tab_tokens = finder_widgets::tabs::tokens(dark, false);
        let tab_outline = dock_look
            .and_then(|values| values.get("tab_outline"))
            .and_then(|value| value.as_str())
            .and_then(finder_widgets::tabs::TabOutline::parse)
            .or(tab_tokens.outline)
            .unwrap_or(finder_widgets::tabs::TabOutline::Joined);
        let tab_look = finder_widgets::tabs::look(
            &visuals_of(dark),
            false,
            finder_widgets::tabs::TabSet { outline: Some(tab_outline), ..Default::default() },
        );
        let tab_radius = dock_look
            .and_then(|values| values.get("tab_radius"))
            .and_then(|value| value.as_f64())
            .map(|value| value as f32)
            .or(tab_tokens.radius)
            .unwrap_or(tab_look.radius);
        add(&mut rows, "dock.tab_radius", "Rayon des onglets", &dock_group, range(0.0, 40.0), format!("{tab_radius:.0}"), "tabs.radius");
        let options = [
            ("separate", "Bord droit (séparé)"),
            ("joined", "Bord arrondi (joint au pane)"),
        ]
        .into_iter()
        .map(|(id, label)| PropOption { id: id.into(), label: label.into(), color: None })
        .collect();
        let mut p = Property::new("dock.tab_outline", "Contour des onglets", Kind::Choice { options, multiple: false, open: false });
        p.group = dock_group.clone();
        p.selected = vec![tab_outline.name().to_owned()];
        p.description = "tabs.outline : contour droit séparé ou contour arrondi joint au pane".to_owned();
        rows.push(p);
        let tab_outline = |kind: &str| {
            let active = kind == "active";
            let (w, c) = self.outline(&visuals_of(dark), active);
            (format!("{w:.1}"), to_hex(c, true))
        };
        for kind in ["active", "inactive"] {
            let (w, c) = tab_outline(kind);
            let label = if kind == "active" { "actif" } else { "inactif" };
            add(&mut rows, &format!("dock.tab_{kind}_color"), &format!("Contour de l'onglet {label}"), &dock_group, Kind::Color { alpha: true }, c, &format!("tabs.{kind}_stroke : couleur"));
            add(&mut rows, &format!("dock.tab_{kind}_width"), &format!("Épaisseur de l'onglet {label}"), &dock_group, float(0.0, 6.0), w, &format!("tabs.{kind}_stroke : épaisseur"));
        }
        add(&mut rows, "sheet.dock", "Contenu du dock", &dock_group, Kind::Color { alpha: true }, hex(sheet_of("dock")), "layout.dock.sheet");
        let saving = "Feuille de style";
        let name = if self.save_name.is_empty() { self.sheet.clone() } else { self.save_name.clone() };
        add(&mut rows, "sheet.watch", "Recharger si la feuille change", saving, Kind::Bool, if self.watch_sheet { "1" } else { "0" }.to_owned(), "Relit la feuille de style quand son fichier est modifié (pour l'écrire à la main)");
        add(&mut rows, "save.name", "Nom de la feuille", saving, Kind::Text, name, "Le fichier de assets/style_sheets (thème actuel seulement)");
        add(&mut rows, "save.go", "Enregistrer", saving, Kind::Action { label: "Enregistrer dans la feuille".into() }, String::new(), "Écrit les valeurs montrées comme jetons de la feuille");
        if !self.save_status.is_empty() {
            let mut p = Property::new("save.status", "", Kind::Text);
            p.group = saving.to_owned();
            p.value = self.save_status.clone();
            p.readonly = true;
            rows.push(p);
        }
        add(&mut rows, "terminal.opacity", "Opacité du terminal", "Terminal", range(0.0, 100.0), format!("{}", (self.terminal_opacity * 100.0).round() as i64), "");
        rows
    }

    /// Writes the values shown now (shell and boxes of the theme) as tokens of the style sheet named in the panel,
    /// keeps every other key of the file, then makes the sheet the current one: it gives the values from now on
    /// (the same as `save_to_sheet` of examples/finder.py)
    /// With the option on, the style sheet is read again when its file changes (looked at twice a second)
    fn reload_sheet_if_changed(&mut self, ctx: &egui::Context) {
        if !self.watch_sheet || self.sheet.is_empty() || self.secondary {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        let now = ctx.input(|i| i.time);
        if now - self.sheet_checked < 0.5 {
            return;
        }
        self.sheet_checked = now;
        let modified = crate::sheets::modified(&self.sheet);
        if self.sheet_modified.is_none() {
            self.sheet_modified = modified;
        } else if modified != self.sheet_modified {
            self.sheet_modified = modified;
            crate::sheets::forget(&self.sheet);
            crate::sheets::set_current(&self.sheet);
            self.apply_theme(ctx);
            self.save_status = format!("Feuille rechargée: {}", self.sheet);
        }
    }

    fn save_to_sheet(&mut self, ctx: &egui::Context, dark: bool) {
        use serde_json::{json, Map, Value};
        let mut name = self.save_name.trim().trim_end_matches(".json").to_owned();
        if name.is_empty() {
            name = self.sheet.clone();
        }
        if name == "finder" {
            name = "macshell_finder".to_owned(); // finder.json is read by older builds, which know no shell tokens
        }
        if name.is_empty() || name.contains('/') || name.contains('\\') || name.starts_with('.') {
            self.save_status = "Nom de feuille invalide".to_owned();
            return;
        }
        let Some(folder) = crate::sheets::folder() else {
            self.save_status = "Dossier des feuilles introuvable".to_owned();
            return;
        };
        let path = folder.join(format!("{name}.json"));
        let side = if dark { "dark" } else { "light" };
        let other_side = if dark { "light" } else { "dark" };
        let mut data: Map<String, Value> = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(Value::Object(map)) => map,
                _ => {
                    self.save_status = "La feuille n'est pas un objet JSON".to_owned();
                    return;
                }
            },
            Err(_) => Map::from_iter([("name".to_owned(), json!(name))]),
        };
        let shell = finder_shell::shell::effective(dark);
        let hex = |c: Color32| finder_notes::property_set::to_hex(c, true);
        let mut tokens = Map::new();
        tokens.insert(
            "shell.background".into(),
            json!(match &shell.background {
                finder_shell::shell::Background::Backdrop(n) => n.clone(),
                finder_shell::shell::Background::Image(path) => path.clone(),
                finder_shell::shell::Background::None => "none".to_owned(),
            }),
        );
        tokens.insert("shell.window_shadow".into(), json!(shell.window_shadow));
        tokens.insert("shell.effect.tint".into(), json!(hex(shell.tint.unwrap_or(Color32::TRANSPARENT))));
        for (key, value) in [
            ("opacity", shell.opacity),
            ("blur", shell.blur),
            ("luminance", shell.luminance),
            ("contrast", shell.contrast),
            ("saturation", shell.saturation),
            ("transparency", shell.transparency),
        ] {
            tokens.insert(format!("shell.effect.{key}"), json!(value));
        }
        tokens.insert("shell.controls.offset".into(), json!([shell.controls_offset.x, shell.controls_offset.y]));
        for region in ["sidebar", "topbar", "bottombar", "dock"] {
            let r = finder_shell::layout::resolve_for(region, Some(dark));
            let margin = r.margin.map_or(r.gap, |m| f32::from(m.left.max(m.right).max(m.top).max(m.bottom)));
            tokens.insert(format!("layout.{region}.margin"), json!(margin));
            tokens.insert(format!("layout.{region}.rounding"), json!(r.rounding));
            if region == "dock" {
                tokens.insert("layout.dock.gap".into(), json!(r.gap));
                tokens.insert("layout.dock.inner_margin".into(), json!(r.inner_margin));
            } else {
                tokens.insert(format!("layout.{region}.outline_width"), json!(r.outline.width));
                tokens.insert(format!("layout.{region}.outline_color"), json!(hex(r.outline.color)));
                tokens.insert(format!("layout.{region}.outline_shown"), json!(r.outline_parts.shown != Some(false)));
            }
            if let Some(sheet) = r.sheet_set(dark) {
                tokens.insert(format!("layout.{region}.sheet"), json!(hex(sheet)));
            }
        }
        for kind in ["active", "inactive"] {
            let (w, c) = self.outline(&visuals_of(dark), kind == "active");
            tokens.insert(format!("tabs.{kind}_stroke"), json!([w, hex(c)]));
        }
        let tab_tokens = finder_widgets::tabs::tokens(dark, false);
        let tab_outline = self.looks[dark as usize]
            .regions
            .get("dock")
            .and_then(|dock| dock.get("tab_outline"))
            .and_then(|value| value.as_str())
            .and_then(finder_widgets::tabs::TabOutline::parse)
            .or(tab_tokens.outline)
            .unwrap_or(finder_widgets::tabs::TabOutline::Joined);
        let tab_look = finder_widgets::tabs::look(
            &visuals_of(dark),
            false,
            finder_widgets::tabs::TabSet { outline: Some(tab_outline), ..Default::default() },
        );
        tokens.insert("tabs.radius".into(), json!(tab_tokens.radius.unwrap_or(tab_look.radius)));
        tokens.insert("tabs.outline".into(), json!(tab_outline.name()));
        // the shape of the boxes is the same in both themes
        let shared: Vec<(String, Value)> = tokens
            .iter()
            .filter(|(k, _)| {
                k.as_str() == "shell.controls.offset"
                    || k.ends_with(".margin")
                    || k.ends_with(".outline_width")
                    || k.ends_with(".outline_shown")
                    || k.ends_with(".rounding")
                    || k.as_str() == "layout.dock.gap"
                    || k.as_str() == "layout.dock.inner_margin"
                    || k.as_str() == "tabs.radius"
                    || k.as_str() == "tabs.outline"
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut mine = match data.remove(side) {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        };
        for (key, value) in tokens {
            mine.insert(key, value);
        }
        data.insert(side.to_owned(), Value::Object(mine));
        let mut other = match data.remove(other_side) {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        };
        for (key, value) in shared {
            other.insert(key, value);
        }
        data.insert(other_side.to_owned(), Value::Object(other));
        let written = serde_json::to_string_pretty(&Value::Object(data))
            .map_err(|e| e.to_string())
            .and_then(|text| {
                let tmp = path.with_extension("json.tmp");
                std::fs::write(&tmp, text + "\n").map_err(|e| e.to_string())?;
                std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
            });
        if let Err(e) = written {
            self.save_status = format!("Enregistrement impossible: {e}");
            return;
        }
        crate::sheets::forget(&name);
        self.sheet = name.clone();
        crate::sheets::set_current(&self.sheet);
        for look in &mut self.looks {
            *look = Look::default();
        }
        self.apply_theme(ctx);
        self.save_status = format!("Feuille enregistrée: {name}");
    }

    fn apply_appearance(&mut self, ui: &egui::Ui, dark: bool, change: finder_notes::property_set::Change) {
        use finder_notes::property_set::{parse_hex_loose, Change};
        let d = dark as usize;
        let (id, value) = match &change {
            Change::Set { id, value } => (id.as_str(), value.clone()),
            Change::Choose { id, ids } => (id.as_str(), ids.first().cloned().unwrap_or_default()),
            _ => return,
        };
        let ctx = ui.ctx().clone();
        let mut look = self.looks[d].clone();
        let color = |v: &str| parse_hex_loose(v).unwrap_or([128, 128, 128, 255]);
        let number = || value.trim().parse::<f64>().unwrap_or(0.0);
        match id {
            "accent" => {
                let c = color(&value);
                self.accent_custom = Some([c[0], c[1], c[2]]);
                self.apply_theme(&ctx);
            }
            "sheet" => {
                self.sheet = if value == "-" { String::new() } else { value.clone() };
                crate::sheets::set_current(&self.sheet);
                self.apply_theme(&ctx);
            }
            "blue" => {
                self.blue_folders = value == "1";
                finder_widgets::icons::set_blue(self.blue_folders);
            }
            "sheet.watch" => {
                self.watch_sheet = value == "1";
                self.sheet_modified = crate::sheets::modified(&self.sheet);
            }
            "save.name" => self.save_name = value.clone(),
            "save.go" => self.save_to_sheet(&ctx, dark),
            "terminal.show" => self.show_terminal = value == "1",
            "notes.numbers" => crate::notes::set_heading_numbers(value == "1"),
            "notes.fold" => crate::notes::set_fold_sections(value == "1"),
            "notes.narrow" => crate::notes::set_narrow_column(value == "1"),
            "notes.scroll" => crate::notes::set_scroll_overflow(value == "1"),
            "dock.tabs" => dock::set_always_show_tabs(value == "1"),
            "notes.toc" => crate::notes::set_floating_toc(value == "1"),
            "terminal.opacity" => self.terminal_opacity = (number() / 100.0).clamp(0.0, 1.0) as f32,
            "font.ui" | "font.terminal" => {
                let installed = installed_fonts();
                let font = value.parse::<usize>().ok().filter(|i| *i > 0).and_then(|i| installed.get(i - 1)).map(|(_, p)| p.clone());
                if id == "font.ui" { self.font_ui = font } else { self.font_terminal = font }
                ctx.set_fonts(fonts(terminals::nerd_font().as_deref(), self.font_ui.as_deref(), self.font_terminal.as_deref()));
            }
            "font.ui_size" => {
                self.font_size = number() as f32;
                self.apply_theme(&ctx);
            }
            "font.files_size" => {
                self.file_name_font_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "font.tabs_size" => {
                self.tab_title_font_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "font.sections_size" => {
                self.section_font_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "font.breadcrumb_size" => {
                self.breadcrumb_font_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "font.text_color" => {
                look.text = Some(value.chars().take(7).collect());
            }
            "font.info_size" => self.info_font_size = Some(number() as f32),
            "files.tree_icon_size" => {
                self.tree_icon_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "files.icon_view_size" => self.icon_view_size = Some(number() as f32),
            "files.list_icon_size" => {
                self.list_icon_size = Some(number() as f32);
                self.apply_theme(&ctx);
            }
            "font.terminal_size" => self.terminal_font_size = number() as f32,
            "shell.background" => {
                look.image_wanted = value == "image";
                if value == "image" {
                    let current = look.shell.get("background").and_then(|v| v.as_str()).unwrap_or("").to_owned();
                    let is_backdrop = finder_shell::shell::BACKDROPS.contains(&current.as_str());
                    let path = if is_backdrop || current == "none" || current.is_empty() {
                        self.selected.iter().next().filter(|p| is_image(p)).map(|p| p.display().to_string()).unwrap_or_default()
                    } else {
                        current
                    };
                    look.shell.insert("background".into(), serde_json::json!(if path.is_empty() { "none".to_owned() } else { path }));
                } else {
                    look.shell.insert("background".into(), serde_json::json!(value));
                }
            }
            "shell.image" | "shell.pick" => {
                let path = if id == "shell.pick" { self.selected.iter().next().filter(|p| is_image(p)).map(|p| p.display().to_string()).unwrap_or_default() } else { expand(Path::new(value.trim())).display().to_string() };
                if !path.is_empty() && path != "." {
                    look.image_wanted = false;
                    look.shell.insert("background".into(), serde_json::json!(path));
                }
            }
            "shell.effect.tint" => {
                look.shell.insert("tint".into(), serde_json::json!(if value.len() == 9 { value.clone() } else { format!("{value}ff") }));
            }
            "shell.window_shadow" => {
                look.shell.insert("window_shadow".into(), serde_json::json!(value == "1"));
            }
            "shell.controls.offset.x" | "shell.controls.offset.y" => {
                let current = finder_shell::shell::effective(dark).controls_offset;
                let (x, y) = if id.ends_with(".x") { (number() as f32, current.y) } else { (current.x, number() as f32) };
                look.shell.insert("controls_offset".into(), serde_json::json!([x, y]));
            }
            _ if id.starts_with("shell.effect.") => {
                look.shell.insert(id["shell.effect.".len()..].to_owned(), serde_json::json!(number()));
            }
            _ if id.starts_with("box.") => {
                let key = &id[4..];
                let json = match key {
                    "outline_shown" => serde_json::json!(value == "1"),
                    "outline_color" => serde_json::json!(value),
                    _ => serde_json::json!(number()),
                };
                for region in ["sidebar", "topbar", "bottombar"] {
                    look.regions.entry(region.to_owned()).or_default().insert(key.to_owned(), json.clone());
                }
            }
            _ if id.starts_with("sheet.") => {
                let regions: &[&str] = match &id[6..] {
                    "sidebar" => &["sidebar"],
                    "bars" => &["topbar", "bottombar"],
                    _ => &["dock"],
                };
                for region in regions {
                    let rules = look.regions.entry((*region).to_owned()).or_default();
                    if value == "#00000000" {
                        rules.remove("sheet");
                    } else {
                        rules.insert("sheet".into(), serde_json::json!(if value.len() == 9 { value.clone() } else { format!("{value}ff") }));
                    }
                }
            }
            "dock.tab_radius" => {
                for theme_look in &mut self.looks {
                    theme_look.regions.entry("dock".to_owned()).or_default().insert("tab_radius".to_owned(), serde_json::json!(number()));
                }
                self.apply_theme(&ctx);
                return;
            }
            "dock.tab_outline" => {
                for theme_look in &mut self.looks {
                    theme_look.regions.entry("dock".to_owned()).or_default().insert("tab_outline".to_owned(), serde_json::json!(value));
                }
                self.apply_theme(&ctx);
                return;
            }
            _ if id.starts_with("dock.tab_") => {
                let json = if id.ends_with("_color") { serde_json::json!(if value.len() == 9 { value.clone() } else { format!("{value}ff") }) } else { serde_json::json!(number()) };
                look.regions.entry("dock".to_owned()).or_default().insert(id[5..].to_owned(), json);
            }
            "dock.rounding" => {
                for theme_look in &mut self.looks {
                    theme_look.regions.entry("dock".to_owned()).or_default().insert("rounding".to_owned(), serde_json::json!(number()));
                }
                self.apply_theme(&ctx);
                return;
            }
            _ if id.starts_with("dock.") => {
                look.regions.entry("dock".to_owned()).or_default().insert(id[5..].to_owned(), serde_json::json!(number()));
            }
            _ => {}
        }
        if look != self.looks[d] {
            self.looks[d] = look;
            self.apply_theme(&ctx);
        }
    }

    /// The path of the file open in the viewer (the folder shown when none is), with the breadcrumb of finder-files: a click
    /// on a folder goes there (the viewer closes), a click on the last element types a path (Enter on a folder goes
    /// there, on a file opens it like a link does)
    fn path_bar(&mut self, ui: &mut egui::Ui) {
        let here = path_bar_path(self.viewer_path(), &self.selected_paths(), self.folder(), |p| p.exists());
        if std::mem::take(&mut self.path_edit_request) {
            finder_files::path::begin_edit(ui, "finder-path", &here.to_string_lossy());
        }
        let options = BreadcrumbOptions { max_width: ui.available_width().max(40.0), id: "finder-path".into(), ..Default::default() };
        let out = breadcrumb(ui, &here, &options);
        self.path_editing = out.editing;
        for (path, response) in out.hits {
            egui::Popup::context_menu(&response)
                .style(finder_style::style::menu_style())
                .show(|ui| self.path_menu(ui, &path));
        }
        if let Some(path) = out.clicked {
            self.path_go(&expand(Path::new(&path)));
        }
    }

    /// What a click on a folder of the path bar or a path typed in it does (`path_bar_go` of finder.py): a folder is
    /// entered (the viewer closes), a file is shown in its folder, selected and opened in the viewer when it can be
    /// (history and guarded writes of `follow`)
    fn path_go(&mut self, path: &Path) {
        if path.is_dir() {
            self.go(path.to_path_buf());
        } else if path.exists() {
            self.follow(path);
        }
    }

    /// Above a tag view: which tag it is, how many items it holds, and the way back to the folder
    fn tag_header(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.tag_filter else { return };
        let Some(tag) = self.tag_list().into_iter().find(|t| t.id == id) else {
            // the tag was deleted
            self.set_tag_filter(None);
            return;
        };
        let count = self.items.len();
        let mut close = false;
        let mut ask_delete = false;
        let mut new_color: Option<String> = None;
        let mut new_name: Option<String> = None;
        if self.tag_title.as_ref().is_some_and(|(i, _)| *i != id) {
            self.tag_title = None;
        }
        let mut title = self.tag_title.take();
        // a band as high as the toolbar, across the pane: the sheet of the pane is left clear behind it (see
        // `pane_ui`), so it has the tint of the toolbar
        let size = egui::vec2(ui.available_width(), TOP_H);
        let band = ui
            .allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                // the color of the tag: a picker in place of the dot
                let mut color = tagsui::parse_color(&tag.color);
                if egui::color_picker::color_edit_button_srgba(ui, &mut color, egui::color_picker::Alpha::Opaque).on_hover_text("Couleur de l'étiquette").changed() {
                    new_color = Some(tagsui::to_hex(color));
                }
                match title.take() {
                    Some((_, mut text)) => {
                        // the name is a field: Enter keeps it, Escape or a click elsewhere gives it up
                        let field = egui::Id::unique("tag-title-field");
                        let fresh = !ui.memory(|m| m.has_focus(field));
                        let mut output = egui::TextEdit::singleline(&mut text).id(field).desired_width(180.0).show(ui);
                        if fresh {
                            output.response.request_focus();
                            output.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
                            output.state.store(ui.ctx(), field);
                        }
                        let enter = ui.input(|i| i.key_pressed(Key::Enter));
                        if enter && (output.response.has_focus() || output.response.lost_focus()) {
                            new_name = Some(text);
                        } else if ui.input(|i| i.key_pressed(Key::Escape)) || (output.response.lost_focus() && !fresh) {
                            // given up
                        } else {
                            title = Some((id, text));
                        }
                    }
                    None => {
                        let label = finder_notes::tags::tag_badge(ui, &tag.name, tagsui::parse_color(&tag.color), true, false);
                        if label.on_hover_text("Cliquer pour renommer").on_hover_cursor(egui::CursorIcon::Text).clicked() {
                            title = Some((id, tag.name.clone()));
                        }
                    }
                }
                ui.weak(format!("{count} élément(s) avec cette étiquette ou ses sous-étiquettes"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::image(glyphs::image(glyphs::CLOSE, 12.0, ui.visuals().text_color())).frame(false).min_size(egui::vec2(28.0, 22.0))).on_hover_text("Revenir au dossier").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        close = true;
                    }
                    if ui.add(egui::Button::image(glyphs::image(glyphs::by_name("trash"), 14.0, ui.visuals().text_color())).frame(false).min_size(egui::vec2(28.0, 22.0))).on_hover_text("Supprimer l'étiquette").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        ask_delete = true;
                    }
                });
            })
            .response
            .rect;
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(TAG_BAND), band));
        if ask_delete {
            self.confirm_tag_delete = Some((tag.id, tag.name.clone()));
        }
        if let (Some(hex), Some(store)) = (new_color, self.tags.as_mut()) {
            store.recolor(tag.id, &hex);
        }
        // a name with a slash would make a path of tags
        if let (Some(name), Some(store)) = (new_name.map(|n| n.trim().replace('/', "-")), self.tags.as_mut()) {
            if !name.is_empty() && name != tag.name {
                store.rename(tag.id, &name);
            }
        }
        self.tag_title = title;
        if close {
            self.set_tag_filter(None);
        }
    }

    /// The tags of the store, read once per version of the store
    /// The number of items tagged with each tag (or a tag under it), kept until the store changes
    fn tag_count(&self, id: i64) -> usize {
        let Some(store) = &self.tags else { return 0 };
        let mut known = self.tag_counts.borrow_mut();
        if known.0 != store.version + 1 {
            let counts = store.all().iter().map(|t| (t.id, store.tagged_with(t.id).len())).collect();
            *known = (store.version + 1, counts);
        }
        known.1.get(&id).copied().unwrap_or(0)
    }

    pub fn tag_list(&self) -> Vec<crate::tagstore::Tag> {
        let Some(store) = &self.tags else { return Vec::new() };
        let mut known = self.all_tags.borrow_mut();
        if known.0 != store.version + 1 {
            *known = (store.version + 1, store.all());
        }
        known.1.clone()
    }

    /// One row of the sidebar: the icon in the accent color (white when selected) and the name
    fn place_row(&self, ui: &mut egui::Ui, glyph: glyphs::Glyph, name: &str, on: bool) -> egui::Response {
        self.place_row_with(ui, glyph, name, on, egui::Sense::click())
    }

    fn place_row_with(&self, ui: &mut egui::Ui, glyph: glyphs::Glyph, name: &str, on: bool, sense: egui::Sense) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), sense);
        let accent = self.accent_color();
        if on {
            // the fill of the picked item of finder.py: `select_fill` (the sheet, else the accent at 25 %), the text keeps its color
            ui.painter().rect_filled(rect, crate::sheets::number("item_rounding", ui.visuals().dark_mode), crate::sheets::select_fill(accent, ui.visuals().dark_mode));
        } else if response.hovered() {
            ui.painter().rect_filled(rect, crate::sheets::number("item_rounding", ui.visuals().dark_mode), crate::sheets::color("hover_fill", ui.visuals().dark_mode).unwrap_or_default());
        }
        glyphs::image(glyph, 16.0, accent).paint_at(ui, egui::Rect::from_center_size(egui::pos2(rect.left() + 16.0, rect.center().y), egui::vec2(16.0, 16.0)));
        let color = ui.visuals().text_color();
        ui.painter().text(egui::pos2(rect.left() + 32.0, rect.center().y), egui::Align2::LEFT_CENTER, name, egui::TextStyle::Body.resolve(ui.style()), color);
        response
    }

    /// The sidebar of examples/finder.py: a top band (the window buttons and the toggle), the favorites,
    /// the locations and the tags in a scroll area, a bottom band with the free space of the drive
    /// The top bar of the sidebar: the toggle, at the right (the shell keeps the room of the window buttons and
    /// moves the window by the free space)
    fn sidebar_top(&mut self, ui: &mut egui::Ui) {
        // open, the toggle is at the right of the sidebar; closed, it is next to the window buttons
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(6.0);
            self.sidebar_button(ui);
        });
    }

    /// The bottom bar of the sidebar: the free space of the disk
    fn sidebar_bottom(&mut self, ui: &mut egui::Ui) {
        let anchor = self.folder().ancestors().last().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("/"));
        if let Some(free) = free_space(&anchor) {
            ui.add_space(4.0);
            ui.add(glyphs::image(glyphs::DRIVE, 16.0, ui.visuals().text_color()));
            self.info_text(ui, format!("{:.0} Go libres", free as f64 / 1e9));
        }
    }

    /// The body of the sidebar: the favorites, the places and the tags
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        // the panel takes the width it was given (or dragged to): without this it shrinks to its content
        ui.set_min_width(ui.available_width());
        let folder = self.folder().to_path_buf();
        ui.style_mut().spacing.scroll.fade.strength = 0.0; // no light band at the edge of the list
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let (open, header) = self.section(ui, "Favoris");
            if open {
                self.favorites_section(ui, header.top(), &folder);
            } else {
                self.fav_rect = None;
                self.fav_rows.clear();
            }
            ui.add_space(finder_widgets::section::look(ui.style()).gap);
            let drives: Vec<(String, PathBuf)> = if cfg!(windows) {
                ('A'..='Z').map(|c| (format!("{c}:"), PathBuf::from(format!("{c}:\\")))).filter(|(_, p)| is_dir_fast(p)).collect()
            } else {
                vec![(root_name(), PathBuf::from("/"))]
            };
            let mut open = !self.closed_sections.contains("Emplacements");
            finder_widgets::section::show(ui, &mut open, "Emplacements", |ui| {
                for (name, path) in drives {
                    if self.place_row(ui, glyphs::DRIVE, &name, folder == path).clicked() {
                        self.go(path);
                    }
                }
            });
            self.keep_section("Emplacements", open);
            let mut open = !self.closed_sections.contains("Étiquettes");
            finder_widgets::section::show(ui, &mut open, "Étiquettes", |ui| {
                let tags = self.tag_list();
                if tags.is_empty() {
                    ui.weak("Aucune étiquette");
                }
                self.tag_tree(ui, TagTreeMode::Filter, &tags);
            });
            self.keep_section("Étiquettes", open);
        });
    }

    /// A section of the sidebar whose content the caller draws after the title (the open state is `closed_sections`)
    fn section(&mut self, ui: &mut egui::Ui, title: &str) -> (bool, egui::Rect) {
        let mut open = !self.closed_sections.contains(title);
        let header = finder_widgets::section::header(ui, title, open);
        if header.clicked() {
            open = !open;
        }
        self.keep_section(title, open);
        (open, header.rect)
    }

    fn keep_section(&mut self, title: &str, open: bool) {
        if open {
            self.closed_sections.remove(title);
        } else {
            self.closed_sections.insert(title.to_owned());
        }
    }

    /// The tree of the tags, the same in the sidebar and in the pane of the tags: a tag per row with its icon in its color,
    /// an arrow to fold what is under it, the trash at the right (a second click deletes), and a drag to move it
    /// (under another one, or before or after it). In the sidebar (`Filter`) a click shows the items of the tag; in
    /// the pane (`Pick`) a check box puts the tag on the selected items, or takes it off.
    pub fn tag_tree(&mut self, ui: &mut egui::Ui, mode: TagTreeMode, tags: &[crate::tagstore::Tag]) {
        use finder_notes::tag_tree::{CheckState, TagRow, TagTreeEvent, TagTreeOptions};
        let pick = matches!(mode, TagTreeMode::Pick);
        let selection = if pick { self.selected_paths() } else { Vec::new() };
        let own: Vec<std::collections::HashSet<i64>> = self.tags.as_ref().map(|s| selection.iter().map(|p| s.own(p)).collect()).unwrap_or_default();
        let rows: Vec<TagRow<i64>> = tags
            .iter()
            .enumerate()
            .map(|(index, tag)| {
                // in a pick, the tag is on, off or mixed for the selected items
                let have = own.iter().filter(|set| set.contains(&tag.id)).count();
                let check = if selection.is_empty() || have == 0 { CheckState::Off } else if have == own.len() { CheckState::On } else { CheckState::Mixed };
                TagRow::new(tag.id, tag.name.clone(), tag.depth, tagsui::parse_color(&tag.color))
                    .children(tags.get(index + 1).is_some_and(|next| next.depth > tag.depth))
                    .count(Some(self.tag_count(tag.id) as i64))
                    .check(check)
            })
            .collect();
        let dark = ui.visuals().dark_mode;
        let accent = self.accent_color();
        let options = TagTreeOptions {
            id: ui.scope_id().with(if pick { "tag-tree-pick" } else { "tag-tree-filter" }),
            deletable: true,
            movable: true,
            checks: pick,
            rounding: crate::sheets::try_number("item_rounding", dark),
            selected_fill: Some(crate::sheets::select_fill(accent, dark)),
            hover_fill: crate::sheets::color("hover_fill", dark),
            accent: Some(accent),
            danger: crate::sheets::color("danger", dark),
            ..Default::default()
        };
        let selected = if pick { None } else { self.tag_filter };
        let output = finder_notes::tag_tree::show(ui, &rows, selected.as_ref(), &mut self.tag_state, &options);
        for event in output.events {
            match event {
                TagTreeEvent::Select(id) if pick => {
                    let all_have = !selection.is_empty() && own.iter().all(|set| set.contains(&id));
                    if let Some(store) = self.tags.as_mut() {
                        for path in &selection {
                            if all_have { store.untag(path, id) } else { store.tag(path, id) }
                        }
                    }
                }
                TagTreeEvent::Select(id) => {
                    let next = if self.tag_filter == Some(id) { None } else { Some(id) };
                    self.set_tag_filter(next);
                }
                TagTreeEvent::Toggle(_) => {}
                TagTreeEvent::Delete(id) => {
                    if let Some(store) = self.tags.as_mut() {
                        store.delete(id);
                    }
                    if self.tag_filter == Some(id) {
                        self.set_tag_filter(None);
                    }
                }
                TagTreeEvent::Move { key, parent, before } => {
                    if let Some(store) = self.tags.as_mut() {
                        store.move_tag_at(key, parent, before);
                    }
                }
            }
        }
    }

    /// The favorites (folders and files), kept in the database: a click opens it, a right click opens the menu (new window,
    /// new tab, remove), a drag reorders them, and a folder dropped on the section is added
    fn favorites_section(&mut self, ui: &mut egui::Ui, top: f32, folder: &Path) {
        enum Act {
            Open(PathBuf),
            Window(PathBuf),
            Tab(PathBuf),
            Remove(i64),
            Order(Vec<i64>),
        }
        let favorites: Vec<crate::tagstore::Favorite> = self
            .tags
            .as_ref()
            .map(|t| t.favorites())
            .unwrap_or_default()
            .into_iter()
            .filter(|f| exists_fast(Path::new(&f.path)))
            .collect();
        let mut rows = Vec::new();
        let mut act = None;
        for favorite in favorites.iter() {
            let path = PathBuf::from(&favorite.path);
            let response = self.place_row_with(ui, glyphs::by_name(&favorite.icon), &favorite.label, folder == path, egui::Sense::click_and_drag());
            rows.push(response.rect.center().y);
            if self.fav_drag == Some(favorite.id) {
                // the row being moved is faded
                ui.painter().rect_filled(response.rect, crate::sheets::number("item_rounding", ui.visuals().dark_mode), ui.visuals().panel_fill.gamma_multiply(0.6));
            }
            if response.clicked() {
                act = Some(Act::Open(path.clone()));
            }
            if response.drag_started() {
                self.fav_drag = Some(favorite.id);
            }
            egui::Popup::context_menu(&response)
                .style(finder_style::style::menu_style())
                .show(|ui| {
                    if ui.button("Ouvrir dans une nouvelle fenêtre").clicked() {
                        act = Some(Act::Window(path.clone()));
                        ui.close();
                    }
                    if ui.button("Ouvrir dans un nouvel onglet").clicked() {
                        act = Some(Act::Tab(path.clone()));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Retirer des favoris").clicked() {
                        act = Some(Act::Remove(favorite.id));
                        ui.close();
                    }
                });
        }
        let ids: Vec<i64> = favorites.iter().map(|f| f.id).collect();
        let bottom = ui.cursor().top();
        let area = ui.max_rect();
        self.fav_rect = Some(egui::Rect::from_min_max(egui::pos2(area.left(), top), egui::pos2(area.right(), bottom.max(top + 20.0))));
        // moving a favorite with the mouse: the place is under the pointer, the drop puts it there
        if let Some(moving) = self.fav_drag {
            let pointer = ui.ctx().pointer_latest_pos();
            if ui.ctx().input(|i| i.pointer.primary_down()) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                if let Some(p) = pointer {
                    self.fav_insert = Some(rows.iter().filter(|y| **y < p.y).count());
                    if let Some(favorite) = favorites.iter().find(|f| f.id == moving) {
                        // the name follows the pointer
                        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("fav-ghost"));
                        let painter = ui.ctx().layer_painter(layer);
                        painter.text(p + egui::vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, &favorite.label, egui::TextStyle::Body.resolve(ui.style()), ui.visuals().text_color());
                    }
                }
            } else {
                if let (Some(at), Some(from)) = (self.fav_insert, ids.iter().position(|i| *i == moving)) {
                    let mut order = ids.clone();
                    let id = order.remove(from);
                    order.insert(if at > from { at - 1 } else { at }.min(order.len()), id);
                    if order != ids {
                        act = Some(Act::Order(order));
                    }
                }
                self.fav_drag = None;
                self.fav_insert = None;
            }
        }
        // the line where the favorite goes
        if let Some(at) = self.fav_insert {
            if !rows.is_empty() {
                let y = if at == 0 {
                    rows[0] - 14.0
                } else if at >= rows.len() {
                    rows[rows.len() - 1] + 14.0
                } else {
                    (rows[at - 1] + rows[at]) / 2.0
                };
                ui.painter().line_segment([egui::pos2(area.left() + 6.0, y), egui::pos2(area.right() - 6.0, y)], egui::Stroke::new(2.0, self.accent_color()));
            }
        }
        self.fav_ids = ids;
        self.fav_rows = rows;
        match act {
            Some(Act::Open(path)) => self.open(&path),
            Some(Act::Window(path)) => self.new_window = Some(path),
            Some(Act::Tab(path)) => self.open_in_new_tab(path),
            Some(Act::Remove(id)) => {
                if let Some(store) = &mut self.tags {
                    store.remove_favorite(id);
                }
            }
            Some(Act::Order(order)) => {
                if let Some(store) = &mut self.tags {
                    store.set_favorite_order(&order);
                }
            }
            None => {}
        }
    }

    /// Folders and files dragged over the favorites are added there, at the place under the pointer; returns true
    /// when the files were for the favorites (the folder shown does not take them)
    fn favorites_drop(&mut self, ctx: &egui::Context, hovered: &[PathBuf], dropped: &[PathBuf]) -> bool {
        let pointer = finder_shell::native_dnd::native_pointer().or_else(|| ctx.pointer_latest_pos());
        let over = pointer.zip(self.fav_rect).filter(|(p, r)| r.contains(*p));
        let Some((pointer, _)) = over else {
            if self.fav_drag.is_none() {
                self.fav_insert = None;
            }
            return false;
        };
        if hovered.is_empty() && dropped.is_empty() {
            return false;
        }
        let at = self.fav_rows.iter().filter(|y| **y < pointer.y).count();
        if !hovered.is_empty() {
            self.fav_insert = Some(at);
        }
        if !dropped.is_empty() {
            self.fav_insert = None;
            let mut order = self.fav_ids.clone();
            let mut place = at.min(order.len());
            if let Some(store) = &mut self.tags {
                for folder in dropped.iter().filter(|p| p.exists()) {
                    if let Some(id) = store.add_favorite(folder) {
                        order.insert(place, id);
                        place += 1;
                    }
                }
                store.set_favorite_order(&order);
            }
        }
        true
    }

#[cfg(feature = "pdf")]
    /// The pages, title and author of a PDF, and its first page
    fn pdf_preview(&mut self, ui: &mut egui::Ui, path: &Path) {
        if self.preview_pdf.as_ref().map(|(p, _)| p.as_path()) != Some(path) {
            let doc = finder_pdf::pdf_view::PdfDocument::open(path.to_string_lossy().into_owned(), None, false);
            self.preview_pdf = Some((path.to_path_buf(), doc));
        }
        if let Some((_, doc)) = self.preview_pdf.as_mut() {
            let info = doc.info();
            egui::Grid::new("pdf-infos").num_columns(2).show(ui, |ui| {
                ui.weak("Pages");
                ui.label(info.pages.map(|p| p.to_string()).unwrap_or_default());
                ui.end_row();
                for (label, value) in [("Titre", &info.title), ("Auteur", &info.author)] {
                    if let Some(v) = value {
                        ui.weak(label);
                        ui.label(v);
                        ui.end_row();
                    }
                }
            });
            ui.add_space(6.0);
            let options = finder_pdf::pdf_view::ThumbnailOptions { size: (ui.available_width() - 12.0).min(260.0), label: false, ..Default::default() };
            let _ = finder_pdf::pdf_view::pdf_thumbnail(ui, doc, 1, &options);
        }
    }

    #[cfg(not(feature = "pdf"))]
    fn pdf_preview(&mut self, _ui: &mut egui::Ui, _path: &Path) {}

    pub fn preview(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        let selection: Vec<&Entry> = self.items.iter().filter(|e| self.selected.contains(&e.path)).collect();
        match selection.as_slice() {
            [] => {
                ui.weak(format!("{} éléments", self.items.len()));
            }
            [one] => {
                let e = (*one).clone();
                if let Some(uri) = icons::icon_uri(ui.ctx(), &e.path.to_string_lossy(), 96.0) {
                    ui.vertical_centered(|ui| ui.add(egui::Image::new(uri).fit_to_exact_size(egui::vec2(96.0, 96.0))));
                }
                ui.label(RichText::new(&e.name).strong());
                ui.weak(model::kind_of(&e));
                ui.separator();
                egui::Grid::new("infos").num_columns(2).show(ui, |ui| {
                    if !e.is_dir {
                        ui.weak("Taille");
                        ui.label(model::human_size(e.size));
                        ui.end_row();
                    }
                    ui.weak("Modifié");
                    ui.label(model::format_date(e.modified));
                    ui.end_row();
                });
                ui.separator();
                if e.path.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")) && cfg!(feature = "pdf") {
                    self.pdf_preview(ui, &e.path);
                } else if model::is_image(&e.path) {
                    let uri = file_uri(&e.path);
                    ui.add(egui::Image::new(uri).max_width(ui.available_width()).corner_radius(6.0));
                } else if model::is_text(&e.path) && e.size < 512 * 1024 {
                    if self.preview_text.as_ref().map(|(p, _)| p) != Some(&e.path) {
                        let text = std::fs::read_to_string(&e.path).unwrap_or_default();
                        let text: String = text.chars().take(6000).collect();
                        self.preview_text = Some((e.path.clone(), text));
                    }
                    if let Some((_, text)) = &self.preview_text {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(text).monospace().small()).wrap());
                        });
                    }
                }
            }
            many => {
                ui.label(RichText::new(format!("{} éléments", many.len())).strong());
                let total: u64 = many.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
                ui.weak(model::human_size(total));
            }
        }
    }

    fn info_text(&self, ui: &mut egui::Ui, text: impl Into<egui::RichText>) {
        ui.scope(|ui| {
            if let Some(size) = self.info_font_size {
                let body_size = egui::TextStyle::Body.resolve(ui.style()).size;
                finder_style::style::scale_text(ui, size / body_size);
            }
            ui.weak(text);
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        let folders = self.items.iter().filter(|e| e.is_dir).count();
        let files = self.items.len() - folders;
        let mut text = format!("{folders} dossiers, {files} fichiers");
        if !self.selected.is_empty() {
            text += &format!(" — {} sélectionné(s)", self.selected.len());
        }
        if let Some(error) = lock(&self.core).error() {
            text += &format!(" — ⚠ surveillance indisponible: {error}");
        }
        self.info_text(ui, text);
        if let Some((paths, cut)) = &self.clipboard {
            self.info_text(ui, format!("{} {}", paths.len(), if *cut { "coupé(s)" } else { "copié(s)" }));
        }
        if self.transfer.running() > 0 {
            self.info_text(ui, format!("{} en cours", self.transfer.running()));
            ui.add(egui::ProgressBar::new(self.transfer.progress() as f32).desired_width(100.0).animate(true));
        }
    }
}

impl eframe::App for FinderApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let saved = Saved {
            folder: Some(self.folder().to_path_buf()),
            view: self.view,
            theme: self.theme,
            accent: self.accent,
            sort_key: self.sort_key,
            ascending: self.ascending,
            show_sidebar: self.show_sidebar,
            show_dock: self.show_dock,
            show_terminal: self.show_terminal,
            terminal_opacity: self.terminal_opacity,
            font_ui: self.font_ui.clone(),
            font_terminal: self.font_terminal.clone(),
            font_size: self.font_size,
            terminal_font_size: self.terminal_font_size,
            file_name_font_size: self.file_name_font_size,
            tab_title_font_size: self.tab_title_font_size,
            section_font_size: self.section_font_size,
            breadcrumb_font_size: self.breadcrumb_font_size,
            info_font_size: self.info_font_size,
            list_icon_size: self.list_icon_size,
            tree_icon_size: self.tree_icon_size,
            icon_view_size: self.icon_view_size,
            column_widths: self.column_widths.clone(),
            meta_columns: self.meta_columns.clone(),
            meta_seen: self.meta_seen.clone(),
            hidden_columns: self.views.hidden_columns(),
            looks: self.looks.clone(),
            accent_custom: self.accent_custom,
            show_hidden: self.show_hidden,
            blue_folders: self.blue_folders,
            watch_sheet: self.watch_sheet,
            dock: self.dock.as_ref().and_then(|d| serde_json::to_string(d).ok()),
            open_folders: self.open_folders.iter().cloned().collect(),
            closed_sections: self.closed_sections.iter().cloned().collect(),
            index_ignore: self.index_ignore.clone(),
            sheet_name: Some(self.sheet.clone()),
            heading_numbers: crate::notes::heading_numbers(),
            fold_sections: crate::notes::fold_sections(),
            floating_toc: crate::notes::floating_toc(),
            narrow_column: crate::notes::narrow_column(),
            scroll_overflow: crate::notes::scroll_overflow(),
            always_show_tabs: dock::always_show_tabs(),
            note_folds: {
                // the most recent notes only would be better; the biggest lists of a long life are cut
                let mut folds = finder_text::markdown::folds_snapshot();
                while folds.len() > 300 {
                    folds.pop_first();
                }
                folds
            },
        };
        if let Ok(json) = serde_json::to_string(&saved) {
            storage.set_string(STATE_KEY, json);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.finish_notes();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4] // the background is painted by the app (or is the native glass)
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        finder_shell::native_dnd::pump_drop_input(ctx, raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        screenshot_for_checks(ui.ctx());
        // the sheet gives values for each theme: the style follows a change of the theme of the system
        if self.applied_dark != Some(self.shown_dark(ui.ctx())) {
            let ctx = ui.ctx().clone();
            self.apply_theme(&ctx);
        }
        self.reload_sheet_if_changed(ui.ctx());
        if std::env::var_os("FINDER_TAB2").is_some() && ui.ctx().cumulative_frame_nr() == 20 {
            self.open_in_new_tab(self.folder().to_path_buf()); // for the checks with two tabs of folder
        }
        // for the checks of the look: a pane of the dock shown by itself (FINDER_PANE=activity, tags, recent...)
        if let Some(name) = std::env::var_os("FINDER_PANE") {
            if ui.ctx().cumulative_frame_nr() == 20 {
                let pane = match name.to_string_lossy().as_ref() {
                    "activity" => Some(crate::dock::Pane::Activity),
                    "tags" => Some(crate::dock::Pane::Tags),
                    "recent" => Some(crate::dock::Pane::Recent),
                    "properties" => Some(crate::dock::Pane::Properties),
                    "actions" => Some(crate::dock::Pane::Actions),
                    _ => None,
                };
                self.pending_pane = pane;
            }
        }
        finder_shell::native_dnd::set_window(&*frame);
        #[cfg(target_os = "macos")]
        finder_shell::window::mark_window(&*frame);
        // the buttons of the system as they are before the shell moves them (`shell.controls.*`)
        #[cfg(target_os = "macos")]
        if !BUTTONS_READ.load(std::sync::atomic::Ordering::Relaxed) {
            let plausible = |b: &finder_shell::shell::Buttons| b.left > 0.0 && b.top > 0.0 && b.top < 80.0 && b.spacing > b.size * 0.5 && b.size > 4.0;
            if let Some(buttons) = finder_shell::window::window_buttons(&*frame).filter(plausible) {
                finder_shell::shell::set_system_buttons(buttons);
                BUTTONS_READ.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        if self.custom_titlebar && !self.corners_applied {
            self.corners_applied = true;
            let _ = finder_shell::window::set_rounded_corners(&*frame);
        }
        // the native backdrop, its blur and the shadow the shell asked for
        finder_shell::shell::apply_pending(&*frame);
        self.draw(ui);
        // the window buttons of the system where the shell wants them (AppKit puts them back when it lays the title
        // bar out: at every frame), and back where they were when it no longer asks
        #[cfg(target_os = "macos")]
        {
            use std::sync::atomic::Ordering;
            let place = |b: finder_shell::shell::Buttons| finder_shell::window::place_window_buttons(&*frame, b.left as f64, b.top as f64, b.spacing as f64);
            match finder_shell::shell::buttons_wanted() {
                Some(buttons) => {
                    place(buttons);
                    BUTTONS_MOVED.store(true, Ordering::Relaxed);
                }
                None if BUTTONS_MOVED.swap(false, Ordering::Relaxed) => place(finder_shell::shell::system_buttons()),
                None => {}
            }
        }
        self.other_windows(ui.ctx());
    }
}

/// the buttons of the system were read, and moved by the shell
#[cfg(target_os = "macos")]
static BUTTONS_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(target_os = "macos")]
static BUTTONS_MOVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl FinderApp {
    /// The native glass of a second window: found among the windows of the app (its viewport gives no handle), given
    /// the backdrop of the shell and its blur like the first window
    #[cfg(target_os = "macos")]
    fn native_backdrop(&mut self, ctx: &egui::Context, shell: &finder_shell::shell::Shell) {
        let backdrop = match &shell.background {
            finder_shell::shell::Background::Backdrop(name) => Some(name.clone()),
            _ => None,
        };
        if self.native.is_none() && backdrop.is_some() && ctx.cumulative_frame_nr() > 2 {
            if let Some(native) = finder_shell::window::claim_new_window() {
                let _ = finder_shell::window::apply_backdrop(&native, backdrop.as_deref().unwrap_or("none"));
                self.native = Some(native);
            }
        }
        if let Some(native) = &self.native {
            let filter = if backdrop.is_some() { (shell.blur.round() as u32, shell.contrast, shell.saturation) } else { (0, 1.0, 1.0) };
            if self.native_filter != Some(filter) {
                self.native_filter = Some(filter);
                let _ = finder_shell::window::set_window_filter(native, filter.0, filter.1, filter.2);
            }
        }
    }

    /// Opens the windows asked for and draws them; the closed ones are dropped
    fn other_windows(&mut self, ctx: &egui::Context) {
        if let Some(folder) = self.new_window.take() {
            self.window_serial += 1;
            let id = egui::ViewportId::from_hash_of(("finder-window", self.window_serial));
            let window = self.new_window(ctx, folder);
            self.windows.push((id, Box::new(window)));
        }
        let mut open = std::mem::take(&mut self.windows);
        open.retain_mut(|(id, window)| {
            let builder = egui::ViewportBuilder::default()
                .with_title("Finder")
                .with_inner_size([900.0, 600.0])
                .with_min_inner_size([480.0, 320.0])
                .with_transparent(true);
            let builder = if MAC_TITLEBAR {
                builder.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false)
            } else {
                builder
            };
            let mut keep = true;
            ctx.show_viewport_immediate(*id, builder, |ui, _class| {
                ui.push_id(*id, |ui| {
                    // no native backdrop here (no handle of the window): the layers keep their own opacity over a
                    // light base, not over an opaque fill that hides them. A color or a picture is painted by `draw`
                    let dark = ui.visuals().dark_mode;
                    let shell = finder_shell::shell::effective(dark);
                    let glass = matches!(shell.background, finder_shell::shell::Background::Backdrop(_));
                    #[cfg(target_os = "macos")]
                    window.native_backdrop(ui.ctx(), &shell);
                    // the native backdrop exists on macOS only
                    #[cfg(target_os = "macos")]
                    let has_native = window.native.is_some();
                    #[cfg(not(target_os = "macos"))]
                    let has_native = false;
                    if glass && !has_native {
                        let rect = ui.ctx().content_rect();
                        let base = style::glass_base(dark, None);
                        ui.painter().rect_filled(rect, 0.0, egui::Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 60));
                    }
                    window.draw(ui);
                });
                if ui.ctx().input(|i| i.viewport().close_requested()) {
                    keep = false;
                }
            });
            // a window that closes writes what is typed in it (the properties of a note, the Source of a base)
            if !keep {
                window.finish_notes();
            }
            // a window opened from this one
            if let Some(folder) = window.new_window.take() {
                self.new_window = Some(folder);
            }
            keep
        });
        open.append(&mut self.windows);
        self.windows = open;
    }

    /// The body of the window: the dock of the panes around the central pane (no title)
    fn body(&mut self, ui: &mut egui::Ui) {
        self.hide_new_properties();
        if let Some(mut tree) = self.dock.take() {
            if let Some(pane) = self.pending_pane.take() {
                dock::reveal(&mut tree, pane);
                self.show_dock = true;
            }
            dock::show(self, &mut tree, ui);
            self.dock = Some(tree);
        }
    }

    /// The window: its panels and its views
    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if std::mem::take(&mut self.focus_view) {
            // a field of search that still has the focus would keep the arrows from the view
            ctx.memory_mut(|m| m.surrender_focus(egui::Id::unique("search-field")));
        }
        let prof = std::env::var_os("FINDER_PROF").is_some();
        let t0 = std::time::Instant::now();
        self.poll_transfer();
        self.poll_activity();
        let t_refresh = t0.elapsed();
        // only when it changes: a viewport command asks for another frame, so sending it every frame never lets the app sleep
        let title = self.folder().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Finder".into());
        if self.title != title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        if self.custom_titlebar {
            finder_shell::titlebar::edge_resize(&ctx);
        }
        // the window: a sidebar as tall as the window with its bars, the body column with its bars and the dock, laid
        // out by the shell of the core (the same as macshell of examples/finder.py: `shell.*` and `layout.*` tokens)
        let dark = ui.visuals().dark_mode;
        finder_shell::layout::begin_frame();
        finder_shell::layout::set_region_theme(dark);
        finder_shell::layout::set_fullsize_content(MAC_TITLEBAR || self.custom_titlebar);
        // between the boxes the window is seen (its background), not the panel color of the theme
        finder_shell::layout::with_rules(|rules| {
            rules.active = true;
            rules.background.get_or_insert(Color32::TRANSPARENT);
        });
        finder_shell::shell::reset_buttons_wanted();
        let call = finder_shell::shell::ShellTokens::default();
        let (light, dark_shell) = (finder_shell::shell::resolve(&call, false), finder_shell::shell::resolve(&call, true));
        let shell = if dark { dark_shell.clone() } else { light.clone() };
        // the background (native glass or picture), its effects, the shadow and the tint
        finder_shell::shell::prepare(ui, &light, &dark_shell);
        finder_shell::backdrop_image::paint(&ctx, ui.max_rect());
        let controls = if MAC_TITLEBAR {
            if shell.controls_moved {
                finder_shell::shell::set_buttons_wanted(finder_shell::shell::system_buttons().moved(shell.controls_offset, shell.controls_gap_given));
            }
            finder_shell::shell::Controls::System
        } else if self.custom_titlebar {
            finder_shell::shell::Controls::Drawn
        } else {
            finder_shell::shell::Controls::None
        };
        if let Some(folder) = self.new_tab.take() {
            self.make_new_tab(folder);
        }
        // the tab of folder shown is the one of the toolbar
        let active: Vec<u64> = self.dock.as_ref().map(|tree| tree.active_tiles().into_iter().filter_map(|id| match tree.tiles.get(id) {
            Some(egui_tiles::Tile::Pane(Pane::Central(n))) => Some(*n),
            _ => None,
        }).collect()).unwrap_or_default();
        // with several tabs shown at once the one that has the focus is the one of the toolbar
        let shown = self.focus_tab.filter(|n| active.contains(n)).or_else(|| active.first().copied());
        if let Some(n) = shown {
            self.active_tab = n;
            self.swap_tab(n);
        }
        let before = self.show_sidebar;
        let mut sidebar_shown = before;
        {
            // the slots all draw with the app: one after the other, never at the same time
            let this = std::cell::RefCell::new(&mut *self);
            let mut sidetop = |ui: &mut egui::Ui| this.borrow_mut().sidebar_top(ui);
            let mut sidebody = |ui: &mut egui::Ui| this.borrow_mut().sidebar(ui);
            let mut sidebottom = |ui: &mut egui::Ui| this.borrow_mut().sidebar_bottom(ui);
            let mut toolbar = |ui: &mut egui::Ui| this.borrow_mut().toolbar(ui);
            let mut status = |ui: &mut egui::Ui| this.borrow_mut().bottom_bar(ui);
            let mut body = |ui: &mut egui::Ui| {
                // the dock lays the sheets of its panes itself: no fill under it
                let frame = finder_shell::layout::central_frame(ui.style()).unwrap_or(egui::Frame::NONE).fill(Color32::TRANSPARENT);
                egui::CentralPanel::default().frame(frame).show(ui, |ui| this.borrow_mut().body(ui));
            };
            let content = finder_shell::shell::ShellContent {
                sidebar_shown: Some(&mut sidebar_shown),
                sidebar_width: 240.0,
                sidebar_min: 200.0,
                sidetopbar: Some(finder_shell::shell::BarContent::Function(&mut sidetop)),
                sidebody: Some(&mut sidebody),
                sidebottombar: Some(finder_shell::shell::BarContent::Function(&mut sidebottom)),
                bodytopbar: Some(finder_shell::shell::BarContent::Function(&mut toolbar)),
                bodybottombar: Some(finder_shell::shell::BarContent::Function(&mut status)),
                body: Some(&mut body),
                ..Default::default()
            };
            finder_shell::shell::show(ui, &shell, controls, content);
        }
        if sidebar_shown != before {
            self.show_sidebar = sidebar_shown;
        }
        if self.terminals_shown() {
            let folder = self.folder().to_path_buf();
            self.terminals.follow(&folder);
        }
        let t_panels = t0.elapsed();
        let t_central = t_panels;
        self.drops(&ctx);
        self.keyboard(&ctx);
        self.modals(&ctx);
        if prof {
            thread_local! { static FPS: std::cell::Cell<(std::time::Instant, u32)> = std::cell::Cell::new((std::time::Instant::now(), 0)); }
            FPS.with(|f| {
                let (start, n) = f.get();
                if start.elapsed().as_secs_f32() >= 2.0 {
                    eprintln!("{:.1} frames/s", n as f32 / start.elapsed().as_secs_f32());
                    f.set((std::time::Instant::now(), 0));
                } else {
                    f.set((start, n + 1));
                }
            });
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
            let total = ms(t0.elapsed());
            if total > 4.0 {
                eprintln!("frame {total:.1} ms: refresh {:.1}, panels {:.1}, central {:.1}, rest {:.1} ({} items)", ms(t_refresh), ms(t_panels) - ms(t_refresh), ms(t_central) - ms(t_panels), total - ms(t_central), self.items.len());
            }
        }
        if self.transfer.running() > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

/// macOS: the content goes under the title bar, with the buttons of the system over the sidebar
/// The name of the volume of the root of the disk
fn root_name() -> String {
    if cfg!(target_os = "macos") { "Macintosh HD".into() } else { "/".into() }
}

/// The free space of the drive of a folder, read every few seconds (not at every frame)
fn free_space(path: &Path) -> Option<u64> {
    let owned = path.to_path_buf();
    probe(format!("free:{}", path.display()), None, 10.0, move || fs4::available_space(&owned).ok())
}

/// The last answer of `call`, asked again in a thread at most every `every` seconds. A call on a disconnected
/// network drive can block for many seconds: the window never waits for it, it draws with the last answer
/// (`default` until the first one arrives). Like `probe` of examples/finder.py.
fn probe<T: Clone + Send + 'static>(key: String, default: T, every: f64, call: impl FnOnce() -> T + Send + 'static) -> T {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Instant;
    struct Known {
        value: Box<dyn std::any::Any + Send>,
        at: Option<Instant>,
        busy: bool,
    }
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Mutex<Known>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let known = cache
        .lock()
        .unwrap()
        .entry(key)
        .or_insert_with(|| Arc::new(Mutex::new(Known { value: Box::new(default.clone()), at: None, busy: false })))
        .clone();
    let mut guard = known.lock().unwrap();
    let due = guard.at.map_or(true, |t| t.elapsed().as_secs_f64() > every);
    if !guard.busy && due {
        guard.busy = true; // stays true while the system blocks: no thread piles up
        let shared = known.clone();
        std::thread::spawn(move || {
            let value = call();
            let mut k = shared.lock().unwrap();
            k.value = Box::new(value);
            k.at = Some(Instant::now());
            k.busy = false;
        });
    }
    guard.value.downcast_ref::<T>().cloned().unwrap_or(default)
}

/// `Path::is_dir` that gives up (false) after `seconds`: for the start of the app
fn is_dir_within(path: &Path, seconds: f64) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    let owned = path.to_path_buf();
    std::thread::spawn(move || {
        let _ = tx.send(owned.is_dir());
    });
    rx.recv_timeout(std::time::Duration::from_secs_f64(seconds)).unwrap_or(false)
}

/// `Path::is_dir` for what is drawn at every frame: never waits for a slow drive
fn is_dir_fast(path: &Path) -> bool {
    let owned = path.to_path_buf();
    probe(format!("dir:{}", path.display()), true, 5.0, move || owned.is_dir())
}

/// `Path::exists` for what is drawn at every frame: never waits for a slow drive
fn exists_fast(path: &Path) -> bool {
    let owned = path.to_path_buf();
    probe(format!("exists:{}", path.display()), true, 5.0, move || owned.exists())
}

/// The heights of the top and bottom bands, in the sidebar and in the body
/// The color of the error texts (finder.py: (220, 90, 90))
pub const ERROR_COLOR: egui::Color32 = egui::Color32::from_rgb(220, 90, 90);

pub const TOP_H: f32 = 40.0;
/// the key of the rectangle of the header of a tag, which the dock leaves clear of the sheet of its pane
pub const TAG_BAND: &str = "finder-tag-band";

/// The fill of a region of the window (`sidebar`, `topbar`, `bottombar`, `central`, `dock`), in the order of finder.py:
/// the `layout.<region>.sheet` token of the style sheet, then the glass of the layer (its levels come from the sheet)
pub fn region_fill(layer: style::Layer, region: &str, visuals: &egui::Visuals) -> Color32 {
    crate::sheets::layout_sheet(region, visuals.dark_mode).unwrap_or_else(|| style::layer_fill(layer, visuals))
}

/// the bottom bands are as high as the top ones
const BOTTOM_H: f32 = TOP_H;
/// What the toolbar keeps for the navigation, the name, the view and the panes
const TOOLBAR_FIXED: f32 = 560.0;
/// The search field: its widest, and the least worth showing
const SEARCH_WIDTH: f32 = 240.0;
const SEARCH_MIN: f32 = 90.0;

pub const MAC_TITLEBAR: bool = cfg!(target_os = "macos");

/// The `file://` uri of a path, as the image loaders of egui want it (`file:///C:/dir/a.png` on Windows,
/// where `file://C:\dir` would be read as a network path)
pub fn file_uri(path: &Path) -> String {
    let p = path.to_string_lossy();
    if cfg!(windows) { format!("file:///{}", p.replace('\\', "/")) } else { format!("file://{p}") }
}

/// "Work/ Invoice" -> ["Work", "Invoice"]
fn tagsui_split(text: &str) -> Vec<String> {
    crate::tagstore::TagStore::split_path(text)
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn open_with_system(path: &Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(crate::actions::windows_path(path)).spawn();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

/// Inter for the texts, with a semibold family for the titles (the style of finder-style needs it)
fn fonts(nerd: Option<&Path>, ui_font: Option<&Path>, terminal_font: Option<&Path>) -> egui::FontDefinitions {
    use egui::{FontData, FontFamily};
    let mut fonts = egui::FontDefinitions::default();
    let proportional = fonts.families[&FontFamily::Proportional].clone();
    for (name, data) in [
        ("Inter-Regular", &include_bytes!("../../assets/fonts/Inter-Regular.ttf")[..]),
        ("Inter-SemiBold", &include_bytes!("../../assets/fonts/Inter-SemiBold.ttf")[..]),
    ] {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(data)));
    }
    fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "Inter-Regular".to_owned());
    let bold = std::iter::once("Inter-SemiBold".to_owned()).chain(proportional).collect();
    fonts.families.insert(style::bold_family(), bold);
    // the font chosen for the interface comes first (the titles keep Inter semibold: a file has no bold)
    if let Some(data) = ui_font.and_then(|p| std::fs::read(p).ok()) {
        fonts.font_data.insert("chosen".to_owned(), Arc::new(FontData::from_owned(data)));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "chosen".to_owned());
        fonts.families.get_mut(&style::bold_family()).unwrap().insert(1, "chosen".to_owned());
    }
    // the font of the terminal (the one chosen, else the Nerd Font of the prompt), with the monospace
    // fonts behind it for the characters it does not have
    let mut family: Vec<String> = Vec::new();
    if let Some(data) = terminal_font.or(nerd).and_then(|p| std::fs::read(p).ok()) {
        fonts.font_data.insert("nerd".to_owned(), Arc::new(FontData::from_owned(data)));
        family.push("nerd".to_owned());
    }
    family.extend(fonts.families[&FontFamily::Monospace].clone());
    fonts.families.insert(FontFamily::Name("nerd".into()), family);
    fonts
}

/// `FINDER_SHOT=/path/file.png finder`: saves the window to a PNG after a second and quits, to look at the
/// result without the screen (the checks of the look)
fn screenshot_for_checks(ctx: &egui::Context) {
    let Some(path) = std::env::var_os("FINDER_SHOT").map(std::path::PathBuf::from) else { return };
    thread_local! { static FRAMES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    let n = FRAMES.with(|f| {
        f.set(f.get() + 1);
        f.get()
    });
    ctx.request_repaint();
    if n == 90 {
        let ctx2 = ctx.clone();
        ctx.request_screenshot(move |image| {
            let [w, h] = image.resolution();
            let bytes: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
            if let Some(buffer) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                let _ = buffer.save(&path);
            }
            ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
            ctx2.request_repaint();
        });
    }
}

