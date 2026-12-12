//! *Enregistrer comme vue…*: the state of a file view (the list, the tree) written as a `.vues` of its folder, with
//! one table view: its columns and their widths, the sort, the group, the filters of the bar (`quickFilters`, with
//! their switch and their pin), the funnels of the header (as quick filters that are on) and the rules of color
//! (`colorRules`).
//!
//! The operators of the bar (`finder_widgets::view_bar::Op`) have their match in [`crate::vues_rules::Op`]; a value
//! is written the way the `.vues` reads it (`1,5 Mo` is a number of bytes, `lundi` a day `2026-12-07`). What a `.vues`
//! cannot say (the column *Type*, which is a word made from the extension) is left out, written as a comment in the
//! file and named in [`Written::left_out`].
//!
//! Nothing here draws or writes a file.

use finder_widgets::columns::{parse_date, parse_number, ColumnsState, DataType, Filter};
use finder_widgets::view_bar::{Condition, Op as BarOp};

use crate::base_edit::q;
use crate::meta::MetaDef;
use crate::vues_rules::{gen_rules, kind_of, Kind, Op, Rule};

/// What the app tells about the view
pub struct BarView<'a> {
    pub state: &'a ColumnsState,
    /// the name of the view (the tab of the `.vues`)
    pub name: &'a str,
    /// the keys of the columns in their default order (`ColumnsState::ordered` puts the user's order over it)
    pub columns: &'a [String],
    /// the rows are taken under the folder too (the tree), not only in it (the list)
    pub recursive: bool,
    /// the field of a `.vues` that a column key names (`Étiquettes` is `file.tags`, a property `meta.<Nom>`); the
    /// keys of the file views (`name`, `modified`, `size`) are known here
    pub field: &'a dyn Fn(&str) -> Option<String>,
    /// a value of the view as the `.vues` reads it, for a field (a tag shown by its name is written by its path)
    pub value: &'a dyn Fn(&str, &str) -> String,
    pub defs: &'a [MetaDef],
}

/// The text of the `.vues`, and the rules it could not say (in words)
pub struct Written {
    pub text: String,
    pub left_out: Vec<String>,
}

/// The field of a column of the file views: `name`, `modified`, `size` (`kind` has none, see [`order_field`])
pub fn file_field(key: &str) -> Option<String> {
    Some(
        match key {
            "name" => "file.name",
            "modified" => "file.mtime",
            "size" => "file.size",
            _ => return None,
        }
        .to_owned(),
    )
}

/// The field that sorts, groups or shows a column: the column *Type* is the extension there (it orders the files of
/// a kind together), though no filter can be said on it
fn order_field(view: &BarView<'_>, key: &str) -> Option<String> {
    (view.field)(key).or_else(|| file_field(key)).or_else(|| (key == "kind").then(|| "file.ext".to_owned()))
}

fn filter_field(view: &BarView<'_>, key: &str) -> Option<String> {
    (view.field)(key).or_else(|| file_field(key))
}

pub fn vues_from_bar(view: &BarView<'_>) -> Written {
    let state = view.state;
    let mut left_out = vec![];
    let title = |key: &str| state.catalog.iter().find(|(k, _)| k == key).map(|(_, t)| t.clone()).unwrap_or_else(|| if key == "name" { "Nom".into() } else { key.to_owned() });
    let ty = |key: &str| state.catalog_types.get(key).copied().unwrap_or(DataType::Text);

    // the filters of the bar, then the funnels of the header (the one of the name is the search field: not kept)
    let mut quick = vec![];
    for f in &state.quick {
        match rule_of(view, &f.cond) {
            Some(mut r) => {
                r.pinned = f.pinned;
                r.active = f.active;
                quick.push(r);
            }
            None if f.cond.complete() => left_out.push(f.cond.describe(&title(&f.cond.key), ty(&f.cond.key))),
            None => {}
        }
    }
    for (key, f) in state.filters.iter().filter(|(k, f)| k.as_str() != "name" && !f.is_empty()) {
        let conds = header_conditions(key, f, ty(key));
        for cond in conds {
            match rule_of(view, &cond) {
                Some(r) => quick.push(r),
                None => left_out.push(cond.describe(&title(key), ty(key))),
            }
        }
    }
    let mut colors = vec![];
    for c in &state.colors {
        match rule_of(view, &c.cond) {
            Some(mut r) => {
                r.color = Some(format!("#{:02x}{:02x}{:02x}", c.color.r(), c.color.g(), c.color.b()));
                colors.push(r);
            }
            None if c.cond.complete() => left_out.push(format!("couleur : {}", c.cond.describe(&title(&c.cond.key), ty(&c.cond.key)))),
            None => {}
        }
    }

    // the columns shown, in the order of the user
    let shown: Vec<(String, String)> =
        state.ordered(view.columns).into_iter().filter(|k| !state.hidden.contains(k)).filter_map(|k| order_field(view, &k).map(|f| (k, f))).collect();
    let pinned = shown.iter().take_while(|(k, _)| state.pinned_left.contains(k)).count();

    let mut sort = vec![];
    if let Some(f) = order_field(view, &state.sort_key) {
        sort.push((f, state.ascending));
    }
    for (key, asc) in &state.then_by {
        if let Some(f) = order_field(view, key) {
            if !sort.iter().any(|(s, _)| *s == f) {
                sort.push((f, *asc));
            }
        }
    }

    let mut v = vec![
        format!("# {} : la vue enregistrée depuis la barre de vue des fichiers", view.name),
        "# Le format est décrit dans docs/vues-format.md".to_owned(),
        "version: 1".to_owned(),
        "target:".to_owned(),
        "  roots: [\".\"]".to_owned(),
        "  kind: all".to_owned(),
        format!("  recursive: {}", view.recursive),
        "views:".to_owned(),
        "  - type: table".to_owned(),
        format!("    name: {}", q(view.name)),
    ];
    if !shown.is_empty() {
        v.push(format!("    order: [{}]", shown.iter().map(|(_, f)| q(f)).collect::<Vec<_>>().join(", ")));
    }
    let sizes: Vec<String> = shown.iter().filter_map(|(k, f)| state.widths.get(k).map(|w| format!("{}: {}", q(f), w.round() as i64))).collect();
    if !sizes.is_empty() {
        v.push(format!("    columnSize: {{ {} }}", sizes.join(", ")));
    }
    if pinned > 0 {
        v.push(format!("    pinned: {pinned}"));
    }
    if !sort.is_empty() {
        v.push("    sort:".to_owned());
        for (f, asc) in &sort {
            v.push(format!("      - property: {}", q(f)));
            v.push(format!("        direction: {}", if *asc { "asc" } else { "desc" }));
        }
    }
    if !state.group.is_empty() {
        match order_field(view, &state.group) {
            Some(f) => {
                v.push("    groupBy:".to_owned());
                v.push(format!("      property: {}", q(&f)));
            }
            None => left_out.push(format!("groupes : {}", title(&state.group))),
        }
    }
    if !quick.is_empty() {
        v.extend(gen_rules("    ", "quickFilters", &quick, &q));
    }
    if !colors.is_empty() {
        v.extend(gen_rules("    ", "colorRules", &colors, &q));
    }
    if !left_out.is_empty() {
        v.push("    # non repris (un .vues ne sait pas le dire) :".to_owned());
        v.extend(left_out.iter().map(|l| format!("    #   {}", l.replace('\n', " "))));
    }
    let mut text = v.join("\n");
    text.push('\n');
    Written { text, left_out }
}

/// The conditions a funnel of the header says: a text it contains, the values kept, a range
fn header_conditions(key: &str, f: &Filter, ty: DataType) -> Vec<Condition> {
    let cond = |op, value: String| Condition { key: key.to_owned(), op, value };
    match ty {
        DataType::Text if !f.text.trim().is_empty() => vec![cond(BarOp::Contains, f.text.trim().to_owned())],
        DataType::Choice => match &f.choices {
            Some(set) => vec![cond(BarOp::AnyOf, set.iter().cloned().collect::<Vec<_>>().join("\n"))],
            None => vec![],
        },
        DataType::Number | DataType::Date => {
            let mut out = vec![];
            if !f.min.trim().is_empty() {
                out.push(cond(BarOp::Ge, f.min.trim().to_owned()));
            }
            if !f.max.trim().is_empty() {
                out.push(cond(BarOp::Le, f.max.trim().to_owned()));
            }
            out
        }
        _ => vec![],
    }
}

/// A condition of the bar as a rule of a `.vues`; None when it says nothing yet or the `.vues` cannot say it
fn rule_of(view: &BarView<'_>, cond: &Condition) -> Option<Rule> {
    if !cond.complete() {
        return None;
    }
    let field = filter_field(view, &cond.key)?;
    let kind = kind_of(&field, view.defs);
    let value = |v: &str| (view.value)(&field, v);
    let rule = |op: Op, value: String| Rule { property: field.clone(), op, value, pinned: false, active: true, color: None };
    let r = match (kind, cond.op) {
        (_, BarOp::Empty) => rule(Op::IsEmpty, String::new()),
        (_, BarOp::NotEmpty) => rule(Op::IsNotEmpty, String::new()),
        (Kind::Bool, op) => {
            // a box is shown as « oui » / « non »: the rule is « est coché » or « n’est pas coché »
            let truths: Vec<bool> = cond.items().iter().filter_map(|i| truth(i)).collect();
            let all = |b: bool| !truths.is_empty() && truths.iter().all(|t| *t == b);
            let positive = matches!(op, BarOp::Is | BarOp::AnyOf | BarOp::Contains);
            let negative = matches!(op, BarOp::IsNot | BarOp::NoneOf | BarOp::NotContains);
            match () {
                _ if (positive && all(true)) || (negative && all(false)) => rule(Op::IsTrue, String::new()),
                _ if (positive && all(false)) || (negative && all(true)) => rule(Op::IsFalse, String::new()),
                _ => return None,
            }
        }
        (Kind::Tags, op) => {
            let one = |o| rule(o, value(cond.value.trim()));
            let list = |o| rule(o, cond.items().iter().map(|i| value(i)).collect::<Vec<_>>().join("\n"));
            match op {
                BarOp::Contains | BarOp::Is => one(Op::HasTag),
                BarOp::NotContains | BarOp::IsNot => one(Op::NotHasTag),
                BarOp::AnyOf => list(Op::IsAnyOf),
                BarOp::NoneOf => list(Op::IsNoneOf),
                _ => return None,
            }
        }
        (Kind::Number, op) => {
            let n = parse_number(&cond.value)?;
            let n = if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", n as i64) } else { format!("{n}") };
            rule(compare(op)?, n)
        }
        (Kind::Date, op) => rule(compare(op)?, day(&cond.value)?),
        (_, op) => {
            let o = match op {
                BarOp::Contains => Op::Contains,
                BarOp::NotContains => Op::NotContains,
                BarOp::Is => Op::Is,
                BarOp::IsNot => Op::IsNot,
                BarOp::AnyOf => Op::IsAnyOf,
                BarOp::NoneOf => Op::IsNoneOf,
                // a text compared as a number or a date in the view (a column of the app): not said
                _ => return None,
            };
            let v = if o.is_list() { cond.items().iter().map(|i| value(i)).collect::<Vec<_>>().join("\n") } else { value(cond.value.trim()) };
            rule(o, v)
        }
    };
    // the `.vues` must read it back
    matches!(r.to_expr(view.defs), Ok(Some(_))).then_some(r)
}

fn compare(op: BarOp) -> Option<Op> {
    Some(match op {
        BarOp::Is => Op::Is,
        BarOp::IsNot => Op::IsNot,
        BarOp::Lt => Op::Lt,
        BarOp::Le => Op::Lte,
        BarOp::Gt => Op::Gt,
        BarOp::Ge => Op::Gte,
        _ => return None,
    })
}

fn truth(text: &str) -> Option<bool> {
    match text.trim().to_lowercase().as_str() {
        "oui" | "vrai" | "true" | "yes" | "1" | "coché" => Some(true),
        "non" | "faux" | "false" | "no" | "0" | "décoché" => Some(false),
        _ => None,
    }
}

/// A day typed in the bar as the `.vues` reads it: today, tomorrow and yesterday stay words (the view follows the
/// days), another day is written `2026-12-07`
fn day(text: &str) -> Option<String> {
    let t = text.trim();
    let l = t.to_lowercase();
    if matches!(l.as_str(), "aujourd'hui" | "aujourd’hui" | "auj" | "today" | "demain" | "tomorrow" | "hier" | "yesterday") {
        return Some(l);
    }
    let today = chrono::Local::now().date_naive();
    if let Some(d) = finder_widgets::date_input::parse_date(t, today) {
        return Some(d.format("%Y-%m-%d").to_string());
    }
    let (seconds, _) = parse_date(t)?;
    let d = chrono::DateTime::from_timestamp(seconds as i64, 0)?.with_timezone(&chrono::Local).date_naive();
    Some(d.format("%Y-%m-%d").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::{ChoiceOption, Config, MetaType};
    use crate::vues::{Layout, Vues};
    use egui::Color32;
    use finder_widgets::view_bar::{ColorRule, QuickFilter};

    fn defs() -> Vec<MetaDef> {
        let d = |id, name: &str, ty, config| MetaDef { id, name: name.into(), ty, description: String::new(), config };
        vec![
            d(1, "Statut", MetaType::Choice, Config { options: vec![ChoiceOption { id: 1, label: "Fini".into(), color: String::new() }], ..Default::default() }),
            d(2, "Relu", MetaType::Bool, Config::default()),
        ]
    }

    fn field(key: &str) -> Option<String> {
        match key {
            "Étiquettes" => Some("file.tags".into()),
            "Statut" | "Relu" => Some(format!("meta.{key}")),
            _ => None,
        }
    }

    fn value(field: &str, v: &str) -> String {
        if field == "file.tags" { format!("Projets/{v}") } else { v.to_owned() }
    }

    fn cond(key: &str, op: BarOp, value: &str) -> Condition {
        Condition { key: key.into(), op, value: value.into() }
    }

    fn state() -> ColumnsState {
        let mut s = ColumnsState::new("modified");
        s.ascending = false;
        s.then_by = vec![("name".into(), true)];
        s.catalog = vec![("name".into(), "Nom".into()), ("size".into(), "Taille".into()), ("kind".into(), "Type".into()), ("Statut".into(), "Statut".into())];
        s.catalog_types = [("name", DataType::Text), ("size", DataType::Number), ("modified", DataType::Date), ("kind", DataType::Choice), ("Étiquettes", DataType::Choice), ("Statut", DataType::Choice), ("Relu", DataType::Choice)]
            .into_iter()
            .map(|(k, t)| (k.to_owned(), t))
            .collect();
        s.hidden = vec!["modified".into()];
        s.widths.insert("name".into(), 280.4);
        s.group = "Statut".into();
        s.quick = vec![
            QuickFilter { cond: cond("size", BarOp::Ge, "1,5 Mo"), active: true, pinned: true },
            QuickFilter { cond: cond("Étiquettes", BarOp::AnyOf, "Client\nUrgent"), active: false, pinned: true },
            QuickFilter { cond: cond("Relu", BarOp::Is, "Oui"), active: true, pinned: false },
            QuickFilter { cond: cond("kind", BarOp::AnyOf, "Document PDF"), active: true, pinned: false },
            QuickFilter { cond: cond("name", BarOp::Contains, ""), active: true, pinned: true },
        ];
        s.filters.insert("modified".into(), Filter { min: "2026-01-31".into(), ..Default::default() });
        s.filters.insert("name".into(), Filter { text: "recherche".into(), ..Default::default() });
        s.colors = vec![ColorRule { cond: cond("Statut", BarOp::Is, "Fini"), color: Color32::from_rgb(0x46, 0xa7, 0x58) }];
        s
    }

    #[test]
    fn the_bar_becomes_a_table_view_that_reads_back() {
        let s = state();
        let d = defs();
        let columns: Vec<String> = ["name", "modified", "size", "kind", "Statut"].map(String::from).to_vec();
        let w = vues_from_bar(&BarView { state: &s, name: "Liste", columns: &columns, recursive: false, field: &field, value: &value, defs: &d });
        let vues = Vues::parse(&w.text).unwrap_or_else(|e| panic!("{e}\n{}", w.text));
        assert!(!vues.target.recursive, "{}", w.text);
        let view = &vues.views[0];
        assert_eq!(view.name, "Liste");
        let Layout::Table(t) = &view.layout else { panic!("not a table: {}", w.text) };
        assert_eq!(t.order, ["file.name", "file.size", "file.ext", "meta.Statut"]);
        assert_eq!(t.column_size, [("file.name".to_owned(), 280.0)]);
        let sort: Vec<(String, bool)> = view.sort.iter().map(|s| (s.property.clone(), s.descending)).collect();
        assert_eq!(sort, [("file.mtime".to_owned(), true), ("file.name".to_owned(), false)]);
        assert_eq!(view.group_by.as_ref().map(|g| g.property.as_str()), Some("meta.Statut"));
        let quick: Vec<(String, Op, String, bool, bool)> = view.quick.iter().map(|r| (r.property.clone(), r.op, r.value.clone(), r.pinned, r.active)).collect();
        assert_eq!(
            quick,
            [
                ("file.size".to_owned(), Op::Gte, "1500000".to_owned(), true, true),
                ("file.tags".to_owned(), Op::IsAnyOf, "Projets/Client\nProjets/Urgent".to_owned(), true, false),
                ("meta.Relu".to_owned(), Op::IsTrue, String::new(), false, true),
                ("file.mtime".to_owned(), Op::Gte, "2026-01-31".to_owned(), false, true),
            ]
        );
        assert_eq!(view.colors.len(), 1);
        assert_eq!(view.colors[0].color.as_deref(), Some("#46a758"));
        // the kind has no field: named, and written as a comment
        assert_eq!(w.left_out, ["Type est l’un de Document PDF"]);
        assert!(w.text.contains("#   Type est l’un de Document PDF"));
        // the search field is not kept
        assert!(!w.text.contains("recherche"));
        assert!(crate::vues::validate(&w.text).is_empty(), "{:?}", crate::vues::validate(&w.text));
    }

    #[test]
    fn days_are_written_as_the_vues_reads_them() {
        assert_eq!(day("hier").as_deref(), Some("hier"));
        assert_eq!(day("31/01/2026").as_deref(), Some("2026-01-31"));
        assert_eq!(day("2026-01-31 14:30").as_deref(), Some("2026-01-31"));
        assert_eq!(day("pas une date"), None);
    }
}
