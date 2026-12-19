//! The window: sidebar, toolbar, the folder in the middle, a preview on the right and a status bar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, Key, Modifiers, RichText};
use finder_style::style;
use finder_files::transfer::Transfer;
use finder_files::watcher::{default_core, expand, lock, Core, Entry};
use serde::{Deserialize, Serialize};

use crate::actions;
pub(crate) use palette::{PaletteOptions, PaletteState};
use crate::dock::{self, Pane};
use crate::glyphs;
use finder_files::path::{breadcrumb, combo, BreadcrumbOptions, ComboOptions};
use crate::model::{self, History, SortKey, ViewState};
use finder_store::tagstore::{How, TagStore};
use crate::tagsui;
use crate::terminals::{self, Terminals};
use crate::terminal_profiles::{self, Profile, SavedTab};
use finder_notes::note_view::OpenRequest;
use crate::viewer::{self, Viewer};
use crate::views::{self, Views};

mod tabs;
mod navigation;
mod indexing;
mod activity;
mod file_ops;
mod appearance;
mod zones;
pub mod settings;
mod bars;
mod tags_ui;
mod preview;
mod dialogs;
mod palette;
mod docks;
mod terminal_ui;
mod journal;
pub(crate) use journal::NoteFiles;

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
            if let Some(path) = finder_shell::shell::field_of_key(key) {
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

/// A picture the background of the app can be (the extensions of `appearance::IMAGE_EXTENSIONS`)
pub(crate) fn is_image(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| appearance::IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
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
    /// the icon view and the `.vues` show the thumbnail of a picture, an SVG or a PDF instead of its icon
    pub icon_thumbnails: bool,
    /// the kinds kept by the icon view (`Kind::key`, joined by commas, empty: all) and its grouping (`GroupBy::key`)
    pub icon_filter: String,
    pub icon_group: String,
    /// how the boxes of the window are put together (`Disposition::name`)
    pub disposition: String,
    /// the space between two blocks (None: the gap of the style) and the one rounding of the blocks and of the tabs
    pub block_gap: Option<f32>,
    pub block_round: Option<f32>,
    /// the rounding of the docks and of their tabs
    pub dock_round: Option<f32>,
    /// the widths of the columns of the list and of the tree, by view and column key
    column_widths: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f32>>,
    /// the meta properties shown as columns (ids of `meta_defs`)
    meta_columns: Vec<i64>,
    /// the columns hidden with the settings of the header, by view and column key
    hidden_columns: std::collections::BTreeMap<String, Vec<String>>,
    /// the filters of the list and of the tree (the bar and the funnels of the header), by view
    view_filters: std::collections::BTreeMap<String, crate::views::SavedFilters>,
    /// the bar of the list and of the tree (filters, sort, colors) is shown even when nothing applies
    view_bar: bool,
    /// the properties already seen: a new one is hidden in the views until the settings show it
    meta_seen: Vec<i64>,
    /// the look of the light theme and of the dark theme, kept apart
    looks: [Look; 2],
    /// an accent chosen with the color picker
    accent_custom: Option<[u8; 3]>,
    show_hidden: bool,
    /// the rows of the views in the comfortable density (32 points), else compact (24)
    comfort_rows: bool,
    /// Windows: the folders in the blue of the Finder, not the yellow of the Explorer
    blue_folders: bool,
    /// reload the style sheet when its file changes
    watch_sheet: bool,
    dock: Option<String>,
    /// the sections of the panel on the right and its width
    side: Option<String>,
    open_folders: Vec<PathBuf>,
    /// the sections of the sidebar that are folded (Favoris, Emplacements, Étiquettes)
    closed_sections: Vec<String>,
    /// what the indexation of a folder leaves out
    index_ignore: finder_store::indexignore::IgnoreRules,
    /// the paths pinned in the Activités pane (watched even when no view shows them)
    pinned_folders: Vec<PathBuf>,
    /// the pins of `pinned_folders` that watch their sub-folders too
    pinned_recursive: Vec<PathBuf>,
    /// the style sheet (a name of `assets/style_sheets`, "" for none; nothing saved: `finder`)
    sheet_name: Option<String>,
    /// the headings of the notes are numbered, their sections can be folded, and the sections folded by note (the rank of
    /// their heading)
    heading_numbers: bool,
    fold_sections: bool,
    floating_toc: bool,
    /// the size of the text of the notes: 0 small, 1 normal, 2 large (`finder_text::markdown::TextScale`)
    text_scale: u8,
    /// the notes are drawn in a column of 640 points, and what is wider (tables, code) scrolls instead of shrinking
    narrow_column: bool,
    scroll_overflow: bool,
    /// the block of the properties above a note (else the properties pane is their one list)
    properties_block: bool,
    /// the properties the pane lists: all, those of the file, those that have a value
    properties_shown: crate::metaui::Shown,
    /// the terminals the user can open (None: the first ones, the shell and Python), and the terminal tabs open
    terminal_profiles: Option<Vec<Profile>>,
    terminal_tabs: Vec<SavedTab>,
    note_folds: std::collections::BTreeMap<String, Vec<usize>>,
    /// the folders and the formats of the daily note and of the templates
    note_files: NoteFiles,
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
            icon_thumbnails: false,
            icon_filter: String::new(),
            icon_group: String::new(),
            disposition: String::new(),
            block_gap: None,
            block_round: None,
            dock_round: None,
            column_widths: Default::default(),
            meta_columns: Vec::new(),
            hidden_columns: Default::default(),
            view_filters: Default::default(),
            view_bar: false,
            meta_seen: Vec::new(),
            looks: Default::default(),
            accent_custom: None,
            show_hidden: false,
            comfort_rows: false,
            blue_folders: !cfg!(target_os = "macos"),
            watch_sheet: false,
            dock: None,
            side: None,
            open_folders: Vec::new(),
            closed_sections: Vec::new(),
            index_ignore: Default::default(),
            pinned_folders: Vec::new(),
            pinned_recursive: Vec::new(),
            sheet_name: None,
            heading_numbers: false,
            fold_sections: false,
            floating_toc: false,
            text_scale: 1,
            narrow_column: false,
            scroll_overflow: false,
            properties_block: false,
            properties_shown: Default::default(),
            terminal_profiles: None,
            terminal_tabs: Vec::new(),
            note_folds: Default::default(),
            note_files: NoteFiles::default(),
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
    pub icon_thumbnails: bool,
    /// the icon view shows one kind of item only (None: all), and groups its items
    pub icon_filter: Vec<finder_files::kinds::Kind>,
    pub icon_group: finder_files::kinds::GroupBy,
    pub column_widths: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f32>>,
    pub meta_columns: Vec<i64>,
    pub meta_seen: Vec<i64>,
    pub looks: [Look; 2],
    /// the look of the panel of the appearance: the groups folded, the filter
    appearance_set: finder_notes::property_set::PropertySetState,
    /// the settings window (state kept by the first window)
    settings: settings::Settings,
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
    /// the native backdrop given to a second window ("none" without one)
    #[cfg(target_os = "macos")]
    native_material: Option<String>,
    /// the frames a second window has looked for its window of the system (it gives up after `NATIVE_TRIES`)
    #[cfg(target_os = "macos")]
    native_tries: u32,
    corners_applied: bool,
    /// the keyboard goes back to the view (after a navigation, a search field that is still focused lets it go)
    focus_view: bool,
    custom_titlebar: bool,
    terminals: Terminals,
    /// the terminals the user can open (*Réglages › Terminal*), in the order of the menus
    pub terminal_profiles: Vec<Profile>,
    /// the terminal that was in front last (the actions of the terminal act on it when none is)
    last_terminal: Option<u64>,
    /// what is in front: the toolbar and the bottom bar show it (computed at the start of each frame)
    pub active_view: ActiveView,
    /// tabs asked for while the dock could not be changed (a menu, an action): put in it at the next frame
    pub dock_requests: Vec<DockRequest>,
    /// the last tab of folder was closed: its state is in the fields of the app, and no tab shows it. What it showed
    /// then (the folder, the file of the viewer): a navigation away from it (the sidebar) opens a tab on it again
    orphan_tab: Option<(PathBuf, Option<PathBuf>)>,
    pub show_hidden: bool,
    /// the rows of the views in the comfortable density (`Saved::comfort_rows`)
    pub comfort_rows: bool,
    /// the bar of the list and of the tree is shown even when nothing of it applies (`Saved::view_bar`)
    pub view_bar: bool,
    blue_folders: bool,
    /// the daily note and the templates (*Réglages › Notes*)
    pub(crate) note_files: NoteFiles,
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
    /// the paths gone with their tags or values that the check of the base asks to forget (until the answer)
    pub(crate) confirm_forget: Option<Vec<String>>,
    /// the name of the tag being edited in the title of its view (the tag, the text)
    tag_title: Option<(i64, String)>,
    /// the popup of the action palette (None: closed)
    palette: Option<PaletteState>,
    /// the palette of the Actions section of the panel on the right (its own state)
    pub(crate) palette_pane: PaletteState,
    /// the Base SQL pane
    pub sql: crate::sqlpane::SqlState,
    /// the page of the help shown in its pane
    pub help: crate::help::HelpState,
    pub notice: Option<String>,
    /// the note a link points at, asked to create: nothing is created before the person confirms
    pub note_create: Option<NoteCreate>,
    /// the walk of "Indexer le dossier" running in a thread: the folder, the count so far, the result when done
    indexing: Option<(PathBuf, Arc<finder_store::tagstore::IndexProgress>, Arc<Mutex<Option<Option<usize>>>>)>,
    dock: Option<egui_tiles::Tree<Pane>>,
    /// the panel on the right: the panes that are not folders nor terminals, in sections that fold
    pub side: crate::sidepanel::SidePanel,
    /// the journal of the Activités pane: what the system told about the disk and the messages of the app
    pub activity: crate::activity::Journal,
    /// the paths pinned in the Activités pane (the first window only), kept between two runs
    pub pins: finder_files::pins::Pins,
    select_after: Vec<PathBuf>,
    pub tags: Option<TagStore>,
    /// the note shown whose front matter was last read into the base, with its size and date (read again when they move)
    fm_synced: Option<(PathBuf, Option<(u64, Option<std::time::SystemTime>)>)>,
    /// when the base was last asked whether another program wrote it, and its `PRAGMA data_version` then
    /// (`follow_external_writes`: `finder-ctl`, its MCP server)
    db_watch: (f64, i64),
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
    /// what the indexation read of the PDF files shown (`pdf_info`), read again every few seconds
    pub pdf_cache: std::cell::RefCell<crate::metaui::PdfCache>,
    /// what the cells of the property columns changed, applied once the view is drawn
    pub meta_edits: std::cell::RefCell<Vec<crate::metaui::MetaEdit>>,
    /// a pane to show, asked while the dock was being drawn (a click on the icon of a column)
    pub pending_pane: Option<Pane>,
    /// what the indexation leaves out, and the window that edits it (the text of the entry being typed)
    pub index_ignore: finder_store::indexignore::IgnoreRules,
    pub index_ignore_edit: Option<String>,
    /// the tags of the rows shown, by path, until the store changes
    tag_cache: std::cell::RefCell<(u64, std::collections::HashMap<PathBuf, std::rc::Rc<Vec<(Color32, String, How, usize)>>>)>,
    /// the tag paths of the rows shown, and the tags of the store with their colors, until the store changes
    tag_paths_cache: std::cell::RefCell<(u64, std::collections::HashMap<PathBuf, std::rc::Rc<tagsui::RowTags>>)>,
    library_cache: std::cell::RefCell<(u64, std::rc::Rc<tagsui::Library>)>,
    /// what the widget of the tags changed in the cells of the rows, applied once the view is drawn
    pub tag_edits: std::cell::RefCell<Vec<tagsui::TagEdit>>,
    opened_cache: std::cell::RefCell<(u64, std::collections::HashMap<String, f64>)>,
    opened_loaded: std::cell::Cell<bool>,
    /// every tag, read once per version of the store (not once per row)
    all_tags: std::cell::RefCell<(u64, Vec<finder_store::tagstore::Tag>)>,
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
    /// the one tile of the dock that has the focus (the last clicked, its tab or its pane): only it is drawn with the
    /// active outline. `None` before a click: the central pane of the active tab
    pub(crate) focus_tile: Option<egui_tiles::TileId>,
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

/// What the path bar shows: the file open in the viewer if it still exists, else the
/// selected item (one only), else the folder
fn path_bar_path(viewer: Option<&Path>, selected: &[PathBuf], folder: &Path, exists: impl Fn(&Path) -> bool) -> PathBuf {
    match (viewer, selected) {
        (Some(file), _) if exists(file) => file.to_path_buf(),
        (_, [one]) => one.clone(),
        _ => folder.to_path_buf(),
    }
}

/// The content of a new `.vues`
const NEW_VUES: &str = "# Vues : un modèle à corriger (un tableau, un calendrier, un kanban et un gantt sur les fichiers de ce dossier)\n# Le format est décrit dans docs/vues-format.md\nversion: 1\ntarget:\n  roots: [\".\"]       # le dossier de ce fichier ; \"~/Documents\" ou un chemin absolu marchent aussi\n  kind: files        # files, folders ou all\n  recursive: false   # true : avec les sous-dossiers\n  # filters: 'file.ext == \"pdf\"'\nviews:\n  - type: table\n    name: Tableau\n    order: [file.name, file.ext, file.size, file.mtime]\n    sort:\n      - property: file.mtime\n        direction: desc\n    # groupBy:\n    #   property: file.ext\n  - type: calendar\n    name: Calendrier\n    date: file.mtime\n  - type: kanban\n    name: Kanban\n    # column: meta.Statut   # une propriété à choix, créée dans le panneau Propriétés\n  - type: gantt\n    name: Gantt\n    date: file.mtime     # le début ; end: une autre date pour la fin\n    scale: week          # day, week ou month\n";

#[cfg(test)]
mod path_bar_tests {
    use super::*;

    #[test]
    fn the_new_vues_template_reads_and_has_its_four_views() {
        assert!(finder_notes::vues::validate(NEW_VUES).is_empty());
        let v = finder_notes::vues::Vues::parse(NEW_VUES).unwrap();
        assert_eq!(v.views.len(), 4);
        assert!(matches!(v.views[3].layout, finder_notes::vues::Layout::Gantt(_)));
        assert!(NEW_VUES.ends_with("month\n") && !NEW_VUES.contains('\r'));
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

/// What is in front of the window, that the toolbar and the bottom bar show: the folder of the active tab, the file
/// open in it, a terminal (the number of its tab), the help, or nothing (every tab closed)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveView {
    Folder,
    File,
    Terminal(u64),
    Help,
    Empty,
}

/// A tab asked for, put in the dock at the next frame: a folder (or a file) in a new tab, at a spot (None: next to the
/// active tab), or a terminal already opened, by the number of its tab
pub enum DockRequest {
    Folder(PathBuf, Option<dock::Spot>),
    Terminal(u64, dock::Spot),
}

impl FinderApp {
    pub fn new(cc: &eframe::CreationContext<'_>, start: Option<PathBuf>, custom_titlebar: bool) -> Self {
        // the system fonts of the diagrams are loaded on a thread now, not on the first note that has one
        finder_text::markdown::preload_fonts();
        egui_extras::install_image_loaders(&cc.egui_ctx);
        #[cfg(feature = "heic")]
        crate::heic::install(&cc.egui_ctx);
        #[cfg(feature = "pdf")]
        finder_widgets::thumbnails::set_pdf_renderer(|path, width| {
            let mut doc = finder_pdf::pdf_view::PdfDocument::open(path.to_string_lossy().into_owned(), None, true);
            doc.render_png(1, Some(width), 1.0, false)?.ok()
        });
        let mut saved: Saved = cc
            .storage
            .and_then(|s| s.get_string(STATE_KEY))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        crate::notes::set_heading_numbers(saved.heading_numbers);
        finder_text::markdown::set_text_scale(finder_text::markdown::TextScale::from_u8(saved.text_scale));
        crate::notes::set_fold_sections(saved.fold_sections);
        crate::notes::set_floating_toc(saved.floating_toc);
        crate::notes::set_narrow_column(saved.narrow_column);
        crate::notes::set_properties_block(saved.properties_block);
        crate::notes::set_scroll_overflow(saved.scroll_overflow);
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
            comfort_rows: self.comfort_rows,
            blue_folders: self.blue_folders,
            note_files: self.note_files.clone(),
            sheet_name: Some(self.sheet.clone()),
            show_dock: false,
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
            icon_thumbnails: self.icon_thumbnails,
            icon_filter: self.icon_filter.iter().map(|k| k.key()).collect::<Vec<_>>().join(","),
            icon_group: self.icon_group.key().to_owned(),
            disposition: finder_shell::layout::disposition().name().to_owned(),
            block_gap: finder_shell::layout::block_gap(),
            block_round: finder_shell::layout::block_round(),
            dock_round: finder_shell::layout::dock_round(),
            column_widths: self.column_widths.clone(),
            meta_columns: self.meta_columns.clone(),
            meta_seen: self.meta_seen.clone(),
            hidden_columns: self.views.hidden_columns(),
            view_filters: self.views.filters(),
            view_bar: self.view_bar,
            terminal_profiles: Some(self.terminal_profiles.clone()),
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
        // a file given (`finder note.md`): its folder opens, then the file itself, as a click on it (`follow`)
        let start = start.map(|p| expand(&p));
        let start_file = start.as_ref().filter(|p| p.is_file()).map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()));
        let folder = start
            .map(|p| match &start_file {
                Some(f) => f.parent().map_or(p, Path::to_path_buf),
                None => p,
            })
            .filter(|p| is_dir_within(p, 1.5))
            .or(saved.folder.filter(|p| is_dir_within(p, 1.5)))
            .unwrap_or(home);
        // the terminals of the layout saved are opened again (the shell and Python of the layouts saved before the
        // profiles become tabs of the first two profiles)
        let mut terminals = Terminals::new(font_path.as_deref());
        let terminal_profiles = saved.terminal_profiles.clone().unwrap_or_else(terminal_profiles::defaults);
        let dock_tree = {
            let tabs = &saved.terminal_tabs;
            let mut reopen = |pane: Pane| -> Option<Pane> {
                let (profile, start, id) = match pane {
                    Pane::Shell => (terminal_profiles::SHELL_ID, folder.clone(), None),
                    Pane::Python => (terminal_profiles::PYTHON_ID, folder.clone(), None),
                    Pane::Terminal(n) => {
                        let tab = tabs.iter().find(|t| t.id == n)?;
                        (tab.profile, Some(tab.folder.clone()).filter(|f| f.is_dir()).unwrap_or_else(|| folder.clone()), Some(n))
                    }
                    other => return Some(other),
                };
                let profile = terminal_profiles.iter().find(|p| p.id == profile)?;
                terminals.spawn(profile, &start, id).map(Pane::Terminal)
            };
            dock::restore(saved.dock.as_deref(), &mut reopen)
        };
        // the disposition is a setting of the whole process: a window opened from another has the same one
        // FINDER_DISPOSITION=unified|split|disjoint forces it (for the checks of the look)
        let disposition = std::env::var("FINDER_DISPOSITION").unwrap_or_else(|_| saved.disposition.clone());
        finder_shell::layout::set_disposition(finder_shell::layout::Disposition::parse(&disposition));
        // the setters keep the values in their range
        finder_shell::layout::set_block_round(saved.block_round);
        finder_shell::layout::set_dock_round(saved.dock_round);
        finder_shell::layout::set_block_gap(saved.block_gap);
        let first_panel = saved.side.is_none();
        finder_widgets::icons::set_blue(saved.blue_folders);
        // the icon of the .vues files, instead of the generic one
        finder_widgets::icons::set_extension_icon("vues", Some(include_bytes!("../../../assets/app_icon/vues.svg").to_vec()));
        let sheet = saved.sheet_name.clone().unwrap_or_else(|| "finder".to_owned());
        crate::sheets::set_current(&sheet);
        let core = default_core();
        finder_style::grid_style::set_comfort(saved.comfort_rows);
        let mut views = Views::new(&core, &folder, saved.show_hidden);
        views.set_column_widths(&saved.column_widths);
        views.set_hidden_columns(&saved.hidden_columns);
        views.set_filters(&saved.view_filters);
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
            icon_thumbnails: saved.icon_thumbnails,
            icon_filter: saved.icon_filter.split(',').filter_map(finder_files::kinds::Kind::from_key).collect(),
            icon_group: finder_files::kinds::GroupBy::from_key(&saved.icon_group),
            column_widths: saved.column_widths.clone(),
            meta_columns: saved.meta_columns.clone(),
            meta_seen: saved.meta_seen.clone(),
            looks: saved.looks,
            watch_sheet: saved.watch_sheet,
            sheet_modified: None,
            sheet_checked: 0.0,
            appearance_set: Default::default(),
            settings: Default::default(),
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
            #[cfg(target_os = "macos")]
            native_material: None,
            #[cfg(target_os = "macos")]
            native_tries: 0,
            corners_applied: false,
            focus_view: false,
            custom_titlebar,
            terminals,
            terminal_profiles,
            last_terminal: None,
            active_view: ActiveView::Folder,
            dock_requests: Vec::new(),
            orphan_tab: None,
            show_hidden: saved.show_hidden,
            comfort_rows: saved.comfort_rows,
            view_bar: saved.view_bar,
            blue_folders: saved.blue_folders,
            note_files: saved.note_files.clone(),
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
            confirm_forget: None,
            tag_title: None,
            palette: None,
            palette_pane: PaletteState::default(),
            sql: Default::default(),
            help: Default::default(),
            notice: None,
            note_create: None,
            indexing: None,
            dock: Some(dock_tree),
            side: crate::sidepanel::SidePanel::restore(saved.side.as_deref()),
            activity: Default::default(),
            pins: finder_files::pins::Pins::restore(&saved.pinned_folders, &saved.pinned_recursive),
            select_after: Vec::new(),
            tags: TagStore::open(None).ok(),
            fm_synced: None,
            db_watch: (0.0, 0),
            search_state: Default::default(),
            index_search: Default::default(),
            recent_limit: crate::tagsui::RECENT_PAGE,
            tag_filter: None,
            tags_query: String::new(),
            tag_state: Default::default(),
            meta: crate::metaui::MetaUi::showing(saved.properties_shown),
            meta_cache: Default::default(),
            pdf_cache: Default::default(),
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
            focus_tile: None,
            active_tab: 0,
            tab_focus: Default::default(),
            tabs_drawn: Default::default(),
            #[cfg(feature = "pdf")]
            preview_pdf: None,
        };
        if first_panel {
            // the first time the panel is there, only the preview is open: the other sections are one click away
            for pane in dock::SIDE.into_iter().filter(|p| *p != Pane::Preview) {
                app.keep_section(&crate::sidepanel::SidePanel::key(pane), false);
            }
        }
        // the rules of the indexation are kept in the base (finder-ctl reads them there); a base without them takes
        // the ones the window kept before
        if let Some(store) = app.tags.as_mut() {
            if store.index_ignore_stored().is_none() {
                store.set_index_ignore(&app.index_ignore);
            }
            app.index_ignore = store.index_ignore();
        }
        app.apply_theme(ctx);
        if let Some(file) = start_file {
            app.follow(&file);
        }
        app
    }

}

impl eframe::App for FinderApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let saved = Saved {
            folder: Some(self.folder().to_path_buf()),
            view: self.view,
            theme: self.theme,
            accent: self.accent,
            sort_key: self.sort_key.clone(),
            ascending: self.ascending,
            show_sidebar: self.show_sidebar,
            show_dock: self.show_dock,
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
            icon_thumbnails: self.icon_thumbnails,
            icon_filter: self.icon_filter.iter().map(|k| k.key()).collect::<Vec<_>>().join(","),
            icon_group: self.icon_group.key().to_owned(),
            disposition: finder_shell::layout::disposition().name().to_owned(),
            block_gap: finder_shell::layout::block_gap(),
            block_round: finder_shell::layout::block_round(),
            dock_round: finder_shell::layout::dock_round(),
            column_widths: self.column_widths.clone(),
            meta_columns: self.meta_columns.clone(),
            meta_seen: self.meta_seen.clone(),
            hidden_columns: self.views.hidden_columns(),
            view_filters: self.views.filters(),
            view_bar: self.view_bar,
            looks: self.looks.clone(),
            accent_custom: self.accent_custom,
            show_hidden: self.show_hidden,
            comfort_rows: self.comfort_rows,
            blue_folders: self.blue_folders,
            note_files: self.note_files.clone(),
            watch_sheet: self.watch_sheet,
            dock: self.dock.as_ref().and_then(|d| serde_json::to_string(d).ok()),
            side: serde_json::to_string(&self.side).ok(),
            open_folders: self.open_folders.iter().cloned().collect(),
            closed_sections: self.closed_sections.iter().cloned().collect(),
            index_ignore: self.index_ignore.clone(),
            pinned_folders: self.pins.paths(),
            pinned_recursive: self.pins.recursive_paths(),
            sheet_name: Some(self.sheet.clone()),
            heading_numbers: crate::notes::heading_numbers(),
            text_scale: finder_text::markdown::text_scale() as u8,
            fold_sections: crate::notes::fold_sections(),
            floating_toc: crate::notes::floating_toc(),
            narrow_column: crate::notes::narrow_column(),
            properties_block: crate::notes::properties_block(),
            properties_shown: self.meta.shown,
            scroll_overflow: crate::notes::scroll_overflow(),
            terminal_profiles: Some(self.terminal_profiles.clone()),
            terminal_tabs: self.terminals.saved(),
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
        // before winit closes the connection the listening of the drops shares (Wayland)
        finder_shell::native_dnd::stop();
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
        crate::notes::set_panes_hidden(!self.show_dock);
        self.follow_external_writes(ui.ctx());
        finder_widgets::thumbnails::set_enabled(self.icon_thumbnails);
        if std::env::var_os("FINDER_TAB2").is_some() && ui.ctx().cumulative_frame_nr() == 20 {
            self.open_in_new_tab(self.folder().to_path_buf()); // for the checks with two tabs of folder
        }
        // for the checks of the look: a second window opens by itself (FINDER_WINDOW2)
        if !self.secondary && std::env::var_os("FINDER_WINDOW2").is_some() {
            match ui.ctx().cumulative_frame_nr() {
                20 => self.new_window = Some(self.new_target()),
                n if n < 60 => ui.ctx().request_repaint(),
                _ => {}
            }
        }
        // for the checks of the look: an action run at the start (FINDER_ACTION=the label of an action, its start
        // enough, case ignored; `palette` opens the palette), so that the captures show a dialog, the settings, a pane
        if let Ok(wanted) = std::env::var("FINDER_ACTION") {
            if ui.ctx().cumulative_frame_nr() == 25 {
                let wanted = wanted.trim().to_lowercase();
                if wanted == "palette" {
                    self.open_palette();
                } else if let Some(action) = crate::actions::ACTIONS.iter().find(|a| a.label.to_lowercase() == wanted).or_else(|| crate::actions::ACTIONS.iter().find(|a| a.label.to_lowercase().starts_with(&wanted))) {
                    let ctx = ui.ctx().clone();
                    if (action.enabled)(self) {
                        (action.run)(self, &ctx);
                    }
                    finder_style::dlog!("captures", "FINDER_ACTION : {}", action.label);
                }
            }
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
        self.settings_window(ui.ctx());
        self.open_file_links(ui.ctx());
        finder_style::style::focus_ring(ui.ctx());
    }
}

/// the buttons of the system were read, and moved by the shell
#[cfg(target_os = "macos")]
static BUTTONS_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(target_os = "macos")]
static BUTTONS_MOVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl FinderApp {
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
                .with_title(NEW_WINDOW_TITLE)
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
                    // without the native backdrop (Windows and Linux: no handle of the window; macOS: before it is
                    // found) an opaque base of the glass, else the transparent window would show the desktop sharp.
                    // A color or a picture is painted by `draw`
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
                        ui.painter().rect_filled(rect, 0.0, egui::Color32::from_rgb(base.r(), base.g(), base.b()));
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
            self.adopt_orphan_tab(&mut tree);
            self.apply_dock_requests(&mut tree);
            if let Some(pane) = self.pending_pane.take() {
                if pane.is_side() {
                    // its section is added if it was taken away, and opened
                    self.side.add(pane);
                    self.keep_section(&crate::sidepanel::SidePanel::key(pane), true);
                } else {
                    dock::reveal(&mut tree, pane);
                }
                self.show_dock = true;
            }
            // the panel on the right takes its share of the body when it is shown, the dock keeps the rest
            let area = ui.max_rect();
            let (dock_rect, panel_rect) = match self.show_dock {
                true => crate::sidepanel::split(ui, area, &mut self.side),
                false => (area, None),
            };
            ui.scope_builder(egui::UiBuilder::new().max_rect(dock_rect), |ui| dock::show(self, &mut tree, ui));
            if let Some(rect) = panel_rect {
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| crate::sidepanel::show(self, ui));
            }
            // what the + of a bar asked while the dock was drawn
            if !self.dock_requests.is_empty() {
                self.apply_dock_requests(&mut tree);
                ui.ctx().request_repaint();
            }
            self.drop_lost_terminals(&tree);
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
        self.poll_activity(&ctx);
        let t_refresh = t0.elapsed();
        // only when it changes: a viewport command asks for another frame, so sending it every frame never lets the app sleep
        let title = self.folder().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Finder".into());
        // a second window keeps the title it was created with until it found its window of the system (macOS)
        #[cfg(target_os = "macos")]
        let claiming = self.secondary && self.native.is_none() && self.native_tries < NATIVE_TRIES;
        #[cfg(not(target_os = "macos"))]
        let claiming = false;
        if self.title != title && !claiming {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        if self.custom_titlebar {
            finder_shell::titlebar::edge_resize(&ctx);
        }
        // the window: a sidebar as tall as the window with its bars, the body column with its bars and the dock, laid
        // out by the shell of the core (`shell.*` and `layout.*` tokens)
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
        finder_shell::shell::paint_tint(&ctx, ui.max_rect(), &light, &dark_shell);
        let controls = if MAC_TITLEBAR {
            // the buttons follow the space around the blocks (computed), plus the adjustment of the settings
            let shift = finder_shell::layout::controls_shift();
            if shell.controls_moved || shift > 0.0 {
                let offset = shell.controls_offset + egui::vec2(shift, shift);
                finder_shell::shell::set_buttons_wanted(finder_shell::shell::system_buttons().moved(offset, shell.controls_gap_given));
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
        self.active_view = self.compute_active_view(shown.is_some());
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
        // the terminals that follow the Finder go to the folder of the active tab
        if self.orphan_tab.is_none() {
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
/// (`default` until the first one arrives).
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


pub const TOP_H: f32 = 40.0;
/// the key of the rectangle of the header of a tag, which the dock leaves clear of the sheet of its pane
pub const TAG_BAND: &str = "finder-tag-band";

/// The fill of a region of the window (`sidebar`, `topbar`, `bottombar`, `central`, `dock`), in this order:
/// the `layout.<region>.sheet` token of the style sheet, then the glass of the layer (its levels come from the sheet)
pub fn region_fill(layer: style::Layer, region: &str, visuals: &egui::Visuals) -> Color32 {
    let fill = crate::sheets::layout_sheet(region, visuals.dark_mode).unwrap_or_else(|| style::layer_fill(layer, visuals));
    style::text_floor(fill, visuals.dark_mode)
}

/// the bottom bands are as high as the top ones
const BOTTOM_H: f32 = TOP_H;
/// What the toolbar keeps for the navigation, the name, the view and the panes
const TOOLBAR_FIXED: f32 = 600.0;
/// The search field: its widest, and the least worth showing
const SEARCH_WIDTH: f32 = 240.0;
const SEARCH_MIN: f32 = 90.0;

pub const MAC_TITLEBAR: bool = cfg!(target_os = "macos");

/// The title a second window is created with, kept until it found its window of the system (`claim_new_window`)
pub(crate) const NEW_WINDOW_TITLE: &str = "Finder";
/// How many frames a second window looks for its window of the system before it gives up
#[cfg(target_os = "macos")]
pub(crate) const NATIVE_TRIES: u32 = 120;

/// The `file://` uri of a path, as the image loaders of egui want it (`file:///C:/dir/a.png` on Windows,
/// where `file://C:\dir` would be read as a network path)
pub fn file_uri(path: &Path) -> String {
    let p = path.to_string_lossy();
    if cfg!(windows) { format!("file:///{}", p.replace('\\', "/")) } else { format!("file://{p}") }
}

/// "Work/ Invoice" -> ["Work", "Invoice"]
fn tagsui_split(text: &str) -> Vec<String> {
    finder_store::tagstore::TagStore::split_path(text)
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
        ("Inter-Regular", &include_bytes!("../../../assets/fonts/Inter-Regular.ttf")[..]),
        ("Inter-SemiBold", &include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf")[..]),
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
    // the true bold and italic of the notes: egui-md's families (Inter), declared here so that a later
    // `set_fonts` (a font chosen in Appearance) keeps them; each is followed by the proportional fonts above
    egui_md::fonts::apply(&mut fonts, &egui_md::fonts::Faces::inter());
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

