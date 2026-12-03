//! Draws a `.base` file ([`crate::base`]): a bar of tabs with its views, then the view as a table (the data grid of
//! [`pyegui_widgets::grid`], the columns of `order`, the groups of `groupBy` as rows that fold), as cards or as a list. A view of
//! another type (a plugin's: `tasknotesKanban`...) is drawn as a table and says its type.
//!
//! [`base_view`] **writes nothing**. It returns what the person did ([`BaseViewOutput`]): the notes to open, and the
//! cells edited ([`CellChange`]: the note, the property, the new value) for the app to write through its own queue of
//! writes, with [`frontmatter::apply`] and [`CellChange::edit`]. A cell gives a change only when the person edits it
//! and the text differs from what the cell showed: never at the first frame, never from a redraw. A list that is not
//! touched is not written. The cells of `file.*` and of the formulas, the values that are maps and the lists whose
//! items have a comma cannot be edited.
//!
//! The evaluation (the notes read, the filters, the formulas, the sort) runs on a thread; the view shows the last
//! result while the next one is made, and evaluates again when the base file, the list of files of the index, the
//! view, the minute or a note changed ([`BaseViewOptions::refresh`] is how often the notes are looked at).
//!
//! `summaries` are read ([`crate::base::View::summaries`]) but not drawn. `columnSize` sets the first width of a column.

use std::collections::{HashMap, HashSet};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use egui::{Align2, Frame, RichText, ScrollArea, Sense, TextStyle, Ui};

use crate::base::{self, Base, NoteStore, ResultGroup, ResultRow, ViewKind, ViewResult};
use crate::base_config::{self, ConfigState, ToolbarInput};
use crate::base_edit::BaseEdit;
use pyegui_widgets::columns::DataType;
use crate::embed::VaultIndex;
use pyegui_widgets::chips::chips_edit;
use crate::frontmatter::{self, PropType};
use pyegui_widgets::grid::{self, GridColumn, GridOptions, GridRow, GridState};
use crate::note_view::OpenRequest;
use pyegui_widgets::tabs::{self, TabViewOptions};

/// A property of a note that the person edited
#[derive(Clone, PartialEq, Debug)]
pub struct CellChange {
    pub path: PathBuf,
    /// the key in the properties (without `note.`)
    pub key: String,
    pub value: frontmatter::Value,
    /// the value the cell started from
    pub previous: frontmatter::Value,
}

impl CellChange {
    /// The edit to give to [`frontmatter::apply`]
    pub fn edit(&self) -> frontmatter::Edit {
        frontmatter::Edit::Set { key: self.key.clone(), value: self.value.clone() }
    }
}

/// A cell edit that was not turned into a change, with the reason (letters in a number, a cell that is not editable)
#[derive(Clone, PartialEq, Debug)]
pub struct Rejected {
    pub path: PathBuf,
    pub key: String,
    pub text: String,
    pub reason: String,
}

/// What [`base_view`] gives back
#[derive(Clone, PartialEq, Debug, Default)]
pub struct BaseViewOutput {
    /// the notes clicked this frame (the name of a note, a double click on a row)
    pub opens: Vec<OpenRequest>,
    /// the cells edited this frame
    pub changes: Vec<CellChange>,
    pub rejected: Vec<Rejected>,
    /// the view shown (an index of `Base::views`)
    pub view: usize,
    /// the base could not be read (the file is missing or is not YAML): the message
    pub error: Option<String>,
    /// the changes of the configuration of the base asked this frame (columns, sort, group, filters, formulas, views):
    /// the app writes them with [`crate::base_edit::apply`] to the text of the `.base` it has just read. The view shows
    /// them at once, from its own copy of the model
    pub config: Vec<BaseEdit>,
    /// a new note was asked for (the name typed, confirmed)
    pub create: Option<NewNoteRequest>,
}

/// A new note asked from a view. The app creates the file (the core never does), with `properties` in its front matter
#[derive(Clone, PartialEq, Debug)]
pub struct NewNoteRequest {
    /// the `.base` file it was asked from
    pub base: PathBuf,
    pub view: usize,
    /// the name of the note, without folder or `.md` (cleaned by [`crate::embed::sanitize_note_name`])
    pub name: String,
    /// the folder from the vault: the one typed with the name, else the one of `file.inFolder("...")`
    pub folder: Option<String>,
    /// what the filters imply (see [`crate::base::new_note_defaults`]): `file.hasTag("x")` gives `tags: [x]`,
    /// `status == "todo"` gives `status: todo`
    pub properties: Vec<(String, frontmatter::Value)>,
}

/// The texts of the view, to translate. `{kind}`, `{n}` and `{total}` are replaced
#[derive(Clone, Debug)]
pub struct BaseTexts {
    pub loading: String,
    pub no_rows: String,
    /// under the tabs of a view of another type
    pub foreign_view: String,
    pub empty_group: String,
    /// the count of notes kept by the filters (`{n}` shown, `{total}` kept)
    pub count: String,
    pub excluded: String,
    // the toolbar
    pub properties: String,
    pub sort: String,
    pub group: String,
    pub filters: String,
    pub formulas: String,
    pub view_options: String,
    pub new_note: String,
    pub new_note_hint: String,
    pub invalid_note_name: String,
    pub create: String,
    pub cancel: String,
    pub add: String,
    pub remove: String,
    pub hide: String,
    pub add_property: String,
    pub add_sort: String,
    pub ascending: String,
    pub descending: String,
    pub none: String,
    pub all_of: String,
    pub any_of: String,
    pub none_of: String,
    pub condition_hint: String,
    pub add_condition: String,
    pub add_group: String,
    pub view_filters: String,
    pub global_filters: String,
    pub show_column: String,
    pub invalid_name: String,
    pub name_exists: String,
    pub delete_formula: String,
    pub add_formula: String,
    pub formula_name_hint: String,
    pub formula_expr_hint: String,
    pub preview_busy: String,
    pub view_name: String,
    pub view_type: String,
    pub type_table: String,
    pub type_cards: String,
    pub type_list: String,
    pub limit: String,
    pub no_limit: String,
    pub duplicate: String,
    /// added to the name of a duplicated view
    pub copy_suffix: String,
    pub new_view: String,
    /// the name of a new view
    pub new_view_name: String,
    pub delete_view: String,
    pub confirm_delete: String,
    // the editors of the cells
    pub add_item_hint: String,
    pub remove_item: String,
}

impl Default for BaseTexts {
    fn default() -> Self {
        BaseTexts {
            loading: "Reading the notes...".into(),
            no_rows: "No note matches".into(),
            foreign_view: "View of type {kind}, shown as a table".into(),
            empty_group: "(empty)".into(),
            count: "{n} notes".into(),
            excluded: "{n} notes left out by a filter that failed".into(),
            properties: "Properties".into(),
            sort: "Sort".into(),
            group: "Group".into(),
            filters: "Filter".into(),
            formulas: "Formulas".into(),
            view_options: "View".into(),
            new_note: "New note".into(),
            new_note_hint: "Name of the note".into(),
            invalid_note_name: "This name cannot be used for a note".into(),
            create: "Create".into(),
            cancel: "Cancel".into(),
            add: "Add".into(),
            remove: "Remove".into(),
            hide: "Hide this column".into(),
            add_property: "Add a column".into(),
            add_sort: "Add a sort".into(),
            ascending: "Ascending".into(),
            descending: "Descending".into(),
            none: "None".into(),
            all_of: "All of".into(),
            any_of: "Any of".into(),
            none_of: "None of".into(),
            condition_hint: "Condition, e.g. status == \"done\"".into(),
            add_condition: "Add a condition".into(),
            add_group: "Add a group".into(),
            view_filters: "Filters of this view".into(),
            global_filters: "Filters of all the views".into(),
            show_column: "Column".into(),
            invalid_name: "A name is letters, digits and _".into(),
            name_exists: "This name is already used".into(),
            delete_formula: "Delete this formula".into(),
            add_formula: "New formula".into(),
            formula_name_hint: "Name".into(),
            formula_expr_hint: "Expression, e.g. note.price * 2".into(),
            preview_busy: "...".into(),
            view_name: "Name".into(),
            view_type: "Type".into(),
            type_table: "Table".into(),
            type_cards: "Cards".into(),
            type_list: "List".into(),
            limit: "Limit".into(),
            no_limit: "None".into(),
            duplicate: "Duplicate".into(),
            copy_suffix: "copy".into(),
            new_view: "New view".into(),
            new_view_name: "New view".into(),
            delete_view: "Delete this view".into(),
            confirm_delete: "Confirm the deletion".into(),
            add_item_hint: "Add".into(),
            remove_item: "Remove".into(),
        }
    }
}

impl BaseTexts {
    /// The texts in French (the ones of the Finder)
    pub fn french() -> Self {
        BaseTexts {
            loading: "Lecture des notes…".into(),
            no_rows: "Aucune note ne correspond".into(),
            foreign_view: "Vue de type {kind}, affichée en tableau".into(),
            empty_group: "(vide)".into(),
            count: "{n} notes".into(),
            excluded: "{n} notes écartées par un filtre en erreur".into(),
            properties: "Propriétés".into(),
            sort: "Trier".into(),
            group: "Grouper".into(),
            filters: "Filtres".into(),
            formulas: "Formules".into(),
            view_options: "Vue".into(),
            new_note: "Nouvelle note".into(),
            new_note_hint: "Nom de la note".into(),
            invalid_note_name: "Nom de note invalide".into(),
            create: "Créer".into(),
            cancel: "Annuler".into(),
            add: "Ajouter".into(),
            remove: "Retirer".into(),
            hide: "Masquer".into(),
            add_property: "Ajouter une propriété".into(),
            add_sort: "Ajouter un tri".into(),
            ascending: "Croissant".into(),
            descending: "Décroissant".into(),
            none: "Aucun".into(),
            all_of: "Toutes les conditions".into(),
            any_of: "Au moins une condition".into(),
            none_of: "Aucune des conditions".into(),
            condition_hint: "Expression, ex. status == \"todo\"".into(),
            add_condition: "Ajouter une condition".into(),
            add_group: "Ajouter un groupe".into(),
            view_filters: "Filtres de cette vue".into(),
            global_filters: "Filtres de toutes les vues".into(),
            show_column: "Afficher la colonne".into(),
            invalid_name: "Nom invalide".into(),
            name_exists: "Ce nom existe déjà".into(),
            delete_formula: "Supprimer la formule".into(),
            add_formula: "Ajouter une formule".into(),
            formula_name_hint: "Nom".into(),
            formula_expr_hint: "Formule".into(),
            preview_busy: "Calcul…".into(),
            view_name: "Nom de la vue".into(),
            view_type: "Type".into(),
            type_table: "Tableau".into(),
            type_cards: "Cartes".into(),
            type_list: "Liste".into(),
            limit: "Limite".into(),
            no_limit: "Sans limite".into(),
            duplicate: "Dupliquer".into(),
            copy_suffix: " (copie)".into(),
            new_view: "Nouvelle vue".into(),
            new_view_name: "Vue".into(),
            delete_view: "Supprimer la vue".into(),
            confirm_delete: "Supprimer ?".into(),
            add_item_hint: "Ajouter…".into(),
            remove_item: "Retirer".into(),
        }
    }
}

/// What [`base_view`] takes
#[derive(Clone, Debug)]
pub struct BaseViewOptions {
    /// tells two views of one ui apart
    pub id: String,
    /// how often the files are looked at again
    pub refresh: Duration,
    /// the cells of the properties of a note can be edited (off for an embed: it is read only)
    pub editable: bool,
    /// the height of the table or of the list (None: all the room)
    pub max_height: Option<f32>,
    /// the width of a card
    pub card_width: f32,
    /// show the count of notes and the errors under the tabs
    pub status: bool,
    /// the toolbar of the configuration of the base (columns, sort, group, filters, formulas, views) is drawn; off for an embed
    pub configurable: bool,
    pub texts: BaseTexts,
}

impl BaseViewOptions {
    pub fn new(id: impl Into<String>) -> Self {
        BaseViewOptions { id: id.into(), refresh: Duration::from_millis(2000), editable: true, max_height: None, card_width: 240.0, status: true, configurable: true, texts: BaseTexts::default() }
    }
}

struct Loaded {
    path: PathBuf,
    stamp: (Option<SystemTime>, u64),
    text_hash: u64,
    base: Result<Arc<Base>, String>,
}

struct Done {
    key: u64,
    fingerprint: u64,
    minute: i64,
    /// None: nothing changed since the last result
    result: Option<Arc<ViewResult>>,
}

#[derive(Default)]
struct Slot {
    running: bool,
    done: Option<Done>,
}

/// What is kept between frames: the base read, the last result, the state of the table of each view
pub struct BaseViewState {
    /// the view shown
    pub view: usize,
    loaded: Option<Loaded>,
    checked: Option<Instant>,
    store: Arc<Mutex<NoteStore>>,
    slot: Arc<Mutex<Slot>>,
    /// the result and what it was made for: (view, key, fingerprint of the notes, minute)
    result: Option<(usize, u64, u64, i64, Arc<ViewResult>)>,
    last_run: Option<Instant>,
    force: bool,
    grids: HashMap<usize, GridState>,
    collapsed: HashSet<String>,
    /// the model with the changes the app has not written yet: (base, when, hash)
    overlay: Option<(Arc<Base>, Instant, u64)>,
    cfg: ConfigState,
    /// the editor of a list (chips in a popup) open on a cell
    editor: Option<ListEditor>,
}

struct ListEditor {
    row: String,
    col: usize,
    buffer: String,
    anchor: egui::Rect,
    /// the frame it was opened: the click that opened it is not a click outside
    fresh: bool,
}

impl Default for BaseViewState {
    fn default() -> Self {
        BaseViewState { view: 0, loaded: None, checked: None, store: Arc::default(), slot: Arc::default(), result: None, last_run: None, force: false, grids: HashMap::new(), collapsed: HashSet::new(), overlay: None, cfg: ConfigState::default(), editor: None }
    }
}

impl BaseViewState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates again at the next frame (the files are looked at, the formulas run)
    pub fn invalidate(&mut self) {
        self.force = true;
        self.checked = None;
        self.overlay = None;
    }

    /// Forgets the changes of the configuration that are shown but not in the file yet (the app refused to write them, or
    /// did not): the view shows the file again, and the indices of the views are the file's
    pub fn drop_overlay(&mut self) {
        self.overlay = None;
        self.cfg_reset();
    }

    fn cfg_reset(&mut self) {
        self.checked = None;
        self.force = true;
    }

    /// The base as it is shown: the file as it was read with the changes that are not written yet. None before the first
    /// frame or when the file cannot be read
    pub fn base(&self) -> Option<&Base> {
        if let Some((b, _, _)) = &self.overlay {
            return Some(b);
        }
        self.loaded.as_ref().and_then(|l| l.base.as_ref().ok()).map(|b| b.as_ref())
    }

    /// The last result of the view shown
    pub fn result(&self) -> Option<&ViewResult> {
        self.result.as_ref().map(|r| r.4.as_ref())
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn load(state: &mut BaseViewState, path: &Path) {
    let meta = std::fs::metadata(path).ok();
    let stamp = (meta.as_ref().and_then(|m| m.modified().ok()), meta.as_ref().map_or(0, |m| m.len()));
    if state.loaded.as_ref().is_some_and(|l| l.path == path && l.stamp == stamp && meta.is_some()) {
        return;
    }
    let (base, text_hash) = match std::fs::read_to_string(path) {
        Ok(text) => {
            let mut h = DefaultHasher::new();
            text.hash(&mut h);
            (Base::parse(&text).map(Arc::new), h.finish())
        }
        Err(e) => (Err(format!("cannot read {}: {e}", path.display())), 0),
    };
    if let Ok(b) = &base {
        if state.view >= b.views.len() {
            state.view = 0;
        }
    }
    state.loaded = Some(Loaded { path: path.to_owned(), stamp, text_hash, base });
    // what the file says now is what is shown
    state.overlay = None;
    state.editor = None;
}

#[allow(clippy::too_many_arguments)]
fn drive(state: &mut BaseViewState, ctx: &egui::Context, base: &Arc<Base>, text_hash: u64, this: &Path, index: &VaultIndex, refresh: Duration) {
    let key = {
        let mut h = DefaultHasher::new();
        (text_hash, state.view, this, index.generation(), index.root()).hash(&mut h);
        h.finish()
    };
    let mut slot = lock(&state.slot);
    if let Some(done) = slot.done.take() {
        match done.result {
            Some(r) => state.result = Some((state.view, done.key, done.fingerprint, done.minute, r)),
            None => {
                if let Some(r) = state.result.as_mut() {
                    r.1 = done.key;
                }
            }
        }
    }
    let current = state.result.as_ref().is_some_and(|r| r.0 == state.view && r.1 == key);
    let due = state.last_run.is_none_or(|t| t.elapsed() >= refresh);
    if slot.running || (current && !due && !state.force) {
        return;
    }
    slot.running = true;
    drop(slot);
    let previous = state.result.as_ref().filter(|r| r.0 == state.view && r.1 == key && !state.force).map(|r| (r.2, r.3));
    state.force = false;
    state.last_run = Some(Instant::now());
    let (base, view, this, index, store, slot, ctx) = (base.clone(), state.view, this.to_owned(), index.clone(), state.store.clone(), state.slot.clone(), ctx.clone());
    let job = move || {
        let now = chrono::Local::now().naive_local();
        let minute = now.and_utc().timestamp() / 60;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mut store = lock(&store);
            let fingerprint = store.sync(index.root(), index.files());
            if previous == Some((fingerprint, minute)) {
                return (fingerprint, None);
            }
            (fingerprint, Some(base::run_view(&base, view, &this, &index, &mut store, now)))
        }));
        let done = match outcome {
            Ok((fingerprint, result)) => Done { key, fingerprint, minute, result: result.map(Arc::new) },
            Err(_) => Done { key, fingerprint: 0, minute, result: Some(Arc::new(ViewResult { errors: vec!["internal error while evaluating the view".to_owned()], ..Default::default() })) },
        };
        let mut slot = lock(&slot);
        slot.done = Some(done);
        slot.running = false;
        ctx.request_repaint();
    };
    // a deep formula needs more stack than the default of a thread
    if std::thread::Builder::new().name("pyegui-base".into()).stack_size(16 << 20).spawn(job).is_err() {
        lock(&state.slot).running = false;
    }
}

fn open_of(path: &Path) -> OpenRequest {
    OpenRequest { path: Some(path.to_owned()), name: path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), heading: None, block: None }
}

fn fill(template: &str, pairs: &[(&str, String)]) -> String {
    let mut s = template.to_owned();
    for (k, v) in pairs {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// Draws the base `path` and returns what was done. `this` is the file the formulas call `this` (the note that embeds the
/// base; the base file itself by default). `index` finds the notes: it must be the index of the vault.
pub fn base_view(ui: &mut Ui, state: &mut BaseViewState, path: &Path, this: Option<&Path>, index: &VaultIndex, o: &BaseViewOptions) -> BaseViewOutput {
    let mut out = BaseViewOutput { view: state.view, ..Default::default() };
    if state.checked.is_none_or(|t| t.elapsed() >= o.refresh) || state.loaded.as_ref().is_none_or(|l| l.path != path) {
        load(state, path);
        state.checked = Some(Instant::now());
    }
    let Some(loaded) = state.loaded.as_ref() else { return out };
    let (base, text_hash) = match &loaded.base {
        Ok(b) => (b.clone(), loaded.text_hash),
        Err(e) => {
            out.error = Some(e.clone());
            let msg = e.clone();
            Frame::group(ui.style()).fill(ui.visuals().faint_bg_color).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(msg).color(ui.visuals().error_fg_color));
            });
            ui.ctx().request_repaint_after(o.refresh);
            return out;
        }
    };
    if state.overlay.as_ref().is_some_and(|(_, at, _)| at.elapsed() > Duration::from_secs(8)) {
        // the app did not write them (refused, or no write): the file is the truth
        state.overlay = None;
    }
    let (base, text_hash) = match &state.overlay {
        Some((b, _, h)) => (b.clone(), *h),
        None => (base, text_hash),
    };
    let this_path = this.unwrap_or(path).to_owned();
    drive(state, ui.ctx(), &base, text_hash, &this_path, index, o.refresh);
    ui.ctx().request_repaint_after(o.refresh.min(Duration::from_millis(500)));

    ui.push_id(("pyegui-base-view", &o.id), |ui| {
        let titles: Vec<String> = base.views.iter().map(|v| if !v.name.is_empty() { v.name.clone() } else { v.kind.clone() }).collect();
        if base.views.len() > 1 {
            let active = state.view.min(base.views.len() - 1);
            let mut tab_out = BaseViewOutput::default();
            let events = tabs::tab_view(ui, &titles, active, &TabViewOptions::default(), |ui| {
                draw_view(ui, state, &base, path, &this_path, index, o, &mut tab_out);
            });
            out.opens = tab_out.opens;
            out.changes = tab_out.changes;
            out.rejected = tab_out.rejected;
            out.config = tab_out.config;
            out.create = tab_out.create;
            if let Some(i) = events.selected {
                state.view = i;
                ui.ctx().request_repaint();
            }
        } else {
            draw_view(ui, state, &base, path, &this_path, index, o, &mut out);
        }
    });
    out.view = state.view;
    out
}

/// Applies the edits of the toolbar to the model, which the view shows at once, and tells the app
fn apply_config(state: &mut BaseViewState, ctx: &egui::Context, base: &Arc<Base>, edits: Vec<BaseEdit>, out: &mut BaseViewOutput) {
    let mut model = (**base).clone();
    let mut done = false;
    for e in edits {
        if model.apply_edit(&e).is_err() {
            continue;
        }
        match &e {
            BaseEdit::AddView { .. } => {
                state.view = model.views.len() - 1;
                state.grids.clear();
            }
            BaseEdit::DuplicateView { view, .. } => {
                state.view = view + 1;
                state.grids.clear();
            }
            BaseEdit::DeleteView { view } => {
                if *view < state.view {
                    state.view -= 1;
                }
                state.view = state.view.min(model.views.len() - 1);
                state.grids.clear();
            }
            _ => {}
        }
        out.config.push(e);
        done = true;
    }
    if done {
        let mut h = DefaultHasher::new();
        format!("{model:?}").hash(&mut h);
        state.overlay = Some((Arc::new(model), Instant::now(), h.finish()));
        ctx.request_repaint();
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_view(ui: &mut Ui, state: &mut BaseViewState, base: &Arc<Base>, base_path: &Path, this: &Path, index: &VaultIndex, o: &BaseViewOptions, out: &mut BaseViewOutput) {
    let view_ix = state.view.min(base.views.len() - 1);
    if o.configurable {
        let shown = state.result.as_ref().filter(|r| r.0 == view_ix).map(|r| r.4.clone());
        let mut epoch = DefaultHasher::new();
        (format!("{:?}", base.formulas), view_ix, shown.as_ref().map(|r| r.total)).hash(&mut epoch);
        let paths: Vec<PathBuf> = shown.iter().flat_map(|r| r.groups.iter().flat_map(|g| g.rows.iter().map(|r| r.path.clone()))).take(3).collect();
        let store = state.store.clone();
        let mut preview = |expr: &str| {
            let mut guard = store.try_lock().ok()?;
            // a formula that panics is an error of the preview, not of the window
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| base::preview_formula(base, expr, &paths, 3, this, index, &mut guard, chrono::Local::now().naive_local())));
            Some(r.unwrap_or_else(|_| Err("internal error while evaluating the formula".to_owned())))
        };
        let input = ToolbarInput::new(base, view_ix, shown.as_deref(), &o.texts, o.editable, epoch.finish());
        let tb = base_config::toolbar(ui, &mut state.cfg, &input, &mut preview);
        if !tb.edits.is_empty() {
            apply_config(state, ui.ctx(), base, tb.edits, out);
        }
        if let Some(name) = tb.create {
            match crate::embed::sanitize_note_name(&name) {
                Some((folder, clean)) => {
                    let defaults = base::new_note_defaults(base, view_ix);
                    out.create = Some(NewNoteRequest { base: base_path.to_owned(), view: view_ix, name: clean, folder: folder.or(defaults.folder), properties: defaults.properties });
                    state.cfg.new_note_error = false;
                }
                None => {
                    state.cfg.new_note = Some(name);
                    state.cfg.new_note_error = true;
                }
            }
        }
    }
    let view = match state.base().and_then(|b| b.views.get(state.view)) {
        Some(v) => v.clone(),
        None => base.views[0].clone(),
    };
    let view_ix = if state.base().is_some_and(|b| state.view < b.views.len()) { state.view } else { 0 };
    let view = &view;
    if o.status && view.is_foreign() {
        ui.label(RichText::new(fill(&o.texts.foreign_view, &[("kind", view.kind.clone())])).color(ui.visuals().weak_text_color()));
    }
    let Some(result) = state.result.as_ref().filter(|r| r.0 == view_ix).map(|r| r.4.clone()) else {
        ui.label(RichText::new(&o.texts.loading).color(ui.visuals().weak_text_color()));
        return;
    };
    if o.status {
        let shown = result.row_count();
        let mut line = fill(&o.texts.count, &[("n", shown.to_string()), ("total", result.total.to_string())]);
        if shown != result.total {
            line = format!("{line} ({shown} / {})", result.total);
        }
        ui.label(RichText::new(line).color(ui.visuals().weak_text_color()));
        if result.excluded_by_error > 0 {
            ui.label(RichText::new(fill(&o.texts.excluded, &[("n", result.excluded_by_error.to_string())])).color(ui.visuals().error_fg_color));
        }
        for e in result.errors.iter().take(3) {
            ui.label(RichText::new(e).color(ui.visuals().error_fg_color)).on_hover_text(e);
        }
        if result.errors.len() > 3 {
            ui.label(RichText::new(format!("+ {}", result.errors.len() - 3)).color(ui.visuals().error_fg_color));
        }
    }
    if result.row_count() == 0 {
        ui.label(RichText::new(&o.texts.no_rows).color(ui.visuals().weak_text_color()));
        return;
    }
    match view.drawn_as() {
        ViewKind::Table => draw_table(ui, state, view_ix, &result, o, out),
        ViewKind::Cards => draw_cards(ui, &result, o, out),
        ViewKind::List => draw_list(ui, &result, o, out),
    }
}

fn group_label(g: &ResultGroup, o: &BaseViewOptions) -> String {
    let l = g.label.clone().unwrap_or_default();
    if l.is_empty() { o.texts.empty_group.clone() } else { l }
}

const GROUP_PREFIX: char = '\u{1}';

fn draw_table(ui: &mut Ui, state: &mut BaseViewState, view_ix: usize, result: &Arc<ViewResult>, o: &BaseViewOptions, out: &mut BaseViewOutput) {
    let columns: Vec<GridColumn> = result
        .columns
        .iter()
        .map(|c| {
            let mut g = GridColumn::new(&c.id, &c.title);
            g.ty = if c.numeric { DataType::Number } else { DataType::Text };
            if let Some(w) = c.width {
                g.width = w;
            }
            // the text and the numbers are edited in the cell; the other types have their own editor
            g.editable = c.editable && o.editable && matches!(c.ptype, PropType::Text | PropType::Number);
            g.custom = true;
            g
        })
        .collect();
    let grouped = result.groups.iter().any(|g| g.label.is_some());
    let mut rows: Vec<GridRow> = vec![];
    let mut error_cells: HashSet<(String, usize)> = HashSet::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for g in &result.groups {
        if grouped {
            let label = group_label(g, o);
            let mut cells = vec![String::new(); columns.len()];
            cells[0] = label.clone();
            counts.insert(label.clone(), g.rows.len());
            rows.push(GridRow { id: format!("{GROUP_PREFIX}{label}"), cells, readonly: true, ..Default::default() });
            if state.collapsed.contains(&label) {
                continue;
            }
        }
        for r in &g.rows {
            let id = r.path.to_string_lossy().into_owned();
            for (c, cell) in r.cells.iter().enumerate() {
                if cell.error {
                    error_cells.insert((id.clone(), c));
                }
            }
            rows.push(GridRow { id, cells: r.cells.iter().map(|c| c.text.clone()).collect(), readonly: false, ..Default::default() });
        }
    }
    let options = GridOptions {
        header: pyegui_widgets::columns::HeaderOptions { resizable: true, pinnable: false, reorderable: false, filterable: false, drag_out: false, grow_left: false, tinted: false, settings: false },
        multi_select: false,
        sortable: false,
        keep_order: true,
        id: format!("{}-{view_ix}", o.id),
        max_height: o.max_height,
        ..Default::default()
    };
    let look = pyegui_style::grid_style::look(ui.visuals());
    let mut opens: Vec<PathBuf> = vec![];
    let keys: Vec<String> = columns.iter().map(|c| c.key.clone()).collect();
    let link_keys: HashSet<&str> = result.columns.iter().filter(|c| c.link).map(|c| c.id.as_str()).collect();
    let collapsed = state.collapsed.clone();
    let by_id: HashMap<String, &ResultRow> = result.groups.iter().flat_map(|g| g.rows.iter()).map(|r| (r.path.to_string_lossy().into_owned(), r)).collect();
    let mut pending: Vec<(String, usize, frontmatter::Value)> = vec![];
    let mut open_editor: Option<(String, usize, egui::Rect)> = None;
    let editable_ui = o.editable;
    let grid_state = state.grids.entry(view_ix).or_insert_with(|| GridState::new(""));
    let mut cell = |ui: &mut Ui, row: &GridRow, column: &GridColumn, rect: egui::Rect| -> bool {
        let first = keys.first().is_some_and(|k| *k == column.key);
        if let Some(label) = row.id.strip_prefix(GROUP_PREFIX) {
            if first {
                let painter = ui.painter().with_clip_rect(rect);
                let hovered = ui.ctx().pointer_hover_pos().is_some_and(|p| rect.contains(p));
                grid::draw_chevron(&painter, egui::pos2(rect.left() + 14.0, rect.center().y), !collapsed.contains(label), &look, hovered);
                let text = format!("{label} ({})", counts.get(label).copied().unwrap_or(0));
                painter.text(egui::pos2(rect.left() + 28.0, rect.center().y), Align2::LEFT_CENTER, text, TextStyle::Body.resolve(ui.style()), ui.visuals().strong_text_color());
            }
            return true;
        }
        let c = keys.iter().position(|k| *k == column.key).unwrap_or(0);
        let text = row.cells.get(c).map_or("", |s| s.as_str());
        if error_cells.contains(&(row.id.clone(), c)) {
            let painter = ui.painter().with_clip_rect(rect);
            painter.text(egui::pos2(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, text, TextStyle::Body.resolve(ui.style()), ui.visuals().error_fg_color);
            return true;
        }
        if link_keys.contains(column.key.as_str()) {
            let response = ui.interact(rect, egui::Id::new(("pyegui-base-link", &row.id, &column.key)), Sense::click());
            let color = ui.visuals().hyperlink_color;
            let font = TextStyle::Body.resolve(ui.style());
            let painter = ui.painter().with_clip_rect(rect);
            let pos = egui::pos2(rect.left() + 8.0, rect.center().y);
            let galley = painter.layout_no_wrap(text.to_owned(), font, color);
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                let y = pos.y + galley.size().y / 2.0;
                painter.hline(pos.x..=pos.x + galley.size().x, y, egui::Stroke::new(1.0, color));
            }
            painter.galley(egui::pos2(pos.x, pos.y - galley.size().y / 2.0), galley, color);
            if response.clicked() {
                opens.push(PathBuf::from(&row.id));
            }
            return true;
        }
        if editable_ui {
            let col = result.columns.get(c);
            let cell = by_id.get(row.id.as_str()).and_then(|r| r.cells.get(c));
            if let (Some(col), Some(cell)) = (col, cell) {
                if let (true, Some(current)) = (col.editable, &cell.edit) {
                    match col.ptype {
                        PropType::Checkbox => {
                            let mut checked = matches!(current, frontmatter::Value::Bool(true));
                            let h = ui.spacing().interact_size.y.min(rect.height());
                            let spot = egui::Rect::from_min_size(egui::pos2(rect.left() + 8.0, rect.center().y - h / 2.0), egui::vec2(h, h));
                            if ui.put(spot, egui::Checkbox::without_text(&mut checked)).changed() {
                                pending.push((row.id.clone(), c, frontmatter::Value::Bool(checked)));
                            }
                            return true;
                        }
                        PropType::Date | PropType::DateTime => {
                            let text = current.to_text();
                            let date = text.get(..10).and_then(|d| d.parse::<jiff::civil::Date>().ok());
                            let mut day = date.unwrap_or_else(|| {
                                let t = chrono::Local::now().date_naive();
                                jiff::civil::Date::new(chrono::Datelike::year(&t) as i16, chrono::Datelike::month(&t) as i8, chrono::Datelike::day(&t) as i8).unwrap_or_default()
                            });
                            let spot = rect.shrink2(egui::vec2(4.0, 1.0));
                            let salt = format!("base-date-{}-{c}", row.id);
                            let r = ui.put(spot, egui_extras::DatePickerButton::new(&mut day).id_salt(&salt).show_icon(false));
                            if r.changed() {
                                let day = format!("{:04}-{:02}-{:02}", day.year(), day.month(), day.day());
                                let value = if col.ptype == PropType::DateTime {
                                    let rest = text.get(10..).filter(|r| r.len() >= 6).unwrap_or("T00:00");
                                    frontmatter::Value::DateTime(format!("{day}{rest}"))
                                } else {
                                    frontmatter::Value::Date(day)
                                };
                                pending.push((row.id.clone(), c, value));
                            }
                            return true;
                        }
                        t if t.is_list() => {
                            let r = ui.interact(rect, egui::Id::new(("base-list-cell", &row.id, c)), Sense::click());
                            if r.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                            }
                            if r.clicked() {
                                open_editor = Some((row.id.clone(), c, rect));
                            }
                            return false;
                        }
                        _ => {}
                    }
                }
            }
        }
        false
    };
    let grid_out = grid::show(ui, grid_state, &columns, &rows, &options, &mut cell, &mut |_, _| {});
    drop(cell);
    drop(by_id);

    // the editors of the cells: what was done in them (a box ticked, a date chosen) and the chips of a list
    for (row_id, c, value) in pending {
        push_change(state, view_ix, result, &row_id, c, value, out);
    }
    if let Some((row, col, anchor)) = open_editor {
        state.editor = Some(ListEditor { row, col, buffer: String::new(), anchor, fresh: true });
    }
    show_list_editor(ui, state, view_ix, o, out);

    // a click on a group folds it
    if let Some(id) = &grid_out.clicked {
        if let Some(label) = id.strip_prefix(GROUP_PREFIX) {
            if !state.collapsed.remove(label) {
                state.collapsed.insert(label.to_owned());
            }
            ui.ctx().request_repaint();
        }
    }
    for p in opens {
        out.opens.push(open_of(&p));
    }
    for id in &grid_out.activated {
        if !id.starts_with(GROUP_PREFIX) {
            let open = open_of(Path::new(id));
            if !out.opens.contains(&open) {
                out.opens.push(open);
            }
        }
    }
    if let Some((row_id, col_key, text)) = grid_out.edited {
        if o.editable {
            apply_edit(state, view_ix, result, &row_id, &col_key, &text, out);
        }
    }
}

/// A cell given a new value by an editor (a box, a date, the chips): a change if it is not the value the cell had
fn push_change(state: &mut BaseViewState, view_ix: usize, result: &Arc<ViewResult>, row_id: &str, c: usize, value: frontmatter::Value, out: &mut BaseViewOutput) {
    let Some(row) = result.groups.iter().flat_map(|g| g.rows.iter()).find(|r| r.path.to_string_lossy() == row_id) else { return };
    let Some(col) = result.columns.get(c) else { return };
    let Some(current) = row.cells.get(c).and_then(|cell| cell.edit.as_ref()) else { return };
    if value == *current {
        return;
    }
    let key = col.id.strip_prefix("note.").unwrap_or(&col.id).to_owned();
    out.changes.push(CellChange { path: row.path.clone(), key, value: value.clone(), previous: current.clone() });
    // the cell shows the new value at once, and the next evaluation reads it from the file
    if let Some(r) = state.result.as_mut().filter(|r| r.0 == view_ix) {
        let shared = Arc::make_mut(&mut r.4);
        if let Some(target) = shared.groups.iter_mut().flat_map(|g| g.rows.iter_mut()).find(|r| r.path == row.path) {
            target.cells[c].text = value.to_text();
            target.cells[c].edit = Some(value);
        }
    }
    state.force = true;
}

/// An edit of the grid (a text typed in a cell), turned into a change (or not)
fn apply_edit(state: &mut BaseViewState, view_ix: usize, result: &Arc<ViewResult>, row_id: &str, col_key: &str, text: &str, out: &mut BaseViewOutput) {
    let Some(c) = result.columns.iter().position(|c| c.id == col_key) else { return };
    let Some(row) = result.groups.iter().flat_map(|g| g.rows.iter()).find(|r| r.path.to_string_lossy() == row_id) else { return };
    let key = col_key.strip_prefix("note.").unwrap_or(col_key).to_owned();
    let reject = |out: &mut BaseViewOutput, reason: String| out.rejected.push(Rejected { path: row.path.clone(), key: key.clone(), text: text.to_owned(), reason });
    let cell = &row.cells[c];
    let Some(current) = &cell.edit else {
        reject(out, "this cell cannot be edited".to_owned());
        return;
    };
    let types = frontmatter::find_vault(&row.path).map(|v| frontmatter::read_types(&v)).unwrap_or_default();
    let ty = frontmatter::type_of(&types, &key, current);
    match base::value_from_edit(current, text, ty) {
        Ok(None) => {}
        Err(reason) => reject(out, reason),
        Ok(Some(value)) => push_change(state, view_ix, result, row_id, c, value, out),
    }
}

/// The chips of the list of the cell that was clicked, in a popup under it
fn show_list_editor(ui: &mut Ui, state: &mut BaseViewState, view_ix: usize, o: &BaseViewOptions, out: &mut BaseViewOutput) {
    let Some(ed) = state.editor.as_ref() else { return };
    let (row_id, col, anchor, fresh) = (ed.row.clone(), ed.col, ed.anchor, ed.fresh);
    let Some(result) = state.result.as_ref().filter(|r| r.0 == view_ix).map(|r| r.4.clone()) else {
        state.editor = None;
        return;
    };
    let current = result.groups.iter().flat_map(|g| g.rows.iter()).find(|r| r.path.to_string_lossy() == row_id).and_then(|r| r.cells.get(col)).and_then(|c| c.edit.clone());
    let Some(current) = current else {
        state.editor = None;
        return;
    };
    let items = current.to_list();
    let id = egui::Id::new(("pyegui-base-list-editor", &o.id));
    let mut buffer = state.editor.as_mut().map(|e| std::mem::take(&mut e.buffer)).unwrap_or_default();
    let mut changed = None;
    let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(anchor.left_bottom()).constrain(true).show(ui.ctx(), |ui| {
        Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_min_width(anchor.width().max(220.0));
            changed = chips_edit(ui, id, &items, &mut buffer, &o.texts.add_item_hint, &o.texts.remove_item);
        });
    });
    let inside = ui.ctx().pointer_interact_pos().is_some_and(|p| area.response.rect.contains(p));
    let outside = ui.input(|i| i.pointer.any_pressed()) && !fresh && !inside;
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if let Some(e) = state.editor.as_mut() {
        e.buffer = buffer;
        e.fresh = false;
    }
    if let Some(v) = changed {
        push_change(state, view_ix, &result, &row_id, col, frontmatter::Value::List(v), out);
    }
    if outside || escape {
        state.editor = None;
    }
}

fn cells_to_show<'a>(result: &'a ViewResult, row: &'a ResultRow) -> Vec<(&'a str, &'a str, bool)> {
    result.columns.iter().zip(&row.cells).filter(|(c, cell)| !c.link && !cell.text.is_empty()).map(|(c, cell)| (c.title.as_str(), cell.text.as_str(), cell.error)).collect()
}

fn draw_cards(ui: &mut Ui, result: &Arc<ViewResult>, o: &BaseViewOptions, out: &mut BaseViewOutput) {
    ScrollArea::vertical().id_salt(("base-cards", &o.id)).max_height(o.max_height.unwrap_or(f32::INFINITY)).auto_shrink([false, true]).show(ui, |ui| {
        for g in &result.groups {
            if g.label.is_some() {
                ui.strong(group_label(g, o));
            }
            ui.horizontal_wrapped(|ui| {
                for r in &g.rows {
                    Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(o.card_width);
                        if ui.link(&r.name).clicked() {
                            out.opens.push(open_of(&r.path));
                        }
                        for (title, text, error) in cells_to_show(result, r) {
                            let color = if error { ui.visuals().error_fg_color } else { ui.visuals().text_color() };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(format!("{title}:")).color(ui.visuals().weak_text_color()));
                                ui.label(RichText::new(text).color(color));
                            });
                        }
                    });
                }
            });
        }
    });
}

fn draw_list(ui: &mut Ui, result: &Arc<ViewResult>, o: &BaseViewOptions, out: &mut BaseViewOutput) {
    ScrollArea::vertical().id_salt(("base-list", &o.id)).max_height(o.max_height.unwrap_or(f32::INFINITY)).auto_shrink([false, true]).show(ui, |ui| {
        for g in &result.groups {
            if g.label.is_some() {
                ui.strong(group_label(g, o));
            }
            for r in &g.rows {
                ui.horizontal_wrapped(|ui| {
                    ui.label("•");
                    if ui.link(&r.name).clicked() {
                        out.opens.push(open_of(&r.path));
                    }
                    let rest: Vec<String> = cells_to_show(result, r).into_iter().map(|(_, text, _)| text.to_owned()).collect();
                    if !rest.is_empty() {
                        ui.label(RichText::new(rest.join(" · ")).color(ui.visuals().weak_text_color()));
                    }
                });
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn vault(name: &str) -> (PathBuf, VaultIndex, PathBuf) {
        let root = std::env::temp_dir().join(format!("pyegui-baseview-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(".obsidian")).unwrap();
        fs::write(root.join("a.md"), "---\nstatus: open\ntags: [task, x]\ntest: [one, two]\n---\nbody\n").unwrap();
        fs::write(root.join("b.md"), "---\nstatus: done\ntags:\n  - task\n---\n").unwrap();
        let base = root.join("t.base");
        fs::write(&base, "views:\n  - type: table\n    name: T\n    order: [file.name, status, tags, test]\n  - type: cards\n    name: C\n    order: [file.name, status]\n    groupBy:\n      property: status\n  - type: list\n    name: L\n    order: [file.name]\n  - type: tasknotesKanban\n    name: K\n    order: [file.name]\n").unwrap();
        let index = VaultIndex::scan(&root);
        (root, index, base)
    }

    fn frame(ctx: &egui::Context, state: &mut BaseViewState, base: &Path, index: &VaultIndex, o: &BaseViewOptions, time: f64, events: Vec<egui::Event>) -> BaseViewOutput {
        let mut out = BaseViewOutput::default();
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 500.0))), events, time: Some(time), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            out = base_view(ui, state, base, None, index, o);
        });
        output.textures_delta.clear();
        out
    }

    fn wait_for_result(ctx: &egui::Context, state: &mut BaseViewState, base: &Path, index: &VaultIndex, o: &BaseViewOptions) -> BaseViewOutput {
        let mut last = BaseViewOutput::default();
        for n in 0..400 {
            last = frame(ctx, state, base, index, o, n as f64 * 0.1, vec![]);
            if state.result().is_some() {
                // one more frame draws it
                return frame(ctx, state, base, index, o, n as f64 * 0.1 + 0.05, vec![]);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        last
    }

    #[test]
    fn every_kind_of_view_draws_and_nothing_is_changed_without_an_edit() {
        let (root, index, base) = vault("draw");
        let ctx = egui::Context::default();
        let o = BaseViewOptions::new("t");
        for view in 0..4 {
            let mut state = BaseViewState::new();
            state.view = view;
            let first = frame(&ctx, &mut state, &base, &index, &o, 0.0, vec![]);
            assert!(first.changes.is_empty() && first.opens.is_empty() && first.rejected.is_empty());
            let out = wait_for_result(&ctx, &mut state, &base, &index, &o);
            assert_eq!(out.view, view);
            assert!(out.changes.is_empty() && out.opens.is_empty() && out.rejected.is_empty() && out.config.is_empty() && out.create.is_none(), "view {view}: {out:?}");
            let result = state.result().expect("result");
            assert_eq!(result.row_count(), 2);
            // more frames, and a re-layout at another size: still nothing
            for n in 0..5 {
                let out = frame(&ctx, &mut state, &base, &index, &o, 10.0 + n as f64, vec![]);
                assert!(out.changes.is_empty() && out.rejected.is_empty());
            }
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_missing_or_broken_base_is_a_message() {
        let (root, index, _) = vault("broken");
        let ctx = egui::Context::default();
        let o = BaseViewOptions::new("t");
        let mut state = BaseViewState::new();
        let out = frame(&ctx, &mut state, &root.join("nope.base"), &index, &o, 0.0, vec![]);
        assert!(out.error.is_some());
        fs::write(root.join("bad.base"), "views: [").unwrap();
        let mut state = BaseViewState::new();
        let out = frame(&ctx, &mut state, &root.join("bad.base"), &index, &o, 0.0, vec![]);
        assert!(out.error.unwrap().contains("YAML"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_edit_makes_a_change_only_when_the_text_differs() {
        let (root, index, base) = vault("edit");
        let ctx = egui::Context::default();
        let o = BaseViewOptions::new("t");
        let mut state = BaseViewState::new();
        let _ = wait_for_result(&ctx, &mut state, &base, &index, &o);
        let result = state.result.as_ref().unwrap().4.clone();
        let a = root.join("a.md").to_string_lossy().into_owned();
        let mut out = BaseViewOutput::default();
        // the editor of the `test` list is left with the text it started with
        apply_edit(&mut state, 0, &result, &a, "test", "one, two", &mut out);
        apply_edit(&mut state, 0, &result, &a, "tags", "task, x", &mut out);
        apply_edit(&mut state, 0, &result, &a, "status", "open", &mut out);
        assert!(out.changes.is_empty() && out.rejected.is_empty(), "{out:?}");
        // a real edit
        apply_edit(&mut state, 0, &result, &a, "test", "one, three", &mut out);
        assert_eq!(out.changes.len(), 1);
        assert_eq!(out.changes[0].value, frontmatter::Value::List(vec!["one".into(), "three".into()]));
        assert_eq!(out.changes[0].key, "test");
        // the change gives the edit for `frontmatter::apply`, which touches nothing else
        let text = fs::read_to_string(root.join("a.md")).unwrap();
        let written = frontmatter::apply(&text, &[out.changes[0].edit()]).unwrap();
        assert!(written.contains("tags: [task, x]") && written.contains("status: open") && written.ends_with("body\n"), "{written}");
        // a file name cannot be edited
        let mut out = BaseViewOutput::default();
        apply_edit(&mut state, 0, &result, &a, "file.name", "z", &mut out);
        assert!(out.changes.is_empty());
        assert_eq!(out.rejected.len(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_config_edit_shows_at_once_and_is_returned_once() {
        let (root, index, base) = vault("config");
        let ctx = egui::Context::default();
        let o = BaseViewOptions::new("t");
        let mut state = BaseViewState::new();
        let _ = wait_for_result(&ctx, &mut state, &base, &index, &o);
        assert_eq!(state.result().unwrap().columns.len(), 4);
        let arc = Arc::new(state.base().unwrap().clone());
        let mut out = BaseViewOutput::default();
        let edit = BaseEdit::SetOrder { view: 0, order: vec!["file.name".into(), "status".into()] };
        apply_config(&mut state, &ctx, &arc, vec![edit.clone(), BaseEdit::SetLimit { view: 9, limit: None }], &mut out);
        // the edit that cannot be applied is not returned
        assert_eq!(out.config, vec![edit]);
        assert_eq!(state.base().unwrap().views[0].order, ["file.name", "status"]);
        // the view follows the model before the file is written, and later frames return nothing
        let mut later = BaseViewOutput::default();
        for n in 0..300 {
            later = frame(&ctx, &mut state, &base, &index, &o, 50.0 + n as f64 * 0.1, vec![]);
            assert!(later.config.is_empty() && later.changes.is_empty());
            if state.result().is_some_and(|r| r.columns.len() == 2) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(later.config.is_empty());
        assert_eq!(state.result().unwrap().columns.len(), 2);
        // adding a view selects it
        let arc = Arc::new(state.base().unwrap().clone());
        let mut out = BaseViewOutput::default();
        apply_config(&mut state, &ctx, &arc, vec![BaseEdit::AddView { kind: "table".into(), name: "N".into() }], &mut out);
        assert_eq!(state.view, 4);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_editors_of_the_cells_give_a_change_only_for_another_value() {
        use frontmatter::Value;
        let (root, index, base) = vault("editors");
        let ctx = egui::Context::default();
        let o = BaseViewOptions::new("t");
        let mut state = BaseViewState::new();
        let _ = wait_for_result(&ctx, &mut state, &base, &index, &o);
        let result = state.result.as_ref().unwrap().4.clone();
        let a = root.join("a.md").to_string_lossy().into_owned();
        let mut out = BaseViewOutput::default();
        let col = result.columns.iter().position(|c| c.id == "test").unwrap();
        // the chips give the list they were given: nothing
        push_change(&mut state, 0, &result, &a, col, Value::List(vec!["one".into(), "two".into()]), &mut out);
        assert!(out.changes.is_empty());
        // a chip removed
        push_change(&mut state, 0, &result, &a, col, Value::List(vec!["one".into()]), &mut out);
        assert_eq!(out.changes.len(), 1);
        assert_eq!(out.changes[0].previous, Value::List(vec!["one".into(), "two".into()]));
        assert_eq!(out.changes[0].value, Value::List(vec!["one".into()]));
        // the cell shows it, so the same value again is not a change
        let shown = state.result.as_ref().unwrap().4.clone();
        push_change(&mut state, 0, &shown, &a, col, Value::List(vec!["one".into()]), &mut out);
        assert_eq!(out.changes.len(), 1);
        // a file name has no editor
        push_change(&mut state, 0, &result, &a, 0, Value::Text("x".into()), &mut out);
        assert_eq!(out.changes.len(), 1);
        let _ = fs::remove_dir_all(root);
    }
}
