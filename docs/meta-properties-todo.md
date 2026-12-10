# Meta properties: what is left

Done in `finder-rs` (PR #42): definitions and typed values, closed / open / multiple lists, inheritance and folder
summaries, columns in the list and tree views, formula properties, rules of the indexation. See
[finder-database.md](finder-database.md) for the tables.

## Done (2026-12-10)

- **Several items selected**: the pane edits them all: a value they share is shown as for one item, values that differ
  show « mixte » (a list ticks the options they all have, a click adds or removes that option on each item).
- **Edit in the cells**: the cells of the property columns have the editor of their type (`metaui::edit_cell`).
- **Rules**: applied to the folder shown and its sub-folders at each visit (`metastore::apply_rules_to`); a level made of
  a text and a name (`P-{num}`); a name used on several levels gives each folder its own (tested); a preview of what a
  rule writes in its window (`metastore::preview_rule`).
- **Formulas**: `{a if b else c}` (with `==`, `!=`, `<`, `<=`, `>`, `>=`), a date with a format (`{modified:%Y}`), the
  properties of the folders above (`{parent.Client}`, `{parent.parent.X}`).
- **Types**: `url`, e-mail and phone by the "Lien" flag; `link` to another file is the "Fichier" kind of that flag (a
  path or a `[[note]]`, opened in the viewer).
- **Moving or renaming**: a move or a rename in the app moves the tags and values; outside the app the indexation
  finds the file again, or notes the path in `gone` (see `finder_store::orphans` and `finder-database.md`); the action
  « Vérifier la base » lists what is lost and offers to forget it.
- **Right-click on a header**: hide this column, and a check box per column.

- **Types** (2026-12-10, second pass): a number is shown as a *note* in stars (`config.number_format = rating`,
  `config.stars`, 5 by default) or a *duration* (`duration`: stored in seconds, typed `1h30`, `90 min`, `1:30`, a number
  alone is minutes, written `1h30` in a front matter); a text can be a *color* (`config.color`, `#rrggbb` with a picker).
  A date with `range` sums up a folder as the envelope of its dates, sorts by its start, and the criteria of the Index
  pane match the days a range overlaps.
- **Lists shared** by several properties: the table `meta_lists` (see `finder-database.md`).

## Still open

- The criteria of a `.vues` compare the start of a range (`CAST(value AS REAL)`), not the overlap.
- A duration typed in a criterion of the Index pane is a number of seconds.
- The file id of the system (inode, file index on Windows) would tell two copies of a moved file apart; today the name,
  the size and the date do.
