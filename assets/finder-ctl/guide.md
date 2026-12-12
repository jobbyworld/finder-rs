# The guide of the Finder MCP server

Read by the tool `guide` (and `finder-ctl guide`): each `## topic` is one page; the first word of the title is its name.

## start: how to work with this server

The Finder (finder-rs) keeps the **tags** and the **meta properties** of files and folders in its SQLite base
(`tags.db`). These tools read and change them; the app running shows a change within a second. Nothing on the disk
changes, except the front matter of a markdown note, which holds its properties.

A good order of work:

1. `properties_list` (and `tags_list`): learn the names, types and options that exist. Never guess an option label.
2. For a property you have not written yet, `property_help {name}`: the formats it takes, with examples, and values
   already in the base.
3. Find the items: `find_files` (the app's index: name, folder, kind, tag, conditions on properties), `tags_find`,
   or the paths the person gave.
4. Read what they hold: `tags_of`, `properties_of` (what the app shows: own, inherited from a folder, summaries).
5. Change: `tags_add`, `tags_remove`, `properties_set`, `properties_unset`, or `apply` for several operations at once.
   **For many items or a change the person did not spell out, first call with `dry_run: true`**, show what would
   change, then call again without it.

Every write is checked whole before anything is written: an error (an unknown option, a path that does not exist, a
value of the wrong type) leaves the base as it was and says why. The answer of a write lists the changes and how many
operations changed nothing (`unchanged`: the tag was already there, the value the same).

`find_files` only sees what the index holds: when a folder is missing from it, `index_status {path}` says so and
`index_folder {path}` records it (topic `index`).

Topics: `start`, `tags`, `properties`, `values`, `find`, `batch`, `recipes`, `index`.

## tags: the tree of tags

- A tag has a name, a color and maybe a parent: the tags form a tree. A tag is named by its **path** from the top,
  `Clients/Dupont` (levels separated by `/`, case and accents ignored). A single name (`Dupont`) is enough when only
  one tag has it; when several do, the error lists their paths.
- An item has its **own** tags (put on it), the tags of the **folders** above it (`how: folder`) and the **parents**
  of its tags (`how: parent`: an item tagged `Clients/Dupont` has `Clients` too). Only own tags are stored.
- So: to tag everything in a folder, tag the folder once, not each file. `tags_remove` only takes off an own tag; a
  tag an item has by its folder is taken off the folder.
- `tags_find {tag}` lists the items the tag is put on (and those of the tags under it, unless `exact`), not the files
  inside a tagged folder. To list those too, `find_files {tag}`.
- `tags_add {create: true}` makes the tags that do not exist, with the levels above them; without it an unknown tag is
  an error (so a typo does not make a new tag).
- `apply` also renames (`rename_tag`), moves under another tag (`move_tag`, `parent` empty: top level), recolors
  (`recolor_tag`, `#rrggbb`) and deletes (`delete_tag`: the tag leaves its items, the tags under it go up a level).

## properties: the meta properties

- A property has a name and a type: `text`, `longtext`, `number`, `bool`, `date`, `choice` (a list of options),
  `formula` (computed from a template, never written).
- A **choice** is closed (only its options) or open (a new label joins the list), and takes one option or several
  (`multiple`). Its options are written by their **label**; the base keeps an id, so renaming an option keeps the values.
- A value put on a **folder** is inherited by everything in it (`how: inherited`, `from`: the folder), unless the
  property says otherwise (`inherit: false`). A value put on the item itself wins. A folder with no value shows the
  summary of the values below it (`how: summary`). So: to give a value to all the files of a folder, set it on the
  folder.
- A value put on a markdown note is also written in its front matter (YAML between `---`).
- `apply` also creates a property (`create_property {name, type, options, multiple, open, unit, time, range, formula}`)
  and changes the options of a list (`add_option`, `rename_option`, `merge_option`: the items holding `from` get
  `into`; `remove_option`: the option leaves the list and the values).
- `property_help {name}` says exactly what one property takes.

## values: writing a value

A value is given as a person types it in the app (a JSON string), or as a JSON number, boolean, array of labels.
`null` or an empty string removes the value.

| Type | Examples |
|---|---|
| text, longtext | `"Dupont SA"`, `"ligne 1\nligne 2"` |
| number | `12`, `"1200,5"`, `"1200.5"` (the unit is shown, not typed) |
| number as a duration | `"1h30"`, `"90 min"`, `"1:30"`, `"2 j"`; a number alone is minutes |
| number as a rating | `4`, `"★★★★"` (0 to the highest note, 5 by default) |
| bool | `true`, `false`, `"oui"`, `"non"` |
| date | `"15/03/2026"`, `"2026-03-15"`, `"demain"`, `"lundi prochain"` |
| date with a time | `"15/03/2026 à 14:00"`, `"2026-03-15T14:00"` |
| date range | `"12/03/2026 au 20/03/2026"` |
| choice | `"Terminé"` (the label of an option, case ignored) |
| choice, several | `["budget", "urgent"]` or `"budget, urgent"` |

- `mode` of `properties_set`: `replace` (default), `add` / `remove` (a choice with several: the labels given join or
  leave those there).
- A closed list refuses a label it does not have; `create_options: true` adds it. An open list adds it anyway. The
  error lists the options there are: pick one of them rather than adding a near duplicate.
- Several properties at once: `values: {"Statut": "Terminé", "Avancement": 80}`.

## find: searching the index

`find_files` searches the **index of the app** (the table `files`: the folders the app has shown or indexed), not the
whole disk. A folder never opened in the app may be missing: say so to the person, who can index it (action
« Indexer le dossier »).

- `name`: a part of the name, case and accents ignored. `under`: a folder, with its sub-folders. `kind`: `all`,
  `files`, `folders`, `pdf`, `image`. `tag`: the items that have it (own, by a folder, or a tag under it). `limit`:
  200 by default (`more: true` when there are others).
- `where`: conditions on properties, all of them must hold, on the own or inherited value:

| Condition | Means |
|---|---|
| `Statut=Terminé` | a choice is this option (a list of several: holds it) |
| `Avancement>=50`, `Avancement<=80` | a number from / up to |
| `Échéance<=31/12/2026`, `Échéance>=2026-01-01`, `Échéance=15/03/2026` | a date up to / from / on that day |
| `Payé=oui` | a bool |
| `repo~finder` | a text contains (case and accents ignored) |
| `Statut` | has a value |
| `!Statut` | has none |

## batch: several operations as one (`apply`)

`apply {ops: [...], dry_run, allow_missing}` runs the operations in order, all checked first, then written in one
transaction, or not at all. An operation is an object with `op`:

```json
{"ops": [
  {"op": "create_property", "name": "Client", "type": "choice", "open": true},
  {"op": "tag", "paths": ["~/Projets/A"], "tags": ["Clients/Dupont"], "create": true},
  {"op": "set", "paths": ["~/Projets/A"], "values": {"Client": "Dupont", "Statut": "En cours"}},
  {"op": "set", "paths": ["~/Notes/a.md"], "values": {"qui": ["LN"]}, "mode": "add"},
  {"op": "unset", "paths": ["~/Notes/a.md"], "properties": ["Échéance"]},
  {"op": "untag", "paths": ["~/Projets/B"], "tags": ["Clients/Dupont"]}
]}
```

All the operations: `tag {paths, tags, create}`, `untag {paths, tags}`, `set {paths, values, mode, create_options}`,
`unset {paths, properties}`, `create_tag {tag, color}`, `rename_tag {tag, name}`, `move_tag {tag, parent}`,
`recolor_tag {tag, color}`, `delete_tag {tag}`, `create_property {name, type, description, options, multiple, open,
unit, time, range, formula}`, `add_option {property, option}`, `rename_option {property, option, to}`,
`merge_option {property, from, into}`, `remove_option {property, option}`.
An error names the operation (`opération 3: ...`). A later operation sees what the earlier ones made (a tag created in
operation 1 can be put in operation 2), in a dry run too.

## recipes: common requests

- **« Mets le statut Terminé sur les dossiers tagués esp32 »**: `tags_find {tag: "esp32"}` → the paths;
  `property_help {name: "Statut"}` → the exact label; `properties_set {paths, values: {"Statut": "Terminé"},
  dry_run: true}`, show it, then again without `dry_run`.
- **« Tague tous les PDF de ce dossier Facture »**: `find_files {under, kind: "pdf"}` → the paths; `tags_add {paths,
  tags: ["Facture"]}`. If the whole folder is meant, tag the folder instead: its files inherit the tag.
- **« Quels projets n'ont pas de statut ? »**: `find_files {kind: "folders", under, where: ["!Statut"]}`.
- **« Range ces notes par thème »**: read them (`properties_of`), propose the values, then one `apply` with a `set`
  per group of notes; `dry_run` first.
- **« Fusionne les options En cours et Encours »**: `apply {ops: [{"op": "merge_option", "property": "Statut",
  "from": "Encours", "into": "En cours"}]}`.
- **A property that does not exist yet**: ask the person its type and, for a list, its options, then
  `create_property`; do not create one silently to hold a value.

## index: the index of the files and its rules

The app keeps an **index** of the files and folders it knows (table `files`): a folder enters it when it is shown in
the app, or with everything below it when it is **indexed**. `find_files`, the summaries of folders and the property
rules only see what the index holds.

- `index_status`: without `path`, the totals and the folders the index started from; with `path`, whether the index
  has it, when the folder was last read, how many entries are below it, how many sub-folders were never read
  (`folders_not_read` > 0: index it to read them), and the rule that leaves it out if any.
- `index_folder {path}`: walks the folder and records everything below it, as the app's action « Indexer le
  dossier »; reads the front matter of the notes and the PDF metadata; links are not followed. Then the property
  rules are applied. It can take a while on a big folder: on a folder you do not know, run it first with
  `dry_run: true` (counts, and the first 50 entries the rules leave out).

### Folders left out (`index_ignore_list`, `index_ignore_set`, `index_check`)

Rules shared with the app (window « Dossiers ignorés par l'indexation ») and kept in the base:

| Rule | Leaves out |
|---|---|
| `hidden: true` | every entry whose name starts with a dot (`.git`, `.env`) |
| `node_modules` | the folders of that name, case ignored (files are never left out by a name) |
| `*.app`, `cache*`, `*tmp*` | `*` at the start and/or the end only: any text |
| `/Volumes/Backup` | a path (with a separator): that folder and everything under it |

`index_ignore_set {add, remove, hidden, reset}` changes them (reset first goes back to the defaults). A folder already
in the index stays there: index its parent again to drop it. A walk that **starts** inside a left-out folder still
reads it. `index_check {paths}` says, for each path, whether it is left out, by which rule and at which folder.

### Property rules (`property_rules_*`)

A rule reads the names of folders into properties. Under a **root**, a **pattern** describes the levels below it:

| Pattern | Gives |
|---|---|
| `{Client}/{Projet}` | the first folder below the root → property Client, the one below it → Projet |
| `*/{Projet}` or `_/{Projet}` | a level that accepts any folder and gives nothing |
| `Clients/{Client}` | plain text: only a folder of that name (case ignored); elsewhere the rule does not apply |
| `{Projet} [Statut=En cours]` | the folder of that level also gets Statut = En cours (`;` between several) |
| `{Projet!Archives\|Old}` | refuses the folders called so, and what is below them |

The values are put on the folders; what they hold inherits them like any folder value. A value a person typed is never
replaced; values of a choice property must be labels of its options (an open list takes new ones). The properties
the pattern names must exist (create them first with `apply` / `create_property`): an unknown one gets nothing.

Order: `index_folder` the root if `index_status` shows it is not read, `property_rules_preview {root, pattern}`, show
the sample, then `property_rules_add {root, pattern, name}` (it applies all the rules). `property_rules_update {rule,
enabled: false}` turns one off (its values go away), `property_rules_remove {rule}` deletes it and its values,
`property_rules_apply` applies them all again after an indexation done in the app.
