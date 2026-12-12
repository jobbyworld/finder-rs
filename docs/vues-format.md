# The `.vues` file format (version 1)

A `.vues` file describes **views over the Finder database** (`tags.db`, see [finder-database.md](finder-database.md)):
a **target** (which files and folders) and a list of **views** (table, calendar, kanban). Opening it in the Finder
(`finder-rs`) shows one tab per view, with the configuration of the active tab above it. The tabs are dragged to change the order of
the views (the `views` of the file are reordered, comments included).

It follows the idea of the Bases of Obsidian (`.base`, which the Finder no longer opens: the `.vues` replace them; the shared model is `crates/finder-notes/src/base.rs`) and keeps their key names and their
expression language, so that the parser, the line-by-line edit and the toolbar can be shared. The differences:

| | `.base` (Obsidian) | `.vues` |
|---|---|---|
| a row is | a markdown note of a vault | a path (file or folder) known by `tags.db` |
| the rows come from | a walk of the vault | an SQL query on `tags.db` (the `target`) |
| the properties | the YAML front matter of the note | the meta properties (`meta_defs` / `meta_values`), the tags, the PDF metadata, the index |
| an edit writes | the note | the database (`meta_values` with `source = 'user'`, or `items` for the tags), never a file |
| views | `table`, `cards`, `list` | `table`, `calendar`, `kanban`, `gantt` |

The model, the reading, the line-by-line edit and the check of the file are in `crates/finder-notes/src/vues.rs` (`Vues::parse`, `apply` of `VuesEdit`, `validate`), the query in `crates/finder-notes/src/vues_query.rs` (§ 8), the table view in `crates/finder-notes/src/vues_table.rs` (§ 6.1), the kanban in `crates/finder-widgets/src/kanban.rs` (the board) and `crates/finder-notes/src/vues_kanban.rs` (§ 6.3), the calendar in `crates/finder-widgets/src/calendar.rs` and `crates/finder-notes/src/vues_calendar.rs` (§ 6.2), the gantt in `crates/finder-notes/src/vues_gantt.rs` (§ 6.5), the quick filters and the color rules in `crates/finder-notes/src/vues_rules.rs` (§ 6.4), the simple bar in `crates/finder-notes/src/vues_bar.rs` (§ 10), the file drawn whole (tabs, toolbar) in `crates/finder-notes/src/vues_view.rs` (§ 10). The Python bindings are in `src/vues.rs` (`VuesFile`, `vues_view`, `vues_parse`, `vues_apply`, `vues_validate`, see `docs/framework/vues.md`). Both Finders open a `.vues` in the viewer (`vues_reader` of `examples/finder.py`, `finder-rs/src/vuesbody.rs`) and have the action *Créer une vue (.vues)* (category *Outils*), which writes `Vues.vues` in the target folder. Both have the Vue / Source choice in the topbar, like a `.base` (Source: the YAML in the code editor, the errors of `vues_validate` under it, a guarded save). *Créer une vue (.vues)* writes a model to correct: a table, a calendar and a kanban of the files of the folder, with the other keys in comments. *Enregistrer comme vue…* writes the list or the tree as it is shown (columns, sort, group, filters of the bar and of the funnels, color rules) as a `.vues` with one table view (`crates/finder-notes/src/vues_from_bar.rs`). Not done: the PDF thumbnail of a kanban card.

## 1. The file

A `.vues` is YAML 1.2, UTF-8. The top level is a mapping:

| Key | Required | Meaning |
|---|---|---|
| `version` | yes | `1`. A greater version is opened read only, with a warning |
| `target` | yes | which paths are rows (§ 2) |
| `formulas` | no | name to expression; read as `formula.<name>` (§ 4) |
| `properties` | no | field id to its display options (§ 5) |
| `views` | no | the list of the views (§ 6). A file without views has one `table` view |

Rules shared by every level:

- **Unknown keys are kept and ignored.** The line-by-line edit never removes them, so a newer file opened by an older
  app is not damaged.
- **Comments are kept.** The app writes a change by editing only the lines of the key it changes (like `base_edit`).
- **Only a YAML that does not parse, or a top level that is not a mapping, is an error.** Any other problem (a field
  that does not exist, an expression that does not parse) is shown in the view that uses it, the rest works.

## 2. The target

```yaml
target:
  roots: [".", "~/Documents/Clients"]
  kind: files
  recursive: true
  filters:
    and:
      - 'file.hasTag("Client/Actif")'
      - 'meta.Statut != "Archivé"'
```

| Key | Default | Meaning |
|---|---|---|
| `roots` | `["."]` | folders the rows are taken from. A relative path is relative to the folder of the `.vues` file, `~` is the home folder. An empty list means the whole database |
| `kind` | `all` | `files`, `folders` or `all` |
| `recursive` | `true` | `false`: only the direct entries of each root (`files.parent = root`) |
| `filters` | none | a filter tree (§ 3) applied to every view |
| `limit` | none | most rows read from the database (a guard for a root that is too large) |
| `quickFilters` | none | quick filters of every view (§ 6.4) |

A root is never a row itself. The paths are compared in their stored form (absolute, lower case on Windows).

**The target only sees what the index knows** (the `files` table). A folder that was never visited or indexed has no
rows: the action *Indexer le dossier* (palette) indexes a folder and what is under it. The scan date is kept in
`files.last_full_scan`, but the view does not show it.

## 3. Filters

A filter is a tree. A node is a mapping with one or more of `and`, `or`, `not` (each a list of nodes); a leaf is an
expression (a string) that is true or false. Several keys in one mapping are joined by `and`. `not` is true when
**none** of its children is true.

```yaml
filters:
  and:
    - '["pdf", "docx", "md"].contains(file.ext)'
    - or:
        - 'meta.Priorité >= 3'
        - 'file.hasTag("Urgent")'
    - not:
        - 'file.inFolder("Archives")'
```

A leaf whose value is not a boolean is true when it is not empty (Obsidian's rule).

## 4. Expressions

The language is the one of the Bases (`crates/finder-notes/src/base_expr.rs`): literals (numbers, `"text"`, `true`, `false`, `null`,
lists, `/regex/flags`), operators `== != < <= > >= && || ! + - * / %`, dates plus or minus durations
(`today() + "7 days"`), global functions (`if`, `now`, `today`, `date`, `duration`, `number`, `list`, `max`, `min`,
`abs`, `floor`, `ceil`, `round`) and the methods of texts, numbers, lists and dates. Only the **names** change:

### 4.1 Fields

| Id | Type | Source | Editable |
|---|---|---|---|
| `file.path` | text | `files.path`, in the stored form (the separators of the system, lower case on Windows) | no |
| `file.name` | text | `files.name` (with the extension) | no |
| `file.basename` | text | the name without the extension | no |
| `file.ext` | text | the extension, lower case, without the dot | no |
| `file.icon` | text | the icon of the system for the file (a table draws it in the column; as a value it is the extension, so a sort groups the types) | no |
| `file.folder` | text | `files.parent`, in the stored form | no |
| `file.isDir` | bool | `files.is_dir` | no |
| `file.size` | number | `files.size` (bytes) | no |
| `file.mtime` | date | `files.modified` | no |
| `file.lastOpened` | date | `files.last_opened` | no |
| `file.openCount` | number | `files.open_count` | no |
| `file.tags` | list of text | the tags of the path **with inheritance** (folders and parent tags), as `Parent/Child` | yes (own tags) |
| `file.ownTags` | list of text | the own tags only (`items`) | yes |
| `meta.<Name>` | by its type | the meta property `<Name>`, **resolved**: its own value, else the one of the nearest folder above that has one (the summary of a folder is only shown, never filtered or sorted on) | yes, own value |
| `meta["<Name>"]` | | the same, for a name with spaces or punctuation | |
| `<Name>` | | a bare name is `meta.<Name>` | |
| `pdf.pages` | number | `pdf_info.pages` | no |
| `pdf.title`, `pdf.author`, `pdf.subject`, `pdf.keywords`, `pdf.creator`, `pdf.producer`, `pdf.version` | text | `pdf_info` | no |
| `pdf.created`, `pdf.modified` | date | `pdf_info` | no |
| `pdf.encrypted`, `pdf.needsPassword`, `pdf.canPrint`, `pdf.canCopy`, `pdf.canModify`, `pdf.canAnnotate`, `pdf.canFillForms`, `pdf.canAssemble` | bool | `pdf_info` | no |
| `pdf.error` | text | `pdf_info.error` | no |
| `formula.<name>` | by its value | the `formulas` of the file | no |
| `this.file.path`, `this.file.folder`... | | the `.vues` file itself | no |

A `pdf.*` field of a path that is not a PDF (or not read yet) is empty. A `meta.*` field of a property that does not
exist is empty, and the column or field that names it says *propriété inconnue*.

### 4.2 Values of the meta properties

| Type (`meta_defs.type`) | Value in an expression |
|---|---|
| `text`, `longtext` | text |
| `number` | number |
| `bool` | bool |
| `date` | date (midnight) |
| `choice` | the **label** of the option (text); a `multiple` choice is a list of labels |
| `formula` | the text of the template, computed (`meta::eval_formula`) |

A choice is written by label in the file (`meta.Statut == "Validé"`) and compiled to the id of the option when the
query is built, so renaming an option needs the file to be edited, but merging or reordering options does not.

### 4.3 Methods of a row

- `file.hasTag("A/B", ...)`: one of the tags (with inheritance) is a given tag or one of its children. A tag is named by
  its path from the top of the tree, case ignored (`"Client"` is the tag `Client` and its children, not a `Client`
  under another tag).
- `file.inFolder("a/b")`: the path is in the folder `a/b` of its root, or below it; the folders are written with `/` on
  every system, case ignored on Windows. Without roots (the whole database), the argument is an absolute path.
  To find a folder by its name at any depth: `file.path.contains("/Archives/")` (`\\Archives\\` on Windows).
- `file.hasProperty("Name")`: the property has a value, own or inherited.
- `file.tags.contains("A/B")`: the exact tag (case kept) is among the tags; `containsAny` and `containsAll` too.

## 5. `properties`

```yaml
properties:
  meta.Échéance: { displayName: "Échéance" }
  file.size: { displayName: "Taille", format: size }
```

| Key | Meaning |
|---|---|
| `displayName` | title of the column, field or card line |
| `format` | `size` (human sizes), `date` (`15/12/2025`), `datetime` (`15/12/2025 09:10`), `relative` (`il y a 3 jours`), `raw`; by default the type decides: a date is said the way people say it (`Aujourd'hui`, `Hier`, `lundi dernier`, `12 mars`, `12 mars 2025`; with a time `il y a 5 min`, `Hier à 09:10`) |

## 6. Views

Every view has:

| Key | Default | Meaning |
|---|---|---|
| `type` | `table` | `table`, `calendar`, `kanban`, `gantt`. Another type is drawn as a table with its name shown |
| `name` | `Vue <n>` | the title of the tab |
| `filters` | none | a filter tree, added (`and`) to the one of the target |
| `sort` | none | a list of `{ property: <id>, direction: asc \| desc }` |
| `limit` | none | most rows shown |
| `groupBy` | none | `{ property: <id>, direction: asc \| desc }`: the rows split by the value of a field (§ 7) |
| `quickFilters` | none | the quick filters of the view (§ 6.4) |
| `colorRules` | none | the color rules of the view (§ 6.4) |

### 6.1 `table`

```yaml
- type: table
  name: Tous
  order: [file.name, meta.Statut, meta.Échéance, pdf.pages]
  sort: [{ property: meta.Échéance, direction: asc }]
  columnSize: { file.name: 280 }
  pinned: 1
```

| Key | Default | Meaning |
|---|---|---|
| `order` | `[file.name]` | the columns, by field id |
| `columnSize` | | field id to a width in points |
| `pinned` | `0` | number of columns pinned on the left |
| `summaries` | | field id to `count`, `sum`, `average`, `min`, `max`, `range`, `empty`, `filled`, shown in the line under the rows, where a click on a column chooses its summary (or « Aucun ») |

A cell of a `meta.*` field is edited in place with the editor of its type: a text or a number typed in the cell
(an empty text removes the own value, a text that is not a number or not an option is refused with the reason), a
bool by its box, a date by its picker, a choice by the list of its options (boxes for a `multiple` one). A new label
typed in an open list adds the option. The tags are not edited in the table yet. A change of the width, of the sort
(a click on a title), of the order or of the pinned columns is written back into the file when the mouse is
released.

### 6.2 `calendar`

```yaml
- type: calendar
  name: Échéancier
  date: meta.Échéance
  end: meta.Fin
  mode: month
  weekStart: monday
  title: file.basename
  color: meta.Statut
  fields: [meta.Client]
```

| Key | Default | Meaning |
|---|---|---|
| `date` | **required** | a field of type date: the day of the event. A row without it is not shown (the view counts them: *12 sans date*) |
| `end` | none | a date field: the event is a bar from `date` to `end` (an `end` before `date` is ignored) |
| `mode` | `month` | `month`, `week` or `agenda` (a list by day, from today) |
| `weekStart` | `monday` | `monday` or `sunday` |
| `title` | `file.basename` | the text of the event (a field id or `formula.x`) |
| `color` | none | a `choice` field: the color of its option; or a `formula` giving `#rrggbb` |
| `fields` | `[]` | fields shown under the title as "Name: value" (in `week` and `agenda`, in the month as far as the room of the day allows, and in the tooltip) |

Dragging an event to another day writes `date` (and moves `end` by the same number of days) when they are `meta.*`
properties of type date; otherwise (a date of the index or of the PDF, a formula) the event is shown and cannot be
dragged. An event of several days is taken by any of its days and moves by the gap between that day and the day it
is dropped on. A click selects the path, a double click opens it. The header goes to the previous or next month (or
week), back to today, and changes the mode, which is written back into the file (`mode`). `color` is a choice (the
color of its option) or a field or formula that gives `#rrggbb`. An `end` before `date` is left out.

### 6.3 `kanban`

```yaml
- type: kanban
  name: Suivi
  column: meta.Statut
  columns: [À faire, En cours, Validé]
  showEmpty: true
  card:
    title: file.basename
    fields: [meta.Échéance, file.tags]
    cover: thumbnail
  sort: [{ property: meta.Échéance, direction: asc }]
  wipLimit: { En cours: 5 }
```

| Key | Default | Meaning |
|---|---|---|
| `column` | **required** | what makes the columns: a `choice` field (one column per option), or `tags.children("Parent")` (one column per child tag of `Parent`; a path with two of them is in the first) |
| `columns` | all the options, in their order | the columns shown and their order, by label. An option left out is hidden (its cards too) |
| `showEmpty` | `true` | a column *Sans valeur* for the rows with no value |
| `hideEmptyColumns` | `false` | the columns without a card are not drawn (in a view with `groupBy`, a column is hidden when it is empty in every lane). While a card is dragged all the columns show, so that it can be dropped on an empty one |
| `card.title` | `file.basename` | |
| `card.fields` | `[]` | fields shown on the card |
| `card.cover` | none | `thumbnail`: the image of an image file (the first page of a PDF is not drawn yet) |
| `wipLimit` | | column label to a number: the header turns to the error color above it |

*Sans valeur* is the first column. A label of `columns` is matched with the options case ignored; a label that is
not an option is left out. A row whose value is an option that is not shown is not drawn.

Moving a card to another column writes the value of `column`: the option id in `meta_values` (`source = 'user'`), or
for `tags.children(...)` the child tag replaces the other children of that parent in the own tags. Moving to
*Sans valeur* removes the own value. A card that is in its column by a value or a tag inherited from a folder can be
moved (its own value is written), but moving it to *Sans valeur* leaves it where it is: the inherited value stays. A
`multiple` choice, a field that is not a choice or a parent tag that does not exist cannot make columns (the view
says so). The order of the cards inside a column comes from `sort` and is not stored: a card cannot be dropped
between two others.

A value of a card that is a web address (`http://`, `https://`), or of a property flagged e-mail, URL or phone, is an underlined link: a click opens it and does not select the card. With the pointer over the board, ↓ ↑ move to the next and the previous card of the column, → ← to the same line of the next and of the previous column that has cards, Home and End to the first and the last card of the column.

### 6.4 Quick filters and color rules

```yaml
target:
  quickFilters:                 # every view
    - property: file.ext
      op: is
      value: pdf
views:
  - type: table
    quickFilters:               # this view
      - property: file.name
        op: contains
        value: rapport
        pinned: true
      - property: meta.Statut
        op: is
        value: Fini
        active: false
    colorRules:
      - property: meta.Échéance
        op: lt
        value: today
        color: "#e5484d"
```

A rule is a field, an operator and a value; the simple bar (§ 10) builds them with menus, so a person never types an
expression. The model and the translation are in `crates/finder-notes/src/vues_rules.rs`.

| Key | Default | Meaning |
|---|---|---|
| `property` | **required** | a field id (§ 4.1) |
| `op` | **required** | see below |
| `value` | `""` | the value as typed: a text, a number (`2,5` is read), a date, a tag path, the label of an option; a list (`["Fini", "En cours"]`) for `isAnyOf` and `isNoneOf` |
| `pinned` | `false` | a quick filter shown as a chip under the bar |
| `active` | `true` | `false`: the quick filter is kept but does not filter |
| `color` | | the `#rrggbb` of a color rule |

| Type of the field | Operators (`op`) |
|---|---|
| text, formula | `contains`, `notContains`, `is`, `isNot`, `startsWith`, `notStartsWith`, `endsWith` (case ignored), `isEmpty`, `isNotEmpty` |
| number | `is`, `isNot`, `gt`, `gte`, `lt`, `lte`, `isEmpty`, `isNotEmpty` |
| date | `is` (the day), `lt` (before), `gt` (after), `lte`, `gte`, `isEmpty`, `isNotEmpty`; the value is `2025-01-31`, `31/01/2025`, `today` / `aujourd'hui`, `demain`, `hier`, `+7`, `-30` (days from today) |
| bool | `isTrue`, `isFalse` |
| choice | `is`, `isNot` (the label; a `multiple` choice: holds the label), `isAnyOf`, `isNoneOf` (a list of labels: *est l’un de*, *n’est aucun de*; a `multiple` choice: holds one of them, holds none of them), `isEmpty`, `isNotEmpty` |
| `file.tags`, `file.ownTags` | `hasTag`, `notHasTag` (with the children, like `file.hasTag`), `isAnyOf`, `isNoneOf` (a list of tags: has one of them, has none of them), `isEmpty`, `isNotEmpty` |

Each rule is an expression (`file.name contains "rapport"` is `!file.name.isEmpty() && (file.name.lower().contains("rapport"))`):
a comparison is false on an empty field. The **active quick filters** of the target and of the view are added (`and`)
to the filters of the view when the query is built (§ 8), so the four views are filtered alike. A rule without a value
filters nothing; a value that does not fit the field (a number that is not one) is an error of the query, shown above
the view, and the rule is left out. A rule with an unknown `op` or no `property` is left out with a warning.

The **color rules** are evaluated on the rows of the view, in order: the first one that matches gives its color to the
row (a tinted row with a band on the left in a table, the band of a card, the color of an event or of a bar; it wins
over `color` and over the colors of the groups).

### 6.5 `gantt`

```yaml
- type: gantt
  name: Planning
  date: meta.Début
  end: meta.Fin
  scale: week
  title: file.basename
  color: meta.Statut
  fields: [meta.Client]
```

The keys of a calendar (`date` **required**, `end`, `title`, `color`, `fields`; `mode` and `weekStart` are not used)
and `scale`: `day`, `week` (default) or `month`, the width of a day on the time line. A row is a line: its title on the
left, a bar from the day of `date` to the day of `end` (one day without it; the range of a `range` date property). The
time line shows the months, the days or the weeks, the weekends (day scale) and today. ◀ / ▶ move a page, *Aujourd’hui*
comes back, a horizontal wheel or shift + wheel moves by days. A bar is dragged to other days (`date` and `end` move
together) and its right end changes `end`, when they are `meta.*` dates, written like the calendar (§ 6.2). A click
selects, a double click opens; the tooltip gives the days and the `fields`. The right edge of the column of the names
is dragged to give it more or less room (a double click gives back the width it starts with; kept while the file is
open, not written in it). With a `groupBy` a header line starts each group, with a chevron: a click folds the group (its
bars are hidden, the header stays; kept in the state like the groups of a table) and the bars take the color of their
group. The rows without a date are counted under it. The drawing is
`crates/finder-notes/src/vues_gantt.rs`.

## 7. Grouping

```yaml
groupBy:
  property: meta.Client
  direction: asc
```

`groupBy` splits the rows of a view by the value of a field, in any of the three views (`crates/finder-notes/src/vues_group.rs`).
A group is the text of the cell of the field: a choice gives its label, a date the day, a list its items joined, so two
rows with the same text are in the same group. The rows with no value make the group *(vide)*, always last. The groups
follow `direction` (`asc` by default): by the place of the option in its list for a choice, else by the value. The rows
of a group keep the order of the view (its `sort`). The `Grouper` menu of the toolbar changes it.

| View | What a group is |
|---|---|
| `table` | a header row with a chevron, the label and the count (`Dupont (3)`): a click folds the group (kept in the state of the window, not in the file) |
| `kanban` | a lane: the board of the columns repeated under a header that folds; a card moves between the columns of its lane, never to another lane (the group is the value of another field, which a move does not write); a lane is as high as its fullest column, at most 300 points |
| `calendar` | a color per group (the palette of the tags) unless the view has a `color`, and above the calendar a legend with a box per group and its count: unticking one hides its events (kept in the state, not in the file) |
| `gantt` | a header line per group with a chevron: a click folds the group (kept in the state, not in the file); the bars in the color of their group unless the view has a `color` |

The summaries of a table (`summaries`) stay over all the rows. The sort of a column (a click on a title) orders the rows
inside the groups.

## 8. How the target becomes a query

The core (`crates/finder-notes/src/vues_query.rs`) turns the target and the filters of a view into **one SQL query with bound
parameters** and a **residual** filter (`compile`). It does not depend on SQLite: each app runs `Query::sql` with
`Query::params` on its own connection (`rusqlite`, `sqlite3`), reads each row with `RowData::from_columns` (the
columns of `SELECT_COLUMNS`), fills the resolved meta values (`meta_value`) and the tags of the row, and calls
`Query::finish` (residual filter, sort, limit of the view). `Ctx` gives the roots in the stored form, the separator,
the meta properties, the tags and the time of `now()`.

1. `roots`, `kind`, `recursive` give the base of the `WHERE` on `files` (prefix of `path` with `LIKE ... ESCAPE`,
   or `parent = ?`); a path the index never named (`files.name` empty) is not a row.
2. Each leaf is parsed (`base_expr::parse`), then translated when it can be: comparisons of a field with a constant
   or of two fields of the same kind (null-safe: `IS`, `IS NOT`, a comparison with an empty value is false), `&& || !`,
   `contains` / `startsWith` / `endsWith` of a text with a constant (`instr`, `substr`: case kept, like the formulas),
   `isEmpty`, `file.ext` (`name LIKE '%.ext'`), `file.inFolder`, `file.hasTag` and the `contains*` of the tags (an
   `EXISTS` on `items` with the folders above the path; the tag and its children are found in `tags` when the query
   is built), `meta.X` (a sub-query on `meta_values` that takes the own value or the one of the nearest folder above;
   a choice is compared by the id of its option), `pdf.*` (a `LEFT JOIN pdf_info`), the arithmetic of numbers, a date
   plus or minus a duration, the formulas of the file made of these. Every part without a field (`today() + "7d"`,
   `date("2025-01-01")`) is computed once into a parameter. A meta date is a day (midnight UTC in the base), the dates
   of the files and of the PDF are instants (local time).
3. Only the subtrees that translate **completely** go to SQL, and only as members of an `and`. An `or` or a `not` that
   holds one leaf that does not translate (`lower()`, a regex, `file.basename`, a meta property of type `formula`,
   `this`) goes whole to the residual filter, evaluated in Rust on the rows the query returned. The result is the
   same; only the speed changes (the tests of the module check it on a base in memory, filter by filter).
4. Nothing is ever pasted into the SQL text: every value is a `?`.
5. The sort and the limit of the view are applied in memory, after the residual filter; the SQL only has the `limit`
   of the target (`Query::finish` gives the number of rows before the limit of the view).

The query is run again when the file changes, when the database is written (an edit, an indexation) and when the
watcher says a root changed.

## 9. Errors

| Case | Behaviour |
|---|---|
| YAML that does not parse | the file is shown as text with the message and its line |
| `version` greater than 1 | read only, warning above the tabs |
| expression that does not parse | the filter is ignored and shown in the error color in the toolbar; the other filters apply |
| unknown field | empty values, the column says *propriété inconnue* |
| `calendar` without `date`, `kanban` without `column` | the tab shows what is missing and a button to choose it |
| root that does not exist | ignored, listed in the toolbar |

## 10. The view of a file

`vues_view` draws a `.vues`: one tab per view (`name`) and a "+" that adds a table, then the toolbar of the active
view, the count of its rows, the warnings of the file and the errors of the query, then the view.

The toolbar (`crates/finder-notes/src/vues_bar.rs`), from the right:

| Button | What it does |
|---|---|
| … | the view (`name`, `type`, `limit`, duplicate, new, delete), *Cible* (`target.roots`, `kind`, `recursive`, `limit`), *Formules* (`formulas`, with a preview on the first rows; a formula renamed is renamed everywhere in the file) |
| Couleur | the color rules (§ 6.4) |
| Tri | `sort` |
| Filtre | the quick filters of every view and of this view (§ 6.4), each *Où [champ] [opérateur] [valeur]* with a switch, a pin and a cross; the expressions under *Conditions avancées* |
| Champs | a switch per field: the columns of a table (`order`), the lines of a card (`card.fields`, and `card.title`), of an event or of a bar (`fields`, `title`); the fields shown first, dragged by their handle |
| Lignes / Cartes / Événements / Barres | the *Réglages* below for the type of the view, and *Grouper par* |
| Rechercher dans la vue… | keeps the rows whose name or shown fields contain the text, case ignored (in the state of the window, not in the file) |

Under it the pinned quick filters are chips (*Nom contient rapport ▾*): the switch of a chip turns it on or off
(`active`), a click on its text opens it (field, operator, value, unpin, remove), *+ Filtre* adds a pinned filter to
the view.

The settings of the type of the view (*Lignes / Cartes / Événements / Barres*): a table: nothing (its summaries are chosen in the line under it); a calendar:
`date`, `end`, `color`, `mode`, `weekStart`; a kanban: `column` (a single choice or the children of
a tag), the columns shown, `showEmpty`, `hideEmptyColumns`, `card.cover`, `wipLimit`; a gantt: `date`, `end`,
`color`, `scale`. The title and the fields shown are set in *Champs* only, the same menu for every view.

The *Grouper* menu changes `groupBy` (§ 7). A file of a newer version is drawn read only. Every change is
returned as a `VuesEdit` for `vues::apply` and shows at once; a change of view tells the app to build the query again.

## 11. Complete example

See [assets/vues/projets.vues](../assets/vues/projets.vues) and
[assets/vues/factures.vues](../assets/vues/factures.vues).

![[../assets/vues/projets.vues]]
