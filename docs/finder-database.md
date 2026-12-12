# The Finder database (`tags.db`)

The Finder (`finder-rs`, `crates/finder-store/src/tagstore.rs`) keeps what it knows in **one SQLite file**.
The schema is declared in the store (`CREATE TABLE IF NOT EXISTS`), so the first start creates it. (The Python
Finder `finder.py`, which used to share this file, is no longer in this repository.)

- **Where:** `tags.db` in the user data folder of the system (macOS `~/Library/Application Support/Finder/`,
  Windows `%APPDATA%\Finder\`, Linux `$XDG_DATA_HOME/Finder/`). `FINDER_TAGS` overrides the path.
- **Journal:** write-ahead log (`PRAGMA journal_mode = WAL`), so the window reads while a thread writes.
  `-wal` and `-shm` files next to the database are normal.
- **Foreign keys:** `PRAGMA foreign_keys = ON` (deleting a tag deletes its `items`).
- **Paths:** stored as absolute paths, lower case on Windows (`key` in `tagstore.rs`). Always
  compare with that form.
- **Other programs:** `finder-ctl` (and its MCP server) writes the tags, the properties, the index and its rules through the same store
  (see [finder-ctl.md](finder-ctl.md)); the app reads `PRAGMA data_version` once a second and reads its views again
  when another program wrote the base.
- **Read it:** the **Base SQL** tab of the *Tiroir du bas* (its eye in the menu of the theme button)
  shows the tables and runs a query on the base opened **read-only**.

## Tables

### `tags`

| Column | Type | Meaning |
|---|---|---|
| `id` | INTEGER PRIMARY KEY | |
| `name` | TEXT NOT NULL | name of the tag (a level of the tree) |
| `color` | TEXT NOT NULL | `#rrggbb` |
| `parent_id` | INTEGER, FK `tags(id)` ON DELETE SET NULL | parent tag: the tags form a tree (`Work/Invoice` is the tag `Invoice` under `Work`) |
| `position` | INTEGER NOT NULL DEFAULT 0 | order among the tags |

### `items`

The tags put on files and folders (many to many).

| Column | Type | Meaning |
|---|---|---|
| `path` | TEXT NOT NULL | the file or folder |
| `tag_id` | INTEGER NOT NULL, FK `tags(id)` ON DELETE CASCADE | |

Primary key `(path, tag_id)`; index `items_tag(tag_id)`.

Only the **own** tags are stored. Two rules of inheritance are computed when asked, never copied:

- an item has the tags of the folders that contain it (`own` → `folder`);
- an item with a tag also has all the parent tags of that tag (`parent`).

### `files`

Every path the app knows: opened by the user, and/or indexed. One row per path.

| Column | Type | Filled by | Meaning |
|---|---|---|---|
| `path` | TEXT PRIMARY KEY | | |
| `last_opened` | REAL | opening | seconds since the epoch; index `files_last_opened` |
| `open_count` | INTEGER NOT NULL DEFAULT 0 | opening | |
| `name` | TEXT | index | last component of the path |
| `parent` | TEXT | index | `path` of the folder that holds it |
| `is_dir` | INTEGER | index | 1 for a folder |
| `size` | INTEGER | index | bytes (0 for a folder) |
| `modified` | REAL | index | modification date, seconds since the epoch |
| `last_seen` | REAL | index | files: the time of the walk or visit that found it |
| `last_full_scan` | REAL | index | folders: the time all its entries were last read |

The index columns (`name` … `last_full_scan`) are added with `ALTER TABLE` to a base that was made
without them, by whichever app opens it. A row may only have `last_opened` / `open_count` (opened, never indexed), or only the
index columns (indexed, never opened).

**How it is filled**

1. **Navigation.** Showing a folder records the folder and its direct entries (no walk below) in a thread
   (`TagStore.index_children`, `tagstore::index_children`). The entries that vanished from the folder are deleted
   (and, for a folder, what was recorded under it). If the base is locked by a long walk, the visit is skipped and
   tried again at the next one.
2. **Indexation.** The action "Indexer le dossier" walks the selected folder (or the current one) and everything
   below it, symbolic links listed but not followed. `finder-rs` records without dropping what a walk
   did not meet again.
3. **PDF.** Each time a folder is recorded, the PDF in it that are new or changed are read (see `pdf_info`).

### `pdf_info`

What a PDF says about itself, read with `finder_pdf::pdf::info_of_path`.
A PDF is read again only if its `size` or `mtime` is no longer the one recorded.

| Column | Type | Meaning |
|---|---|---|
| `path` | TEXT PRIMARY KEY | |
| `size`, `mtime` | INTEGER, REAL | of the file when it was read |
| `pages` | INTEGER | **page count** (NULL if unknown) |
| `encrypted`, `needs_password` | INTEGER | 0 or 1; NULL when the file could not be read |
| `can_print`, `can_copy`, `can_modify`, `can_annotate`, `can_fill_forms`, `can_assemble` | INTEGER | rights of the PDF: 1 allowed, 0 forbidden, NULL unknown |
| `title`, `author`, `subject`, `keywords`, `creator`, `producer` | TEXT | document information |
| `created`, `modified` | REAL | dates, seconds since the epoch |
| `pdf_version` | TEXT | e.g. `1.7` |
| `error` | TEXT | why the file could not be read (the other columns are then mostly NULL) |
| `read_at` | REAL | when it was read |

### `favorites`

The favorites of the *Barre latérale*. A new base starts with the home folder and its usual folders.

| Column | Type | Meaning |
|---|---|---|
| `id` | INTEGER PRIMARY KEY | |
| `path` | TEXT NOT NULL UNIQUE | |
| `label` | TEXT NOT NULL | name shown |
| `icon` | TEXT NOT NULL DEFAULT `'folder'` | name of an icon |
| `position` | INTEGER NOT NULL DEFAULT 0 | order in the *Barre latérale* |

### `meta_defs`

The definitions of the meta properties (see `crates/finder-notes/src/meta.rs`).

| Column | Type | Meaning |
|---|---|---|
| `id` | INTEGER PRIMARY KEY | |
| `name` | TEXT NOT NULL UNIQUE | name of the property |
| `type` | TEXT NOT NULL | `text`, `longtext`, `number`, `bool`, `date`, `choice` or `formula` (a name, so a type can be added with no migration) |
| `description` | TEXT NOT NULL DEFAULT `''` | |
| `config` | TEXT NOT NULL DEFAULT `'{}'` | JSON: for a `choice` `mode` (`closed` or `open`), `multiple`, `options` (`id`, `label`, `color`), `next_id`; for a `text` or a `choice` `link` (`none`, `email`, `url` or `tel`: the values are addresses and a button opens them); for a `number` `unit`, `decimals`; for a `formula` `formula`, a template like an f-string (`{filename} {Statut}`); a field with no value alone between `()`, `[]` or `«»` takes the pair away |
| `position` | INTEGER NOT NULL DEFAULT 0 | order of the properties |

### `meta_lists`

The lists of options shared by several list properties (« Responsable » and « Validé par » take their values in « Personnes »).

| Column | Type | Meaning |
|---|---|---|
| `id` | INTEGER PRIMARY KEY | what `config.list` of a property names |
| `name` | TEXT NOT NULL UNIQUE | |
| `config` | TEXT NOT NULL DEFAULT `'{}'` | JSON: `options` (id, label, color), `mode` (closed or open) and `next_id` |

A property with `config.list` takes its options, mode and next id from its list when it is read (`metastore::defs_in`),
and writes them to it (`metastore::save_config`): an option added, renamed, recolored, moved, removed or merged in one is
so in all, and a removed option leaves the values of all of them. Joining a list (`TagStore::use_list`) keeps the values
by their labels (a label the list lacks joins it); leaving it (`leave_list`) keeps a copy of the options; a list that no
property uses any more is deleted. Whether a property takes one value or several stays its own.

### `meta_values`

The value of a property on a file or folder. Only own values are stored.

| Column | Type | Meaning |
|---|---|---|
| `path` | TEXT NOT NULL | the file or folder |
| `def_id` | INTEGER NOT NULL, FK `meta_defs(id)` ON DELETE CASCADE | |
| `value` | TEXT NOT NULL | `text`: as typed; `number`: decimal; `bool`: `1`/`0`; `date`: seconds since 1970 (midnight UTC); `choice`: the **id** of an option (`3`), or a JSON list of ids (`[3,5]`) when `multiple` |
| `source` | TEXT NOT NULL DEFAULT `'user'` | `user` (typed), `auto:<id>` (written by the rule `meta_rules.id`), or `fm` (read from the front matter of a note) |

Primary key `(path, def_id)`; index `meta_values_def(def_id)`.

A `formula` property has no rows in this table: its text is computed when shown from the template and the variables
of the item (`filename`, `stem`, `ext`, `parent`, `path`, `size`, `modified`) and the other properties
(`finder_notes::meta::eval_formula`).

Two rules are computed when asked (`finder_notes::meta::resolve`), never stored: an item **inherits** the value of its
nearest folder that has one (the item's own value wins), and a folder with no value, own or inherited, shows a
**summary** of the values of the items below it (range of numbers or dates, union of the options, `2/3 oui`...). The **scope** (« Portée ») of a property turns each off: `config.no_inherit` (« Transmise aux éléments du dossier » unticked: an item has its own value only, in the panes, the Index pane and the `.vues`) and `config.no_summary` (« Résumée sur le dossier » unticked). A choice keeps the id of its options, never the label:
renaming or merging an option does not touch the values.

### `meta_rules`

The rules of the indexation: under `root`, each level of sub-folders is read with `pattern` and gives the value of a
property (`finder_notes::meta::Pattern`).

| Column | Type | Meaning |
|---|---|---|
| `id` | INTEGER PRIMARY KEY | |
| `root` | TEXT NOT NULL | the folder the pattern starts from (stored path) |
| `pattern` | TEXT NOT NULL | `{project}/{entreprise}/*/{chapter}`: the first level under `root` fills `project`, the second `entreprise`, `*` (or any text) is a level that gives nothing |
| `enabled` | INTEGER NOT NULL DEFAULT 1 | |
| `name` | TEXT NOT NULL DEFAULT `''` | what the list of the rules shows; the pattern when empty (added by `ALTER TABLE` to the bases made before) |

A rule writes its values on the **folders** (the items below inherit them) into `meta_values` with the source
`auto:<id of the rule>`, at the end of an indexation or when asked (`TagStore::apply_meta_rules`), and for the folder
shown and its sub-folders each time a folder is shown (`metastore::apply_rules_to`, called by `index_children`). It first
removes the values it wrote before, and never replaces a value that is already there (typed by the person: source `user`). The
folder name is read as a value of the type of the property (a number, a date, an option: a closed list ignores a name
it does not have, an open one adds it). A level may be a name framed by a text, `P-{num}`: only a folder of that shape,
the name gets what is between. `metastore::preview_rule` says what a rule would write, for the page *Règles d'indexation* of the settings window.

### `settings`

Settings shared by the app and `finder-ctl`, one JSON value per key.

| Column | Type | Meaning |
|---|---|---|
| `key` | TEXT PRIMARY KEY | `index_ignore`: what the indexation leaves out, `{"hidden": true, "names": ["node_modules", "*.app", "/Volumes/Backup"]}` (`indexignore::IgnoreRules`); none: the default rules |
| `value` | TEXT NOT NULL | the JSON |

The app wrote the rules of the indexation in its own state before; at its start, a base without them takes those
(`TagStore::index_ignore`, `set_index_ignore`).

### `gone`

The paths that vanished while they had tags or values of the person (`finder_store::orphans`). The tags (`items`) and the
values (`meta_values`) are attached to a path: when the indexation (at navigation or of a folder) finds that a recorded
entry is no longer on the disk, it looks in `files` for the same file elsewhere: same kind; a folder by its name; a file
by its size and date, and by its name too when it is empty; the same name first; the one candidate must exist and have
no tag nor value of its own. Its tags, values and rows of `files`, `fm_info`, `pdf_info` and `favorites` (the path and
what is below it) then move to the new path. Without one, the path is noted here, its rows are kept, and when an entry
new to a folder matches it, they move to it. A gone path is left out of the tag views. The action « Vérifier la base »
(`orphans::check`) does it for every path of `items` and `meta_values`, drops the rows of `fm_info` and `pdf_info` of the
missing files, and lists what is still gone: the person may forget their tags and values (`orphans::forget`). A move or
a rename made in the app moves the rows at once (`TagStore::path_moved`).

| Column | Type | Meaning |
|---|---|---|
| `path` | TEXT PRIMARY KEY | the path that vanished (stored path) |
| `name`, `is_dir`, `size`, `modified` | TEXT, INTEGER, INTEGER, REAL | what identified it in `files` |
| `gone_at` | REAL NOT NULL | when it was found gone (seconds since 1970) |

### `fm_info`

The notes whose front matter was read (`finder_store::fmimport`): a markdown note is read again only when its `size` or its
`mtime` is not the one kept here.

| Column | Type | Meaning |
|---|---|---|
| `path` | TEXT PRIMARY KEY | the note (stored path) |
| `size`, `mtime` | INTEGER, REAL | of the note when it was read |

Each time a folder is recorded, the `.md` notes in it that are new or changed are read (the first 256 KiB). Each key of the
front matter is a property of the same name (case ignored), made when it does not exist, with the type of its value: a list
is an open `choice` with several answers (the items join the list), a boolean `bool`, a number `number`, a date (also a
quoted `'2027-02-15'`) `date` (with the time for a datetime), else `text`. The values go on the note itself, with the
source `fm`: they are removed and written again at each reading, and **the front matter wins**: a key replaces the value
that is there (typed, or from a rule). A value whose property has no key in the note stays. A value that the type does not
accept (a word for a number, an option a closed list does not have) is left out. The values of a note that is gone are
removed with it. A note shown in the viewer is read when it is opened (whatever `fm_info` says) and again each time its
size or its date moves (typed in the note, written by another program).

The other way, a value of a note changed in the app (`TagStore::set_meta_value`: a cell of a `.vues`, the properties
pane; an option of a choice removed) is written in its front matter (`fmimport::write_property`, by the guarded write):
the key that has the name of the property, whatever its case, or a new key with the name of the property; a choice by its
labels (a list when it has several answers), a date as `2026-03-12` or `2026-03-12T14:30`, a range as the list of its two
dates, an empty value removes the key. The note is then read again, so the value has the source `fm`. A note whose front
matter is not closed is not written, and the app says so (`TagStore::take_sync_errors`). Renaming or deleting a property
does not change the keys of the notes.

> The old table `notes` (a free text per file) is no longer declared or read: the meta properties replace it. A base
> that has it keeps it, untouched.

## Queries to start from

```sql
-- the PDF with the most pages
SELECT f.path, p.pages FROM pdf_info p JOIN files f ON f.path = p.path ORDER BY p.pages DESC LIMIT 20;

-- PDF that could not be read
SELECT path, error FROM pdf_info WHERE error IS NOT NULL;

-- what a folder holds, as known by the index
SELECT name, is_dir, size, datetime(modified, 'unixepoch') FROM files WHERE parent = '/Users/me/Documents' ORDER BY name;

-- the files of one tag (own tags only: inheritance is computed by the apps)
SELECT i.path FROM items i JOIN tags t ON t.id = i.tag_id WHERE t.name = 'Invoice';

-- recently opened
SELECT path, datetime(last_opened, 'unixepoch') FROM files WHERE last_opened IS NOT NULL ORDER BY last_opened DESC LIMIT 20;
```

## Changing the schema

1. Edit the schema in `crates/finder-store/src/tagstore.rs` (`SCHEMA`, and `INDEX_COLUMNS` for a column added to `files`).
2. A column added to an existing table needs an `ALTER TABLE ... ADD COLUMN` at opening (see `add_index_columns`),
   because bases already exist.
3. Update this page.
