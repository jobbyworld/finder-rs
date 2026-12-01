//! The properties of a markdown note (the YAML block at its top, as Obsidian keeps them), see
//! `pyegui_core::frontmatter` and `pyegui_core::note_properties`: `frontmatter_split`, `frontmatter_read`,
//! `frontmatter_write`, the types of a vault, and the `NoteProperties` block with its `note_properties` function.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

use eframe::egui::Id;
use pyegui_core::frontmatter::{self, Edit, PropType, Value};
use pyegui_core::note_properties::{NoteChange, NotePropertiesOptions, NotePropertiesState};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyTuple};

use crate::{current_ui, kwarg, UI};

pub(crate) fn kind_name(v: &Value) -> &'static str {
    match v {
        Value::Empty => "empty",
        Value::Text(_) => "text",
        Value::Number(_) => "number",
        Value::Bool(_) => "bool",
        Value::Date(_) => "date",
        Value::DateTime(_) => "datetime",
        Value::List(_) => "list",
        Value::Other(_) => "other",
    }
}

pub(crate) fn value_to_py<'py>(py: Python<'py>, v: &Value) -> PyResult<Bound<'py, PyAny>> {
    Ok(match v {
        Value::Empty => py.None().into_bound(py),
        Value::Text(s) | Value::Date(s) | Value::DateTime(s) | Value::Other(s) => s.into_pyobject(py)?.into_any(),
        // a whole number is an int
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => (*n as i64).into_pyobject(py)?.into_any(),
        Value::Number(n) => n.into_pyobject(py)?.into_any(),
        Value::Bool(b) => pyo3::types::PyBool::new(py, *b).to_owned().into_any(),
        Value::List(items) => PyList::new(py, items)?.into_any(),
    })
}

/// A Python value as a value of a property. `kind` is "text", "date", "datetime", "number", "bool", "list" or
/// "empty"; without it a str that has the shape of a date or of a datetime is one
fn value_from_py(v: &Bound<'_, PyAny>, kind: Option<&str>) -> PyResult<Value> {
    if v.is_none() || kind == Some("empty") {
        return Ok(Value::Empty);
    }
    if let Ok(b) = v.extract::<bool>() {
        return Ok(Value::Bool(b));
    }
    if let Ok(list) = v.cast::<PyList>() {
        return Ok(Value::List(list.iter().map(|x| x.str().map(|s| s.to_string())).collect::<PyResult<_>>()?));
    }
    if let Ok(t) = v.cast::<PyTuple>() {
        return Ok(Value::List(t.iter().map(|x| x.str().map(|s| s.to_string())).collect::<PyResult<_>>()?));
    }
    if let Ok(i) = v.extract::<i64>() {
        return Ok(Value::Number(i as f64));
    }
    if let Ok(f) = v.extract::<f64>() {
        return Ok(Value::Number(f));
    }
    let s = v.str()?.to_string();
    Ok(match kind {
        Some("text") => Value::Text(s),
        Some("date") => Value::Date(s),
        Some("datetime") => Value::DateTime(s),
        _ if frontmatter::is_datetime(&s) => Value::DateTime(s),
        _ if frontmatter::is_date(&s) => Value::Date(s),
        _ => Value::Text(s),
    })
}

fn read_types(types: Option<&Bound<'_, PyDict>>) -> PyResult<HashMap<String, PropType>> {
    let mut out = HashMap::new();
    if let Some(d) = types {
        for (k, v) in d.iter() {
            let name = v.extract::<String>()?;
            let ty = PropType::parse(&name).ok_or_else(|| PyValueError::new_err(format!("unknown property type {name:?}: {}", type_names())))?;
            out.insert(k.extract::<String>()?, ty);
        }
    }
    Ok(out)
}

fn type_names() -> String {
    PropType::ALL.iter().map(|t| t.name()).collect::<Vec<_>>().join(", ")
}

/// Cuts the text of a note into its properties and its body.
///
/// The properties are the lines between a first line ``---`` and the next line ``---`` (or ``...``). A ``---`` in
/// the body is not looked at. Without a closing line there are no properties.
///
/// Args:
///     text (str): the text of the note
///
/// Returns:
///     tuple[str | None, str]: ``(properties, body)``: the YAML between the two lines (None when the note has none)
///     and what follows the closing line. ``front + body`` is not the text: the two ``---`` lines are left out
///
/// Example::
///
///     front, body = frontmatter_split(open("note.md", encoding="utf-8").read())
#[pyfunction]
fn frontmatter_split(text: &str) -> (Option<String>, String) {
    let s = frontmatter::split(text);
    (s.front.map(str::to_owned), s.body.to_owned())
}

/// Reads the properties of a note.
///
/// Args:
///     text (str): the text of the note
///
/// Keyword args:
///     types (dict[str, str]): the type of each property, as in ``.obsidian/types.json`` (``"text"``,
///         ``"multitext"``, ``"number"``, ``"checkbox"``, ``"date"``, ``"datetime"``, ``"tags"``, ``"aliases"``);
///         see `frontmatter_types`. A property that has none gets the type of its value
///
/// Returns:
///     dict: ``present`` (bool: the note has properties), ``error`` (str | None: what is wrong with the YAML; the keys
///     that could be read are listed anyway) and ``properties``, a list in the order of the file. Each one is a dict
///     with ``key``, ``value`` (None for an empty value, a str, an int or float, a bool, a list of str; a date is
///     a str ``"2024-01-31"``), ``kind`` (``"empty"``, ``"text"``, ``"number"``, ``"bool"``, ``"date"``, ``"datetime"``,
///     ``"list"`` or ``"other"``: a map, shown but not written), ``type`` (the type of the property), ``line`` and ``end``
///     (its lines, counted from the first line after the opening ``---``) and ``duplicate`` (True when the key is
///     already above)
///
/// Example::
///
///     info = frontmatter_read(text)
///     lists = [p["key"] for p in info["properties"] if p["kind"] == "list"]
#[pyfunction]
#[pyo3(signature = (text, **kwargs))]
fn frontmatter_read<'py>(py: Python<'py>, text: &str, kwargs: Option<&Bound<'py, PyDict>>) -> PyResult<Bound<'py, PyDict>> {
    let types = read_types(kwarg::<Bound<'py, PyDict>>(kwargs, "types")?.as_ref())?;
    let fm = frontmatter::read(text);
    let out = PyDict::new(py);
    out.set_item("present", fm.present)?;
    out.set_item("error", fm.error.clone())?;
    let list = PyList::empty(py);
    for e in &fm.entries {
        let d = PyDict::new(py);
        d.set_item("key", &e.key)?;
        d.set_item("value", value_to_py(py, &e.value)?)?;
        d.set_item("kind", kind_name(&e.value))?;
        d.set_item("type", frontmatter::type_of(&types, &e.key, &e.value).name())?;
        d.set_item("line", e.line)?;
        d.set_item("end", e.end)?;
        d.set_item("duplicate", e.duplicate)?;
        list.append(d)?;
    }
    out.set_item("properties", list)?;
    Ok(out)
}

fn read_edit(change: &Bound<'_, PyAny>) -> PyResult<Option<Edit>> {
    let t = change.cast::<PyTuple>().map_err(|_| PyValueError::new_err("a change is a tuple: (\"set\", key, value[, kind]), (\"remove\", key) or (\"rename\", old, new)"))?;
    let part = |i: usize| -> PyResult<Bound<'_, PyAny>> { t.get_item(i).map_err(|_| PyValueError::new_err("the change is incomplete")) };
    let what: String = part(0)?.extract()?;
    Ok(match what.as_str() {
        "set" => {
            let kind = if t.len() > 3 { t.get_item(3)?.extract::<Option<String>>()? } else { None };
            Some(Edit::Set { key: part(1)?.extract()?, value: value_from_py(&part(2)?, kind.as_deref())? })
        }
        "remove" => Some(Edit::Remove { key: part(1)?.extract()? }),
        "rename" => Some(Edit::Rename { from: part(1)?.extract()?, to: part(2)?.extract()? }),
        // the type of a property is the vault's, not the note's
        "type" => None,
        other => return Err(PyValueError::new_err(format!("unknown change {other:?}: set, remove, rename or type"))),
    })
}

/// Applies changes to the text of a note and returns the new text. **Only the lines of the keys that change are
/// written again**: the comments, the blank lines, the order of the other properties, the line endings (LF or CRLF)
/// and the body stay as they were. A key that is not there is added at the end of the properties; a note without
/// properties gets them at its top.
///
/// Args:
///     text (str): the text of the note
///     changes (list[tuple]): applied in order, each one of
///
///         - ``("set", key, value)`` or ``("set", key, value, kind)``: the value is None (empty), a str, an int or a
///           float, a bool or a list of str. A str that has the shape of a date (``"2024-01-31"``) or of a datetime
///           (``"2024-01-31T10:30"``) is written as one; ``kind`` ("text", "date", "datetime") says it otherwise
///         - ``("remove", key)``
///         - ``("rename", old, new)``: raises ValueError when ``new`` is already there
///         - ``("type", key, type)`` is ignored: the type is kept by the vault (`frontmatter_types_set`). This lets the
///           list returned by `note_properties` be given as it is
///
/// Returns:
///     str: the new text
///
/// Example::
///
///     text = frontmatter_write(text, [("set", "status", "done"), ("set", "tags", ["a", "b"]), ("remove", "draft")])
#[pyfunction]
fn frontmatter_write(text: &str, changes: &Bound<'_, PyAny>) -> PyResult<String> {
    let mut edits = Vec::new();
    for change in changes.try_iter()? {
        edits.extend(read_edit(&change?)?);
    }
    frontmatter::apply(text, &edits).map_err(|e| PyValueError::new_err(e.to_string()))
}

/// The types of the properties of a vault, read from ``<vault>/.obsidian/types.json``.
///
/// Args:
///     vault (str): the folder of the vault
///
/// Returns:
///     dict[str, str]: the type of each property that has one (empty when the file is missing)
///
/// Example::
///
///     types = frontmatter_types("/Users/me/Documents/Vault")
#[pyfunction]
fn frontmatter_types(vault: &str) -> HashMap<String, String> {
    frontmatter::read_types(std::path::Path::new(vault)).into_iter().map(|(k, t)| (k, t.name().to_owned())).collect()
}

/// The text of a ``types.json`` with the type of one property set (or removed). The caller reads and writes the file
/// (``<vault>/.obsidian/types.json``): this returns the new text, the other entries of the file are kept.
///
/// Args:
///     json (str): the text of the file ("" when it does not exist yet)
///     key (str): the property
///     type (str | None): ``"text"``, ``"multitext"``, ``"number"``, ``"checkbox"``, ``"date"``, ``"datetime"``,
///         ``"tags"`` or ``"aliases"``; None removes the entry
///
/// Returns:
///     str: the new text of the file
///
/// Example::
///
///     path = os.path.join(vault, ".obsidian", "types.json")
///     old = open(path, encoding="utf-8").read() if os.path.exists(path) else ""
///     open(path, "w", encoding="utf-8").write(frontmatter_types_set(old, "done", "checkbox"))
#[pyfunction]
#[pyo3(name = "frontmatter_types_set")]
fn frontmatter_types_set(json: &str, key: &str, r#type: Option<&str>) -> PyResult<String> {
    let ty = match r#type {
        Some(name) => Some(PropType::parse(name).ok_or_else(|| PyValueError::new_err(format!("unknown property type {name:?}: {}", type_names())))?),
        None => None,
    };
    Ok(frontmatter::types_set(json, key, ty))
}

/// The vault of a note: the nearest folder above it that has a ``.obsidian`` folder.
///
/// Args:
///     path (str): the path of the note
///
/// Returns:
///     str | None: the folder of the vault, None when the note is in none
///
/// Example::
///
///     vault = frontmatter_vault(path)
///     types = frontmatter_types(vault) if vault else {}
#[pyfunction]
fn frontmatter_vault(path: &str) -> Option<String> {
    frontmatter::find_vault(std::path::Path::new(path)).map(|p| p.to_string_lossy().into_owned())
}

/// The state of a properties block: whether it is open, the field being typed in. Create it once, outside the update
/// function, and draw it with note_properties().
///
/// Args:
///     open (bool): the block is open (True, default)
///
/// Attributes (read and write):
///     open (bool): the block is open
///
/// Usage::
///
///     props = NoteProperties()
///
///     def update_func(ctx):
///         changes = note_properties(props, text)
#[pyclass]
pub(crate) struct NoteProperties(NotePropertiesState);

impl Deref for NoteProperties {
    type Target = NotePropertiesState;
    fn deref(&self) -> &NotePropertiesState {
        &self.0
    }
}

impl DerefMut for NoteProperties {
    fn deref_mut(&mut self) -> &mut NotePropertiesState {
        &mut self.0
    }
}

#[pymethods]
impl NoteProperties {
    #[new]
    #[pyo3(signature = (open=true))]
    fn new(open: bool) -> Self {
        NoteProperties(NotePropertiesState::new(open))
    }

    #[getter]
    fn get_open(&self) -> bool {
        self.open
    }

    #[setter]
    fn set_open(&mut self, open: bool) {
        self.open = open;
    }
}

/// Draws the "Properties" block of a note, as Obsidian shows it above the text, and returns what the person changed.
///
/// A folding block with a row for each property of the note: the name, then an editor chosen by the type of the
/// property (a text field, a number field, a check box, a date field that understands "demain" and "12/03/2026", chips
/// for the lists, tags and aliases with a field to add one). A click on a name opens its menu (rename, type, remove),
/// the last row adds a property. It is built on `property_set`, so it takes the look of the theme.
///
/// The block keeps no text and writes no file. Give it the text of the note at each frame, apply the changes it returns
/// with `frontmatter_write` and save the note; a ``"type"`` change is for ``types.json``, see `frontmatter_types_set`.
///
/// Args:
///     state (NoteProperties): the state (create it once, outside the update function)
///     text (str): the text of the note (the whole file: the properties are read from its top)
///
/// Keyword args:
///     types (dict[str, str]): the types of the vault, see `frontmatter_types` (read them once, not at each frame)
///
///     key (str): what the note is, its path: when it changes, what was being typed is dropped
///
///     title (str): the title of the block (default "Properties")
///
///     editable (bool): False to show the properties without editing them (default True)
///
///     max_height (float): the rows scroll beyond this height (default 360)
///
///     row_height (float): default 28
///
///     suggestions (dict[str, list[str]]): the values offered to a list, by property (the tags of the vault for ``tags``)
///
///     id (str): tells two blocks with one state apart
///
///     type_labels (dict[str, str]): the names of the types, by type (``{"checkbox": "Case à cocher"}``)
///
///     add_label, name_hint, rename_label, remove_label, type_menu_label, empty_text, invalid_text, exists_text,
///     date_hint, datetime_hint, list_hint (str): the texts of the widget, to translate it
///
/// Returns:
///     list[tuple]: the changes of this frame, in order: ``("set", key, value, kind)`` (the value as for
///     `frontmatter_write`, ``kind`` is "empty", "text", "number", "bool", "date", "datetime" or "list"; a new property
///     is a ``set`` with an empty value), ``("remove", key)``, ``("rename", old, new)`` and ``("type", key, type)``.
///     The list can be given to `frontmatter_write` as it is
///
/// Example::
///
///     state = NoteProperties()
///     text = open(path, encoding="utf-8").read()
///     types = frontmatter_types(frontmatter_vault(path) or "")
///
///     def update_func(ctx):
///         global text
///         changes = note_properties(state, text, types=types, key=path)
///         if changes:
///             text = frontmatter_write(text, changes)
///             open(path, "w", encoding="utf-8").write(text)
///             for kind, *args in changes:
///                 if kind == "type":
///                     types[args[0]] = args[1]
#[pyfunction]
#[pyo3(signature = (state, text, **kwargs))]
unsafe fn note_properties(py: Python<'_>, state: &Bound<'_, NoteProperties>, text: &str, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyList>> {
    let ui = current_ui(&UI)?;
    let types = read_types(kwarg::<Bound<'_, PyDict>>(kwargs, "types")?.as_ref())?;
    let id = match kwarg::<String>(kwargs, "id")? {
        Some(id) => Id::unique(("pyegui-note-properties", id)),
        None => Id::unique(("pyegui-note-properties", state.as_ptr() as usize)),
    };
    let mut o = NotePropertiesOptions::new(id);
    o.key = kwarg::<String>(kwargs, "key")?.unwrap_or_default();
    o.editable = kwarg::<bool>(kwargs, "editable")?.unwrap_or(true);
    o.row_height = kwarg::<f32>(kwargs, "row_height")?.unwrap_or(o.row_height);
    o.max_height = kwarg::<f32>(kwargs, "max_height")?.unwrap_or(o.max_height);
    macro_rules! label {
        ($field:ident) => {
            if let Some(t) = kwarg::<String>(kwargs, stringify!($field))? {
                o.$field = t;
            }
        };
    }
    label!(title);
    label!(add_label);
    label!(name_hint);
    label!(rename_label);
    label!(remove_label);
    label!(type_menu_label);
    label!(empty_text);
    label!(invalid_text);
    label!(exists_text);
    label!(date_hint);
    label!(datetime_hint);
    label!(list_hint);
    if let Some(d) = kwarg::<Bound<'_, PyDict>>(kwargs, "suggestions")? {
        for (k, v) in d.iter() {
            o.suggestions.insert(k.extract()?, v.extract()?);
        }
    }
    if let Some(d) = kwarg::<Bound<'_, PyDict>>(kwargs, "type_labels")? {
        for (k, v) in d.iter() {
            let name = k.extract::<String>()?;
            let ty = PropType::parse(&name).ok_or_else(|| PyValueError::new_err(format!("unknown property type {name:?}: {}", type_names())))?;
            let at = PropType::ALL.iter().position(|t| *t == ty).unwrap_or(0);
            o.type_labels[at] = v.extract()?;
        }
    }
    let fm = frontmatter::read(text);
    let changes = {
        let mut state = state.borrow_mut();
        pyegui_core::note_properties::note_properties(ui, &mut state.0, &fm, &types, &o)
    };
    let out = PyList::empty(py);
    for change in changes {
        match change {
            NoteChange::Set { key, value } => out.append(("set", key, value_to_py(py, &value)?, kind_name(&value)))?,
            NoteChange::Remove { key } => out.append(("remove", key))?,
            NoteChange::Rename { from, to } => out.append(("rename", from, to))?,
            NoteChange::SetType { key, ty } => out.append(("type", key, ty.name()))?,
        }
    }
    Ok(out.unbind())
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<NoteProperties>()?;
    m.add_function(wrap_pyfunction!(frontmatter_split, m)?)?;
    m.add_function(wrap_pyfunction!(frontmatter_read, m)?)?;
    m.add_function(wrap_pyfunction!(frontmatter_write, m)?)?;
    m.add_function(wrap_pyfunction!(frontmatter_types, m)?)?;
    m.add_function(wrap_pyfunction!(frontmatter_types_set, m)?)?;
    m.add_function(wrap_pyfunction!(frontmatter_vault, m)?)?;
    m.add_function(wrap_pyfunction!(note_properties, m)?)?;
    Ok(())
}
