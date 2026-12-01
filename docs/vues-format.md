# The `.vues` file format (version 1)

A `.vues` file describes **views over the Finder database** (`tags.db`, see [finder-database.md](finder-database.md)):
a **target** (which files and folders) and a list of **views** (table, calendar, kanban). Opening it in the Finder
(`examples/finder.py` or `finder-rs`) shows one tab per view, with the configuration of the active tab above it.

It follows the idea of the Bases of Obsidian (`.base`, see `core/src/base.rs`) and keeps their key names and their
expression language, so that the parser, the line-by-line edit and the toolbar can be shared. The differences:

| | `.base` (Obsidian) | `.vues` |
|---|---|---|
| a row is | a markdown note of a vault | a path (file or folder) known by `tags.db` |
| the rows come from | a walk of the vault | an SQL query on `tags.db` (the `target`) |
| the properties | the YAML front matter of the note | the meta properties (`meta_defs` / `meta_values`), the tags, the PDF metadata, the index |
| an edit writes | the note | the database (`meta_values` with `source = 'user'`, or `items` for the tags), never a file |
| views | `table`, `cards`, `list` | `table`, `calendar`, `kanban` |

The model, the reading, the line-by-line edit and the check of the file are in `core/src/vues.rs` (`Vues::parse`, `apply` of `VuesEdit`, `validate`), the query in `core/src/vues_query.rs` (§ 8). The views and the apps are not done yet.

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

A root is never a row itself. The paths are compared in their stored form (absolute, lower case on Windows).

**The target only sees what the index knows** (the `files` table). A folder that was never visited or indexed has no
rows. The view shows when its roots were last fully scanned (`files.last_full_scan`) and offers *Indexer les racines*.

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

The language is the one of the Bases (`core/src/base_expr.rs`): literals (numbers, `"text"`, `true`, `false`, `null`,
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
| `format` | `size` (human sizes), `date`, `datetime`, `relative` (`il y a 3 jours`), `raw`; by default the type decides |

## 6. Views

Every view has:

| Key | Default | Meaning |
|---|---|---|
| `type` | `table` | `table`, `calendar`, `kanban`. Another type is drawn as a table with its name shown |
| `name` | `Vue <n>` | the title of the tab |
| `filters` | none | a filter tree, added (`and`) to the one of the target |
| `sort` | none | a list of `{ property: <id>, direction: asc \| desc }` |
| `limit` | none | most rows shown |
| `groupBy` | none | **reserved for version 1.1** (§ 7): read and kept, not applied |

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
| `summaries` | | field id to `count`, `sum`, `average`, `min`, `max`, `range`, `empty`, `filled`, shown at the bottom |

A cell of an editable field (§ 4.1) is edited in place with the editor of its type (the ones of the meta
properties).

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
| `fields` | `[]` | fields shown under the title (in `week` and `agenda`) |

Dragging an event to another day writes `date` (and moves `end` by the same number of days) when they are editable
`meta.*` fields; otherwise the event cannot be dragged. A click selects the path, a double click opens it.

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
| `card.title` | `file.basename` | |
| `card.fields` | `[]` | fields shown on the card |
| `card.cover` | none | `thumbnail` (the image or first page of a PDF) |
| `wipLimit` | | column label to a number: the header turns to the error color above it |

Moving a card to another column writes the value of `column`: the option id in `meta_values` (`source = 'user'`), or
for `tags.children(...)` the child tag replaces the other children of that parent in the own tags. Moving to
*Sans valeur* removes the own value. A `multiple` choice cannot make columns (the view says so). The order of the
cards inside a column comes from `sort` and is not stored: a card cannot be dropped between two others.

## 7. Grouping (version 1.1)

```yaml
groupBy: { property: meta.Client, direction: asc }
```

Reserved now so that version 1 files stay valid: a table shows folding groups, a kanban shows one horizontal lane per
group, a calendar colors or filters by group. Version 1 reads the key, keeps it and ignores it.

## 8. How the target becomes a query

The core (`core/src/vues_query.rs`) turns the target and the filters of a view into **one SQL query with bound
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

## 10. Complete example

See [examples/vues/projets.vues](../examples/vues/projets.vues) and
[examples/vues/factures.vues](../examples/vues/factures.vues).
