//! The kanban view of a `.vues` (see `docs/vues-format.md`, § 6.3): the rows of [`crate::vues_query`] as the cards
//! of the board of [`finder_widgets::kanban`], one column per option of a `choice` meta property or per child of a tag
//! (`tags.children("Parent")`), a column *Sans valeur* when `showEmpty`.
//!
//! [`kanban_view`] **writes nothing**. A card dropped on another column gives:
//!
//! - for a choice, a [`CellEdit`] (the id of the option in the stored form, None for *Sans valeur*), for the app to
//!   write in `meta_values`;
//! - for the children of a tag, a [`TagMove`] (the own child tags of that parent to remove, the one to add), for the
//!   app to write in `items`. A card that is in its column by a tag inherited from a folder stays there: only the own
//!   tags of the path are changed.
//!
//! The card shows its new column at once, until the next version of the rows. The cards are in the order of the
//! rows (the `sort` of the view). A field that cannot make columns (not a choice, a multiple choice, a parent tag that
//! does not exist) is told in the view, in French.

use std::collections::HashMap;

use chrono::NaiveDateTime;
use egui::{Color32, Ui};

use crate::base_expr::V;
use finder_widgets::kanban::{self, KanbanCard, KanbanColumn, KanbanOptions, KanbanState};
use crate::meta::{self, MetaDef, MetaType};
use crate::vues::{field, ColumnSource, Field, KanbanLayout, Layout, Vues};
use crate::vues_group::groups_of;
use crate::vues_query::{Evaluator, RowData, TagNode};
use crate::vues_table::{cell_text, fill, CellEdit, VuesTexts};

/// The height of a lane of a kanban grouped by a field (`groupBy`)
const LANE_HEIGHT: f32 = 300.0;

/// The key of the column of the cards without a value
pub const EMPTY: &str = "\u{1}empty";

/// The own tags of a path changed by a card moved between the children of a tag
#[derive(Clone, PartialEq, Debug)]
pub struct TagMove {
    pub path: String,
    /// the own tags to remove (children of the parent)
    pub remove: Vec<i64>,
    /// the tag to add (None for *Sans valeur*)
    pub add: Option<i64>,
}

#[derive(Default, Debug)]
pub struct KanbanViewOutput {
    pub edits: Vec<CellEdit>,
    pub tag_moves: Vec<TagMove>,
    /// the paths double clicked
    pub opened: Vec<String>,
    /// the path clicked
    pub clicked: Option<String>,
}

/// What the kanban draws
pub struct KanbanInput<'a> {
    pub vues: &'a Vues,
    pub view: usize,
    /// the rows of `Query::finish`
    pub rows: &'a [RowData],
    pub ev: &'a Evaluator,
    pub defs: &'a [MetaDef],
    pub tags: &'a [TagNode],
    /// changes when the rows, the definitions or the tags change
    pub version: u64,
    pub now: NaiveDateTime,
    /// the cards can be moved (false for a file of a newer version)
    pub editable: bool,
    pub id: &'a str,
    pub max_height: Option<f32>,
    pub texts: &'a VuesTexts,
    /// the colors of the color rules of the view, by path (`crate::vues_rules`)
    pub row_colors: Option<&'a std::collections::HashMap<String, egui::Color32>>,
}

/// Where the columns come from
#[derive(Clone, Debug, PartialEq)]
pub enum Board {
    /// a single choice: the index of its definition
    Choice(usize),
    /// the children of a tag: (id, full path, name), in the order of the tags
    Tags { parent: i64, children: Vec<(i64, String, String)> },
}

/// The path of a tag from the top of the tree (`Étape/Signé`)
pub fn tag_path(tags: &[TagNode], id: i64) -> Option<String> {
    let mut parts = vec![];
    let mut at = Some(id);
    while let Some(i) = at {
        if parts.len() > 64 {
            break;
        }
        let t = tags.iter().find(|t| t.id == i)?;
        parts.push(t.name.as_str());
        at = t.parent;
    }
    parts.reverse();
    Some(parts.join("/"))
}

/// The board of a kanban layout, or why there is none (in French)
pub fn board_of(layout: &KanbanLayout, defs: &[MetaDef], tags: &[TagNode], texts: &VuesTexts) -> Result<Board, String> {
    match &layout.column {
        None => Err(texts.no_column.clone()),
        Some(ColumnSource::Field(id)) => {
            let Field::Meta(name) = field(id) else { return Err(fill(&texts.not_a_choice, &[("name", id)])) };
            let i = defs.iter().position(|d| d.name == name).or_else(|| defs.iter().position(|d| d.name.to_lowercase() == name.to_lowercase()));
            match i {
                None => Err(fill(&texts.not_a_choice, &[("name", &name)])),
                Some(i) if defs[i].ty != MetaType::Choice => Err(fill(&texts.not_a_choice, &[("name", &defs[i].name)])),
                Some(i) if defs[i].is_multiple() => Err(fill(&texts.multiple_columns, &[("name", &defs[i].name)])),
                Some(i) => Ok(Board::Choice(i)),
            }
        }
        Some(ColumnSource::TagChildren(parent)) => {
            let wanted = parent.trim_start_matches('#').to_lowercase();
            let Some(p) = tags.iter().find(|t| tag_path(tags, t.id).is_some_and(|x| x.to_lowercase() == wanted)) else {
                return Err(fill(&texts.unknown_tag, &[("name", parent)]));
            };
            let children = tags.iter().filter(|t| t.parent == Some(p.id)).filter_map(|t| Some((t.id, tag_path(tags, t.id)?, t.name.clone()))).collect();
            Ok(Board::Tags { parent: p.id, children })
        }
    }
}

/// The columns of the board: the options (or the child tags) kept by `columns`, in its order, and *Sans valeur*
/// first when `showEmpty`
pub fn columns_of(board: &Board, layout: &KanbanLayout, defs: &[MetaDef], texts: &VuesTexts) -> Vec<KanbanColumn> {
    let all: Vec<(String, String, Option<Color32>)> = match board {
        Board::Choice(i) => defs[*i].config.options.iter().map(|o| (o.id.to_string(), o.label.clone(), Color32::from_hex(&o.color).ok())).collect(),
        Board::Tags { children, .. } => children.iter().map(|(id, _, name)| (id.to_string(), name.clone(), None)).collect(),
    };
    let kept: Vec<&(String, String, Option<Color32>)> = match &layout.columns {
        None => all.iter().collect(),
        Some(labels) => labels.iter().filter_map(|l| all.iter().find(|c| c.1 == *l).or_else(|| all.iter().find(|c| c.1.to_lowercase() == l.to_lowercase()))).collect(),
    };
    let mut out = vec![];
    if layout.show_empty {
        out.push(KanbanColumn::new(EMPTY, &texts.no_value));
    }
    for (key, label, color) in kept {
        let mut c = KanbanColumn::new(key, label);
        c.color = *color;
        c.limit = layout.wip_limit.iter().find(|(l, _)| l == label).map(|(_, n)| *n as usize);
        if !out.iter().any(|x: &KanbanColumn| x.key == c.key) {
            out.push(c);
        }
    }
    out
}

/// The columns that hold a card, in their order
pub fn non_empty(columns: Vec<KanbanColumn>, cards: &[KanbanCard]) -> Vec<KanbanColumn> {
    columns.into_iter().filter(|c| cards.iter().any(|k| k.column == c.key)).collect()
}

/// The column of a row
pub fn column_of(board: &Board, row: &RowData, defs: &[MetaDef]) -> String {
    match board {
        Board::Choice(i) => {
            let def = &defs[*i];
            match row.metas.iter().find(|(k, _)| *k == def.name).map(|(_, v)| v) {
                Some(V::Str(label)) => def.config.find(label).map_or_else(|| EMPTY.to_owned(), |id| id.to_string()),
                _ => EMPTY.to_owned(),
            }
        }
        Board::Tags { children, .. } => children.iter().find(|(_, path, _)| row.tags.iter().any(|t| t == path)).map_or_else(|| EMPTY.to_owned(), |(id, _, _)| id.to_string()),
    }
}

/// What a card moved to the column `to` writes
pub fn move_of(board: &Board, row: &RowData, to: &str, defs: &[MetaDef]) -> Result<CellEdit, TagMove> {
    let target: Option<i64> = if to == EMPTY { None } else { to.parse().ok() };
    match board {
        Board::Choice(i) => {
            let def = &defs[*i];
            Ok(CellEdit { path: row.path.clone(), def_id: def.id, name: def.name.clone(), value: target.map(|id| meta::encode_ids(&[id], false)), new_def: None })
        }
        Board::Tags { children, .. } => Err(TagMove {
            path: row.path.clone(),
            remove: children.iter().filter(|(id, path, _)| Some(*id) != target && row.own_tags.iter().any(|t| t == path)).map(|(id, _, _)| *id).collect(),
            add: target.filter(|id| !children.iter().any(|(c, path, _)| c == id && row.own_tags.iter().any(|t| t == path))),
        }),
    }
}

const IMAGES: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"];

/// The state of a kanban view: the board, the cards computed, the cards moved and not read again yet
#[derive(Default)]
pub struct KanbanViewState {
    board: KanbanState,
    computed: Option<(u64, usize)>,
    cards: Vec<KanbanCard>,
    /// card to its new column, until the next version of the rows
    moved: HashMap<String, String>,
}

impl KanbanViewState {
    pub fn new() -> Self {
        Self::default()
    }
}

/// The uri of a file for the loaders of egui: `file:///C:/dir/x.png` (two slashes would make `C:` a host name)
fn file_uri(path: &str) -> String {
    let p = path.replace('\\', "/");
    if p.starts_with('/') {
        format!("file://{p}")
    } else {
        format!("file:///{p}")
    }
}

/// The address a field of a card opens: a property flagged e-mail, URL or phone (`Config::link`), or any value that is
/// a web address with its scheme
fn links_of(id: &str, text: &str, chips: &[(String, Color32, bool)], defs: &[MetaDef]) -> Vec<String> {
    if let Field::Meta(name) = field(id) {
        let def = defs.iter().find(|d| d.name == name).or_else(|| defs.iter().find(|d| d.name.to_lowercase() == name.to_lowercase()));
        if let Some(def) = def.filter(|d| matches!(d.ty, MetaType::Text | MetaType::Choice) && d.config.link != meta::LinkKind::None) {
            // a list: one address for each value (its chip); a text: its own
            return if chips.is_empty() { def.config.link.href(text).into_iter().collect() } else { chips.iter().filter_map(|c| def.config.link.href(&c.0)).collect() };
        }
    }
    let lower = text.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") { meta::LinkKind::Url.href(text).into_iter().collect() } else { vec![] }
}

fn cards_of(input: &KanbanInput, layout: &KanbanLayout, board: &Board) -> Vec<KanbanCard> {
    let tag_colors = crate::vues_table::tag_colors(input.tags);
    let shown: Vec<&String> = layout.card.fields.iter().filter(|id| id.as_str() != "file.icon").collect();
    input
        .rows
        .iter()
        .map(|row| {
            let note = input.ev.note(row);
            let text = |id: &str| match input.ev.value(&note, id) {
                Ok(v) => cell_text(&v, input.vues.format_of(id), input.now, input.texts),
                Err(e) => e.to_string(),
            };
            let mut title = text(&layout.card.title);
            if title.is_empty() {
                title = row.name.clone();
            }
            let image = (layout.card.cover.as_deref() == Some("thumbnail") && IMAGES.contains(&row.ext().as_str())).then(|| file_uri(&row.path));
            let chips: Vec<Vec<(String, Color32, bool)>> = shown.iter().map(|id| input.ev.value(&note, id).map(|v| crate::vues_table::value_chips(id, &v, input.defs, &tag_colors)).unwrap_or_default()).collect();
            KanbanCard {
                id: row.path.clone(),
                column: column_of(board, row, input.defs),
                title,
                // the field "icon" is not a line: it draws the icon of the file before the title
                fields: shown.iter().map(|id| (input.vues.title_of(id), text(id))).collect(),
                chips: chips.clone(),
                links: shown.iter().zip(&chips).map(|(id, c)| links_of(id, &text(id), c, input.defs)).collect(),
                image,
                color: input.row_colors.and_then(|m| m.get(&row.path)).copied(),
                icon: layout.card.fields.iter().any(|id| id == "file.icon").then(|| (row.path.clone(), row.is_dir)),
            }
        })
        .collect()
}

/// Draws the kanban view. See the module
pub fn kanban_view(ui: &mut Ui, state: &mut KanbanViewState, input: &KanbanInput) -> KanbanViewOutput {
    let mut out = KanbanViewOutput::default();
    let Some(view) = input.vues.views.get(input.view) else { return out };
    let layout = match &view.layout {
        Layout::Kanban(k) => k.clone(),
        _ => KanbanLayout::default(),
    };
    let board = match board_of(&layout, input.defs, input.tags, input.texts) {
        Ok(b) => b,
        Err(message) => {
            ui.colored_label(ui.visuals().warn_fg_color, message);
            return out;
        }
    };
    if state.computed != Some((input.version, input.view)) {
        state.cards = cards_of(input, &layout, &board);
        state.moved.clear();
        state.computed = Some((input.version, input.view));
    }
    let mut columns = columns_of(&board, &layout, input.defs, input.texts);
    for c in &mut columns {
        c.accepts = input.editable;
    }
    let cards: Vec<KanbanCard> = state
        .cards
        .iter()
        .map(|c| match state.moved.get(&c.id) {
            Some(to) => KanbanCard { column: to.clone(), ..c.clone() },
            None => c.clone(),
        })
        .collect();
    // the columns without a card (in the whole view, lanes included) are left out, but not while a card is dragged:
    // it could not be dropped on them
    if layout.hide_empty_columns && !kanban::dragging(ui.ctx(), &format!("{}-{}", input.id, input.view)) {
        columns = non_empty(columns, &cards);
    }
    let lane_options = |lane: Option<usize>, height: Option<f32>| KanbanOptions {
        id: match lane {
            Some(g) => format!("{}-{}-{g}", input.id, input.view),
            None => format!("{}-{}", input.id, input.view),
        },
        draggable: input.editable,
        max_height: height,
        chip: Some(|ui, text, color, tag| {
            crate::tags::tag_badge(ui, text, color, tag, true);
        }),
        ..Default::default()
    };
    let mut moved = None;
    match &view.group_by {
        // one lane per group, each its own board: a card moves between the columns of its lane, never to another lane
        // (the group is the value of another field)
        Some(key) => {
            let groups = groups_of(input.rows, input.ev, key, input.vues, input.defs, input.now, input.texts);
            egui::ScrollArea::vertical().id_salt(("finder-vues-lanes", input.id, input.view)).auto_shrink([false, true]).max_height(input.max_height.unwrap_or(f32::INFINITY)).show(ui, |ui| {
                for (g, group) in groups.iter().enumerate() {
                    let lane: Vec<KanbanCard> = group.rows.iter().filter_map(|&i| cards.get(i).cloned()).collect();
                    // as high as its fullest column needs (about 47 points a card under a 70 points header), at most LANE_HEIGHT
                    let fullest = columns.iter().map(|c| lane.iter().filter(|k| k.column == c.key).count()).max().unwrap_or(0);
                    let lane_height = (fullest as f32 * 47.0 + 70.0).clamp(130.0, LANE_HEIGHT);
                    let title = egui::RichText::new(format!("{} ({})", group.label, group.rows.len())).strong();
                    egui::CollapsingHeader::new(title).id_salt(("finder-vues-lane", input.id, input.view, &group.label)).default_open(true).show(ui, |ui| {
                        let k = kanban::kanban(ui, &mut state.board, &columns, &lane, &lane_options(Some(g), Some(lane_height)));
                        if k.clicked.is_some() {
                            out.clicked = k.clicked;
                        }
                        out.opened.extend(k.opened);
                        if k.moved.is_some() {
                            moved = k.moved;
                        }
                    });
                }
            });
        }
        None => {
            let k = kanban::kanban(ui, &mut state.board, &columns, &cards, &lane_options(None, input.max_height));
            out.clicked = k.clicked;
            out.opened.extend(k.opened);
            moved = k.moved;
        }
    }
    if let Some(m) = moved {
        if let Some(row) = input.rows.iter().find(|r| r.path == m.card) {
            match move_of(&board, row, &m.to, input.defs) {
                Ok(edit) => out.edits.push(edit),
                Err(tags) => out.tag_moves.push(tags),
            }
            state.moved.insert(m.card, m.to);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::{ChoiceOption, Config};

    fn defs() -> Vec<MetaDef> {
        let d = |id, name: &str, ty, config| MetaDef { id, name: name.into(), ty, description: String::new(), config };
        let opt = |id, label: &str| ChoiceOption { id, label: label.into(), color: "#22aa55".into() };
        vec![
            d(1, "Statut", MetaType::Choice, Config { options: vec![opt(1, "À faire"), opt(2, "En cours"), opt(3, "Fini")], ..Default::default() }),
            d(2, "Thèmes", MetaType::Choice, Config { multiple: true, options: vec![opt(1, "Rouge")], ..Default::default() }),
            d(3, "Client", MetaType::Text, Config::default()),
        ]
    }

    fn tags() -> Vec<TagNode> {
        let t = |id, name: &str, parent| TagNode { id, name: name.into(), parent, color: String::new() };
        vec![t(1, "Étape", None), t(2, "Devis", Some(1)), t(3, "Signé", Some(1)), t(4, "Autre", None)]
    }

    fn layout(text: &str) -> KanbanLayout {
        let v = Vues::parse(&format!("version: 1\nviews:\n  - type: kanban\n{text}")).unwrap();
        match &v.views[0].layout {
            Layout::Kanban(k) => k.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_url_or_a_flagged_property_is_a_link_on_the_card() {
        let defs = vec![
            MetaDef { id: 1, name: "Mail".into(), ty: MetaType::Text, description: String::new(), config: meta::Config { link: meta::LinkKind::Email, ..Default::default() } },
            MetaDef { id: 2, name: "Notes".into(), ty: MetaType::Text, description: String::new(), config: meta::Config::default() },
        ];
        assert_eq!(links_of("Mail", "a@ex.fr", &[], &defs), ["mailto:a@ex.fr"]);
        assert!(links_of("meta.Mail", "pas une adresse", &[], &defs).is_empty());
        assert_eq!(links_of("Notes", "https://ex.fr/a", &[], &defs), ["https://ex.fr/a"]);
        assert!(links_of("Notes", "www.ex.fr", &[], &defs).is_empty(), "without the flag only a scheme makes a link");
        assert!(links_of("Notes", "texte libre", &[], &defs).is_empty());
        let chips = vec![("a@ex.fr".to_owned(), Color32::GRAY, false), ("rien".to_owned(), Color32::GRAY, false), ("b@ex.fr".to_owned(), Color32::GRAY, false)];
        assert_eq!(links_of("Mail", "a@ex.fr, rien, b@ex.fr", &chips, &defs), ["mailto:a@ex.fr", "mailto:b@ex.fr"], "one for each value of a list");
    }

    #[test]
    fn boards_columns_and_moves() {
        let (d, t, texts) = (defs(), tags(), VuesTexts::default());
        assert_eq!(board_of(&layout("    name: K\n"), &d, &t, &texts), Err(texts.no_column.clone()));
        assert!(board_of(&layout("    column: Thèmes\n"), &d, &t, &texts).unwrap_err().contains("choix multiple"));
        assert!(board_of(&layout("    column: Client\n"), &d, &t, &texts).unwrap_err().contains("liste de choix"));
        assert!(board_of(&layout("    column: file.name\n"), &d, &t, &texts).is_err());
        assert!(board_of(&layout("    column: tags.children(\"Rien\")\n"), &d, &t, &texts).unwrap_err().contains("Rien"));

        let l = layout("    column: meta.statut\n    columns: [Fini, à faire, Inconnu]\n    wipLimit: {Fini: 2}\n");
        let b = board_of(&l, &d, &t, &texts).unwrap();
        assert_eq!(b, Board::Choice(0));
        let cols = columns_of(&b, &l, &d, &texts);
        assert_eq!(cols.iter().map(|c| (c.key.as_str(), c.title.as_str(), c.limit)).collect::<Vec<_>>(), [(EMPTY, "Sans valeur", None), ("3", "Fini", Some(2)), ("1", "À faire", None)]);
        assert!(cols[1].color.is_some());

        let row = |metas: Vec<(&str, V)>, tags: Vec<&str>, own: Vec<&str>| RowData {
            path: "/r/x.pdf".into(),
            name: "x.pdf".into(),
            metas: metas.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
            tags: tags.into_iter().map(str::to_owned).collect(),
            own_tags: own.into_iter().map(str::to_owned).collect(),
            ..Default::default()
        };
        let r = row(vec![("Statut", V::Str("En cours".into()))], vec![], vec![]);
        assert_eq!(column_of(&b, &r, &d), "2");
        assert_eq!(column_of(&b, &row(vec![("Statut", V::Null)], vec![], vec![]), &d), EMPTY);
        assert_eq!(move_of(&b, &r, "3", &d), Ok(CellEdit { path: "/r/x.pdf".into(), def_id: 1, name: "Statut".into(), value: Some("3".into()), new_def: None }));
        assert_eq!(move_of(&b, &r, EMPTY, &d).unwrap().value, None);

        let l = layout("    column: tags.children(\"étape\")\n    showEmpty: false\n");
        let b = board_of(&l, &d, &t, &texts).unwrap();
        assert_eq!(columns_of(&b, &l, &d, &texts).iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Devis", "Signé"]);
        let r = row(vec![], vec!["Étape/Signé", "Étape", "Autre"], vec!["Étape/Signé", "Autre"]);
        assert_eq!(column_of(&b, &r, &d), "3");
        assert_eq!(move_of(&b, &r, "2", &d), Err(TagMove { path: "/r/x.pdf".into(), remove: vec![3], add: Some(2) }));
        assert_eq!(move_of(&b, &r, EMPTY, &d), Err(TagMove { path: "/r/x.pdf".into(), remove: vec![3], add: None }));
        // inherited only: nothing to remove
        let inherited = row(vec![], vec!["Étape/Devis", "Étape"], vec![]);
        assert_eq!(move_of(&b, &inherited, "3", &d), Err(TagMove { path: "/r/x.pdf".into(), remove: vec![], add: Some(3) }));

        // `hideEmptyColumns`: only the columns that hold a card
        let l = layout("    column: Statut
    hideEmptyColumns: true
");
        assert!(l.hide_empty_columns);
        let b = board_of(&l, &d, &t, &texts).unwrap();
        let cols = columns_of(&b, &l, &d, &texts);
        let card = |column: &str| KanbanCard { id: column.into(), column: column.into(), ..Default::default() };
        assert_eq!(cols.len(), 4, "Sans valeur and the three options");
        assert_eq!(non_empty(cols, &[card("2"), card("2"), card(EMPTY)]).iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), [EMPTY, "2"]);
    }

    #[test]
    fn draws_without_changes() {
        use crate::vues_query::Ctx;
        let v = Vues::parse("version: 1\nviews:\n  - type: kanban\n    column: Statut\n    card:\n      title: file.basename\n      fields: [Client]\n").unwrap();
        let (d, t, texts) = (defs(), tags(), VuesTexts::default());
        let now = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let ctx_q = Ctx { file: std::path::Path::new("/r/t.vues"), roots: vec!["/r".into()], sep: '/', fold_paths: false, defs: &d, tags: &t, now, force_residual: false };
        let ev = Evaluator::new(&v, &ctx_q);
        let rows = vec![
            RowData { path: "/r/a.pdf".into(), name: "a.pdf".into(), metas: vec![("Statut".into(), V::Str("Fini".into())), ("Client".into(), V::Str("Dupont".into()))], ..Default::default() },
            RowData { path: "/r/b.md".into(), name: "b.md".into(), ..Default::default() },
        ];
        let input = KanbanInput { vues: &v, view: 0, rows: &rows, ev: &ev, defs: &d, tags: &t, version: 1, now, editable: true, id: "k", max_height: None, texts: &texts, row_colors: None };
        let ctx = egui::Context::default();
        let mut state = KanbanViewState::new();
        for n in 0..3 {
            let mut out = KanbanViewOutput::default();
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 500.0))), time: Some(n as f64 * 0.1), ..Default::default() };
            let mut o = ctx.run_ui(raw, |ui| out = kanban_view(ui, &mut state, &input));
            o.textures_delta.clear();
            assert!(out.edits.is_empty() && out.tag_moves.is_empty() && out.opened.is_empty() && out.clicked.is_none());
        }
        assert_eq!(state.cards.iter().map(|c| (c.title.as_str(), c.column.as_str())).collect::<Vec<_>>(), [("a", "3"), ("b", EMPTY)]);
        assert_eq!(state.cards[0].fields, [("Client".to_owned(), "Dupont".to_owned())]);
    }
}
