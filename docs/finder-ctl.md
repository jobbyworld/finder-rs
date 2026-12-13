# `finder-ctl`: the tags and the properties from a terminal, and for Claude (MCP)

`finder-ctl` (crate `crates/finder-ctl`) reads and changes the tags and the meta properties of the Finder in
`tags.db`, from a terminal or as an **MCP server** over stdio (`finder-ctl mcp`), so that Claude (Claude Code,
Claude Desktop) can do it. It changes nothing on the disk except the base and, for a markdown note, the
front matter that holds its properties.

- **The same rules as the app.** Every change goes through `finder_store::ops`, which calls the methods of `TagStore`:
  a value put on a note is written to its front matter, an option of a list is stored by its id, a shared list stays
  shared, the paths are stored as `tagstore::key` stores them.
- **The app follows.** The app reads `PRAGMA data_version` once a second; when another program wrote the base, its
  panes (tags, properties, Index, the `.vues`) are read again. Nothing to reload by hand.
- **Checked before written.** A command or a batch runs once without writing; only when every operation is valid does
  it run again, in one transaction (`BEGIN IMMEDIATE`). An error leaves the base as it was. `--dry-run` (`dry_run`)
  returns the changes without writing them.
- **The base:** `--db FILE`, else `FINDER_TAGS`, else the one of the app (`tagstore::default_path`).

## Build and install

```bash
cargo build --release -p finder-ctl              # target/release/finder-ctl
cargo xtask bundle-macos                         # Finder.app/Contents/MacOS/finder-ctl beside the app
```

Register the MCP server in Claude Code (one line; `--scope user` for every project):

```bash
claude mcp add finder -- /Applications/Finder.app/Contents/MacOS/finder-ctl mcp
```

To try it on a test base with examples of requests: [finder-mcp-test.md](finder-mcp-test.md) (in French).

In Claude Desktop (`claude_desktop_config.json`):

```json
{ "mcpServers": { "finder": { "command": "/Applications/Finder.app/Contents/MacOS/finder-ctl", "args": ["mcp"] } } }
```

## Names and values

- **A tag** is its path in the tree, `Travail/Facture`, case and accents ignored; a single name is enough when only one
  tag has it. An item also has the tags of its folders (`folder`) and the parents of its tags (`parent`).
- **A property** is its name. A value is written as it is typed in the app: a choice by the label of its option (a
  list of labels, or `a, b`, for a property that takes several), a number (`1200,5` or `1200.5`), `oui` / `non` /
  `true` / `false`, a date (`15/03/2026`, `2026-03-15`, `demain`, `12/03/2026 au 20/03/2026` for a range), a
  duration (`1h30`) or stars (`★★★`) as the configuration of the number says. An empty value or `null` removes it.
  A formula is computed, never written.
- **A closed list** refuses a label it does not have, unless `--create-options` (`create_options`); an open list takes it.
- **A path** is absolute, `~/…`, or relative to the current folder; `.` and `..` are resolved on the text, links are not
  followed (the app keeps the paths as it shows them). It must exist, unless `--allow-missing`.

## Commands

```
finder-ctl tags list
finder-ctl tags of CHEMIN... [--own]
finder-ctl tags find TAG [--exact]
finder-ctl tags add -t TAG [-t TAG] CHEMIN... [--create]
finder-ctl tags rm -t TAG CHEMIN...
finder-ctl tags create|rename|move|color|delete ...
finder-ctl meta list
finder-ctl meta help PROP
finder-ctl meta of CHEMIN... [--own]
finder-ctl meta set CHEMIN... -v 'Statut=Validé' -v 'Montant=120' [--add | --remove] [--create-options]
finder-ctl meta unset CHEMIN... -p Statut
finder-ctl meta create NOM --type choice --options 'À faire, Fini' [--multiple] [--open]
finder-ctl meta option add|rename|merge|remove PROP ...
finder-ctl find [NOM] [--under DOSSIER] [--kind pdf] [--tag TAG] [-w 'Statut=Validé'] [-w 'Montant>=100']
finder-ctl apply lot.json [--dry-run]
finder-ctl index status [DOSSIER]
finder-ctl index run DOSSIER [--dry-run]
finder-ctl index check CHEMIN...
finder-ctl index ignore [list] | add NOM... | rm NOM... | hidden on|off | reset
finder-ctl rules list | preview RACINE MOTIF | add RACINE MOTIF [--name NOM] [--no-apply]
finder-ctl rules enable|disable|rm RÈGLE | edit RÈGLE [--name] [--pattern] [--root] | apply
finder-ctl guide [THÈME]
finder-ctl mcp
```

`--json` gives every answer as JSON; `finder-ctl help` lists the options. `find` searches the index of the app (the
table `files`: the folders shown or indexed), not the disk; its conditions are `Prop=valeur`, `Prop>=…`, `Prop<=…`,
`Prop~texte` (contains), `Prop` (has a value) and `!Prop` (has none), on the own or inherited value.

`index run` indexes a folder as the action *Indexer le dossier* of the app (`tagstore::index_tree`: the front matter of
the notes and, with the default feature `pdf`, the PDF metadata are read; links are not followed), then applies the
property rules. The folders it leaves out are the rules of the window *Dossiers ignorés par l'indexation*, kept in the
base (table `settings`, key `index_ignore`) since this version so that the app and `finder-ctl` share them; `index
ignore` changes them, `index check` says which rule leaves a path out. `rules` lists, previews, adds, turns on and off
and removes the property rules (`meta_rules`: `{Client}/{Projet}` under a root reads folder names into properties); a
change applies the rules again unless `--no-apply`. The operations are `finder_store::indexops`.

## A batch

```json
{
  "dry_run": false,
  "ops": [
    {"op": "create_property", "name": "Statut", "type": "choice", "options": ["À faire", "Fini"]},
    {"op": "tag", "paths": ["~/Documents/Projet A"], "tags": ["Clients/Dupont"], "create": true},
    {"op": "set", "paths": ["~/Documents/Projet A"], "values": {"Statut": "Fini", "Montant": 1200.5}},
    {"op": "set", "paths": ["~/Notes/réunion.md"], "values": {"Thèmes": ["budget"]}, "mode": "add"},
    {"op": "unset", "paths": ["~/Notes/réunion.md"], "properties": ["Échéance"]}
  ]
}
```

The operations: `tag {paths, tags, create}`, `untag {paths, tags}`, `set {paths, values, mode: replace|add|remove,
create_options}`, `unset {paths, properties}`, `create_tag {tag, color}`, `rename_tag {tag, name}`,
`move_tag {tag, parent}`, `recolor_tag {tag, color}`, `delete_tag {tag}`, `create_property {name, type, description,
options, multiple, open, unit, time, range, formula}`, `add_option {property, option}`,
`rename_option {property, option, to}`, `merge_option {property, from, into}`, `remove_option {property, option}`.
The answer lists the changes (`tag_created`, `tagged`, `value_set` with the value before…), how many operations
changed nothing, and the notes whose front matter could not take a value.

## The MCP server

JSON-RPC 2.0, one message per line on stdin and stdout (`initialize`, `ping`, `tools/list`, `tools/call`); the base is
opened at the first call. The tools:

| Tool | Does |
|---|---|
| `guide` | the guide for the model, by topic: `start` (the order of work), `tags`, `properties`, `values`, `find`, `batch`, `recipes`, `index`; the pages are `assets/finder-ctl/guide.md` (compiled in) |
| `property_help` | what one property takes: the formats, examples valid for it (a test reads each one), notes (inheritance, shared list), the values most used in the base |
| `tags_list`, `tags_of`, `tags_find` | the tree of the tags, the tags of items, the items of a tag |
| `properties_list`, `properties_of` | the properties (type, options), the values of items as the app shows them |
| `find_files` | the search of the index (name, folder, kind, tag, conditions) |
| `tags_add`, `tags_remove` | put or take tags off items (`create`, `dry_run`) |
| `properties_set`, `properties_unset` | put or remove values (`mode`, `create_options`, `dry_run`) |
| `apply` | a batch, as above |
| `index_status` | the totals of the index and the folders it started from, or one folder: known, last read, entries below, sub-folders never read, the rule that leaves it out |
| `index_folder` | index a folder and everything below it, then apply the property rules (`dry_run`: counts and what the rules leave out) |
| `index_check` | for paths: left out or not, by which rule and at which folder, in the index or not |
| `index_ignore_list`, `index_ignore_set` | the folders the indexation leaves out (`hidden`, names, paths), shared with the app; `add`, `remove`, `hidden`, `reset`, `dry_run` |
| `property_rules_list`, `property_rules_preview` | the property rules, and what a pattern would give the folders of the index |
| `property_rules_add`, `property_rules_update`, `property_rules_remove`, `property_rules_apply` | add, turn on/off, rename or change, remove (with the values it wrote), apply them all |

The instructions of the server ask the model to read `guide start` first and `property_help` before writing a
property for the first time. A refused operation is a result with `isError: true` and the reason (an unknown option, with the options there are),
so that the model can correct it.

Run on macOS only so far; the code has no part that depends on the system (paths in lower case on Windows, as the
store keeps them).
