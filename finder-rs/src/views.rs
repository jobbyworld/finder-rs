//! The views of a folder: the list, the icons and the tree are the file views of the finder crates
//! (`FolderView`, `TreeState`), the same code as `FileListView`, `FileIconView` and `FileTreeView`
//! of the crates. The application keeps the folder, the history, the selection and the sort,
//! gives them to the view before it is drawn and reads what the user did after.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui;
use finder_widgets::columns::{DataType, HeaderOptions, Value};
use finder_files::files::{
    draw_folder, draw_tree, Column, Extra, FolderView, Hooks, Shape, Shared, SortBy, TreeParams, TreeState, Vec2Size,
};
use finder_files::watcher::{expand, lock, Core, Entry};

use crate::actions::ACTIONS;
use crate::app::{FinderApp, ViewMode};
use crate::model::SortKey;
use crate::tagsui;

const DATE_FORMAT: &str = finder_files::files::HUMAN_DATES;
/// The size of the icons of the icon view
pub const ICON_SIZE: f32 = 56.0;

/// The state of the three views, kept between frames. The list and the icons are taken out of it
/// while they are drawn, so the closures that give the tags can read the application
pub struct Views {
    list: Option<FolderView>,
    icons: Option<FolderView>,
    tree: Shared<TreeState>,
    /// the items that carry the tag of the tag view, until the tag or the store changes
    tagged: Option<((i64, u64), Vec<PathBuf>)>,
    /// the items shown at the last frame, and the version of the listings they were made from
    shown_key: Option<(Vec<PathBuf>, u64)>,
}

impl Views {
    pub fn new(core: &Arc<Mutex<Core>>, folder: &Path, show_hidden: bool) -> Self {
        let make = |id: &str| {
            let mut v = FolderView::new(id.into(), folder.to_path_buf(), core.clone(), show_hidden, true, false, true, "name");
            v.keep_focus = true;
            v
        };
        let mut icons = make("icons");
        icons.icon_size = ICON_SIZE;
        let mut tree = TreeState::new("tree".into(), folder.to_path_buf(), core.clone(), show_hidden, true, false, true, true);
        tree.keep_focus = true;
        Views { list: Some(make("list")), icons: Some(icons), tree: Shared::new(tree), tagged: None, shown_key: None }
    }

    /// The widths of the columns the user chose, by view ("list" and "tree") and column key
    pub fn column_widths(&self) -> BTreeMap<String, BTreeMap<String, f32>> {
        let mut out = BTreeMap::new();
        let sorted = |w: &HashMap<String, f32>| w.iter().map(|(k, v)| (k.clone(), *v)).collect::<BTreeMap<_, _>>();
        if let Some(list) = &self.list {
            out.insert("list".to_owned(), sorted(&list.columns.widths));
        }
        out.insert("tree".to_owned(), sorted(&self.tree.borrow().columns.widths));
        out.retain(|_, w| !w.is_empty());
        out
    }

    /// Gives the views these widths again (what was kept between two runs, or chosen in another tab)
    pub fn set_column_widths(&mut self, widths: &BTreeMap<String, BTreeMap<String, f32>>) {
        if &self.column_widths() == widths {
            return;
        }
        let map = |name: &str| widths.get(name).map(|w| w.iter().map(|(k, v)| (k.clone(), *v)).collect::<HashMap<_, _>>()).unwrap_or_default();
        if let Some(list) = &mut self.list {
            list.columns.set_widths(map("list"));
        }
        self.tree.borrow_mut().columns.set_widths(map("tree"));
    }

    /// The columns hidden by the user, by view ("list" and "tree") and column key
    pub fn hidden_columns(&self) -> BTreeMap<String, Vec<String>> {
        let mut out = BTreeMap::new();
        if let Some(list) = &self.list {
            out.insert("list".to_owned(), list.columns.hidden.clone());
        }
        out.insert("tree".to_owned(), self.tree.borrow().columns.hidden.clone());
        out.retain(|_, h| !h.is_empty());
        out
    }

    pub fn set_hidden_columns(&mut self, hidden: &BTreeMap<String, Vec<String>>) {
        if let Some(list) = &mut self.list {
            list.columns.hidden = hidden.get("list").cloned().unwrap_or_default();
        }
        self.tree.borrow_mut().columns.hidden = hidden.get("tree").cloned().unwrap_or_default();
    }

    /// The filters of the list, of the icons and of the tree (those of the bar and those of the funnels of the header), by view
    pub fn filters(&self) -> BTreeMap<String, SavedFilters> {
        let mut out = BTreeMap::new();
        if let Some(list) = &self.list {
            out.insert("list".to_owned(), SavedFilters::of(&list.columns));
        }
        if let Some(icons) = &self.icons {
            out.insert("icons".to_owned(), SavedFilters::of(&icons.columns));
        }
        out.insert("tree".to_owned(), SavedFilters::of(&self.tree.borrow().columns));
        out.retain(|_, f| !f.is_empty());
        out
    }

    /// What `f` makes of the columns of the list or of the tree (None for the icons, or the list while it is drawn)
    pub fn with_columns<R>(&self, mode: ViewMode, f: impl FnOnce(&finder_widgets::columns::ColumnsState) -> R) -> Option<R> {
        match mode {
            ViewMode::List => self.list.as_ref().map(|l| f(&l.columns)),
            ViewMode::Tree => Some(f(&self.tree.borrow().columns)),
            ViewMode::Icons => None,
        }
    }

    /// Gives the list and the tree the filters kept between two runs
    pub fn set_filters(&mut self, filters: &BTreeMap<String, SavedFilters>) {
        if let (Some(list), Some(f)) = (&mut self.list, filters.get("list")) {
            f.apply(&mut list.columns);
        }
        if let (Some(icons), Some(f)) = (&mut self.icons, filters.get("icons")) {
            f.apply(&mut icons.columns);
        }
        if let Some(f) = filters.get("tree") {
            f.apply(&mut self.tree.borrow_mut().columns);
        }
    }

    /// Hides columns in the list and in the tree
    pub fn hide_columns(&mut self, keys: &[String]) {
        for state in self.list.iter_mut().map(|l| &mut l.columns).chain(std::iter::once(&mut self.tree.borrow_mut().columns)) {
            state.hidden.extend(keys.iter().filter(|k| !state.hidden.contains(k)).cloned().collect::<Vec<_>>());
        }
    }

    /// Opens these folders in the tree
    pub fn open_in_tree(&self, folders: &[PathBuf]) {
        let mut tree = self.tree.borrow_mut();
        for folder in folders {
            tree.set_open(folder, true);
        }
    }

    /// The folder of the view of the mode under the pointer while files are dragged over it or dropped
    /// on it (the value of the last frame), if there is one
    pub fn drop_target(&self, mode: ViewMode) -> Option<PathBuf> {
        match mode {
            ViewMode::Tree => self.tree.borrow().drop_target.as_ref().map(PathBuf::from),
            ViewMode::Icons => self.icons.as_ref().and_then(|v| v.drop_target.clone()),
            ViewMode::List => self.list.as_ref().and_then(|v| v.drop_target.clone()),
        }
    }

    /// Scrolls the views to an item
    pub fn scroll_to(&mut self, path: &Path) {
        self.tree.borrow_mut().scroll_to = Some(path.to_string_lossy().into_owned());
        for view in [&mut self.list, &mut self.icons].into_iter().flatten() {
            view.scroll_to = Some(path.to_path_buf());
        }
    }
}

/// A filter of the bar of a view, as kept between two runs
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedQuick {
    pub key: String,
    /// `Op::key`
    pub op: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(default)]
    pub pinned: bool,
}

fn yes() -> bool {
    true
}

/// A filter of the funnel of a column, as kept between two runs
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SavedHeaderFilter {
    pub text: String,
    pub min: String,
    pub max: String,
    pub choices: Option<Vec<String>>,
}

/// The filters of a view (the list or the tree), as kept between two runs
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SavedFilters {
    pub quick: Vec<SavedQuick>,
    /// by column key; the filter of the name is the search field and is not kept
    pub header: BTreeMap<String, SavedHeaderFilter>,
}

impl SavedFilters {
    fn of(state: &finder_widgets::columns::ColumnsState) -> Self {
        SavedFilters {
            quick: state
                .quick
                .iter()
                .map(|q| SavedQuick { key: q.cond.key.clone(), op: q.cond.op.key().to_owned(), value: q.cond.value.clone(), active: q.active, pinned: q.pinned })
                .collect(),
            header: state
                .filters
                .iter()
                .filter(|(k, f)| k.as_str() != "name" && !f.is_empty())
                .map(|(k, f)| {
                    let choices = f.choices.as_ref().map(|c| c.iter().cloned().collect());
                    (k.clone(), SavedHeaderFilter { text: f.text.clone(), min: f.min.clone(), max: f.max.clone(), choices })
                })
                .collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.quick.is_empty() && self.header.is_empty()
    }

    fn apply(&self, state: &mut finder_widgets::columns::ColumnsState) {
        use finder_widgets::view_bar::{Condition, Op, QuickFilter};
        state.quick = self
            .quick
            .iter()
            .filter_map(|q| {
                let cond = Condition { key: q.key.clone(), op: Op::from_key(&q.op)?, value: q.value.clone() };
                Some(QuickFilter { cond, active: q.active, pinned: q.pinned })
            })
            .collect();
        state.filters.retain(|k, _| k == "name");
        for (key, f) in self.header.iter().filter(|(k, _)| k.as_str() != "name") {
            let filter = finder_widgets::columns::Filter {
                text: f.text.clone(),
                min: f.min.clone(),
                max: f.max.clone(),
                choices: f.choices.as_ref().map(|c| c.iter().cloned().collect()),
            };
            if !filter.is_empty() {
                state.filters.insert(key.clone(), filter);
            }
        }
    }
}

fn sort_name(key: &SortKey) -> &str {
    match key {
        SortKey::Name => "name",
        SortKey::Modified => "modified",
        SortKey::Size => "size",
        SortKey::Kind => "kind",
        SortKey::Column(key) => key,
    }
}

/// The sort key of the app from the key of a column; a column of the app keeps its key (a view that does not
/// have it sorts by name)
fn sort_key(name: &str) -> SortKey {
    match name {
        "name" => SortKey::Name,
        "modified" => SortKey::Modified,
        "size" => SortKey::Size,
        "kind" => SortKey::Kind,
        "" => SortKey::Name,
        key => SortKey::Column(key.to_string()),
    }
}

/// The columns that are not in the views: the tags of an item and when it was last opened
fn hooks(app: &FinderApp) -> Hooks<'_> {
    let tags = Extra {
        title: "Étiquettes".into(),
        icon: Some(crate::glyphs::column_icon(crate::glyphs::TAG)),
        width: 140.0,
        cell: Box::new(move |ui, path| tagsui::cell(ui, app, path)),
        ty: DataType::Choice,
        value: Some(Box::new(move |path| {
            let tags = app.row_tags(path);
            if tags.is_empty() {
                Value::None
            } else {
                Value::Text(tags.iter().map(|(_, name, _, _)| name.clone()).collect::<Vec<_>>().join(", "))
            }
        })),
        // the order of the tree of the tags: the first tag of a row in the tree, then the next ones (a row with
        // fewer tags comes first among those that start alike)
        sort: Some(Box::new(move |path| {
            let mut ranks: Vec<usize> = app.row_tags(path).iter().map(|(_, _, _, rank)| *rank).collect();
            if ranks.is_empty() {
                return Value::None;
            }
            ranks.sort_unstable();
            Value::Text(ranks.iter().map(|r| format!("{r:05}")).collect::<Vec<_>>().join(" "))
        })),
        options: None,
        group: None,
    };
    let opened = Extra {
        title: "Dernière ouverture".into(),
        icon: None,
        width: 140.0,
        cell: Box::new(move |ui, path| {
            ui.add(egui::Label::new(egui::RichText::new(finder_files::files::date(app.opened_at(path), DATE_FORMAT)).weak()).truncate().selectable(false));
        }),
        ty: DataType::Date,
        value: Some(Box::new(move |path| match app.opened_at(path).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
            Some(d) => Value::Num(d.as_secs_f64()),
            None => Value::None,
        })),
        sort: None,
        options: None,
        group: None,
    };
    let mut extras = vec![tags, opened];
    extras.extend(crate::metaui::extras(app, crate::metaui::RESERVED));
    extras.extend(crate::metaui::pdf_extras(app));
    // the colors of the tags as dots on the icon (the list and the tree have the column of the tags)
    let badges: Option<Box<dyn Fn(&std::path::Path) -> Vec<egui::Color32> + '_>> =
        (app.view == ViewMode::Icons).then(|| Box::new(move |path: &std::path::Path| app.row_tags(path).iter().map(|(color, _, _, _)| *color).collect()) as _);
    Hooks { badges, extras }
}

fn headers() -> [String; 4] {
    ["Nom".into(), "Modifié".into(), "Taille".into(), "Type".into()]
}

fn options() -> HeaderOptions {
    HeaderOptions { resizable: true, pinnable: true, reorderable: true, filterable: true, drag_out: true, grow_left: false, tinted: true, settings: true, groups: &[] }
}

/// The paths of the tag view, read again only when the tag or the store changes
fn tagged(app: &FinderApp, cache: &mut Option<((i64, u64), Vec<PathBuf>)>) -> Option<Vec<PathBuf>> {
    let tag = app.tag_filter?;
    let store = app.tags.as_ref()?;
    let key = (tag, store.version);
    if cache.as_ref().map(|c| c.0) != Some(key) {
        *cache = Some((key, store.tagged_with(tag).into_iter().map(PathBuf::from).collect()));
    }
    cache.as_ref().map(|c| c.1.clone())
}

fn same_set(selected: &HashSet<PathBuf>, view: &[PathBuf]) -> bool {
    selected.len() == view.len() && view.iter().all(|p| selected.contains(p))
}

/// What the application tells a list or icon view before it is drawn
fn feed_folder(view: &mut FolderView, app: &FinderApp, paths: &Option<Vec<PathBuf>>) {
    if view.folder() != app.folder() {
        view.go(app.folder());
    }
    view.show_hidden = app.show_hidden;
    // a field being typed in keeps the focus
    view.keep_focus = !app.path_editing;
    view.columns.set_name_text(app.search.clone());
    view.columns.sort_key = sort_name(&app.sort_key).into();
    view.columns.ascending = app.ascending;
    view.columns.bar = app.view_bar;
    if &view.paths != paths {
        view.paths = paths.clone();
    }
    if !same_set(&app.selected, &view.selected) {
        view.selected = app.selected.iter().cloned().collect();
        view.cursor = view.selected.last().cloned();
        view.anchor = view.cursor.clone();
    }
}

/// What the user did in a view during a frame, applied once the view is free
#[derive(Default)]
struct Outcome {
    action: Option<usize>,
    tag: Option<(i64, bool)>,
    /// a right click: the palette of the actions opens (there is no other context menu)
    palette: bool,
}

impl Outcome {
    fn apply(self, app: &mut FinderApp, ctx: &egui::Context) {
        if self.palette {
            app.open_palette();
        }
        if let Some(action) = self.action {
            (ACTIONS[action].run)(app, ctx);
        }
        if let Some((tag, on)) = self.tag {
            let paths = app.selected_paths();
            if let Some(store) = app.tags.as_mut() {
                for path in &paths {
                    if on {
                        store.tag(path, tag)
                    } else {
                        store.untag(path, tag)
                    }
                }
            }
        }
    }
}

/// What the view read back: the selection, the sort, the items shown, the items opened
struct Back {
    selected: Vec<PathBuf>,
    sort: (String, bool),
    shown: Vec<PathBuf>,
    activated: Vec<PathBuf>,
    /// the item that got a click of the middle button: it opens in a new tab
    middle: Option<PathBuf>,
    folder: Option<PathBuf>,
    /// the column whose icon was clicked
    icon: Option<String>,
}

/// Draws the view of the mode (list, icons or tree) in the central area
pub fn show(app: &mut FinderApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let mut cache = app.views.tagged.take();
    let paths = tagged(app, &mut cache);
    app.views.tagged = cache;
    // the widths of the columns are the same in every tab (and kept between two runs)
    let widths = app.column_widths.clone();
    app.views.set_column_widths(&widths);
    let mut out = Outcome::default();
    let back;

    if app.view == ViewMode::Tree {
        let shared = app.views.tree.clone();
        {
            let mut t = shared.borrow_mut();
            let root = expand(app.folder());
            if t.root != root {
                t.root = root;
            }
            t.show_hidden = app.show_hidden;
            t.keep_focus = !app.path_editing;
            t.columns.set_name_text(app.search.clone());
            t.columns.sort_key = sort_name(&app.sort_key).into();
            t.columns.ascending = app.ascending;
            t.columns.bar = app.view_bar;
            if t.paths != paths {
                t.paths = paths.clone();
            }
            let mut wanted: Vec<PathBuf> = app.selected.iter().cloned().collect();
            wanted.sort();
            let mut current: Vec<PathBuf> = t.selected.iter().map(PathBuf::from).collect();
            current.sort();
            if wanted != current {
                t.select_paths(&wanted);
            }
        }
        let params = TreeParams {
            opts: options(),
            headers: headers(),
            date_format: DATE_FORMAT.into(),
            builtin: vec![SortBy::Modified, SortBy::Size, SortBy::Kind],
            header: true,
            grid: std::env::var_os("FINDER_GRID_TREE").is_some(),
        };
        {
            let hooks = hooks(app);
            let menu_out = std::cell::RefCell::new(Outcome::default());
            // the menu of the tree is the palette: the popup of egui is closed at once
            let menu = |ui: &mut egui::Ui, _ids: &Vec<String>| {
                menu_out.borrow_mut().palette = true;
                ui.close();
            };
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                draw_tree(ui, &shared, &hooks, &params, Some(&menu));
            });
            out = menu_out.into_inner();
        }
        let icon = shared.borrow_mut().columns.icon_clicked.take();
        let t = shared.borrow();
        app.view_bar = t.columns.bar;
        back = Back {
            selected: t.selected.iter().map(PathBuf::from).collect(),
            sort: (t.columns.sort_key.clone(), t.columns.ascending),
            shown: t.shown.iter().map(PathBuf::from).collect(),
            activated: t.activated.iter().map(PathBuf::from).collect(),
            middle: t.middle_clicked.as_ref().map(PathBuf::from),
            folder: None,
            icon,
        };
        app.open_folders = t.open.iter().map(PathBuf::from).collect();
    } else {
        let icons = app.view == ViewMode::Icons;
        let mut view = if icons { app.views.icons.take() } else { app.views.list.take() }.expect("view in use");
        feed_folder(&mut view, app, &paths);
        if icons {
            view.kind_filter = app.icon_filter.clone();
            view.group_by = app.icon_group;
        }
        // the columns of the list: the icon view filters, sorts and colors by them too
        let catalog: Vec<Column> = {
            use SortBy::*;
            let extra_count = 2 + app.meta_defs().len();
            [Name, Modified, Size, Kind].into_iter().map(Column::Sort).chain((0..extra_count).map(Column::Extra)).collect()
        };
        let shape = if icons {
            Shape::Icons { icon: app.icon_view_size.unwrap_or(ICON_SIZE), tile: Vec2Size { w: 1.0, h: 1.0 }, per_row: 1, catalog, headers: headers(), groups: vec![] }
        } else {
            let columns: Vec<(Column, f32)> = catalog.into_iter().map(|c| (c, 0.0)).collect();
            Shape::List { columns, headers: headers(), date_format: DATE_FORMAT.into(), row_height: finder_files::files::list_row_height(finder_style::grid_style::row_height(), finder_files::files::list_icon_size(ui.visuals().dark_mode)), groups: vec![] }
        };
        let menus = {
            let hooks = hooks(app);
            let opts = if icons { options() } else { HeaderOptions { groups: finder_files::files::LIST_GROUPS, ..options() } };
            draw_folder(ui, &mut view, shape, &hooks, true, opts)
        };
        app.view_bar = view.columns.bar;
        for (response, _paths) in menus {
            if response.secondary_clicked() {
                out.palette = true;
            }
        }
        back = Back {
            selected: view.selected.clone(),
            sort: (view.columns.sort_key.clone(), view.columns.ascending),
            shown: view.shown.clone(),
            activated: view.activated.clone(),
            middle: view.middle_clicked.clone(),
            folder: (view.folder() != app.folder()).then(|| view.folder().to_path_buf()),
            icon: view.columns.icon_clicked.take(),
        };
        if icons {
            app.views.icons = Some(view);
        } else {
            app.views.list = Some(view);
        }
    }

    tagsui::apply_edits(app);
    crate::metaui::apply_edits(app);
    // the icon of a column shows the pane about it: the tags, or the properties
    if let Some(key) = back.icon {
        app.pending_pane = Some(if key == "Étiquettes" { crate::dock::Pane::Tags } else { crate::dock::Pane::Properties });
    }
    app.selected = back.selected.into_iter().collect();
    app.sort_key = sort_key(&back.sort.0);
    app.ascending = back.sort.1;
    app.column_widths = app.views.column_widths();
    app.set_items(&ctx, back.shown);
    if let Some(folder) = back.folder {
        app.go(folder);
    }
    for path in back.activated {
        app.open(&path);
    }
    if let Some(path) = back.middle {
        app.open_in_new_tab(path);
    }
    out.apply(app, &ctx);
}

impl Views {
    /// The items to show as entries, kept while the paths and the listings stay the same
    pub fn items(&mut self, ctx: &egui::Context, core: &Arc<Mutex<Core>>, shown: Vec<PathBuf>) -> Option<Vec<Entry>> {
        let version = lock(core).version();
        if self.shown_key.as_ref().is_some_and(|(paths, v)| *paths == shown && *v == version) {
            return None;
        }
        // the listings of the folders of the items, each read once
        let mut listings: Vec<Arc<Vec<Entry>>> = vec![];
        let mut folders: Vec<&Path> = vec![];
        for path in &shown {
            if let Some(parent) = path.parent() {
                if !folders.contains(&parent) {
                    folders.push(parent);
                    listings.push(lock(core).list(Some(ctx), parent));
                }
            }
        }
        let index: std::collections::HashMap<&Path, &Entry> = listings.iter().flat_map(|l| l.iter()).map(|e| (e.path.as_path(), e)).collect();
        let items: Vec<Entry> = shown.iter().filter_map(|p| index.get(p.as_path()).map(|e| (*e).clone())).collect();
        self.shown_key = Some((shown, version));
        Some(items)
    }
}

#[cfg(test)]
mod filters_tests {
    use super::*;
    use finder_widgets::columns::{ColumnsState, Filter};
    use finder_widgets::view_bar::{Condition, Op, QuickFilter};

    #[test]
    fn the_filters_of_a_view_come_back_from_their_json() {
        let mut state = ColumnsState::new("name");
        let cond = Condition { key: "size".into(), op: Op::Ge, value: "1 Mo".into() };
        state.quick = vec![QuickFilter { cond, active: false, pinned: true }];
        state.filters.insert("kind".into(), Filter { choices: Some(["PDF".to_owned()].into()), ..Default::default() });
        state.filters.insert("name".into(), Filter { text: "rapport".into(), ..Default::default() });
        let json = serde_json::to_string(&SavedFilters::of(&state)).unwrap();
        let saved: SavedFilters = serde_json::from_str(&json).unwrap();
        assert!(!saved.header.contains_key("name"), "the search field is not kept");
        let mut back = ColumnsState::new("name");
        saved.apply(&mut back);
        assert_eq!(back.quick, state.quick);
        assert_eq!(back.filters.get("kind"), state.filters.get("kind"));
        assert!(!back.filters.contains_key("name"));
        // an operator that no longer exists drops its filter, not the others
        let old: SavedFilters = serde_json::from_str(r#"{"quick":[{"key":"a","op":"autre"},{"key":"b","op":"empty"}]}"#).unwrap();
        old.apply(&mut back);
        assert_eq!(back.quick.len(), 1);
        assert!(back.quick[0].active);
    }
}
