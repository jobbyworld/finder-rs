//! A `.vues` file in the viewer: the view of the core (`pyegui_notes::vues_view`), the query of the file on `tags.db`
//! and what the person changed in the views.
//!
//! * The query: `vues_query::compile` gives the SQL, run on the connection of the store (read), the rows get their meta
//!   values (own, else the nearest folder above) and their tags (own, folders above, parent tags) from two maps loaded
//!   once per query, then `Query::finish` applies the residual filter, the sort and the limit. It is built again when the
//!   text of the file, the view, the store (our writes, `PRAGMA data_version` for the others) change.
//! * The writes: cells to `meta_values` (source `user`), tag moves to `items`, configuration to the file through the
//!   guarded write of the bases. A refusal is a line above the view.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use pyegui_notes::meta::{MetaDef, MetaType};
use pyegui_notes::note_view::OpenRequest;
use pyegui_notes::vues::{self, Vues};
use pyegui_notes::vues_query::{self, compile, Ctx, Evaluator, Param, RowData, TagNode};
use pyegui_notes::vues_table::VuesTexts;
use pyegui_notes::vues_view::{vues_view, VuesMode, VuesViewInput, VuesViewState};
use rusqlite::types::Value;

use crate::model::NoteMode;
use crate::tagstore::{key, TagStore};
use crate::viewer::{leave_source, source_ui, Source};

const MESSAGE_SECONDS: f32 = 8.0;
/// the rows are read again at most this often when another program writes the database
const REQUERY_EVERY: Duration = Duration::from_millis(600);

/// What the query gave
struct Built {
    rows: Vec<RowData>,
    total: usize,
    ev: Evaluator,
    errors: Vec<String>,
    defs: Vec<MetaDef>,
    tags: Vec<TagNode>,
    /// the key it was built for: (hash of the text, view, version of the store, data_version of the database)
    key: (u64, usize, u64, i64),
    at: Instant,
    /// grows at each build: the views redraw their caches when it changes
    version: u64,
}

pub struct VuesBody {
    pub(crate) state: VuesViewState,
    pub(crate) message: Option<(String, Instant)>,
    pub(crate) path: PathBuf,
    text: String,
    /// Vue (Render) or Source
    pub(crate) mode: NoteMode,
    /// the text of the Source mode: kept while it holds typing that is not saved
    pub(crate) source: Option<Source>,
    store: Option<TagStore>,
    built: Option<Built>,
    builds: u64,
    texts: VuesTexts,
    /// the database was written by a change of the views: the app's own caches are stale
    pub(crate) written: bool,
    /// the items selected in the view (a table, a calendar or a kanban), told to the panes
    pub(crate) selection: Vec<PathBuf>,
    /// modification time of the file at the last look, and when it was looked at (an embedded `.vues` has no watcher)
    seen: Option<(Option<std::time::SystemTime>, Instant)>,
}

impl Drop for VuesBody {
    fn drop(&mut self) {
        if let Some(line) = self.leave() {
            crate::viewer::push_left(line);
        }
    }
}

fn hash_text(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

impl VuesBody {
    pub fn new(path: &Path) -> VuesBody {
        VuesBody::with_store(path, TagStore::open(None).ok())
    }

    pub fn with_store(path: &Path, store: Option<TagStore>) -> VuesBody {
        VuesBody {
            state: VuesViewState::new(),
            message: None,
            path: path.to_path_buf(),
            mode: NoteMode::Render,
            source: None,
            text: std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n"),
            store,
            built: None,
            builds: 0,
            texts: VuesTexts::default(),
            written: false,
            selection: Vec::new(),
            seen: None,
        }
    }

    /// The file changed on the disk (the Source shows it unless it holds typing)
    pub fn reload(&mut self) {
        if let Ok(raw) = std::fs::read_to_string(&self.path) {
            self.text = raw.replace("\r\n", "\n");
        }
        if let Some(s) = self.source.as_mut().filter(|s| !s.dirty()) {
            s.reload(&self.path);
        }
    }

    /// The mode asked in the topbar: typing that is not saved stays in the Source
    pub fn set_mode(&mut self, wanted: NoteMode) {
        let wanted = if wanted == NoteMode::Source { NoteMode::Source } else { NoteMode::Render };
        if wanted == self.mode {
            return;
        }
        self.mode = wanted;
        if wanted == NoteMode::Source {
            if self.source.is_none() {
                self.source = Source::open(&self.path);
            }
        } else if self.source.as_ref().is_some_and(|s| !s.dirty()) {
            self.source = None;
        }
    }

    /// The Source is left (the viewer closes, the app quits): see `viewer::leave_source`
    pub fn leave(&mut self) -> Option<String> {
        leave_source(&mut self.source, &self.path)
    }

    /// The file is read again when its modification time changed (looked at once a second)
    fn reload_if_changed(&mut self) {
        let modified = || std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        match self.seen {
            Some((_, at)) if at.elapsed() < Duration::from_secs(1) => {}
            Some((was, _)) => {
                let now = modified();
                if now != was {
                    self.reload();
                }
                self.seen = Some((now, Instant::now()));
            }
            None => self.seen = Some((modified(), Instant::now())),
        }
    }

    fn data_version(&self) -> i64 {
        self.store.as_ref().and_then(|s| s.db.query_row("PRAGMA data_version", [], |r| r.get(0)).ok()).unwrap_or(0)
    }

    /// Builds the query again when what it depends on changed
    fn refresh(&mut self, ctx: &egui::Context) {
        let wanted = (hash_text(&self.text), self.state.view, self.store.as_ref().map_or(0, |s| s.version), self.data_version());
        if let Some(b) = &self.built {
            if b.key == wanted {
                return;
            }
            // only another program wrote the database: not at every frame while it indexes
            if b.key.0 == wanted.0 && b.key.1 == wanted.1 && b.key.2 == wanted.2 && b.at.elapsed() < REQUERY_EVERY {
                ctx.request_repaint_after(REQUERY_EVERY);
                return;
            }
        }
        self.builds += 1;
        self.built = Some(self.build(wanted));
    }

    fn build(&self, key_of: (u64, usize, u64, i64)) -> Built {
        let mut built = Built {
            rows: vec![],
            total: 0,
            ev: Evaluator::new(&Vues::default(), &empty_ctx(&[], &[], &self.path)),
            errors: vec![],
            defs: vec![],
            tags: vec![],
            key: key_of,
            at: Instant::now(),
            version: self.builds,
        };
        let Some(store) = &self.store else {
            built.errors.push("Base des étiquettes introuvable".into());
            return built;
        };
        let vues = match Vues::parse(&self.text) {
            Ok(v) => v,
            Err(_) => return built, // the view shows the error of the file
        };
        built.defs = store.meta_defs();
        built.tags = store.all().into_iter().map(|t| TagNode { id: t.id, name: t.name, parent: t.parent }).collect();
        let dir = self.path.parent().map(Path::to_path_buf).unwrap_or_default();
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
        let roots: Vec<String> = vues.resolve_roots(&dir, home.as_deref()).iter().map(|r| key(r)).collect();
        let ctx = Ctx {
            file: &self.path,
            roots,
            sep: std::path::MAIN_SEPARATOR,
            fold_paths: cfg!(windows),
            defs: &built.defs,
            tags: &built.tags,
            now: chrono::Local::now().naive_local(),
            force_residual: false,
        };
        let query = compile(&vues, self.state.view, &ctx);
        built.errors = query.errors.clone();
        let rows = match run(store, &query, &ctx) {
            Ok(rows) => rows,
            Err(e) => {
                built.errors.push(format!("Requête refusée : {e}"));
                vec![]
            }
        };
        let ev = Evaluator::new(&vues, &ctx);
        let done = query.finish(rows, &ev);
        built.errors.extend(done.errors);
        built.total = done.total;
        built.rows = done.rows;
        built.ev = ev;
        built
    }
}

fn empty_ctx<'a>(defs: &'a [MetaDef], tags: &'a [TagNode], file: &'a Path) -> Ctx<'a> {
    Ctx { file, roots: vec![], sep: std::path::MAIN_SEPARATOR, fold_paths: false, defs, tags, now: chrono::Local::now().naive_local(), force_residual: false }
}

fn to_value(p: &Param) -> Value {
    match p {
        Param::Null => Value::Null,
        Param::Int(i) => Value::Integer(*i),
        Param::Real(r) => Value::Real(*r),
        Param::Text(t) => Value::Text(t.clone()),
    }
}

fn to_param(v: Value) -> Param {
    match v {
        Value::Integer(i) => Param::Int(i),
        Value::Real(r) => Param::Real(r),
        Value::Text(t) => Param::Text(t),
        _ => Param::Null,
    }
}

/// The folder and then every folder above a stored path, the path first
fn ancestors(path: &str, sep: char) -> Vec<&str> {
    let mut out = vec![path];
    let mut p = path;
    while let Some((up, _)) = p.rsplit_once(sep) {
        if up.is_empty() {
            break;
        }
        out.push(up);
        p = up;
    }
    out
}

/// Runs the query and fills the metas and the tags of the rows (the two tables are read once)
fn run(store: &TagStore, q: &vues_query::Query, ctx: &Ctx) -> Result<Vec<RowData>, String> {
    let mut statement = store.db.prepare(&q.sql).map_err(|e| e.to_string())?;
    let columns = vues_query::SELECT_COLUMNS.len();
    let raw: Vec<Vec<Param>> = statement
        .query_map(rusqlite::params_from_iter(q.params.iter().map(to_value)), |r| (0..columns).map(|i| r.get::<_, Value>(i).map(to_param)).collect())
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let mut values: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    if let Ok(mut s) = store.db.prepare("SELECT path, def_id, value FROM meta_values") {
        if let Ok(rows) = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))) {
            for (path, def, value) in rows.flatten() {
                values.entry(path).or_default().push((def, value));
            }
        }
    }
    let mut items: HashMap<String, Vec<i64>> = HashMap::new();
    if let Ok(mut s) = store.db.prepare("SELECT path, tag_id FROM items") {
        if let Ok(rows) = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
            for (path, tag) in rows.flatten() {
                items.entry(path).or_default().push(tag);
            }
        }
    }
    let tag_paths: HashMap<i64, String> = ctx.tags.iter().filter_map(|t| Some((t.id, ctx.tag_path(t.id)?))).collect();
    let parent_of: HashMap<i64, Option<i64>> = ctx.tags.iter().map(|t| (t.id, t.parent)).collect();
    let mut out = Vec::with_capacity(raw.len());
    for cols in raw {
        let Some(mut row) = RowData::from_columns(&cols) else { continue };
        let above = ancestors(&row.path, ctx.sep);
        for d in ctx.defs {
            if d.ty == MetaType::Formula {
                row.metas.push((d.name.clone(), pyegui_notes::base_expr::V::Str(row.name.clone())));
                continue;
            }
            let found = above.iter().find_map(|a| values.get(*a).and_then(|v| v.iter().find(|(id, _)| *id == d.id)).map(|(_, t)| t));
            row.metas.push((d.name.clone(), found.map_or(pyegui_notes::base_expr::V::Null, |t| vues_query::meta_value(d, t))));
        }
        row.own_tags = items.get(&row.path).into_iter().flatten().filter_map(|i| tag_paths.get(i).cloned()).collect();
        let mut all: Vec<String> = vec![];
        for a in &above {
            for id in items.get(*a).into_iter().flatten() {
                let mut at = Some(*id);
                let mut guard = 0;
                while let Some(i) = at {
                    if let Some(p) = tag_paths.get(&i) {
                        if !all.contains(p) {
                            all.push(p.clone());
                        }
                    }
                    guard += 1;
                    at = if guard > 64 { None } else { parent_of.get(&i).copied().flatten() };
                }
            }
        }
        row.tags = all;
        out.push(row);
    }
    Ok(out)
}

/// Draws the `.vues` and applies what the person changed. The opened paths go to `opens`
pub fn show(b: &mut VuesBody, ui: &mut egui::Ui, opens: &mut Vec<OpenRequest>) {
    show_in(b, ui, opens, None, false)
}

/// `show` with a height for the view (`None`: what is left of the ui), for a `.vues` embedded in a note
/// `embedded`: the block is drawn in a note: read mode (no toolbar, no configuration, cells can be typed in) and a table
/// with no row is an empty page; false in the viewer (edit mode)
fn show_in(b: &mut VuesBody, ui: &mut egui::Ui, opens: &mut Vec<OpenRequest>, height: Option<f32>, embedded: bool) {
    if b.mode == NoteMode::Source && b.source.is_none() {
        b.source = Source::open(&b.path);
    }
    if b.mode == NoteMode::Source && b.source.is_some() {
        if source_ui(ui, &mut b.source, &mut b.message, &b.path) {
            b.reload(); // the view shows what was saved
        }
        return;
    }
    b.refresh(ui.ctx());
    if let Some((line, since)) = &b.message {
        if since.elapsed().as_secs_f32() < MESSAGE_SECONDS {
            ui.label(RichText::new(line).color(crate::app::ERROR_COLOR));
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        } else {
            b.message = None;
        }
    }
    let Some(built) = &b.built else { return };
    let id = format!("vues {}", b.path.display());
    // in a note the editor gives a short room to its embeds: the height asked is the one of the view, the note scrolls
    if embedded {
        if let Some(h) = height {
            ui.set_max_height(if h.is_finite() { h + 120.0 } else { 100_000.0 });
            // a fixed height is the height of the box, whatever the rows: only `auto` follows the content
            if h.is_finite() {
                ui.set_min_height(h);
            }
        }
    }
    let input = VuesViewInput {
        text: &b.text,
        rows: &built.rows,
        total: built.total,
        ev: &built.ev,
        defs: &built.defs,
        tags: &built.tags,
        version: built.version,
        now: chrono::Local::now().naive_local(),
        editable: true,
        id: &id,
        max_height: Some(height.unwrap_or_else(|| ui.available_height())),
        texts: &b.texts,
        errors: &built.errors,
        mode: if embedded { VuesMode::Read } else { VuesMode::Edit },
        empty_page: embedded,
    };
    let out = vues_view(ui, &mut b.state, &input);
    if let Some(s) = &out.selection {
        b.selection = s.iter().map(PathBuf::from).collect();
    }
    let mut lines = Vec::new();
    for r in &out.rejected {
        lines.push(if r.field.is_empty() { r.reason.clone() } else { format!("Valeur refusée pour « {} » : {}", r.field, r.reason) });
    }
    for p in &out.opened {
        let path = PathBuf::from(p);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        opens.push(OpenRequest { path: Some(path), name, heading: None, block: None });
    }
    if let Some(store) = b.store.as_mut() {
        for e in &out.edits {
            if let Some(def) = &e.new_def {
                if !store.update_meta(def) {
                    lines.push(format!("Propriété « {} » non modifiée", def.name));
                    continue;
                }
            }
            store.set_meta_value(Path::new(&e.path), e.def_id, e.value.as_deref());
            b.written = true;
        }
        for m in &out.tag_moves {
            for r in &m.remove {
                store.untag(Path::new(&m.path), *r);
            }
            if let Some(a) = m.add {
                store.tag(Path::new(&m.path), a);
            }
            b.written = true;
        }
        for e in &out.tag_edits {
            for added in &e.added {
                if let Some(id) = store.create_path(&TagStore::split_path(added)) {
                    store.tag(Path::new(&e.path), id);
                }
            }
            for removed in &e.removed {
                if let Some(id) = store.find_path(&TagStore::split_path(removed)) {
                    store.untag(Path::new(&e.path), id);
                }
            }
            b.written = true;
        }
    } else if !out.edits.is_empty() || !out.tag_moves.is_empty() || !out.tag_edits.is_empty() {
        lines.push("Base des étiquettes introuvable : rien n'est écrit".into());
    }
    if !out.config.is_empty() {
        let result = crate::basewrite::write_guarded(&b.path, |disk| match vues::apply(&disk.replace("\r\n", "\n"), &out.config) {
            Ok(new) if new == disk.replace("\r\n", "\n") => Ok(None),
            Ok(new) => Ok(Some(if disk.contains("\r\n") { new.replace('\n', "\r\n") } else { new })),
            Err(e) => Err(e.to_string()),
        });
        match result {
            Ok(_) => b.reload(),
            Err(line) => lines.push(line),
        }
    }
    if !lines.is_empty() {
        b.message = Some((lines.join(" ; "), Instant::now()));
    }
    if let Some(e) = out.error {
        let _ = e; // drawn by the view itself
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("finder-vues-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("v.vues");
        std::fs::write(&file, "version: 1\ntarget:\n  roots: [\".\"]\n  kind: files\nviews:\n  - type: table\n    name: T\n    order: [file.name, Statut]\n").unwrap();
        (dir, file)
    }

    fn frame(ctx: &egui::Context, body: &mut VuesBody, t: f64) -> Vec<OpenRequest> {
        let mut opens = vec![];
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), time: Some(t), ..Default::default() };
        let mut o = ctx.run_ui(raw, |ui| show(body, ui, &mut opens));
        o.textures_delta.clear();
        opens
    }

    #[test]
    fn a_vues_is_queried_with_metas_and_tags_and_draws_without_writing() {
        let (dir, file) = setup("draw");
        let mut store = TagStore::open(Some(Path::new(":memory:"))).unwrap();
        let a = dir.join("a.pdf");
        let sub = dir.join("sub");
        let b = sub.join("b.txt");
        for (p, is_dir) in [(&a, 0), (&sub, 1), (&b, 0)] {
            let k = key(p);
            let parent = key(p.parent().unwrap());
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            store.db.execute("INSERT INTO files (path, name, parent, is_dir, size, modified) VALUES (?, ?, ?, ?, 10, 1700000000.0)", rusqlite::params![k, name, parent, is_dir]).unwrap();
        }
        let def = store.create_meta("Statut", MetaType::Text).unwrap();
        store.set_meta_value(&sub, def, Some("Ouvert"));
        let tag = store.create("Client", "", None).unwrap();
        store.tag(&sub, tag);
        let before = std::fs::read_to_string(&file).unwrap();
        let mut body = VuesBody::with_store(&file, Some(store));
        let ctx = egui::Context::default();
        for n in 0..3 {
            frame(&ctx, &mut body, n as f64 * 0.1);
        }
        let built = body.built.as_ref().unwrap();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let mut names: Vec<&str> = built.rows.iter().map(|r| r.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["a.pdf", "b.txt"]);
        let row = built.rows.iter().find(|r| r.name == "b.txt").unwrap();
        // the value and the tag of the folder above are inherited
        assert!(row.metas.iter().any(|(n, v)| n == "Statut" && !matches!(v, pyegui_notes::base_expr::V::Null)), "{:?}", row.metas);
        assert_eq!(row.tags, ["Client"]);
        assert!(row.own_tags.is_empty());
        assert!(built.rows.iter().find(|r| r.name == "a.pdf").unwrap().tags.is_empty());
        // nothing was written, and the query was built once
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        assert!(!body.written && body.message.is_none());
        assert_eq!(body.builds, 1);
        // a change of the text builds it again
        std::fs::write(&file, before.replace("kind: files", "kind: all")).unwrap();
        body.reload();
        frame(&ctx, &mut body, 1.0);
        assert_eq!(body.builds, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The height of a `.vues` embedded in a note whose link gives none, in points
const EMBED_HEIGHT_POINTS: u32 = 380;

thread_local! {
    /// the `.vues` drawn inside notes, one per (file, view asked): their state lives as long as the app
    static EMBEDS: std::cell::RefCell<HashMap<(PathBuf, String), VuesBody>> = std::cell::RefCell::new(HashMap::new());
    /// what the embedded views asked to open, and whether they wrote the database: taken by the viewer after the note
    static PENDING: std::cell::RefCell<(Vec<OpenRequest>, bool)> = const { std::cell::RefCell::new((Vec::new(), false)) };
}

/// Draws the `.vues` `path` inside a note (`![[x.vues]]`, `![[x.vues#View]]`: `section` is the name of the view to start
/// on). The same views as in the viewer, edits included
/// `height`: the one of the link (`![[x.vues|400]]`, `|auto` is 0), else `EMBED_HEIGHT_POINTS` (the value of `note_vues_height` of finder.py)
pub fn show_embedded(ui: &mut egui::Ui, path: &Path, section: Option<&str>, height: Option<u32>) {
    let key = (path.to_path_buf(), section.unwrap_or_default().to_owned());
    // taken out of the map while it draws: a view may ask for another one
    let mut body = EMBEDS.with(|m| m.borrow_mut().remove(&key)).unwrap_or_else(|| {
        let mut b = VuesBody::new(path);
        if let Some(name) = section {
            if let Ok(v) = Vues::parse(&b.text) {
                let wanted = name.trim().to_lowercase();
                if let Some(i) = v.views.iter().position(|v| v.name.trim().to_lowercase() == wanted) {
                    b.state.view = i;
                }
            }
        }
        b
    });
    body.reload_if_changed();
    let mut opens = Vec::new();
    // in a child ui: the room asked for the view must not change the one of the box (its title is drawn above)
    ui.scope(|ui| show_in(&mut body, ui, &mut opens, Some(match height.unwrap_or(EMBED_HEIGHT_POINTS) { 0 => f32::INFINITY, h => h as f32 }), true));
    let written = std::mem::take(&mut body.written);
    PENDING.with(|p| {
        let mut p = p.borrow_mut();
        p.0.extend(opens);
        p.1 |= written;
    });
    EMBEDS.with(|m| m.borrow_mut().insert(key, body));
}

/// What the `.vues` embedded in notes asked since the last call: the paths to open, and whether the database was written
pub fn take_embedded() -> (Vec<OpenRequest>, bool) {
    PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()))
}
