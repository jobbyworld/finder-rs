# Meta properties: what is left

Done in `finder-rs` (PR #42): definitions and typed values, closed / open / multiple lists, inheritance and folder
summaries, columns in the list and tree views, formula properties, rules of the indexation. See
[finder-database.md](finder-database.md) for the tables.

## To do

- **Several items selected**: the pane asks for a single item. Show the common value or "mixte" and set a value on all
  of them (like the tags pane does).
- **Edit in the cells**: the cells of the property columns are read-only, the values are edited in the pane.
- **Rules**
  - run when a folder is only visited (`index_children`), not just after an indexation or with "Appliquer";
  - a level made of a literal and a name (`P-{num}`), and a name used on several levels;
  - a preview of what a rule would write before it is applied.
- **Formulas**: conditions (`{a if b else c}`), a date with a format (`{modified:%Y}`), the properties of the parent
  folder (`{parent.Client}`).
- **Types not done**: `multichoice` is `choice` with `multiple`; `url` (and e-mail, phone) is done by the "Lien" flag of
  `text` and `choice` (`finder_notes::meta::LinkKind`). Still to do `color`, `daterange` (sort by start, filter by
  overlap, summary as the envelope), `rating`, `duration`, and `link` to another file (a `LinkKind` or a type whose
  value is a path or a `[[note]]`, resolved by the table `files`, opened in the viewer).
- **Lists shared** by several properties (a table `meta_lists`): the ids of the options already make it possible
  without a migration of the values.
- **Moving or renaming** a file outside the app loses its values (they are attached to the path, like the tags). Check
  that a move made in the app updates `meta_values` as it does `items`.
  Today `record_folder` (`tagstore.rs`) drops the rows of `files` that vanished, and the values that came from the
  front matter, but the tags (`items`) and the values set by hand (`meta_values`) stay on a path that no longer exists.
  Idea: one tool of the indexation marks those rows `deleted` (a column with the date they were found gone) instead of
  leaving them orphans or dropping them at once, called from the three places that see a folder:
  - the indexation at navigation (`index_children`, the entries of the shown folder);
  - the indexation of a folder (the walk below it);
  - a dedicated check (an action "Vérifier la base": every path of `items`, `meta_values`, `files`, `fm_info`).
  A row marked `deleted` is hidden from the queries; when a new file appears with the same name, size and date (or the
  same file id: inode on macOS and Linux, file index on Windows), its tags and values are moved to the new path,
  otherwise they are purged after a delay (or by the dedicated check, with a list to confirm).
- **Right-click on a header** to show or hide the property columns (today: the checkboxes of the pane).
