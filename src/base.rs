//! What the `.vues` wrappers (`src/vues.rs`) share: the filters and the sort keys as Python values, and the texts of
//! the toolbar by their keys. The model is `pyegui_core::base`, the toolbar texts `pyegui_core::toolbar_texts`.

use pyegui_core::base::{Filter, SortKey};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

macro_rules! text_keys {
    ($($f:ident),* $(,)?) => {
        pub(crate) const TEXT_KEYS: &[&str] = &[$(stringify!($f)),*];
        pub(crate) fn set_text(t: &mut pyegui_core::toolbar_texts::BaseTexts, key: &str, value: String) -> bool {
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
    invalid_note_name, create, cancel, add, remove, hide, add_property, search_property, add_sort, ascending, descending, none, all_of, any_of, none_of, condition_hint,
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
