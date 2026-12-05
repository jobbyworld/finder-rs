//! The `.vues` files (see `docs/vues-format.md`): views over the Finder database. `VuesFile` keeps the state of one
//! file, builds its query (`query`) and takes its rows (`set_rows`), `vues_view` draws it; `vues_parse`, `vues_apply`
//! and `vues_validate` are for scripts. The wrappers of `pyegui_core::vues*`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use pyegui_core::base::Filter;
use pyegui_core::meta::{Config, MetaDef, MetaType};
use pyegui_core::vues::{self, CalendarKey, CalendarMode, ColumnSource, Layout, TargetKind, Vues, VuesEdit};
use pyegui_core::vues_query::{self, Ctx, Evaluator, Param, Query, RowData, TagNode};
use pyegui_core::vues_table::VuesTexts;
use pyegui_core::vues_view::{VuesViewInput, VuesViewState};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyTuple};

use crate::base::{filter_from_py, filter_to_py, sort_from_py, sort_to_py};
use crate::{current_ui, kwarg, UI};

fn hash_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn param_from_py(v: &Bound<'_, PyAny>) -> PyResult<Param> {
    if v.is_none() {
        return Ok(Param::Null);
    }
    if let Ok(b) = v.extract::<bool>() {
        return Ok(Param::Int(b as i64));
    }
    if let Ok(i) = v.extract::<i64>() {
        return Ok(Param::Int(i));
    }
    if let Ok(f) = v.extract::<f64>() {
        return Ok(Param::Real(f));
    }
    if let Ok(s) = v.extract::<String>() {
        return Ok(Param::Text(s));
    }
    Ok(Param::Null)
}

fn param_to_py<'py>(py: Python<'py>, p: &Param) -> PyResult<Bound<'py, PyAny>> {
    Ok(match p {
        Param::Null => py.None().into_bound(py),
        Param::Int(i) => i.into_pyobject(py)?.into_any(),
        Param::Real(r) => r.into_pyobject(py)?.into_any(),
        Param::Text(t) => t.into_pyobject(py)?.into_any(),
    })
}

fn def_to_py<'py>(py: Python<'py>, d: &MetaDef) -> PyResult<Bound<'py, PyAny>> {
    Ok((d.id, &d.name, d.ty.name(), d.config.to_json()).into_pyobject(py)?.into_any())
}

/// The state of a `.vues` file: the view shown, the meta properties and the tags of the database, the query of the
/// view and its rows, the states of the table, the calendar and the kanban. Create it once per file shown, outside the
/// update function.
///
/// The loop of an app: when `needs_query(text)` is True (the file, the view or the database changed), run the SQL of
/// `query(text)` on the database (read only) and give its rows to `set_rows`; then draw with `vues_view`.
///
/// Args:
///     path (str): the ``.vues`` file (its folder is the root ``"."``)
///
/// Attributes (read and write):
///     view (int): the index of the view shown (a click on a tab changes it)
///
/// Attributes (read only):
///     path (str): the file
///
///     row_count (int): the rows given to the view (after the limit of the view)
///
///     total (int): the rows before the limit of the view
///
///     errors (list[str]): the filters that do not parse and the errors of evaluation, in French
///
///     sql_leaves, residual_leaves (int): the conditions translated into SQL, and the ones evaluated on the rows
///
/// Methods:
///     set_meta(defs): the meta properties, as the rows of ``SELECT id, name, type, config FROM meta_defs`` (``config`` is the JSON text)
///
///     set_tags(tags): the tags, as the rows of ``SELECT id, name, parent_id FROM tags``
///
///     invalidate(): the database changed (a value written, an indexation): `needs_query` is True again
///
///     needs_query(text) -> bool: the query must be run again for this text of the file
///
///     query(text, roots=None, sep=None, fold_paths=None) -> (str, list): the SQL of the view shown and its parameters. ``roots``:
///     the roots in the stored form of the database (default: the ``target.roots`` of the file, resolved from its folder and the
///     home folder, in lower case when ``fold_paths``); ``sep``: the separator of the stored paths (default the one of the system);
///     ``fold_paths``: the stored paths are in lower case (default True on Windows). Raises ValueError when the file does not read
///
///     set_rows(rows, metas=None, tags=None): the rows of the query, each a sequence of the columns of the SELECT, in order.
///     ``metas(path)`` gives the meta properties of a path, resolved (its own value, else the one of the nearest folder above),
///     as a dict name to the stored text; ``tags(path)`` gives ``(tags, own_tags)``, the tags with inheritance (folders above and
///     parent tags) and the own ones, as paths ``"Parent/Child"``. The residual filter, the sort and the limit of the view are
///     applied here
///
/// Example::
///
///     vf = VuesFile(path)
///     vf.set_meta(db.execute("SELECT id, name, type, config FROM meta_defs").fetchall())
///     vf.set_tags(db.execute("SELECT id, name, parent_id FROM tags").fetchall())
///
///     def update_func(ctx):
///         text = open(path, encoding="utf-8").read()
///         if vf.needs_query(text):
///             sql, params = vf.query(text)
///             vf.set_rows(db.execute(sql, params).fetchall(), metas=metas_of, tags=tags_of)
///         for event in vues_view(vf, text):
///             ...
#[pyclass(unsendable)]
pub(crate) struct VuesFile {
    path: PathBuf,
    state: VuesViewState,
    defs: Vec<MetaDef>,
    tags: Vec<TagNode>,
    query: Option<Query>,
    ev: Option<Evaluator>,
    rows: Vec<RowData>,
    total: usize,
    errors: Vec<String>,
    version: u64,
    data_version: u64,
    queried: Option<(u64, usize, u64)>,
}

#[pymethods]
impl VuesFile {
    #[new]
    fn new(path: &str) -> Self {
        VuesFile { path: PathBuf::from(path), state: VuesViewState::new(), defs: vec![], tags: vec![], query: None, ev: None, rows: vec![], total: 0, errors: vec![], version: 0, data_version: 0, queried: None }
    }

    #[getter]
    fn path(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }

    #[getter]
    fn view(&self) -> usize {
        self.state.view
    }

    #[setter]
    fn set_view(&mut self, view: usize) {
        self.state.view = view;
    }

    #[getter]
    fn row_count(&self) -> usize {
        self.rows.len()
    }

    #[getter]
    fn total(&self) -> usize {
        self.total
    }

    #[getter]
    fn errors(&self) -> Vec<String> {
        self.errors.clone()
    }

    #[getter]
    fn sql_leaves(&self) -> usize {
        self.query.as_ref().map_or(0, |q| q.sql_leaves)
    }

    #[getter]
    fn residual_leaves(&self) -> usize {
        self.query.as_ref().map_or(0, |q| q.residual_leaves)
    }

    fn set_meta(&mut self, defs: &Bound<'_, PyAny>) -> PyResult<()> {
        let mut out = vec![];
        for d in defs.try_iter()? {
            let (id, name, ty, config): (i64, String, String, Option<String>) = d?.extract().map_err(|_| PyValueError::new_err("a meta property is (id, name, type, config)"))?;
            let ty = MetaType::parse(&ty).ok_or_else(|| PyValueError::new_err(format!("unknown type of property {ty:?}")))?;
            out.push(MetaDef { id, name, ty, description: String::new(), config: Config::parse(config.as_deref().unwrap_or("{}")) });
        }
        self.defs = out;
        self.data_version += 1;
        Ok(())
    }

    fn set_tags(&mut self, tags: &Bound<'_, PyAny>) -> PyResult<()> {
        let mut out = vec![];
        for t in tags.try_iter()? {
            let (id, name, parent): (i64, String, Option<i64>) = t?.extract().map_err(|_| PyValueError::new_err("a tag is (id, name, parent_id)"))?;
            out.push(TagNode { id, name, parent });
        }
        self.tags = out;
        self.data_version += 1;
        Ok(())
    }

    fn invalidate(&mut self) {
        self.data_version += 1;
    }

    fn needs_query(&self, text: &str) -> bool {
        self.queried != Some((hash_of(text), self.state.view, self.data_version))
    }

    #[pyo3(signature = (text, roots=None, sep=None, fold_paths=None))]
    fn query<'py>(&mut self, py: Python<'py>, text: &str, roots: Option<Vec<String>>, sep: Option<String>, fold_paths: Option<bool>) -> PyResult<(String, Bound<'py, PyList>)> {
        let v = Vues::parse(text).map_err(PyValueError::new_err)?;
        let sep = sep.and_then(|s| s.chars().next()).unwrap_or(std::path::MAIN_SEPARATOR);
        let fold = fold_paths.unwrap_or(cfg!(windows));
        let roots = match roots {
            Some(r) => r,
            None => {
                let dir = self.path.parent().unwrap_or(Path::new(".")).to_path_buf();
                let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
                v.resolve_roots(&dir, home.as_deref())
                    .into_iter()
                    .map(|p| {
                        let s = p.to_string_lossy().into_owned();
                        if fold { s.to_lowercase() } else { s }
                    })
                    .collect()
            }
        };
        if self.state.view >= v.views.len() {
            self.state.view = v.views.len().saturating_sub(1);
        }
        let now = chrono::Local::now().naive_local();
        let ctx = Ctx { file: &self.path, roots, sep, fold_paths: fold, defs: &self.defs, tags: &self.tags, now, force_residual: false };
        let q = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vues_query::compile(&v, self.state.view, &ctx))).map_err(|_| PyValueError::new_err("internal error while building the query"))?;
        self.ev = Some(Evaluator::new(&v, &ctx));
        let params = PyList::new(py, q.params.iter().map(|p| param_to_py(py, p)).collect::<PyResult<Vec<_>>>()?)?;
        let sql = q.sql.clone();
        self.query = Some(q);
        self.queried = Some((hash_of(text), self.state.view, self.data_version));
        Ok((sql, params))
    }

    #[pyo3(signature = (rows, metas=None, tags=None))]
    fn set_rows(&mut self, rows: &Bound<'_, PyAny>, metas: Option<Bound<'_, PyAny>>, tags: Option<Bound<'_, PyAny>>) -> PyResult<()> {
        let (Some(q), Some(ev)) = (self.query.as_ref(), self.ev.as_ref()) else {
            return Err(PyValueError::new_err("call query() first"));
        };
        let mut data = vec![];
        for r in rows.try_iter()? {
            let cols = r?.try_iter()?.map(|c| param_from_py(&c?)).collect::<PyResult<Vec<_>>>()?;
            let Some(mut row) = RowData::from_columns(&cols) else {
                return Err(PyValueError::new_err(format!("a row has {} columns: the query gives {}", cols.len(), vues_query::SELECT_COLUMNS.len())));
            };
            if let Some(f) = &metas {
                let m = f.call1((row.path.as_str(),))?;
                if !m.is_none() {
                    let values: HashMap<String, Option<String>> = m.extract()?;
                    for d in &self.defs {
                        let v = values.get(&d.name).cloned().flatten().map_or(pyegui_core::base_expr::V::Null, |t| vues_query::meta_value(d, &t));
                        row.metas.push((d.name.clone(), v));
                    }
                }
            }
            if let Some(f) = &tags {
                let t = f.call1((row.path.as_str(),))?;
                if !t.is_none() {
                    let (all, own): (Vec<String>, Vec<String>) = t.extract().map_err(|_| PyValueError::new_err("tags(path) gives (tags, own_tags)"))?;
                    row.tags = all;
                    row.own_tags = own;
                }
            }
            data.push(row);
        }
        let f = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| q.finish(data, ev))).map_err(|_| PyValueError::new_err("internal error while evaluating the rows"))?;
        self.errors = q.errors.iter().cloned().chain(f.errors).collect();
        self.rows = f.rows;
        self.total = f.total;
        self.version += 1;
        Ok(())
    }
}

macro_rules! vues_text_keys {
    ($($f:ident),* $(,)?) => {
        const VUES_TEXT_KEYS: &[&str] = &[$(stringify!($f)),*];
        fn set_vues_text(t: &mut VuesTexts, key: &str, value: String) -> bool {
            match key {
                $(stringify!($f) => t.$f = value,)*
                _ => return false,
            }
            true
        }
    };
}

vues_text_keys!(
    empty, yes, no, none, not_a_number, not_a_date, not_an_option, not_editable, unknown_property, more, no_value, no_column, multiple_columns,
    not_a_choice, unknown_tag, no_group, no_date, undated, target, roots, add_root_hint, whole_base, kind_files, kind_folders, kind_all, recursive,
    target_limit, settings, date, end, title, color, mode, week_start, monday, sunday, fields, columns_by, tag_children, shown_columns,
    all_columns, show_empty, cover, wip, summaries_title, count, read_only,
);

const CALENDAR_TEXT_KEYS: &[&str] = &["today", "month", "week", "agenda", "week_title", "agenda_empty", "more"];

/// Draws a `.vues` file: one tab per view and a "+" that adds one, the toolbar of the active view (Cible: the roots,
/// the kind of paths, the sub-folders; Réglages: the summaries of a table, the fields of a calendar, the columns of a
/// kanban; then the menus of the bases: columns, sort, filters, formulas, view), the count of the rows, the errors, then the view:
/// a table (cells of the meta properties edited by type), a calendar (month, week, agenda; an event dragged to another day)
/// or a kanban (a card dragged to another column). The rows are the ones given to ``vf.set_rows``.
///
/// **It writes nothing.** What the person did is returned for the app to write in the database or in the file.
///
/// Args:
///     vf (VuesFile): the state, created once
///     text (str): the text of the file, as read
///
/// Keyword args:
///     editable (bool): the cells, the cards, the events and the configuration can be changed (default True; a file of a
///     newer version is read only anyway)
///
///     mode (str): ``"edit"`` (default): the toolbar, the tab "+", the columns and the sort can be changed, and the
///     changes are returned as ``("config", ...)``; ``"read"``: for a view inside a note, the tabs of the views and the
///     cells only, no toolbar and no configuration
///
///     max_height (float or str): the height of the view in points (default: all the room), or ``"auto"``: as tall as its
///     content (a table is as long as its rows, a month as its weeks, the lanes of a kanban as their cards)
///
///     id (str): tells two views of one ui apart
///
///     texts (dict[str, str]): the texts, to translate (they are in French): ``empty``, ``yes``, ``no``, ``none``, ``count`` ({n}),
///     ``no_value``, ``no_date``, ``undated`` ({count}), ``target``, ``settings``, ``read_only``... (an unknown key raises ValueError
///     that lists them)
///
///     toolbar_texts (dict[str, str]): the texts of the menus shared with the bases (the keys of ``texts`` of `base_view`)
///
///     calendar_texts (dict[str, str]): ``today``, ``month``, ``week``, ``agenda``, ``week_title`` ({day}), ``agenda_empty``, ``more`` ({count})
///
///     kind_labels (dict[str, str]): the names of the types of views: ``table``, ``calendar``, ``kanban``
///
/// Returns:
///     list[tuple]: ``("view", index)`` (another view is shown: `needs_query` is True), ``("config", edit)`` (a change of the file:
///     give ``[edit]`` to `vues_apply` with the text and write the result; the view shows it already), ``("cell", path, def_id,
///     name, value, new_def)`` (a meta property of the path set to ``value``, its stored form, or None to remove the own value;
///     ``new_def`` is None or ``(id, name, type, config)``, the definition with an option added, to save first), ``("tags", path,
///     remove, add)`` (the own tags ids to remove from the path and the one to add, or None), ``("rejected", path, field, text,
///     reason)``, ``("open", path)``, ``("select", [path, ...])``, ``("error", message)`` (the file does not read)
///
/// Example::
///
///     # a fixed height, 600 points
///     for event in vues_view(vf, text, max_height=600):
///         if event[0] == "cell":
///             _, path, def_id, name, value, new_def = event
///             store.set_meta_value(path, def_id, value)
///             vf.invalidate()
///         elif event[0] == "config":
///             write(path, vues_apply(text, [event[1]]))
///
///     # an automatic height: the view takes what its content needs
///     events = vues_view(vf, text, max_height="auto")
#[pyfunction]
#[pyo3(signature = (vf, text, **kwargs))]
pub(crate) unsafe fn vues_view(py: Python<'_>, vf: &Bound<'_, VuesFile>, text: &str, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyList>> {
    let ui = current_ui(&UI)?;
    let mut texts = VuesTexts::default();
    if let Some(d) = kwarg::<HashMap<String, String>>(kwargs, "texts")? {
        for (k, v) in d {
            if !set_vues_text(&mut texts, &k, v) {
                return Err(PyValueError::new_err(format!("unknown text {k:?}: the keys are {}", VUES_TEXT_KEYS.join(", "))));
            }
        }
    }
    if let Some(d) = kwarg::<HashMap<String, String>>(kwargs, "toolbar_texts")? {
        for (k, v) in d {
            if !crate::base::set_text(&mut texts.toolbar, &k, v) {
                return Err(PyValueError::new_err(format!("unknown text {k:?}: the keys are {}", crate::base::TEXT_KEYS.join(", "))));
            }
        }
    }
    if let Some(d) = kwarg::<HashMap<String, String>>(kwargs, "calendar_texts")? {
        let c = &mut texts.calendar;
        for (k, v) in d {
            match k.as_str() {
                "today" => c.today = v,
                "month" => c.month = v,
                "week" => c.week = v,
                "agenda" => c.agenda = v,
                "week_title" => c.week_title = v,
                "agenda_empty" => c.agenda_empty = v,
                "more" => c.more = v,
                _ => return Err(PyValueError::new_err(format!("unknown text {k:?}: the keys are {}", CALENDAR_TEXT_KEYS.join(", ")))),
            }
        }
    }
    if let Some(d) = kwarg::<HashMap<String, String>>(kwargs, "kind_labels")? {
        for (k, v) in d {
            match texts.kinds.iter_mut().find(|(kind, _)| *kind == k) {
                Some(slot) => slot.1 = v,
                None => return Err(PyValueError::new_err(format!("unknown type of view {k:?}: table, calendar, kanban"))),
            }
        }
    }
    let editable = kwarg::<bool>(kwargs, "editable")?.unwrap_or(true);
    // a number of points, or "auto": as tall as the content (an infinite height for the core)
    let max_height = match kwarg::<String>(kwargs, "max_height") {
        Ok(Some(word)) if word == "auto" => Some(f32::INFINITY),
        Ok(Some(word)) => return Err(PyValueError::new_err(format!("max_height: a number or \"auto\", not {word:?}"))),
        _ => kwarg::<f32>(kwargs, "max_height")?.filter(|h| *h > 0.0),
    };
    let mode = match kwarg::<String>(kwargs, "mode")?.as_deref() {
        None | Some("edit") => pyegui_core::vues_view::VuesMode::Edit,
        Some("read") => pyegui_core::vues_view::VuesMode::Read,
        Some(other) => return Err(PyValueError::new_err(format!("unknown mode {other:?}: edit, read"))),
    };
    let id = kwarg::<String>(kwargs, "id")?.unwrap_or_else(|| "vues".to_owned());
    let mut guard = vf.borrow_mut();
    let f = &mut *guard;
    let now = chrono::Local::now().naive_local();
    // before the first query, an evaluator of the file alone
    let fallback;
    let ev = match &f.ev {
        Some(e) => e,
        None => {
            let v = Vues::parse(text).unwrap_or_default();
            let ctx = Ctx { file: &f.path, roots: vec![], sep: std::path::MAIN_SEPARATOR, fold_paths: false, defs: &f.defs, tags: &f.tags, now, force_residual: false };
            fallback = Evaluator::new(&v, &ctx);
            &fallback
        }
    };
    let input = VuesViewInput { text, rows: &f.rows, total: f.total, ev, defs: &f.defs, tags: &f.tags, version: f.version, now, editable, id: &id, max_height, texts: &texts, errors: &f.errors, mode, empty_page: false };
    let output = pyegui_core::vues_view::vues_view(ui, &mut f.state, &input);
    let out = PyList::empty(py);
    if let Some(e) = output.error {
        out.append(("error", e))?;
    }
    if output.view_changed {
        out.append(("view", output.view))?;
    }
    for e in &output.config {
        out.append(("config", edit_to_py(py, e)?))?;
    }
    for c in &output.edits {
        let new_def = c.new_def.as_ref().map(|d| def_to_py(py, d)).transpose()?;
        out.append(("cell", &c.path, c.def_id, &c.name, c.value.clone(), new_def))?;
    }
    for t in &output.tag_moves {
        out.append(("tags", &t.path, t.remove.clone(), t.add))?;
    }
    for t in &output.tag_edits {
        out.append(("tagpaths", &t.path, t.added.clone(), t.removed.clone()))?;
    }
    for r in &output.rejected {
        out.append(("rejected", &r.path, &r.field, &r.text, &r.reason))?;
    }
    for p in &output.opened {
        out.append(("open", p))?;
    }
    if let Some(s) = output.selection {
        out.append(("select", s))?;
    }
    Ok(out.unbind())
}

fn calendar_key(k: CalendarKey) -> &'static str {
    match k {
        CalendarKey::Date => "date",
        CalendarKey::End => "end",
        CalendarKey::Title => "title",
        CalendarKey::Color => "color",
    }
}

fn edit_to_py<'py>(py: Python<'py>, e: &VuesEdit) -> PyResult<Bound<'py, PyAny>> {
    use VuesEdit as E;
    let t = |items: Vec<Bound<'py, PyAny>>| -> PyResult<Bound<'py, PyAny>> { Ok(PyTuple::new(py, items)?.into_any()) };
    let s = |x: &str| -> PyResult<Bound<'py, PyAny>> { Ok(x.into_pyobject(py)?.into_any()) };
    let n = |x: usize| -> PyResult<Bound<'py, PyAny>> { Ok(x.into_pyobject(py)?.into_any()) };
    let b = |x: bool| -> PyResult<Bound<'py, PyAny>> { Ok(pyo3::types::PyBool::new(py, x).to_owned().into_any()) };
    let none = || py.None().into_bound(py);
    let opt_s = |x: &Option<String>| -> PyResult<Bound<'py, PyAny>> { x.as_deref().map_or(Ok(none()), s) };
    let list = |x: &[String]| -> PyResult<Bound<'py, PyAny>> { Ok(PyList::new(py, x)?.into_any()) };
    let filter = |f: &Option<Filter>| -> PyResult<Bound<'py, PyAny>> { f.as_ref().map_or(Ok(none()), |f| filter_to_py(py, f)) };
    match e {
        E::SetRoots { roots } => t(vec![s("set_roots")?, list(roots)?]),
        E::SetTargetKind { kind } => t(vec![s("set_target_kind")?, s(kind.name())?]),
        E::SetRecursive { recursive } => t(vec![s("set_recursive")?, b(*recursive)?]),
        E::SetTargetFilters { filters } => t(vec![s("set_target_filters")?, filter(filters)?]),
        E::SetTargetLimit { limit } => t(vec![s("set_target_limit")?, limit.map_or(Ok(none()), n)?]),
        E::SetSort { view, sort } => t(vec![s("set_sort")?, n(*view)?, PyList::new(py, sort.iter().map(|k| sort_to_py(py, k)).collect::<PyResult<Vec<_>>>()?)?.into_any()]),
        E::SetGroup { view, group } => t(vec![s("set_group")?, n(*view)?, group.as_ref().map_or(Ok(none()), |g| sort_to_py(py, g))?]),
        E::SetViewFilters { view, filters } => t(vec![s("set_view_filters")?, n(*view)?, filter(filters)?]),
        E::SetLimit { view, limit } => t(vec![s("set_limit")?, n(*view)?, limit.map_or(Ok(none()), n)?]),
        E::RenameView { view, name } => t(vec![s("rename_view")?, n(*view)?, s(name)?]),
        E::AddView { kind, name } => t(vec![s("add_view")?, s(kind)?, s(name)?]),
        E::DuplicateView { view, name } => t(vec![s("duplicate_view")?, n(*view)?, s(name)?]),
        E::DeleteView { view } => t(vec![s("delete_view")?, n(*view)?]),
        E::SetViewType { view, kind } => t(vec![s("set_view_type")?, n(*view)?, s(kind)?]),
        E::SetDisplayName { id, name } => t(vec![s("set_display_name")?, s(id)?, opt_s(name)?]),
        E::SetFormula { name, expr } => t(vec![s("set_formula")?, s(name)?, opt_s(expr)?]),
        E::RenameFormula { from, to } => t(vec![s("rename_formula")?, s(from)?, s(to)?]),
        E::SetOrder { view, order } => t(vec![s("set_order")?, n(*view)?, list(order)?]),
        E::SetColumnSize { view, id, width } => t(vec![s("set_column_size")?, n(*view)?, s(id)?, width.map_or(Ok::<_, PyErr>(none()), |w| Ok(w.into_pyobject(py)?.into_any()))?]),
        E::SetPinned { view, pinned } => t(vec![s("set_pinned")?, n(*view)?, n(*pinned)?]),
        E::SetSummary { view, id, summary } => t(vec![s("set_summary")?, n(*view)?, s(id)?, opt_s(summary)?]),
        E::SetCalendarField { view, key, field } => t(vec![s("set_calendar_field")?, n(*view)?, s(calendar_key(*key))?, opt_s(field)?]),
        E::SetCalendarMode { view, mode } => t(vec![s("set_calendar_mode")?, n(*view)?, s(mode.name())?]),
        E::SetWeekStart { view, sunday } => t(vec![s("set_week_start")?, n(*view)?, s(if *sunday { "sunday" } else { "monday" })?]),
        E::SetCalendarFields { view, fields } => t(vec![s("set_calendar_fields")?, n(*view)?, list(fields)?]),
        E::SetColumnSource { view, source } => t(vec![s("set_column_source")?, n(*view)?, source.as_ref().map_or(Ok(none()), |c| s(&c.to_text()))?]),
        E::SetColumns { view, columns } => t(vec![s("set_columns")?, n(*view)?, columns.as_deref().map_or(Ok(none()), list)?]),
        E::SetShowEmpty { view, show } => t(vec![s("set_show_empty")?, n(*view)?, b(*show)?]),
        E::SetCardTitle { view, title } => t(vec![s("set_card_title")?, n(*view)?, opt_s(title)?]),
        E::SetCardFields { view, fields } => t(vec![s("set_card_fields")?, n(*view)?, list(fields)?]),
        E::SetCardCover { view, cover } => t(vec![s("set_card_cover")?, n(*view)?, opt_s(cover)?]),
        E::SetWipLimit { view, column, limit } => t(vec![s("set_wip_limit")?, n(*view)?, s(column)?, limit.map_or(Ok::<_, PyErr>(none()), |l| Ok(l.into_pyobject(py)?.into_any()))?]),
    }
}

fn edit_from_py(e: &Bound<'_, PyAny>) -> PyResult<VuesEdit> {
    use VuesEdit as E;
    let t = e.cast::<PyTuple>().map_err(|_| PyValueError::new_err("an edit is a tuple, as `vues_view` returns in (\"config\", edit)"))?;
    let part = |i: usize| -> PyResult<Bound<'_, PyAny>> { t.get_item(i).map_err(|_| PyValueError::new_err("the edit is incomplete")) };
    let what: String = part(0)?.extract()?;
    let n = |i: usize| -> PyResult<usize> { part(i)?.extract() };
    let s = |i: usize| -> PyResult<String> { part(i)?.extract() };
    let os = |i: usize| -> PyResult<Option<String>> { part(i)?.extract() };
    let bad = |what: &str| PyValueError::new_err(format!("unknown value in the edit: {what}"));
    Ok(match what.as_str() {
        "set_roots" => E::SetRoots { roots: part(1)?.extract()? },
        "set_target_kind" => E::SetTargetKind { kind: TargetKind::parse(&s(1)?).ok_or_else(|| bad("kind: files, folders, all"))? },
        "set_recursive" => E::SetRecursive { recursive: part(1)?.extract()? },
        "set_target_filters" => E::SetTargetFilters { filters: filter_from_py(&part(1)?)? },
        "set_target_limit" => E::SetTargetLimit { limit: part(1)?.extract()? },
        "set_sort" => E::SetSort { view: n(1)?, sort: part(2)?.try_iter()?.map(|k| sort_from_py(&k?)).collect::<PyResult<_>>()? },
        "set_group" => {
            let g = part(2)?;
            E::SetGroup { view: n(1)?, group: if g.is_none() { None } else { Some(sort_from_py(&g)?) } }
        }
        "set_view_filters" => E::SetViewFilters { view: n(1)?, filters: filter_from_py(&part(2)?)? },
        "set_limit" => E::SetLimit { view: n(1)?, limit: part(2)?.extract()? },
        "rename_view" => E::RenameView { view: n(1)?, name: s(2)? },
        "add_view" => E::AddView { kind: s(1)?, name: s(2)? },
        "duplicate_view" => E::DuplicateView { view: n(1)?, name: s(2)? },
        "delete_view" => E::DeleteView { view: n(1)? },
        "set_view_type" => E::SetViewType { view: n(1)?, kind: s(2)? },
        "set_display_name" => E::SetDisplayName { id: s(1)?, name: os(2)? },
        "set_formula" => E::SetFormula { name: s(1)?, expr: os(2)? },
        "rename_formula" => E::RenameFormula { from: s(1)?, to: s(2)? },
        "set_order" => E::SetOrder { view: n(1)?, order: part(2)?.extract()? },
        "set_column_size" => E::SetColumnSize { view: n(1)?, id: s(2)?, width: part(3)?.extract()? },
        "set_pinned" => E::SetPinned { view: n(1)?, pinned: n(2)? },
        "set_summary" => E::SetSummary { view: n(1)?, id: s(2)?, summary: os(3)? },
        "set_calendar_field" => {
            let key = match s(2)?.as_str() {
                "date" => CalendarKey::Date,
                "end" => CalendarKey::End,
                "title" => CalendarKey::Title,
                "color" => CalendarKey::Color,
                _ => return Err(bad("calendar field: date, end, title, color")),
            };
            E::SetCalendarField { view: n(1)?, key, field: os(3)? }
        }
        "set_calendar_mode" => E::SetCalendarMode { view: n(1)?, mode: CalendarMode::parse(&s(2)?).ok_or_else(|| bad("mode: month, week, agenda"))? },
        "set_week_start" => E::SetWeekStart { view: n(1)?, sunday: s(2)?.eq_ignore_ascii_case("sunday") },
        "set_calendar_fields" => E::SetCalendarFields { view: n(1)?, fields: part(2)?.extract()? },
        "set_column_source" => E::SetColumnSource { view: n(1)?, source: os(2)?.and_then(|x| ColumnSource::parse(&x)) },
        "set_columns" => E::SetColumns { view: n(1)?, columns: part(2)?.extract()? },
        "set_show_empty" => E::SetShowEmpty { view: n(1)?, show: part(2)?.extract()? },
        "set_card_title" => E::SetCardTitle { view: n(1)?, title: os(2)? },
        "set_card_fields" => E::SetCardFields { view: n(1)?, fields: part(2)?.extract()? },
        "set_card_cover" => E::SetCardCover { view: n(1)?, cover: os(2)? },
        "set_wip_limit" => E::SetWipLimit { view: n(1)?, column: s(2)?, limit: part(3)?.extract()? },
        other => return Err(PyValueError::new_err(format!("unknown edit {other:?}"))),
    })
}

/// Applies changes of the configuration of a ``.vues`` to its text and returns the new text. **Only the lines of what
/// changes are written again** (a map of a view, ``columnSize``, ``summaries`` or ``wipLimit``, is written again whole);
/// the comments, the unknown keys and the line endings stay. The result is read again; a text that would not read back, or a
/// file of a newer version, is refused. `vues_view` returns the changes asked by its toolbar as ``("config", edit)`` events.
///
/// Args:
///     text (str): the text of the ``.vues``
///     edits (list[tuple]): applied in order. The target: ``("set_roots", [root, ...])``, ``("set_target_kind", "files" |
///         "folders" | "all")``, ``("set_recursive", bool)``, ``("set_target_filters", filter)``, ``("set_target_limit", None or
///         int)``. Every view (``view`` is its index): ``("set_sort", view, [(property, "ASC" or "DESC"), ...])``, ``("set_group",
///         view, None or (property, direction))``, ``("set_view_filters", view, filter)``, ``("set_limit", view, None or int)``,
///         ``("rename_view", view, name)``, ``("add_view", kind, name)``, ``("duplicate_view", view, name)``, ``("delete_view",
///         view)``, ``("set_view_type", view, kind)``, ``("set_display_name", id, None or str)``, ``("set_formula", name, None or
///         expression)``, ``("rename_formula", old, new)``. A table: ``("set_order", view, [id, ...])``, ``("set_column_size", view, id,
///         None or width)``, ``("set_pinned", view, n)``, ``("set_summary", view, id, None or name)``. A calendar:
///         ``("set_calendar_field", view, "date" | "end" | "title" | "color", None or id)``, ``("set_calendar_mode", view, "month" |
///         "week" | "agenda")``, ``("set_week_start", view, "monday" | "sunday")``, ``("set_calendar_fields", view, [id, ...])``. A
///         kanban: ``("set_column_source", view, None or id or 'tags.children("Parent")')``, ``("set_columns", view, None or [label,
///         ...])``, ``("set_show_empty", view, bool)``, ``("set_card_title", view, None or id)``, ``("set_card_fields", view, [id,
///         ...])``, ``("set_card_cover", view, None or "thumbnail")``, ``("set_wip_limit", view, label, None or int)``. A filter is None,
///         an expression ``str`` or ``{"and": [filter, ...]}`` (``"or"``, ``"not"``)
///
/// Returns:
///     str: the new text. Raises ValueError with the reason
///
/// Example::
///
///     text = vues_apply(text, [("set_calendar_mode", 1, "week"), ("set_recursive", False)])
#[pyfunction]
fn vues_apply(text: &str, edits: &Bound<'_, PyAny>) -> PyResult<String> {
    let list = edits.try_iter()?.map(|e| edit_from_py(&e?)).collect::<PyResult<Vec<_>>>()?;
    std::panic::catch_unwind(|| vues::apply(text, &list)).map_err(|_| PyValueError::new_err("internal error while editing the file"))?.map_err(|e| PyValueError::new_err(e.to_string()))
}

/// Reads the text of a ``.vues`` and lists what is wrong: the YAML that does not parse (with the line and the column of the
/// parser), the formulas and the filters that are not expressions. The warnings (no ``version``, a calendar without ``date``...)
/// are in `vues_parse`.
///
/// Args:
///     text (str): the text of the ``.vues``
///
/// Returns:
///     list[tuple]: ``(line, column, message)``, both from 1; empty when the file reads
///
/// Example::
///
///     for line, col, message in vues_validate(text):
///         print(f"{line}:{col} {message}")
#[pyfunction]
fn vues_validate(text: &str) -> PyResult<Vec<(usize, usize, String)>> {
    let errors = std::panic::catch_unwind(|| vues::validate(text)).map_err(|_| PyValueError::new_err("internal error while reading the file"))?;
    Ok(errors.into_iter().map(|e| (e.line, e.col, e.message)).collect())
}

/// Reads the text of a ``.vues`` file (see ``docs/vues-format.md``). Keys that are not known are ignored.
///
/// Args:
///     text (str): the YAML of the file
///
/// Returns:
///     dict: ``version``, ``read_only`` (a newer version), ``warnings`` (list of str, in French), ``target`` (``roots``, ``kind``,
///     ``recursive``, ``filters``, ``limit``), ``formulas`` (dict name to expression), ``properties`` (dict id to ``{"displayName",
///     "format"}``) and ``views``: dicts with ``type``, ``name``, ``filters``, ``sort`` (list of ``(property, direction)``),
///     ``group_by``, ``limit`` and the keys of the type: a table ``order``, ``column_size``, ``pinned``, ``summaries``; a calendar
///     ``date``, ``end``, ``mode``, ``week_start``, ``title``, ``color``, ``fields``; a kanban ``column``, ``columns``, ``show_empty``,
///     ``card`` (``title``, ``fields``, ``cover``), ``wip_limit``. A file without views has one table. Raises ValueError when the text
///     is not a YAML mapping
///
/// Example::
///
///     v = vues_parse(open("Projets.vues", encoding="utf-8").read())
///     [view["name"] for view in v["views"]]
#[pyfunction]
fn vues_parse<'py>(py: Python<'py>, text: &str) -> PyResult<Bound<'py, PyDict>> {
    let v = std::panic::catch_unwind(|| Vues::parse(text)).map_err(|_| PyValueError::new_err("internal error while reading the file"))?.map_err(PyValueError::new_err)?;
    let out = PyDict::new(py);
    out.set_item("version", v.version)?;
    out.set_item("read_only", v.read_only())?;
    out.set_item("warnings", &v.warnings)?;
    let target = PyDict::new(py);
    target.set_item("roots", &v.target.roots)?;
    target.set_item("kind", v.target.kind.name())?;
    target.set_item("recursive", v.target.recursive)?;
    target.set_item("filters", v.target.filters.as_ref().map(|f| filter_to_py(py, f)).transpose()?)?;
    target.set_item("limit", v.target.limit)?;
    out.set_item("target", target)?;
    out.set_item("formulas", v.formulas.iter().cloned().collect::<HashMap<_, _>>())?;
    let props = PyDict::new(py);
    for (k, p) in &v.properties {
        let d = PyDict::new(py);
        d.set_item("displayName", &p.display_name)?;
        d.set_item("format", &p.format)?;
        props.set_item(k, d)?;
    }
    out.set_item("properties", props)?;
    let views = PyList::empty(py);
    for w in &v.views {
        let d = PyDict::new(py);
        d.set_item("type", &w.kind)?;
        d.set_item("name", &w.name)?;
        d.set_item("filters", w.filters.as_ref().map(|f| filter_to_py(py, f)).transpose()?)?;
        d.set_item("sort", w.sort.iter().map(|k| sort_to_py(py, k)).collect::<PyResult<Vec<_>>>()?)?;
        d.set_item("group_by", w.group_by.as_ref().map(|k| sort_to_py(py, k)).transpose()?)?;
        d.set_item("limit", w.limit)?;
        match &w.layout {
            Layout::Table(t) => {
                d.set_item("order", &t.order)?;
                d.set_item("column_size", t.column_size.iter().cloned().collect::<HashMap<_, _>>())?;
                d.set_item("pinned", t.pinned)?;
                d.set_item("summaries", t.summaries.iter().cloned().collect::<HashMap<_, _>>())?;
            }
            Layout::Calendar(c) => {
                d.set_item("date", &c.date)?;
                d.set_item("end", &c.end)?;
                d.set_item("mode", c.mode.name())?;
                d.set_item("week_start", if c.sunday_first { "sunday" } else { "monday" })?;
                d.set_item("title", &c.title)?;
                d.set_item("color", &c.color)?;
                d.set_item("fields", &c.fields)?;
            }
            Layout::Kanban(k) => {
                d.set_item("column", k.column.as_ref().map(|c| c.to_text()))?;
                d.set_item("columns", &k.columns)?;
                d.set_item("show_empty", k.show_empty)?;
                let card = PyDict::new(py);
                card.set_item("title", &k.card.title)?;
                card.set_item("fields", &k.card.fields)?;
                card.set_item("cover", &k.card.cover)?;
                d.set_item("card", card)?;
                d.set_item("wip_limit", k.wip_limit.iter().cloned().collect::<HashMap<_, _>>())?;
            }
        }
        views.append(d)?;
    }
    out.set_item("views", views)?;
    Ok(out)
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<VuesFile>()?;
    m.add_function(wrap_pyfunction!(vues_view, m)?)?;
    m.add_function(wrap_pyfunction!(vues_parse, m)?)?;
    m.add_function(wrap_pyfunction!(vues_apply, m)?)?;
    m.add_function(wrap_pyfunction!(vues_validate, m)?)?;
    Ok(())
}
