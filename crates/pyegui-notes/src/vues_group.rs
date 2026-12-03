//! The grouping of a `.vues` view (`groupBy`, see `docs/vues-format.md`, § 7): the rows of a view split by the value
//! of a field. The groups are the same for the three views, each one draws them its own way: a table folds them, a
//! kanban has one lane per group, a calendar colors its events by group and lets the person hide a group.
//!
//! A group is the text of the cell of the field (a choice gives its label, a date the day, a list its items joined),
//! so two rows with the same text are in the same group. The rows with no value are the group *(vide)*, always last.
//! The groups follow `direction` (`asc` or `desc`) by the value of the field; the rows of a group keep the order of the
//! view (its `sort`). The module only reads: nothing is written for a grouping.

use std::collections::HashMap;

use chrono::NaiveDateTime;

use crate::base::SortKey;
use crate::base_expr::{sort_order, V};
use crate::meta::{MetaDef, MetaType};
use crate::vues::{field, Field, Vues};
use crate::vues_query::{Evaluator, RowData};
use crate::vues_table::{cell_text, VuesTexts};

/// The id of the row of the header of a group in a grid (the label follows)
pub const GROUP_PREFIX: &str = "\u{1}group:";

/// A group of rows
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// the text of the value, or the text of the empty group
    pub label: String,
    /// the index in the rows given, in their order
    pub rows: Vec<usize>,
    /// the rows have no value for the field
    pub empty: bool,
}

/// The groups of the rows by the field of `key`, in the order of `key.descending`; the empty group last. The groups of
/// a choice follow the place of their option in the list (as the sort of a column of choices does), the others the value
pub fn groups_of(rows: &[RowData], ev: &Evaluator, key: &SortKey, vues: &Vues, defs: &[MetaDef], now: NaiveDateTime, texts: &VuesTexts) -> Vec<Group> {
    let format = vues.format_of(&key.property);
    let choice = match field(&key.property) {
        Field::Meta(name) => defs.iter().find(|d| d.name == name && d.ty == MetaType::Choice && !d.is_multiple()),
        _ => None,
    };
    let mut out: Vec<(Group, V)> = vec![];
    let mut at: HashMap<String, usize> = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        let v = ev.value(&ev.note(row), &key.property).unwrap_or(V::Null);
        let text = cell_text(&v, format, now, texts);
        let (label, empty) = if text.trim().is_empty() { (texts.no_group.clone(), true) } else { (text, false) };
        match at.get(&label) {
            Some(&g) => out[g].0.rows.push(i),
            None => {
                at.insert(label.clone(), out.len());
                out.push((Group { label, rows: vec![i], empty }, v));
            }
        }
    }
    out.sort_by(|a, b| match (a.0.empty, b.0.empty) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        (false, false) => {
            let place = |v: &V| match (choice, v) {
                (Some(d), V::Str(l)) => d.config.options.iter().position(|o| o.label == *l),
                _ => None,
            };
            let o = match (place(&a.1), place(&b.1)) {
                (Some(x), Some(y)) => x.cmp(&y),
                _ => sort_order(&a.1, &b.1),
            };
            if key.descending { o.reverse() } else { o }
        }
    });
    out.into_iter().map(|(g, _)| g).collect()
}

/// The group of each row, by index in the groups (every row is in one)
pub fn group_of_rows(count: usize, groups: &[Group]) -> Vec<usize> {
    let mut out = vec![0; count];
    for (g, group) in groups.iter().enumerate() {
        for &r in &group.rows {
            if let Some(slot) = out.get_mut(r) {
                *slot = g;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vues_query::Ctx;
    use crate::vues_query::TagNode;
    use chrono::NaiveDate;

    fn row(path: &str, client: Option<&str>) -> RowData {
        RowData { path: path.into(), name: path.rsplit('/').next().unwrap().into(), metas: vec![("Client".into(), client.map_or(V::Null, |c| V::Str(c.into())))], ..Default::default() }
    }

    #[test]
    fn rows_are_grouped_by_the_text_of_the_value_the_empty_group_last() {
        let v = Vues::parse("version: 1\n").unwrap();
        let tags: Vec<TagNode> = vec![];
        let now = NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let q = Ctx { file: std::path::Path::new("/r/t.vues"), roots: vec![], sep: '/', fold_paths: false, defs: &[], tags: &tags, now, force_residual: false };
        let ev = Evaluator::new(&v, &q);
        let rows = vec![row("/r/a", Some("Martin")), row("/r/b", None), row("/r/c", Some("Dupont")), row("/r/d", Some("Martin")), row("/r/e", Some(""))];
        let texts = VuesTexts::default();
        let asc = groups_of(&rows, &ev, &SortKey { property: "Client".into(), descending: false }, &v, &[], now, &texts);
        assert_eq!(asc.iter().map(|g| (g.label.as_str(), g.rows.clone())).collect::<Vec<_>>(), [("Dupont", vec![2]), ("Martin", vec![0, 3]), ("(vide)", vec![1, 4])]);
        assert!(asc[2].empty && !asc[0].empty);
        let desc = groups_of(&rows, &ev, &SortKey { property: "Client".into(), descending: true }, &v, &[], now, &texts);
        assert_eq!(desc.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(), ["Martin", "Dupont", "(vide)"]);
        assert_eq!(group_of_rows(rows.len(), &asc), [1, 2, 0, 1, 2]);
        // a field that does not exist: one group
        let none = groups_of(&rows, &ev, &SortKey { property: "Inconnue".into(), descending: false }, &v, &[], now, &texts);
        assert_eq!(none.len(), 1);
        assert!(none[0].empty && none[0].rows.len() == 5);
        assert!(groups_of(&[], &ev, &SortKey { property: "Client".into(), descending: false }, &v, &[], now, &texts).is_empty());
    }
}
