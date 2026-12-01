//! The Bases of Obsidian (`.base` files), see `pyegui_core::base`, `pyegui_core::base_expr` and
//! `pyegui_core::base_view`: `BaseView` and `base_view` draw one, `base_parse` and `base_eval` are for scripts.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pyegui_core::base::{Base, Filter, SortKey};
use pyegui_core::base_edit::{self, BaseEdit};
use pyegui_core::base_expr::{self, EvalCtx, Formulas, NoVault, NoteData, V};
use pyegui_core::base_view::{BaseViewOptions, BaseViewState};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyList, PyTuple};

use crate::embed::VaultIndex;
use crate::frontmatter::{kind_name, value_to_py};
use crate::{current_ui, kwarg, UI};

/// The state of the view of a base: the base read, the last result, the table of each view, the groups folded. Create
/// it once, outside the update function, one per base drawn, and give it to `base_view`.
///
/// Attributes (read and write):
///     view (int): the index of the view shown (a click on a tab changes it)
///
/// Attributes (read only):
///     view_names (list[str]): the names of the views of the base (empty until it was read)
///
///     row_count (int): the rows of the last result of the view shown
///
/// Methods:
///     invalidate(): reads the files and evaluates the formulas again at the next frame, and forgets the changes of the configuration that are shown but not in the file yet (see ``drop_overlay``)
///
///     drop_overlay(): forgets those changes only. Call it when the app refused or failed to write the edits of a ``("config", edit)`` event: the view shows the file again and its view indices are the file's (until then it shows the changes for 8 seconds)
///
/// Example::
///
///     base = BaseView()
///
///     def update_func(ctx):
///         for event in base_view(base, "/Vault/Tasks.base", vault):
///             ...
#[pyclass]
pub(crate) struct BaseView {
    state: BaseViewState,
}

#[pymethods]
impl BaseView {
    #[new]
    fn new() -> Self {
        BaseView { state: BaseViewState::new() }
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
    fn view_names(&self) -> Vec<String> {
        self.state.base().map(|b| b.views.iter().map(|v| if v.name.is_empty() { v.kind.clone() } else { v.name.clone() }).collect()).unwrap_or_default()
    }

    #[getter]
    fn row_count(&self) -> usize {
        self.state.result().map_or(0, |r| r.row_count())
    }

    fn invalidate(&mut self) {
        self.state.invalidate();
    }

    fn drop_overlay(&mut self) {
        self.state.drop_overlay();
    }
}

/// Draws a `.base` file of an Obsidian vault: a bar of tabs with its views and, under it, the view as a table (the
/// columns of ``order``, the groups of ``groupBy`` as rows that fold, the sort, the filters and the formulas of the
/// file), as cards (``type: cards``) or as a list (``type: list``). A view of another type (a plugin's, such as
/// ``tasknotesKanban``) is drawn as a table and says its type. Clicking the name of a note opens it.
///
/// **It writes nothing.** The cells of the properties of a note are edited by their type (``types.json``): a check box for a boolean, a date picker for a date or a datetime, chips with a cross and a field to add one for a list (a click opens them), a text field (a double click, Enter to confirm) for a text or a number; the edit
/// is returned for the app to write with `frontmatter_write` through its own queue of writes. An edit is returned only
/// when the person types in a cell and the text is not the one the cell showed: a list that is left alone is never
/// written. The cells of ``file.*`` and of formulas, the values that are maps and the lists with a comma in an item are
/// not edited.
///
/// The formulas are those of Obsidian (see `base_eval` for the functions that are supported); a formula that fails shows
/// its message in its cell, a filter that fails leaves the note out and the message is shown once above the table. The
/// notes are read and evaluated by a thread, the view keeps drawing the last result. ``summaries`` are read but not
/// drawn; ``columnSize`` is the first width of a column.
///
/// Args:
///     view (BaseView): the state, created once
///     path (str): the ``.base`` file
///     index (VaultIndex): the files of the vault, which gives the notes
///
/// Keyword args:
///     this (str): the file that ``this`` is in the formulas (``this.file``): the note that holds the base. Default the base file
///
///     editable (bool): the cells can be edited (default True)
///
///     max_height (float): the height of the table or the list; the rows scroll beyond it (default: all the room)
///
///     card_width (float): the width of a card (default 240)
///
///     refresh (float): seconds between two looks at the files (default 2.0)
///
///     status (bool): show the count of notes and the errors under the tabs (default True)
///
///     id (str): tells two views of one ui apart
///
///     configurable (bool): draw the toolbar of the configuration of the base (columns, sort, group, filters, formulas, views and
///     the button of the new note; default True)
///
///     loading_text, no_rows_text, foreign_view_text, empty_group_text, count_text, excluded_text (str): the texts, to translate
///     (``foreign_view_text`` has ``{kind}``, ``count_text`` has ``{n}`` and ``{total}``, ``excluded_text`` has ``{n}``)
///
///     texts (dict[str, str]): the other texts of the toolbar and of the editors, by name (an unknown name raises ValueError
///     that lists them): ``properties``, ``sort``, ``group``, ``filters``, ``formulas``, ``view_options``, ``new_note``,
///     ``new_note_hint``, ``invalid_note_name``, ``create``, ``cancel``, ``add``, ``remove``, ``hide``, ``add_property``,
///     ``add_sort``, ``ascending``, ``descending``, ``none``, ``all_of``, ``any_of``, ``none_of``, ``condition_hint``,
///     ``add_condition``, ``add_group``, ``view_filters``, ``global_filters``, ``show_column``, ``invalid_name``,
///     ``name_exists``, ``delete_formula``, ``add_formula``, ``formula_name_hint``, ``formula_expr_hint``, ``preview_busy``,
///     ``view_name``, ``view_type``, ``type_table``, ``type_cards``, ``type_list``, ``limit``, ``no_limit``, ``duplicate``,
///     ``copy_suffix``, ``new_view``, ``new_view_name``, ``delete_view``, ``confirm_delete``, ``add_item_hint``,
///     ``remove_item`` (also ``loading``, ``no_rows``, ``foreign_view``, ``empty_group``, ``count``, ``excluded``)
///
/// Returns:
///     list[tuple]: what was done in this frame: ``("open", path, None)`` (the name of a note was clicked, or a double click
///     on a row: open it), ``("change", path, key, value, kind, previous)`` (a property was edited; ``previous`` is the value the cell showed, in the shape of ``value``: compare it with the file before writing, and refuse the write if the file changed meanwhile; give ``[("set", key, value,
///     kind)]`` to `frontmatter_write` with the text of the note, and write the file; ``kind`` is "empty", "text",
///     "number", "bool", "date", "datetime" or "list") and ``("rejected", path, key, reason)`` (a text that is not a value
///     of the type of the property: nothing is to be written), ``("config", edit)`` (the person changed the configuration of the
///     base, e.g. ``("set_sort", 0, [("file.name", "DESC")])``: read the ``.base`` text, give ``[edit]`` to `base_apply` and write the
///     result with the same guarded write as the notes; the view already shows the change) and ``("create", name, folder, properties)``
///     (a new note was asked: create ``folder/name.md`` (folder from the vault, or None) with ``properties``, a list of ``(key, value,
///     kind)`` that the filters imply, e.g. ``file.hasTag("x")`` gives ``("tags", ["x"], "list")``, and open it; the core creates nothing)
///
/// Example::
///
///     base = BaseView()
///
///     def update_func(ctx):
///         for event in base_view(base, base_path, vault, max_height=400):
///             if event[0] == "open":
///                 open_note(event[1])
///             elif event[0] == "change":
///                 _, path, key, value, kind, previous = event
///                 text = open(path, encoding="utf-8").read()
///                 open(path, "w", encoding="utf-8").write(frontmatter_write(text, [("set", key, value, kind)]))
#[pyfunction]
#[pyo3(signature = (view, path, index, **kwargs))]
unsafe fn base_view(py: Python<'_>, view: &Bound<'_, BaseView>, path: &str, index: &Bound<'_, VaultIndex>, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyList>> {
    let ui = current_ui(&UI)?;
    let mut o = BaseViewOptions::new(kwarg::<String>(kwargs, "id")?.unwrap_or_else(|| "base".to_owned()));
    if let Some(e) = kwarg::<bool>(kwargs, "editable")? {
        o.editable = e;
    }
    if let Some(s) = kwarg::<bool>(kwargs, "status")? {
        o.status = s;
    }
    o.max_height = kwarg::<f32>(kwargs, "max_height")?.filter(|h| *h > 0.0);
    if let Some(w) = kwarg::<f32>(kwargs, "card_width")? {
        if !w.is_finite() || w <= 0.0 {
            return Err(PyValueError::new_err("card_width must be a positive number"));
        }
        o.card_width = w;
    }
    if let Some(s) = kwarg::<f64>(kwargs, "refresh")? {
        if !s.is_finite() || s < 0.0 {
            return Err(PyValueError::new_err("refresh must be a number of seconds, 0 or more"));
        }
        o.refresh = Duration::from_secs_f64(s);
    }
    macro_rules! text {
        ($kw:literal, $field:ident) => {
            if let Some(t) = kwarg::<String>(kwargs, $kw)? {
                o.texts.$field = t;
            }
        };
    }
    text!("loading_text", loading);
    text!("no_rows_text", no_rows);
    text!("foreign_view_text", foreign_view);
    text!("empty_group_text", empty_group);
    text!("count_text", count);
    text!("excluded_text", excluded);
    if let Some(b) = kwarg::<bool>(kwargs, "configurable")? {
        o.configurable = b;
    }
    if let Some(texts) = kwarg::<HashMap<String, String>>(kwargs, "texts")? {
        for (k, v) in texts {
            if !set_text(&mut o.texts, &k, v) {
                return Err(PyValueError::new_err(format!("unknown text {k:?}: the keys are {}", TEXT_KEYS.join(", "))));
            }
        }
    }
    let this = kwarg::<String>(kwargs, "this")?.map(PathBuf::from);
    let output = {
        let idx = index.borrow();
        let mut v = view.borrow_mut();
        pyegui_core::base_view::base_view(ui, &mut v.state, Path::new(path), this.as_deref(), idx.core(), &o)
    };
    let out = PyList::empty(py);
    for open in output.opens {
        if let Some(p) = open.path {
            out.append(("open", p.to_string_lossy().into_owned(), py.None()))?;
        }
    }
    for c in output.changes {
        out.append(("change", c.path.to_string_lossy().into_owned(), c.key.clone(), value_to_py(py, &c.value)?, kind_name(&c.value), value_to_py(py, &c.previous)?))?;
    }
    for r in output.rejected {
        out.append(("rejected", r.path.to_string_lossy().into_owned(), r.key, r.reason))?;
    }
    for e in &output.config {
        out.append(("config", edit_to_py(py, e)?))?;
    }
    if let Some(c) = output.create {
        let props = PyList::empty(py);
        for (k, v) in &c.properties {
            props.append((k, value_to_py(py, v)?, kind_name(v)))?;
        }
        out.append(("create", c.name, c.folder, props))?;
    }
    Ok(out.unbind())
}

macro_rules! text_keys {
    ($($f:ident),* $(,)?) => {
        pub(crate) const TEXT_KEYS: &[&str] = &[$(stringify!($f)),*];
        pub(crate) fn set_text(t: &mut pyegui_core::base_view::BaseTexts, key: &str, value: String) -> bool {
            match key {
                $(stringify!($f) => t.$f = value,)*
                _ => return false,
            }
            true
        }
    };
}

text_keys!(
    loading, no_rows, foreign_view, empty_group, count, excluded, properties, sort, group, filters, formulas, view_options, new_note, new_note_hint,
    invalid_note_name, create, cancel, add, remove, hide, add_property, add_sort, ascending, descending, none, all_of, any_of, none_of, condition_hint,
    add_condition, add_group, view_filters, global_filters, show_column, invalid_name, name_exists, delete_formula, add_formula, formula_name_hint,
    formula_expr_hint, preview_busy, view_name, view_type, type_table, type_cards, type_list, limit, no_limit, duplicate, copy_suffix, new_view,
    new_view_name, delete_view, confirm_delete, add_item_hint, remove_item,
);

fn dir_name(k: &SortKey) -> &'static str {
    if k.descending { "DESC" } else { "ASC" }
}

pub(crate) fn sort_to_py<'py>(py: Python<'py>, k: &SortKey) -> PyResult<Bound<'py, PyAny>> {
    Ok((&k.property, dir_name(k)).into_pyobject(py)?.into_any())
}

pub(crate) fn sort_from_py(v: &Bound<'_, PyAny>) -> PyResult<SortKey> {
    let (property, direction): (String, String) = v.extract().map_err(|_| PyValueError::new_err("a sort key is (property, \"ASC\" or \"DESC\")"))?;
    Ok(SortKey { property, descending: direction.eq_ignore_ascii_case("desc") })
}

fn edit_to_py<'py>(py: Python<'py>, e: &BaseEdit) -> PyResult<Bound<'py, PyAny>> {
    let t = |items: Vec<Bound<'py, PyAny>>| -> PyResult<Bound<'py, PyAny>> { Ok(PyTuple::new(py, items)?.into_any()) };
    let s = |x: &str| -> PyResult<Bound<'py, PyAny>> { Ok(x.into_pyobject(py)?.into_any()) };
    let n = |x: usize| -> PyResult<Bound<'py, PyAny>> { Ok(x.into_pyobject(py)?.into_any()) };
    let opt = |x: Option<Bound<'py, PyAny>>| x.unwrap_or_else(|| py.None().into_bound(py));
    let filter = |f: &Option<Filter>| -> PyResult<Bound<'py, PyAny>> { Ok(opt(f.as_ref().map(|f| filter_to_py(py, f)).transpose()?)) };
    match e {
        BaseEdit::SetOrder { view, order } => t(vec![s("set_order")?, n(*view)?, PyList::new(py, order)?.into_any()]),
        BaseEdit::SetSort { view, sort } => t(vec![s("set_sort")?, n(*view)?, PyList::new(py, sort.iter().map(|k| sort_to_py(py, k)).collect::<PyResult<Vec<_>>>()?)?.into_any()]),
        BaseEdit::SetGroup { view, group } => t(vec![s("set_group")?, n(*view)?, opt(group.as_ref().map(|g| sort_to_py(py, g)).transpose()?)]),
        BaseEdit::SetViewFilters { view, filters } => t(vec![s("set_view_filters")?, n(*view)?, filter(filters)?]),
        BaseEdit::SetFilters { filters } => t(vec![s("set_filters")?, filter(filters)?]),
        BaseEdit::SetLimit { view, limit } => t(vec![s("set_limit")?, n(*view)?, opt(limit.map(|l| n(l)).transpose()?)]),
        BaseEdit::RenameView { view, name } => t(vec![s("rename_view")?, n(*view)?, s(name)?]),
        BaseEdit::AddView { kind, name } => t(vec![s("add_view")?, s(kind)?, s(name)?]),
        BaseEdit::DuplicateView { view, name } => t(vec![s("duplicate_view")?, n(*view)?, s(name)?]),
        BaseEdit::DeleteView { view } => t(vec![s("delete_view")?, n(*view)?]),
        BaseEdit::SetViewType { view, kind } => t(vec![s("set_view_type")?, n(*view)?, s(kind)?]),
        BaseEdit::SetDisplayName { id, name } => t(vec![s("set_display_name")?, s(id)?, opt(name.as_ref().map(|x| s(x)).transpose()?)]),
        BaseEdit::SetFormula { name, expr } => t(vec![s("set_formula")?, s(name)?, opt(expr.as_ref().map(|x| s(x)).transpose()?)]),
        BaseEdit::RenameFormula { from, to } => t(vec![s("rename_formula")?, s(from)?, s(to)?]),
    }
}

pub(crate) fn filter_from_py(v: &Bound<'_, PyAny>) -> PyResult<Option<Filter>> {
    if v.is_none() {
        return Ok(None);
    }
    if let Ok(text) = v.extract::<String>() {
        return Ok(Some(Filter::Expr(text)));
    }
    let d = v.cast::<PyDict>().map_err(|_| PyValueError::new_err("a filter is None, an expression (str) or {\"and\" | \"or\" | \"not\": [filters]}"))?;
    let mut parts = vec![];
    for (k, items) in d.iter() {
        let key: String = k.extract()?;
        let kids = items.try_iter()?.map(|i| filter_from_py(&i?)).collect::<PyResult<Vec<_>>>()?.into_iter().flatten().collect();
        parts.push(match key.as_str() {
            "and" => Filter::And(kids),
            "or" => Filter::Or(kids),
            "not" => Filter::Not(kids),
            other => return Err(PyValueError::new_err(format!("unknown filter key {other:?}: and, or, not"))),
        });
    }
    Ok(match parts.len() {
        0 => None,
        1 => parts.pop(),
        _ => Some(Filter::And(parts)),
    })
}

fn edit_from_py(e: &Bound<'_, PyAny>) -> PyResult<BaseEdit> {
    let t = e.cast::<PyTuple>().map_err(|_| PyValueError::new_err("an edit is a tuple, as `base_view` returns in (\"config\", edit)"))?;
    let part = |i: usize| -> PyResult<Bound<'_, PyAny>> { t.get_item(i).map_err(|_| PyValueError::new_err("the edit is incomplete")) };
    let what: String = part(0)?.extract()?;
    let view = |i: usize| -> PyResult<usize> { part(i)?.extract() };
    let text = |i: usize| -> PyResult<String> { part(i)?.extract() };
    let opt_text = |i: usize| -> PyResult<Option<String>> { part(i)?.extract() };
    Ok(match what.as_str() {
        "set_order" => BaseEdit::SetOrder { view: view(1)?, order: part(2)?.extract()? },
        "set_sort" => BaseEdit::SetSort { view: view(1)?, sort: part(2)?.try_iter()?.map(|k| sort_from_py(&k?)).collect::<PyResult<_>>()? },
        "set_group" => {
            let g = part(2)?;
            BaseEdit::SetGroup { view: view(1)?, group: if g.is_none() { None } else { Some(sort_from_py(&g)?) } }
        }
        "set_view_filters" => BaseEdit::SetViewFilters { view: view(1)?, filters: filter_from_py(&part(2)?)? },
        "set_filters" => BaseEdit::SetFilters { filters: filter_from_py(&part(1)?)? },
        "set_limit" => BaseEdit::SetLimit { view: view(1)?, limit: part(2)?.extract()? },
        "rename_view" => BaseEdit::RenameView { view: view(1)?, name: text(2)? },
        "add_view" => BaseEdit::AddView { kind: text(1)?, name: text(2)? },
        "duplicate_view" => BaseEdit::DuplicateView { view: view(1)?, name: text(2)? },
        "delete_view" => BaseEdit::DeleteView { view: view(1)? },
        "set_view_type" => BaseEdit::SetViewType { view: view(1)?, kind: text(2)? },
        "set_display_name" => BaseEdit::SetDisplayName { id: text(1)?, name: opt_text(2)? },
        "set_formula" => BaseEdit::SetFormula { name: text(1)?, expr: opt_text(2)? },
        "rename_formula" => BaseEdit::RenameFormula { from: text(1)?, to: text(2)? },
        other => return Err(PyValueError::new_err(format!("unknown edit {other:?}"))),
    })
}

/// Applies changes of the configuration of a base to the text of its ``.base`` file and returns the new text. **Only the
/// lines of what changes are written again**: the other keys, the comments, the quoting, the formulas (the TaskNotes ones
/// are a thousand characters long), the line endings and the options of the plugin views that are not known (``showScheduled``,
/// ``calendarView``...) stay byte for byte. The result is read again; a text that would not read back is refused.
/// `base_view` returns the changes asked by its toolbar as ``("config", edit)`` events: give the edits to this function with
/// the text you have just read, and write the result with your guarded write.
///
/// Args:
///     text (str): the text of the ``.base``
///     edits (list[tuple]): applied in order, each one of ``("set_order", view, [id, ...])``, ``("set_sort", view, [(property,
///         "ASC" or "DESC"), ...])``, ``("set_group", view, None or (property, direction))``, ``("set_view_filters", view,
///         filter)``, ``("set_filters", filter)`` (``filter`` is None, an expression ``str`` or ``{"and": [filter, ...]}``, ``"or"``,
///         ``"not"``, as `base_parse` gives them), ``("set_limit", view, None or int)``, ``("rename_view", view, name)``,
///         ``("add_view", kind, name)``, ``("duplicate_view", view, name)``, ``("delete_view", view)``, ``("set_view_type",
///         view, kind)``, ``("set_display_name", id, None or str)``, ``("set_formula", name, None or expression)`` (adds, changes or
///         deletes), ``("rename_formula", old, new)`` (also in the places that name it). ``view`` is the index in the views
///
/// Returns:
///     str: the new text. Raises ValueError with the reason (no such view, a name taken, a layout of the file that cannot
///     be edited such as ``views: [...]``)
///
/// Example::
///
///     text = open(path, encoding="utf-8").read()
///     text = base_apply(text, [("set_limit", 0, 20), ("set_formula", "double", "price * 2")])
#[pyfunction]
fn base_apply(text: &str, edits: &Bound<'_, PyAny>) -> PyResult<String> {
    let list = edits.try_iter()?.map(|e| edit_from_py(&e?)).collect::<PyResult<Vec<_>>>()?;
    std::panic::catch_unwind(|| base_edit::apply(text, &list))
        .map_err(|_| PyValueError::new_err("internal error while editing the base"))?
        .map_err(|e| PyValueError::new_err(e.to_string()))
}

/// Reads the text of a ``.base`` and lists what is wrong, for a Source mode that shows the YAML: the YAML that does not
/// parse (with the line and the column of the parser) and the formulas and filters that are not expressions (on the line of
/// the formula, or of the filter). The view reads the file again by itself when the app writes it.
///
/// Args:
///     text (str): the text of the ``.base``
///
/// Returns:
///     list[tuple]: ``(line, column, message)``, both from 1; empty when the base reads
///
/// Example::
///
///     for line, col, message in base_validate(text):
///         print(f"{line}:{col} {message}")
#[pyfunction]
fn base_validate(text: &str) -> PyResult<Vec<(usize, usize, String)>> {
    let errors = std::panic::catch_unwind(|| base_edit::validate(text)).map_err(|_| PyValueError::new_err("internal error while reading the base"))?;
    Ok(errors.into_iter().map(|e| (e.line, e.col, e.message)).collect())
}

pub(crate) fn filter_to_py<'py>(py: Python<'py>, f: &Filter) -> PyResult<Bound<'py, PyAny>> {
    Ok(match f {
        Filter::Expr(s) => s.into_pyobject(py)?.into_any(),
        Filter::And(v) | Filter::Or(v) | Filter::Not(v) => {
            let key = match f {
                Filter::And(_) => "and",
                Filter::Or(_) => "or",
                _ => "not",
            };
            let d = PyDict::new(py);
            d.set_item(key, v.iter().map(|c| filter_to_py(py, c)).collect::<PyResult<Vec<_>>>()?)?;
            d.into_any()
        }
    })
}

/// Reads the text of a ``.base`` file. Keys that are not known are ignored.
///
/// Args:
///     text (str): the YAML of the base
///
/// Returns:
///     dict: ``filters`` (an expression ``str`` or a dict ``{"and": [...]}`` / ``"or"`` / ``"not"``, or None), ``formulas``
///     (dict name to expression), ``properties`` (dict property id to its ``displayName``) and ``views``: a list of dicts
///     with ``type``, ``name``, ``filters``, ``order`` (list), ``sort`` (list of ``{"property", "direction"}``),
///     ``group_by`` (``{"property", "direction"}`` or None), ``limit``, ``summaries`` and ``column_size`` (dicts).
///     A base without views has one table. Raises ValueError when the text is not a YAML mapping
///
/// Example::
///
///     base = base_parse(open("Tasks.base", encoding="utf-8").read())
///     [v["name"] for v in base["views"]]
#[pyfunction]
fn base_parse<'py>(py: Python<'py>, text: &str) -> PyResult<Bound<'py, PyDict>> {
    let base = std::panic::catch_unwind(|| Base::parse(text)).map_err(|_| PyValueError::new_err("internal error while reading the base"))?.map_err(PyValueError::new_err)?;
    let out = PyDict::new(py);
    out.set_item("filters", base.filters.as_ref().map(|f| filter_to_py(py, f)).transpose()?)?;
    out.set_item("formulas", base.formulas.iter().cloned().collect::<HashMap<_, _>>())?;
    out.set_item("properties", base.display_names.iter().cloned().collect::<HashMap<_, _>>())?;
    let views = PyList::empty(py);
    for v in &base.views {
        let d = PyDict::new(py);
        d.set_item("type", &v.kind)?;
        d.set_item("name", &v.name)?;
        d.set_item("filters", v.filters.as_ref().map(|f| filter_to_py(py, f)).transpose()?)?;
        d.set_item("order", &v.order)?;
        let sort_item = |k: &pyegui_core::base::SortKey| -> PyResult<Bound<'py, PyDict>> {
            let s = PyDict::new(py);
            s.set_item("property", &k.property)?;
            s.set_item("direction", if k.descending { "DESC" } else { "ASC" })?;
            Ok(s)
        };
        d.set_item("sort", v.sort.iter().map(&sort_item).collect::<PyResult<Vec<_>>>()?)?;
        d.set_item("group_by", v.group_by.as_ref().map(&sort_item).transpose()?)?;
        d.set_item("limit", v.limit)?;
        d.set_item("summaries", v.summaries.iter().cloned().collect::<HashMap<_, _>>())?;
        d.set_item("column_size", v.column_size.iter().cloned().collect::<HashMap<_, _>>())?;
        views.append(d)?;
    }
    out.set_item("views", views)?;
    Ok(out)
}

fn v_from_py(v: &Bound<'_, PyAny>) -> PyResult<V> {
    if v.is_none() {
        return Ok(V::Null);
    }
    if let Ok(b) = v.cast::<PyBool>() {
        return Ok(V::Bool(b.is_true()));
    }
    if let Ok(list) = v.cast::<PyList>() {
        return Ok(V::List(list.iter().map(|x| v_from_py(&x)).collect::<PyResult<_>>()?));
    }
    if let Ok(d) = v.cast::<PyDict>() {
        let mut items = vec![];
        for (k, x) in d.iter() {
            items.push((k.str()?.to_string(), v_from_py(&x)?));
        }
        return Ok(V::Map(items));
    }
    if let Ok(i) = v.extract::<i64>() {
        return Ok(V::Num(i as f64));
    }
    if let Ok(f) = v.extract::<f64>() {
        return Ok(V::Num(f));
    }
    // a str: a date if it has the shape of one, a link `[[note]]`
    Ok(base_expr::from_text(&v.str()?.to_string()))
}

fn v_to_py<'py>(py: Python<'py>, v: &V) -> PyResult<Bound<'py, PyAny>> {
    Ok(match v {
        V::Null => py.None().into_bound(py),
        V::Bool(b) => PyBool::new(py, *b).to_owned().into_any(),
        V::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => (*n as i64).into_pyobject(py)?.into_any(),
        V::Num(n) => n.into_pyobject(py)?.into_any(),
        V::List(l) => PyList::new(py, l.iter().map(|x| v_to_py(py, x)).collect::<PyResult<Vec<_>>>()?)?.into_any(),
        V::Map(m) => {
            let d = PyDict::new(py);
            for (k, x) in m {
                d.set_item(k, v_to_py(py, x)?)?;
            }
            d.into_any()
        }
        other => other.show().into_pyobject(py)?.into_any(),
    })
}

/// Evaluates an expression of the formula language of the Bases of Obsidian for a note with the given properties, for
/// scripts and tests.
///
/// Supported: literals, ``status`` / ``note.status`` / ``note["status"]``, ``file.name`` ``.basename`` ``.path``
/// ``.folder`` ``.ext`` ``.ctime`` ``.mtime`` ``.size`` ``.tags`` ``.links``, ``formula.x``, ``this``, the operators
/// ``== != < <= > >= && || ! + - * / %``, a date plus or minus a duration (``today() + "7 days"``, ``now() - "1d"``);
/// the functions ``if`` (lazy), ``now``, ``today``, ``date``, ``duration``, ``number``, ``list``, ``max``, ``min``, ``file``,
/// ``link``, ``abs``, ``floor``, ``ceil``, ``round``; the methods ``isEmpty``, ``isType``, ``toString``, ``contains``,
/// ``containsAny``, ``containsAll``, ``startsWith``, ``endsWith``, ``lower``, ``upper``, ``trim``, ``title``, ``replace``
/// (a text or a ``/regex/flags``), ``split``, ``slice``, ``repeat``, ``reverse``, ``length``, ``round``, ``toFixed``, ``join``,
/// ``sort``, ``unique``, ``flat``, ``map`` / ``filter`` / ``reduce`` (with ``value``, ``index``, ``acc``), ``format`` (moment
/// tokens, ``[literal]``), ``relative``, ``year`` ``month`` ``day`` ..., ``keys``, ``values``, and of a file ``hasTag``,
/// ``hasLink``, ``inFolder``, ``hasProperty``, ``asLink``. A method called on an empty value gives an empty value.
///
/// Args:
///     expression (str): the expression
///     properties (dict | None): the properties of the note (a str that has the shape of a date is a date)
///
/// Keyword args:
///     formulas (dict[str, str]): the formulas of the base, by name (``formula.name``)
///
///     file_name (str): the file name of the note (default ``note.md``)
///
///     tags (list[str]): the tags of the note
///
///     links (list[str]): the targets of the links of the note
///
/// Returns:
///     the value: None, bool, int or float, str, list, dict; a date, a duration or a link is its text. Raises ValueError
///     with the message when the expression cannot be read or evaluated
///
/// Example::
///
///     base_eval('if(n > 2, "big", "small")', {"n": 3})     # "big"
///     base_eval('(today() + "7 days").format("YYYY-MM-DD")')
#[pyfunction]
#[pyo3(signature = (expression, properties=None, **kwargs))]
fn base_eval<'py>(py: Python<'py>, expression: &str, properties: Option<&Bound<'py, PyDict>>, kwargs: Option<&Bound<'py, PyDict>>) -> PyResult<Bound<'py, PyAny>> {
    let expr = base_expr::parse(expression).map_err(PyValueError::new_err)?;
    let mut props = vec![];
    if let Some(p) = properties {
        for (k, v) in p.iter() {
            props.push((k.str()?.to_string(), v_from_py(&v)?));
        }
    }
    let mut note = NoteData::synthetic(&kwarg::<String>(kwargs, "file_name")?.unwrap_or_else(|| "note.md".to_owned()), props);
    note.tags = kwarg::<Vec<String>>(kwargs, "tags")?.unwrap_or_default().into_iter().map(|t| format!("#{}", t.trim_start_matches('#'))).collect();
    note.links = kwarg::<Vec<String>>(kwargs, "links")?.unwrap_or_default();
    let mut formulas = Formulas::new();
    if let Some(f) = kwarg::<HashMap<String, String>>(kwargs, "formulas")? {
        for (k, v) in f {
            formulas.insert(k, base_expr::parse(&v));
        }
    }
    let note = std::sync::Arc::new(note);
    let now = chrono::Local::now().naive_local();
    let ctx = EvalCtx::new(note.clone(), note, &NoVault, now, &formulas);
    // a bug in the evaluator is an error of the script, never a panic through Python
    let value = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ctx.eval(&expr))).map_err(|_| PyValueError::new_err("internal error while evaluating the expression"))?.map_err(PyValueError::new_err)?;
    v_to_py(py, &value)
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<BaseView>()?;
    m.add_function(wrap_pyfunction!(base_view, m)?)?;
    m.add_function(wrap_pyfunction!(base_parse, m)?)?;
    m.add_function(wrap_pyfunction!(base_apply, m)?)?;
    m.add_function(wrap_pyfunction!(base_validate, m)?)?;
    m.add_function(wrap_pyfunction!(base_eval, m)?)?;
    Ok(())
}
