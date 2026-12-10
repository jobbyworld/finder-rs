//! The rules of the toolbar of a `.vues` that are built with menus, not typed: the **quick filters** (`quickFilters`,
//! of the target or of a view) and the **color rules** (`colorRules`, of a view). See `docs/vues-format.md` § 6.4.
//!
//! A rule is a field, an operator and a value (`file.name contains "test"`). A quick filter can be pinned (a chip
//! under the toolbar) and switched off without being removed (`active: false`). A rule is turned into an expression of
//! the language of the bases ([`Rule::to_expr`]): the query adds the active quick filters to the filters of the view,
//! so the three views (table, calendar, kanban) are filtered alike. A color rule gives its color to the rows that
//! match it: the first rule that matches wins.
//!
//! Nothing here draws or writes a file.

use yaml_rust2::Yaml;

use crate::base::{get, text_of};
use crate::meta::{MetaDef, MetaType};

/// What an operator compares
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Is,
    IsNot,
    Contains,
    NotContains,
    StartsWith,
    NotStartsWith,
    EndsWith,
    IsEmpty,
    IsNotEmpty,
    /// `>` of a number, *après* of a date
    Gt,
    Gte,
    /// `<` of a number, *avant* of a date
    Lt,
    Lte,
    HasTag,
    NotHasTag,
    IsTrue,
    IsFalse,
    /// *est l’un de*: the value is a list (`isAnyOf`)
    IsAnyOf,
    /// *n’est aucun de* (`isNoneOf`)
    IsNoneOf,
}

impl Op {
    pub const ALL: [Op; 19] = [Op::Is, Op::IsNot, Op::Contains, Op::NotContains, Op::StartsWith, Op::NotStartsWith, Op::EndsWith, Op::IsEmpty, Op::IsNotEmpty, Op::Gt, Op::Gte, Op::Lt, Op::Lte, Op::HasTag, Op::NotHasTag, Op::IsTrue, Op::IsFalse, Op::IsAnyOf, Op::IsNoneOf];

    /// The name in the file
    pub fn name(self) -> &'static str {
        match self {
            Op::Is => "is",
            Op::IsNot => "isNot",
            Op::Contains => "contains",
            Op::NotContains => "notContains",
            Op::StartsWith => "startsWith",
            Op::NotStartsWith => "notStartsWith",
            Op::EndsWith => "endsWith",
            Op::IsEmpty => "isEmpty",
            Op::IsNotEmpty => "isNotEmpty",
            Op::Gt => "gt",
            Op::Gte => "gte",
            Op::Lt => "lt",
            Op::Lte => "lte",
            Op::HasTag => "hasTag",
            Op::NotHasTag => "notHasTag",
            Op::IsTrue => "isTrue",
            Op::IsFalse => "isFalse",
            Op::IsAnyOf => "isAnyOf",
            Op::IsNoneOf => "isNoneOf",
        }
    }

    pub fn parse(s: &str) -> Option<Op> {
        let s = s.trim();
        Op::ALL.into_iter().find(|o| o.name().eq_ignore_ascii_case(s)).or(match s {
            "==" | "=" => Some(Op::Is),
            "!=" => Some(Op::IsNot),
            ">" => Some(Op::Gt),
            ">=" => Some(Op::Gte),
            "<" => Some(Op::Lt),
            "<=" => Some(Op::Lte),
            _ => None,
        })
    }

    /// The value is a list of several (`isAnyOf`, `isNoneOf`)
    pub fn is_list(self) -> bool {
        matches!(self, Op::IsAnyOf | Op::IsNoneOf)
    }

    /// The operator needs a value
    pub fn needs_value(self) -> bool {
        !matches!(self, Op::IsEmpty | Op::IsNotEmpty | Op::IsTrue | Op::IsFalse)
    }

    /// The words of the operator for a field of a kind, in French (`contient`, `avant`...)
    pub fn label(self, kind: Kind) -> &'static str {
        let date = kind == Kind::Date;
        match self {
            Op::Is => "est",
            Op::IsNot => "n’est pas",
            Op::Contains => "contient",
            Op::NotContains => "ne contient pas",
            Op::StartsWith => "commence par",
            Op::NotStartsWith => "ne commence pas par",
            Op::EndsWith => "finit par",
            Op::IsEmpty => "est vide",
            Op::IsNotEmpty => "n’est pas vide",
            Op::Gt if date => "après",
            Op::Gt => ">",
            Op::Gte if date => "à partir de",
            Op::Gte => "≥",
            Op::Lt if date => "avant",
            Op::Lt => "<",
            Op::Lte if date => "jusqu’à",
            Op::Lte => "≤",
            Op::HasTag => "a l’étiquette",
            Op::NotHasTag => "n’a pas l’étiquette",
            Op::IsTrue => "est coché",
            Op::IsFalse => "n’est pas coché",
            Op::IsAnyOf if kind == Kind::Tags => "a l’une des étiquettes",
            Op::IsNoneOf if kind == Kind::Tags => "n’a aucune des étiquettes",
            Op::IsAnyOf => "est l’un de",
            Op::IsNoneOf => "n’est aucun de",
        }
    }
}

/// What a field holds, for the operators it offers and the way its value is written
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    Number,
    Date,
    Bool,
    /// a choice (`multiple`: a list of labels)
    Choice { multiple: bool },
    /// `file.tags`, `file.ownTags`
    Tags,
}

impl Kind {
    /// The operators of the kind, the first one being the one of a new rule
    pub fn ops(self) -> &'static [Op] {
        match self {
            Kind::Text => &[Op::Contains, Op::NotContains, Op::Is, Op::IsNot, Op::StartsWith, Op::NotStartsWith, Op::EndsWith, Op::IsEmpty, Op::IsNotEmpty],
            Kind::Number => &[Op::Is, Op::IsNot, Op::Gt, Op::Gte, Op::Lt, Op::Lte, Op::IsEmpty, Op::IsNotEmpty],
            Kind::Date => &[Op::Is, Op::Lt, Op::Gt, Op::Lte, Op::Gte, Op::IsEmpty, Op::IsNotEmpty],
            Kind::Bool => &[Op::IsTrue, Op::IsFalse],
            Kind::Choice { .. } => &[Op::Is, Op::IsNot, Op::IsAnyOf, Op::IsNoneOf, Op::IsEmpty, Op::IsNotEmpty],
            Kind::Tags => &[Op::HasTag, Op::NotHasTag, Op::IsAnyOf, Op::IsNoneOf, Op::IsEmpty, Op::IsNotEmpty],
        }
    }

    /// The text shown in an empty value field
    pub fn hint(self) -> &'static str {
        match self {
            Kind::Date => "AAAA-MM-JJ, aujourd’hui, +7, -30",
            Kind::Number => "nombre",
            Kind::Tags => "Parent/Enfant",
            _ => "valeur",
        }
    }
}

/// What a field of a `.vues` holds
pub fn kind_of(id: &str, defs: &[MetaDef]) -> Kind {
    match id {
        "file.tags" | "file.ownTags" => Kind::Tags,
        "file.size" | "file.openCount" | "pdf.pages" => Kind::Number,
        "file.mtime" | "file.lastOpened" | "pdf.created" | "pdf.modified" => Kind::Date,
        "file.isDir" => Kind::Bool,
        s if s.starts_with("pdf.") && !matches!(s, "pdf.title" | "pdf.author" | "pdf.subject" | "pdf.keywords" | "pdf.creator" | "pdf.producer" | "pdf.version" | "pdf.error") => Kind::Bool,
        s if s.starts_with("file.") || s.starts_with("pdf.") || s.starts_with("formula.") => Kind::Text,
        s => {
            let name = s.strip_prefix("meta.").unwrap_or(s);
            match defs.iter().find(|d| d.name == name) {
                Some(d) => match d.ty {
                    MetaType::Number => Kind::Number,
                    MetaType::Bool => Kind::Bool,
                    MetaType::Date => Kind::Date,
                    MetaType::Choice => Kind::Choice { multiple: d.is_multiple() },
                    MetaType::Text | MetaType::LongText | MetaType::Formula => Kind::Text,
                },
                None => Kind::Text,
            }
        }
    }
}

/// A quick filter or a color rule
#[derive(Clone, PartialEq, Debug)]
pub struct Rule {
    /// a field id (`file.name`, `meta.Statut`...)
    pub property: String,
    pub op: Op,
    /// the value as typed: a text, a number, a date (`2025-01-31`, `today`, `+7`), a tag path, a label of an option
    pub value: String,
    /// a quick filter shown as a chip under the toolbar
    pub pinned: bool,
    /// a quick filter that applies (false: kept, switched off)
    pub active: bool,
    /// the color of a color rule, `#rrggbb`
    pub color: Option<String>,
}

impl Rule {
    pub fn new(property: &str, defs: &[MetaDef]) -> Rule {
        Rule { property: property.to_owned(), op: kind_of(property, defs).ops()[0], value: String::new(), pinned: false, active: true, color: None }
    }

    /// The items of the value: the labels of *est l’un de*, one for the other operators (the value as typed)
    pub fn items(&self) -> Vec<String> {
        if self.op.is_list() {
            self.value.split('\n').map(|i| i.trim().to_owned()).filter(|i| !i.is_empty()).collect()
        } else if self.value.trim().is_empty() {
            vec![]
        } else {
            vec![self.value.trim().to_owned()]
        }
    }

    /// The rule in words: `Nom contient « test »`
    pub fn describe(&self, title: &str, defs: &[MetaDef]) -> String {
        let op = self.op.label(kind_of(&self.property, defs));
        if self.op.needs_value() {
            let value = self.items().join(", ");
            format!("{title} {op} {}", if value.is_empty() { "…".to_owned() } else { value })
        } else {
            format!("{title} {op}")
        }
    }

    /// The rule as an expression of the bases. Ok(None): the rule needs a value it does not have yet (it does not
    /// filter); Err: the value does not fit the field (a number that is not one...)
    pub fn to_expr(&self, defs: &[MetaDef]) -> Result<Option<String>, String> {
        let kind = kind_of(&self.property, defs);
        let f = field_expr(&self.property);
        let v = self.value.trim();
        if self.op.needs_value() && self.items().is_empty() {
            return Ok(None);
        }
        if self.op.is_list() {
            return self.list_expr(kind, &f);
        }
        let s = lit(v);
        let low = lit(&v.to_lowercase());
        let not = |e: String| format!("!({e})");
        let e = match (self.op, kind) {
            (Op::IsEmpty, _) => format!("{f}.isEmpty()"),
            (Op::IsNotEmpty, _) => not(format!("{f}.isEmpty()")),
            (Op::IsTrue, _) => format!("{f} == true"),
            (Op::IsFalse, _) => format!("{f} != true"),
            (Op::HasTag | Op::Contains | Op::Is, Kind::Tags) => tag_expr(&self.property, &s),
            (Op::NotHasTag | Op::NotContains | Op::IsNot, Kind::Tags) => not(tag_expr(&self.property, &s)),
            (Op::Is | Op::Contains, Kind::Choice { multiple: true }) => format!("{f}.contains({s})"),
            (Op::IsNot | Op::NotContains, Kind::Choice { multiple: true }) => not(format!("{f}.contains({s})")),
            (op, Kind::Number) => {
                let n: f64 = v.replace(',', ".").replace(' ', "").parse().map_err(|_| format!("« {v} » n’est pas un nombre"))?;
                let n = if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", n as i64) } else { format!("{n}") };
                match op {
                    Op::Is => format!("{f} == {n}"),
                    Op::IsNot => format!("{f} != {n}"),
                    Op::Gt => format!("{f} > {n}"),
                    Op::Gte => format!("{f} >= {n}"),
                    Op::Lt => format!("{f} < {n}"),
                    Op::Lte => format!("{f} <= {n}"),
                    _ => return Err(format!("« {} » ne s’applique pas à un nombre", op.label(kind))),
                }
            }
            (op, Kind::Date) => {
                let day = date_expr(v)?;
                let next = format!("({day} + \"1 day\")");
                match op {
                    Op::Is => format!("{f} >= {day} && {f} < {next}"),
                    Op::IsNot => format!("!({f} >= {day} && {f} < {next})"),
                    Op::Lt => format!("{f} < {day}"),
                    Op::Lte => format!("{f} < {next}"),
                    Op::Gt => format!("{f} >= {next}"),
                    Op::Gte => format!("{f} >= {day}"),
                    _ => return Err(format!("« {} » ne s’applique pas à une date", op.label(kind))),
                }
            }
            // a text and a single choice: compared case ignored, like a search
            (Op::Is, _) => format!("{f}.lower() == {low}"),
            (Op::IsNot, _) => format!("{f}.lower() != {low}"),
            (Op::Contains, _) => format!("{f}.lower().contains({low})"),
            (Op::NotContains, _) => not(format!("{f}.lower().contains({low})")),
            (Op::StartsWith, _) => format!("{f}.lower().startsWith({low})"),
            (Op::NotStartsWith, _) => not(format!("{f}.lower().startsWith({low})")),
            (Op::EndsWith, _) => format!("{f}.lower().endsWith({low})"),
            (op, k) => return Err(format!("« {} » ne s’applique pas à ce champ ({k:?})", op.name())),
        };
        // an empty field never matches a comparison (a missing value is not "not test")
        let e = match (self.op, kind) {
            (Op::IsEmpty | Op::IsNotEmpty | Op::IsTrue | Op::IsFalse, _) | (_, Kind::Tags) => e,
            _ => format!("!{f}.isEmpty() && ({e})"),
        };
        Ok(Some(e))
    }
}

impl Rule {
    /// *est l’un de* / *n’est aucun de*: the field is one of the items (a list: holds one of them); an empty field
    /// matches neither, like the other comparisons (a tag has no empty case)
    fn list_expr(&self, kind: Kind, f: &str) -> Result<Option<String>, String> {
        let items = self.items();
        let any = |one: &dyn Fn(&str) -> String| items.iter().map(|i| one(i)).collect::<Vec<_>>().join(" || ");
        let any = match kind {
            Kind::Tags => any(&|i| tag_expr(&self.property, &lit(i))),
            Kind::Choice { multiple: true } => any(&|i| format!("{f}.contains({})", lit(i))),
            Kind::Choice { multiple: false } | Kind::Text => any(&|i| format!("{f}.lower() == {}", lit(&i.to_lowercase()))),
            _ => return Err(format!("« {} » ne s’applique pas à ce champ ({kind:?})", self.op.name())),
        };
        let e = if self.op == Op::IsNoneOf { format!("!({any})") } else { format!("({any})") };
        Ok(Some(if kind == Kind::Tags { e } else { format!("!{f}.isEmpty() && {e}") }))
    }
}

/// The field in an expression: `meta["Nom long"]` for a meta name that is not a word
pub fn field_expr(id: &str) -> String {
    match id.strip_prefix("meta.") {
        Some(name) if !name.chars().all(|c| c.is_alphanumeric() || c == '_') || name.is_empty() => format!("meta[{}]", lit(name)),
        _ => id.to_owned(),
    }
}

fn tag_expr(property: &str, s: &str) -> String {
    if property == "file.ownTags" { format!("file.ownTags.contains({s})") } else { format!("file.hasTag({s})") }
}

/// A text between double quotes, for an expression
pub fn lit(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A day typed by a person as an expression: `2025-01-31`, `31/01/2025`, `aujourd'hui` / `today`, `+7` / `-30` (days
/// from today), `demain`, `hier`
pub fn date_expr(v: &str) -> Result<String, String> {
    let l = v.trim().to_lowercase();
    match l.as_str() {
        "today" | "aujourd'hui" | "aujourd’hui" | "auj" => return Ok("today()".into()),
        "demain" | "tomorrow" => return Ok("(today() + \"1 day\")".into()),
        "hier" | "yesterday" => return Ok("(today() - \"1 day\")".into()),
        _ => {}
    }
    if let Some((sign, digits)) = l.strip_prefix('+').map(|d| ('+', d)).or_else(|| l.strip_prefix('-').map(|d| ('-', d))) {
        let digits = digits.trim().trim_end_matches(['j', 'd']).trim();
        if let Ok(n) = digits.parse::<u32>() {
            return Ok(format!("(today() {sign} \"{n} days\")"));
        }
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(&l, "%Y-%m-%d") {
        return Ok(format!("date(\"{}\")", d.format("%Y-%m-%d")));
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(&l, "%d/%m/%Y") {
        return Ok(format!("date(\"{}\")", d.format("%Y-%m-%d")));
    }
    Err(format!("« {v} » n’est pas une date (AAAA-MM-JJ, aujourd’hui, +7, -30)"))
}

// ---- the file

fn bool_of(y: Option<&Yaml>) -> Option<bool> {
    match y? {
        Yaml::Boolean(b) => Some(*b),
        Yaml::String(s) => match s.to_lowercase().as_str() {
            "true" | "yes" | "oui" => Some(true),
            "false" | "no" | "non" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Reads a list of rules (`quickFilters`, `colorRules`); an item that has no `property` or no known `op` is left out
/// and named in `warnings`
pub fn parse_rules(y: Option<&Yaml>, key: &str, warnings: &mut Vec<String>) -> Vec<Rule> {
    let Some(Yaml::Array(items)) = y else { return vec![] };
    let mut out = vec![];
    for (n, item) in items.iter().enumerate() {
        let Yaml::Hash(h) = item else {
            warnings.push(format!("{key} : l’élément {} n’est pas un dictionnaire", n + 1));
            continue;
        };
        let Some(property) = get(h, "property").and_then(text_of).filter(|p| !p.trim().is_empty()) else {
            warnings.push(format!("{key} : l’élément {} n’a pas de « property »", n + 1));
            continue;
        };
        let op_text = get(h, "op").and_then(text_of).unwrap_or_default();
        let Some(op) = Op::parse(&op_text) else {
            warnings.push(format!("{key} : opérateur « {op_text} » inconnu"));
            continue;
        };
        out.push(Rule {
            property,
            op,
            value: match get(h, "value") {
                // a list (`value: [a, b]`) is kept one item to a line
                Some(Yaml::Array(items)) => items.iter().filter_map(text_of).collect::<Vec<_>>().join("\n"),
                other => other.and_then(text_of).unwrap_or_default(),
            },
            pinned: bool_of(get(h, "pinned")).unwrap_or(false),
            active: bool_of(get(h, "active")).unwrap_or(true),
            color: get(h, "color").and_then(text_of),
        });
    }
    out
}

/// The lines of a list of rules at the indentation `ind` (block style; `pinned` and `active` only when they are not
/// the default)
pub fn gen_rules(ind: &str, key: &str, rules: &[Rule], q: &dyn Fn(&str) -> String) -> Vec<String> {
    let mut v = vec![format!("{ind}{key}:")];
    for r in rules {
        v.push(format!("{ind}  - property: {}", q(&r.property)));
        v.push(format!("{ind}    op: {}", r.op.name()));
        if r.op.is_list() {
            // `value: ["a", "b"]`: double quoted, so that a comma or a bracket in a label is safe
            let items: Vec<String> = r.items().iter().map(|i| serde_json::to_string(i).unwrap_or_default()).collect();
            v.push(format!("{ind}    value: [{}]", items.join(", ")));
        } else if r.op.needs_value() {
            v.push(format!("{ind}    value: {}", q(&r.value)));
        }
        if r.pinned {
            v.push(format!("{ind}    pinned: true"));
        }
        if !r.active {
            v.push(format!("{ind}    active: false"));
        }
        if let Some(c) = &r.color {
            v.push(format!("{ind}    color: {}", q(c)));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base_expr;
    use crate::meta::{ChoiceOption, Config};

    fn defs() -> Vec<MetaDef> {
        let d = |id, name: &str, ty, config| MetaDef { id, name: name.into(), ty, description: String::new(), config };
        vec![
            d(1, "Statut", MetaType::Choice, Config { options: vec![ChoiceOption { id: 1, label: "Fini".into(), color: String::new() }], ..Default::default() }),
            d(2, "Échéance", MetaType::Date, Config::default()),
            d(3, "Priorité", MetaType::Number, Config::default()),
            d(4, "Nom long", MetaType::Text, Config::default()),
        ]
    }

    #[test]
    fn every_operator_of_every_kind_gives_an_expression_that_parses() {
        let d = defs();
        for id in ["file.name", "file.size", "file.mtime", "file.isDir", "file.tags", "file.ownTags", "meta.Statut", "meta.Échéance", "meta.Priorité", "meta.Nom long", "pdf.pages", "pdf.canPrint"] {
            let kind = kind_of(id, &d);
            for op in kind.ops() {
                let value = match kind {
                    Kind::Number => "3",
                    Kind::Date => "2025-01-31",
                    _ => "a \"b\" c",
                };
                let r = Rule { op: *op, value: value.into(), ..Rule::new(id, &d) };
                let e = r.to_expr(&d).unwrap().unwrap();
                assert!(base_expr::parse(&e).is_ok(), "{id} {op:?}: {e}");
            }
        }
    }

    #[test]
    fn values_are_checked_and_an_empty_value_does_not_filter() {
        let d = defs();
        let r = |id: &str, op, v: &str| Rule { op, value: v.into(), ..Rule::new(id, &d) }.to_expr(&d);
        assert_eq!(r("file.name", Op::Contains, " ").unwrap(), None);
        assert!(r("meta.Priorité", Op::Gt, "trois").is_err());
        assert!(r("meta.Échéance", Op::Lt, "demain matin").is_err());
        assert_eq!(r("file.name", Op::Contains, "TeSt").unwrap().unwrap(), "!file.name.isEmpty() && (file.name.lower().contains(\"test\"))");
        assert_eq!(r("meta.Nom long", Op::IsEmpty, "").unwrap().unwrap(), "meta[\"Nom long\"].isEmpty()");
        assert_eq!(r("file.name", Op::NotStartsWith, "Rap").unwrap().unwrap(), "!file.name.isEmpty() && (!(file.name.lower().startsWith(\"rap\")))");
        assert_eq!(r("file.tags", Op::HasTag, "Client/Actif").unwrap().unwrap(), "file.hasTag(\"Client/Actif\")");
        assert_eq!(date_expr("+7").unwrap(), "(today() + \"7 days\")");
        assert_eq!(date_expr("31/01/2025").unwrap(), "date(\"2025-01-31\")");
        assert_eq!(r("meta.Priorité", Op::Gte, "2,5").unwrap().unwrap(), "!meta.Priorité.isEmpty() && (meta.Priorité >= 2.5)");
    }

    #[test]
    fn any_of_and_none_of_read_a_list() {
        let d = defs();
        let r = |id: &str, op, v: &str| Rule { op, value: v.into(), ..Rule::new(id, &d) }.to_expr(&d);
        assert_eq!(r("meta.Statut", Op::IsAnyOf, "Fini\nEn cours").unwrap().unwrap(), "!meta.Statut.isEmpty() && (meta.Statut.lower() == \"fini\" || meta.Statut.lower() == \"en cours\")");
        assert_eq!(r("meta.Statut", Op::IsNoneOf, "Fini").unwrap().unwrap(), "!meta.Statut.isEmpty() && !(meta.Statut.lower() == \"fini\")");
        assert_eq!(r("file.tags", Op::IsAnyOf, "A\nB/C").unwrap().unwrap(), "(file.hasTag(\"A\") || file.hasTag(\"B/C\"))");
        assert_eq!(r("file.ownTags", Op::IsNoneOf, "A\nB").unwrap().unwrap(), "!(file.ownTags.contains(\"A\") || file.ownTags.contains(\"B\"))");
        assert_eq!(r("meta.Statut", Op::IsAnyOf, " \n ").unwrap(), None, "no item filters nothing");
        let mut multiple = d.clone();
        multiple[0].config.multiple = true;
        let m = Rule { op: Op::IsAnyOf, value: "a\nb".into(), ..Rule::new("meta.Statut", &multiple) };
        assert_eq!(m.to_expr(&multiple).unwrap().unwrap(), "!meta.Statut.isEmpty() && (meta.Statut.contains(\"a\") || meta.Statut.contains(\"b\"))");
        assert!(base_expr::parse(&m.to_expr(&multiple).unwrap().unwrap()).is_ok());
        assert!(r("meta.Priorité", Op::IsAnyOf, "1").is_err(), "a number has no list");
        let rule = Rule { op: Op::IsAnyOf, value: "Fini\nEn cours".into(), ..Rule::new("meta.Statut", &d) };
        assert_eq!(rule.describe("Statut", &d), "Statut est l’un de Fini, En cours");
        // written as a list and read back, with a comma and a quote in a label
        let rules = vec![Rule { value: "a, b\nc \"d\"".into(), ..rule }];
        let text = gen_rules("", "quickFilters", &rules, &|s| crate::base_edit::q(s)).join("\n");
        let y = yaml_rust2::YamlLoader::load_from_str(&text).unwrap();
        let Yaml::Hash(h) = &y[0] else { panic!() };
        let mut w = vec![];
        assert_eq!(parse_rules(get(h, "quickFilters"), "quickFilters", &mut w), rules, "{text}");
        assert!(w.is_empty());
    }

    #[test]
    fn rules_read_and_write_back() {
        let rules = vec![
            Rule { property: "file.name".into(), op: Op::Contains, value: "test: a".into(), pinned: true, active: false, color: None },
            Rule { property: "meta.Statut".into(), op: Op::IsEmpty, value: String::new(), pinned: false, active: true, color: Some("#ff0000".into()) },
        ];
        let q = |s: &str| crate::base_edit::q(s);
        let text = gen_rules("", "quickFilters", &rules, &q).join("\n");
        let y = yaml_rust2::YamlLoader::load_from_str(&text).unwrap();
        let Yaml::Hash(h) = &y[0] else { panic!() };
        let mut w = vec![];
        assert_eq!(parse_rules(get(h, "quickFilters"), "quickFilters", &mut w), rules);
        assert!(w.is_empty());
    }

    #[test]
    fn the_rules_are_written_into_the_file_and_the_active_ones_filter_the_query() {
        use crate::vues::{self, GanttScale, Layout, Vues, VuesEdit};
        use crate::vues_query::{compile, Ctx, TagNode};
        let text = "version: 1\n# a comment\ntarget:\n  roots: ['.']\nviews:\n  - type: table\n    name: T\n    order: [file.name]\n  - type: gantt\n    name: G\n    date: Échéance\n";
        let name = Rule { pinned: true, value: "rapport".into(), ..Rule::new("file.name", &defs()) };
        let done = Rule { active: false, value: "Fini".into(), ..Rule::new("meta.Statut", &defs()) };
        let red = Rule { color: Some("#e5484d".into()), op: Op::IsEmpty, ..Rule::new("meta.Échéance", &defs()) };
        let new = vues::apply(text, &[
            VuesEdit::SetQuickFilters { view: Some(0), rules: vec![name.clone(), done.clone()] },
            VuesEdit::SetQuickFilters { view: None, rules: vec![Rule { value: "pdf".into(), op: Op::Is, ..Rule::new("file.ext", &defs()) }] },
            VuesEdit::SetColorRules { view: 0, rules: vec![red.clone()] },
            VuesEdit::SetGanttScale { view: 1, scale: GanttScale::Month },
        ])
        .unwrap();
        assert!(new.contains("# a comment"), "{new}");
        let v = Vues::parse(&new).unwrap();
        assert!(v.warnings.is_empty(), "{:?}", v.warnings);
        assert_eq!(v.views[0].quick, [name, done]);
        assert_eq!(v.views[0].colors, [red]);
        assert_eq!(v.target.quick.len(), 1);
        assert!(matches!(&v.views[1].layout, Layout::Gantt(c) if c.scale == GanttScale::Month));
        // the filters that are on are added to the query, the one switched off is not
        let d = defs();
        let tags: Vec<TagNode> = vec![];
        let now = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let ctx = Ctx { file: std::path::Path::new("/r/v.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &tags, now, force_residual: false };
        let q = compile(&v, 0, &ctx);
        assert!(q.errors.is_empty(), "{:?}", q.errors);
        assert_eq!(q.sql_leaves + q.residual_leaves, 2, "{q:?}");
        // removing every rule removes the keys
        let back = vues::apply(&new, &[VuesEdit::SetQuickFilters { view: Some(0), rules: vec![] }, VuesEdit::SetQuickFilters { view: None, rules: vec![] }, VuesEdit::SetColorRules { view: 0, rules: vec![] }]).unwrap();
        assert!(!back.contains("quickFilters") && !back.contains("colorRules"), "{back}");
        // a value that does not fit is an error of the query, not of the file
        let bad = vues::apply(text, &[VuesEdit::SetQuickFilters { view: Some(0), rules: vec![Rule { value: "beaucoup".into(), ..Rule::new("meta.Priorité", &d) }] }]).unwrap();
        assert_eq!(compile(&Vues::parse(&bad).unwrap(), 0, &ctx).errors.len(), 1);
    }
}
