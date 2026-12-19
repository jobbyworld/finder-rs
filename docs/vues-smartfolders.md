# Smart folders in `.vues` files (implemented in part)

> French version: [vues-smartfolders.fr.md](vues-smartfolders.fr.md). Change both pages together.

This page extends [vues-format.md](vues-format.md) (version 1) with **smart folders**: a `.vues` file that, besides its
views, builds a **tree of virtual folders** from the rows it targets. Each node of the tree is a value (an option of a
choice, a tag, a sub-folder, or a row of another target) and shows the views of the file **filtered on that node**.
It also adds **declared properties** (§ 8), which a smart folder needs to be usable on notes written by another
program (the Fibery export of `fibery_dashboard`).

It follows the *Smart Folders* of Fibery: a node of the sidebar whose children are the entities of a database
(levels: Product → Feature), each one showing the same views filtered on that entity. In the Finder the entities are
files known by `tags.db`, and the relations are meta properties.

**What is implemented (steps 1 and 2 of § 11).** The key `folders` and its levels (§ 2, § 3): the five kinds of
source, `match` and `parent` with `node.*` (`value`, `title`, `level`, `depth`, `count`, `file.*`, `meta.*`, `pdf.*`,
`parent.…`), `hideEmpty`, `empty`, `limit` (*Autres…*), `sort`, `only`, `bucket`, `showRows`, `counts`, `default`,
`views` (by level). In the viewer, the tree at the left of the tabs (its edge is dragged; the width of the sheet value
`vues_tree_width`) and the path of the node above them, each part clickable. The tree is computed **in memory** on the
rows of the target with the evaluator of the views (`crates/finder-notes/src/vues_smart.rs`), not by the SQL of § 7:
the result is the same, the limit is `MAX_NODES` (5 000 nodes). The rows of the node are kept before the residual
filter, the sort and the limit of the view (`finder_store::vuesquery::build`, its argument `node`).

**Not yet:** `node.*` in the expressions of the views and the formulas (only in `match` and `parent`), `deep`, the
node in the history, the favorites and the links (§ 6, `#Niveau=valeur`; the paths of the nodes are written and read
by `Tree::path_of` and `Tree::find`), the context menu of a node, the tree in a `.vues` embedded in a note, declared
properties (§ 8), the drops on a node and *Nouvelle note ici*, the tree of the file views, the import from Fibery.
A `folders` level of a node folder whose subfolders hold no row has no node (the folders come from the rows).

## 1. Example

The SIP of the Fibery export: the cards `SIP/*.md` have a choice `Section` and a text `SIP Control`
(`[[Authentication Methods]]`, a link to a card of `SIP Control/`).

```yaml
# SIP par section puis par contrôle
version: 1
target:
  roots: ["SIP"]
  kind: files
  filters: 'file.ext == "md"'

folders:
  name: Sections                  # the title of the root of the tree
  showRows: true                  # the root shows every row (false: only the nodes)
  levels:
    - name: Section
      source: meta.Section        # one node per option, in the order of the options
      hideEmpty: true
    - name: Contrôle
      source:
        target: { roots: ["SIP Control"], kind: files, filters: 'file.ext == "md"' }
        title: file.basename
      match: 'meta["SIP Control"].contains(node.title)'

views:
  - type: table
    name: Exigences
    order: [file.basename, meta["SIP ID"], meta.Statut]
  - type: kanban
    name: Avancement
    column: meta.Statut
```

In the Finder, the file shows a tree on the left of its tabs:

```
Sections (17)
├── Authentication (4)
│   ├── Authentication Methods (2)
│   └── Password Management (2)
├── Client security (1)
│   └── Administration Access (1)
└── Network (1)
```

A click on *Authentication › Password Management* shows the two tabs with only the rows of that node.

## 2. The key `folders`

`folders` is a new key at the top level of the file. A file without it is a version 1 file as before.

| Key | Default | Meaning |
|---|---|---|
| `name` | the name of the file without `.vues` | the title of the root node |
| `levels` | **required** | the list of the levels, from the top (§ 3). One level is a flat list of nodes |
| `showRows` | `true` | the root node and a node with children show their rows (all the rows below them); `false`: only a leaf shows rows, the others show the list of their children as cards |
| `counts` | `true` | the number of rows of each node, after the filters of the target |
| `default` | none | the path of the node opened with the file (`Authentication/Password Management`), else the root |
| `views` | all | the views shown in a node: a list of names of `views`, or a mapping level name → list of names (`{ Section: [Avancement] }`), so that a level shows only some views |

**Compatibility.** The file stays `version: 1`: an app that does not know `folders` keeps the key (unknown keys are kept)
and shows the views over all the rows, which is the content of the root. The filters of the nodes are never written in
the views (§ 4), so nothing breaks there. Only an expression that names `node.*` in a view (§ 5) gives empty values in
such an app: the views should not need it, and *Source* warns when a view does.

## 3. Levels

A level has a `source` (what its nodes are) and a `match` (which rows are in a node). The rows of a node are the rows of
its parent node that match it, so a level below another one splits the rows of each parent node.

| Key | Default | Meaning |
|---|---|---|
| `name` | `Niveau <n>` | shown in the breadcrumb and in the menu of the level |
| `source` | **required** | see the kinds below |
| `match` | from the source | an expression on the row, true when the row is in the node; `node.*` gives the node (§ 5) |
| `sort` | the order of the source | `{ property: node.title \| node.count \| node.<field>, direction }` |
| `hideEmpty` | `false` | a node without rows is not shown (while a row is dragged every node shows) |
| `empty` | `true` | a node *Sans valeur* for the rows that match no node, last |
| `limit` | none | most nodes shown (the others under *Autres…*) |

### 3.1 The kinds of source

| `source` | Nodes | `match` by default |
|---|---|---|
| `meta.X`, a `choice` | one per option, in the order of the options (`columns` of a kanban works the same way: `only: [A, B]` keeps those) | `meta.X == node.value`; a `multiple` choice: `meta.X.contains(node.value)` (a row can be in several nodes) |
| `meta.X`, a text, number or bool | one per distinct value of the rows, sorted | `meta.X == node.value` |
| `meta.X`, a date | one per period: `bucket: day \| week \| month \| quarter \| year` (default `month`) | the date is in the period |
| `tags.children("Parent")` | one per child tag of `Parent`, in the order of the tree; `deep: true` follows the tree of the tags as the tree of nodes (the level then has as many depths as the tags) | `file.hasTag(node.value)` |
| `folders` | one per sub-folder of each root (the folders known by the index), `deep: true` follows the folders | `file.inFolder(node.value)` |
| `{ target: …, title: …, key: … }` | one per row of another target (§ 3.2) | **required** (there is no field to compare by default) |

`node.value` is the option label, the value, the tag path or the folder path, written as in an expression.

### 3.2 Rows of another target: entities

This is the Fibery case: the nodes are the cards of another table, exported as notes. The `target` has the keys of
§ 2 of vues-format.md (relative to the `.vues` file), and:

| Key | Default | Meaning |
|---|---|---|
| `title` | `file.basename` | the text of the node |
| `key` | `file.path` | what `node.value` is (a field id); `node.title` is always the title |
| `filters`, `sort` | none | of the rows of that target, as in a view |
| `parent` | none | for a level below another one: an expression true when the entity belongs to the parent node, e.g. `meta["SIP SECTION"].contains(node.parent.title)`; without it each parent node lists every entity (and `hideEmpty` removes the useless ones) |

`match` links a row to an entity. The forms the queries must translate to SQL (§ 7):

- a link property: `meta.X == node.file.path` (a `link` to a file, see meta-properties: the kind *Fichier*);
- a wiki link written by a note: `meta.X.contains(node.title)` (`[[Authentication Methods]]` holds the title);
- an equal key: `meta["SIP ID"].startsWith(node.meta.Code)`.

## 4. How a node filters

The rows of a node are those of the target that match the `match` of the node and of each of its parents. This filter
is **added** (`and`) to the filters of the target, before the filters of the view (§ 8 of vues-format.md):

```
rows(view, node) = target.filters ∧ match(level₁, node₁) ∧ … ∧ match(levelₖ, nodeₖ) ∧ view.filters ∧ quick filters
```

It is never written in the file: the node chosen is in the state of the window (like the folded groups), with the
history (§ 6). The quick filters, the sort, the groups and the summaries of the views work as before, on the rows of
the node.

## 5. The expressions `node.*`

The expressions of `match`, `parent`, of the views and of the formulas can read the node shown:

| Id | Meaning |
|---|---|
| `node.value` | the value of the node (§ 3.1) |
| `node.title` | its text |
| `node.level` | the name of its level |
| `node.depth` | `0` for the root, `1` for the first level… |
| `node.count` | the number of its rows |
| `node.file.*`, `node.meta.*`, `node.pdf.*` | for a node of another target (§ 3.2): the fields of that row |
| `node.parent.…` | the same for the parent node; `node.parent.parent…` above |

At the root, `node.value` and `node.title` are empty and `node.depth` is `0`. In `match`, `node` is the node being
tested; in a view, the node shown.

## 6. The interface

**In the viewer of the `.vues`.** A tree on the left of the tabs (the width dragged, kept in the state). A node shows
its title, its count and a chevron. A click shows the node in the tabs; the breadcrumb above the tabs gives the path
(`SIP.vues › Authentication › Password Management`), each part clickable. A right-click: *Ouvrir dans un onglet*,
*Copier le lien*, *Ajouter aux favoris*. The tree is folded and unfolded like the groups of a table.

**In the file views.** A `.vues` with `folders` is drawn like a folder in the tree view of `finder-files` (a chevron):
its children are the nodes of the first level, and so on. Double click opens the file on that node. In the list and
icon views it stays a file.

**Favourites and history.** A node is a place: `chemin/du/fichier.vues#Section=Authentication/Contrôle=Password
Management` (the names of the levels and the `node.title` of each node, `/` and `=` escaped). A favourite, a stop of the
history and a link of a note (`[[SIP.vues#Section=Network]]`) can name it. A node that no longer exists opens its
nearest parent, with a warning.

**Moving a row to a node.** Dragging rows (from a table, a kanban, the list) onto a node writes what makes it match,
when it is clear:

| Source of the level | What a drop writes |
|---|---|
| a `choice` (single) | the option, like a kanban column |
| a `multiple` choice | adds the option (Maj: replaces) |
| `tags.children` | the child tag replaces its brothers in the own tags, like a kanban |
| `folders` | **moves the files** into the folder, after a confirmation (the only drop that touches the disk) |
| text, number, date, another target | nothing: the drop is refused with the reason (the `match` is an expression) |

A drop onto a node of level *k* writes the values of every level from 1 to *k*. *Sans valeur* removes the own value.

**A new row in a node.** The action *Nouvelle note ici* creates a markdown note in the first root and gives it the
values of the node (same rule as a drop), so that it appears in the node.

## 7. The query

The core (`vues_query.rs`) gets a **node context**:

1. `Ctx` gains `node: Option<NodeCtx>`: the chain of the nodes from the root, with their values and, for a node of
   another target, the fields of its row (read once when the node is chosen).
2. The `match` of each level of the chain is parsed once (`base_expr::parse`) and compiled like a filter leaf: the
   `node.*` parts are constants of the context, so `meta.Section == node.value` becomes the same SQL as
   `meta.Section == "Network"`, with the value as a bound parameter (`?`). `contains` on a text of a node is translated
   (`instr`), like the other text methods. What does not translate goes to the residual filter, as today.
3. **The nodes and their counts.** For a field source: one query on the target with `GROUP BY` of the value of the field
   (`meta_value` resolved, a choice by the id of its option), giving the count of each node; the options without rows
   come from `meta_defs`. For `tags.children`, the count of each child by the same `EXISTS` as `file.hasTag`. For
   `folders`, the folders of the index under the roots. For another target: its query (§ 8 of vues-format.md), then the
   count of each entity by the `match`, run on the rows of the parent node in memory when it cannot be a `GROUP BY`
   (a limit of 2 000 entities × 20 000 rows; above it the counts are not shown).
4. The tree is built **lazily**: a level is queried when its parent is unfolded, and again when the file, the database
   (`data_version`) or a root changes, like the rows.

## 8. Declared properties (`requires`)

A smart folder and a kanban need properties of a given type. Today the front matter of a note **creates** a property
with the type of its first value (`fmimport::type_of`): a YAML list makes a `multiple` choice, a text makes a `text`. A
kanban or a level on `Statut` then cannot work on notes written by another program, even when every note has one value.
A `.vues` can declare what it needs:

```yaml
requires:
  meta.Statut: { type: choice, options: [To Do, In Progress, Done], open: true }
  meta.Section: { type: choice, multiple: false }
  meta.Échéance: { type: date }
```

| Key | Meaning |
|---|---|
| `type` | `text`, `longtext`, `number`, `bool`, `date`, `choice` (the types of `meta_defs`) |
| `multiple`, `open`, `options`, `time`, `range`, `unit` | the configuration, as `finder-ctl meta create` takes it |

When the file is opened, a property that does not exist is offered for creation (one bar above the tabs, *Créer les
propriétés manquantes*), and one that exists with another type is listed with the difference (nothing is converted
without a click: converting a `multiple` choice to a single one keeps the first option of each value). The front matter
import (`fmimport`) then finds the property and reads a one-item list into a single choice (it already does: `input_of`
takes the first item). The action is also `finder-ctl vues require FILE.vues` for scripts, which replaces the
PowerShell script `_preparer-finder.ps1` that `fibery_dashboard` writes today.

## 9. Errors

| Case | Behaviour |
|---|---|
| `folders` without `levels`, or a level without `source` | the views are shown without the tree, the warning is in the toolbar |
| a `source` field that does not exist | the level has only *Sans valeur*, the warning names the field |
| a `match` that does not parse | the level is shown without filtering (every node holds every row), in the error color |
| a source of another target without `match` | the same, with the reason |
| a drop that cannot be written | refused, with the reason in the status bar |
| a node of a link or of the history that is gone | its nearest parent, with a warning |

## 10. Import from Fibery (`fibery_dashboard`)

`fibery_dashboard` already writes one `.vues` per exported table and one per Fibery view (board → kanban, grid / table /
list → table), placed in the tree of the space, with a `fibery:` block that lets an export update a file that was not
changed in the Finder. With this extension:

- a Fibery smart folder (the folders of `query-folders` with a `fibery/container-entity-type`, none in the workspaces
  read so far: to check on one that has them) becomes a `.vues` with `folders`: one level per database of the smart
  folder, of kind § 3.2 on the exported cards of that database, the `match` from the relation field (the wiki link of
  the front matter, `meta.X.contains(node.title)`), and its views as `views`;
- the export writes `requires` (§ 8) for the choice fields it uses as columns or levels, instead of the PowerShell
  script;
- the levels of the views of a smart folder that Fibery filters by « the current entity » need no filter in the file:
  that is the `match` of the level.

## 11. Work

| Part | Where | Content |
|---|---|---|
| Model | `crates/finder-notes/src/vues.rs` | `Vues.folders: Option<SmartFolders>` (`Level`, `LevelSource`), `Vues.requires`; parse, `validate`, `VuesEdit` for the levels (add, remove, move, change the source) written line by line |
| Expressions | `crates/finder-notes/src/base_expr.rs` | the `node` root in `EvalCtx` (like `this`), its fields and `parent` |
| Query | `crates/finder-notes/src/vues_query.rs` | `Ctx.node`, the compile of `match` with the node as constants, the node and count queries (§ 7) |
| Tree | new `crates/finder-notes/src/vues_smart.rs` | the nodes of a level from the rows or the options, the escape of the node paths, the drop rules (§ 6) |
| Viewer | `crates/finder-notes/src/vues_view.rs`, `finder-rs/src/vuesbody.rs` | the tree on the left, the breadcrumb, the node in the state and the history (`model.rs`) |
| File tree | `crates/finder-files` | a trait of virtual children given by the app (`finder-files` must not import `finder-notes`); `finder-rs` gives the nodes of a `.vues` |
| Places | `finder-rs/src/app/navigation.rs`, `notelinks.rs` | the `#Level=value` paths in favourites, history and links |
| Declared properties | `finder-store` (`ops`, `metastore`), `finder-ctl` | the bar *Créer les propriétés manquantes*, `finder-ctl vues require` |
| Help | `assets/help/vues.md` | a section *Dossiers intelligents* |

**Tests** (in memory, like those of `vues_query`): the nodes and counts of each kind of source; the rows of a node equal
to the rows of the same filter written by hand, SQL and residual; a multiple choice puts a row in several nodes; a level
of another target with a wiki link; the escape of a node path and its reading back; a drop on each kind of source
(written or refused); `requires` on a base without the property, with it, with another type.

**Order.** 1: model, `node.*` and the query (the views filtered on a node chosen in Source). 2: the tree in the viewer
and the history. 3: declared properties. 4: drops and *Nouvelle note ici*. 5: the file tree, favourites and links.
6: the import of Fibery smart folders.
