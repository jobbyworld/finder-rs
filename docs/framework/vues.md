# Views of the database (.vues files)

A `.vues` file gives a target (the files and folders of the Finder database `tags.db` that a filter keeps) and views of it: a table, a calendar, a kanban (see [docs/vues-format.md](../vues-format.md)). `VuesFile` is the state of one file: `query` turns the target and the filters of the view shown into one SQL query with bound parameters, the app runs it on its own connection and gives the rows to `set_rows` (what does not translate into SQL is evaluated there, then the sort and the limit). `vues_view` draws the file: a tab per view, the toolbar (target, settings, sort, filters, formulas, view) and the view; it writes nothing and returns the cells, tags and configuration changed. `vues_apply` writes the changes of the configuration into the text, line by line; `vues_parse` and `vues_validate` read it.

## `VuesFile`


The state of a `.vues` file: the view shown, the meta properties and the tags of the database, the query of the
view and its rows, the states of the table, the calendar and the kanban. Create it once per file shown, outside the
update function.

The loop of an app: when `needs_query(text)` is True (the file, the view or the database changed), run the SQL of
`query(text)` on the database (read only) and give its rows to `set_rows`; then draw with `vues_view`.

**Args**

- `path` (str): the ``.vues`` file (its folder is the root ``"."``)

Attributes (read and write):
    view (int): the index of the view shown (a click on a tab changes it)

Attributes (read only):
    path (str): the file

    row_count (int): the rows given to the view (after the limit of the view)

    total (int): the rows before the limit of the view

    errors (list[str]): the filters that do not parse and the errors of evaluation, in French

    sql_leaves, residual_leaves (int): the conditions translated into SQL, and the ones evaluated on the rows

**Methods**

- `set_meta` (defs): the meta properties, as the rows of ``SELECT id, name, type, config FROM meta_defs`` (``config`` is the JSON text)
- `set_tags` (tags): the tags, as the rows of ``SELECT id, name, parent_id FROM tags``
- `invalidate` (): the database changed (a value written, an indexation): `needs_query` is True again
- needs_query(text) -> bool: the query must be run again for this text of the file
- query(text, roots=None, sep=None, fold_paths=None) -> (str, list): the SQL of the view shown and its parameters. ``roots``:
- the roots in the stored form of the database (default: the ``target.roots`` of the file, resolved from its folder and the
- home folder, in lower case when ``fold_paths``); ``sep``: the separator of the stored paths (default the one of the system);
- ``fold_paths``: the stored paths are in lower case (default True on Windows). Raises ValueError when the file does not read
- `set_rows` (rows, metas=None, tags=None): the rows of the query, each a sequence of the columns of the SELECT, in order.
- ``metas(path)`` gives the meta properties of a path, resolved (its own value, else the one of the nearest folder above),
- as a dict name to the stored text; ``tags(path)`` gives ``(tags, own_tags)``, the tags with inheritance (folders above and
- parent tags) and the own ones, as paths ``"Parent/Child"``. The residual filter, the sort and the limit of the view are
- applied here

**Example:**

```python
vf = VuesFile(path)
vf.set_meta(db.execute("SELECT id, name, type, config FROM meta_defs").fetchall())
vf.set_tags(db.execute("SELECT id, name, parent_id FROM tags").fetchall())

def update_func(ctx):
    text = open(path, encoding="utf-8").read()
    if vf.needs_query(text):
        sql, params = vf.query(text)
        vf.set_rows(db.execute(sql, params).fetchall(), metas=metas_of, tags=tags_of)
    for event in vues_view(vf, text):
        ...
```


- `VuesFile.errors` (attribute)
- `VuesFile.invalidate()` (method)
- `VuesFile.needs_query(text)` (method)
- `VuesFile.path` (attribute)
- `VuesFile.query(text, roots=None, sep=None, fold_paths=None)` (method)
- `VuesFile.residual_leaves` (attribute)
- `VuesFile.row_count` (attribute)
- `VuesFile.set_meta(defs)` (method)
- `VuesFile.set_rows(rows, metas=None, tags=None)` (method)
- `VuesFile.set_tags(tags)` (method)
- `VuesFile.sql_leaves` (attribute)
- `VuesFile.total` (attribute)
- `VuesFile.view` (attribute)

## `vues_view(vf, text, **kwargs)`

Draws a `.vues` file: one tab per view and a "+" that adds one, the toolbar of the active view (Cible: the roots,
the kind of paths, the sub-folders; Réglages: the summaries of a table, the fields of a calendar, the columns of a
kanban; then the menus of the bases: columns, sort, filters, formulas, view), the count of the rows, the errors, then the view:
a table (cells of the meta properties edited by type), a calendar (month, week, agenda; an event dragged to another day)
or a kanban (a card dragged to another column). The rows are the ones given to ``vf.set_rows``.

**It writes nothing.** What the person did is returned for the app to write in the database or in the file.

**Args**

- `vf` (VuesFile): the state, created once
- `text` (str): the text of the file, as read

**Keyword args**

- `editable` (bool): the cells, the cards, the events and the configuration can be changed (default True; a file of a
- newer version is read only anyway)
- `mode` (str): ``"edit"`` (default): the toolbar, the tab "+", the columns and the sort can be changed, and the
- changes are returned as ``("config", ...)``; ``"read"``: for a view inside a note, the tabs of the views and the
- cells only, no toolbar and no configuration
- `max_height` (float or str): the height of the view in points (default: all the room), or ``"auto"``: as tall as its
- content (a table is as long as its rows, a month as its weeks, the lanes of a kanban as their cards)
- `id` (str): tells two views of one ui apart
- `texts` (dict[str, str]): the texts, to translate (they are in French): ``empty``, ``yes``, ``no``, ``none``, ``count`` ({n}),
- ``no_value``, ``no_date``, ``undated`` ({count}), ``target``, ``settings``, ``read_only``... (an unknown key raises ValueError
- that lists them)
- `toolbar_texts` (dict[str, str]): the texts of the menus shared with the bases (the keys of ``texts`` of `base_view`)
- `calendar_texts` (dict[str, str]): ``today``, ``month``, ``week``, ``agenda``, ``week_title`` ({day}), ``agenda_empty``, ``more`` ({count})
- `kind_labels` (dict[str, str]): the names of the types of views: ``table``, ``calendar``, ``kanban``

**Returns**

- list[tuple]: ``("view", index)`` (another view is shown: `needs_query` is True), ``("config", edit)`` (a change of the file:
- give ``[edit]`` to `vues_apply` with the text and write the result; the view shows it already), ``("cell", path, def_id,
- name, value, new_def)`` (a meta property of the path set to ``value``, its stored form, or None to remove the own value;
- ``new_def`` is None or ``(id, name, type, config)``, the definition with an option added, to save first), ``("tags", path,
- remove, add)`` (the own tags ids to remove from the path and the one to add, or None), ``("rejected", path, field, text,
- reason)``, ``("open", path)``, ``("select", [path, ...])``, ``("error", message)`` (the file does not read)

**Example:**

```python
# a fixed height, 600 points
for event in vues_view(vf, text, max_height=600):
    if event[0] == "cell":
        _, path, def_id, name, value, new_def = event
        store.set_meta_value(path, def_id, value)
        vf.invalidate()
    elif event[0] == "config":
        write(path, vues_apply(text, [event[1]]))

# an automatic height: the view takes what its content needs
events = vues_view(vf, text, max_height="auto")
```


## `vues_parse(text)`

Reads the text of a ``.vues`` file (see ``docs/vues-format.md``). Keys that are not known are ignored.

**Args**

- `text` (str): the YAML of the file

**Returns**

- `dict`: ``version``, ``read_only`` (a newer version), ``warnings`` (list of str, in French), ``target`` (``roots``, ``kind``,
- ``recursive``, ``filters``, ``limit``), ``formulas`` (dict name to expression), ``properties`` (dict id to ``{"displayName",
- "format"}``) and ``views``: dicts with ``type``, ``name``, ``filters``, ``sort`` (list of ``(property, direction)``),
- ``group_by``, ``limit`` and the keys of the type: a table ``order``, ``column_size``, ``pinned``, ``summaries``; a calendar
- ``date``, ``end``, ``mode``, ``week_start``, ``title``, ``color``, ``fields``; a kanban ``column``, ``columns``, ``show_empty``,
- ``card`` (``title``, ``fields``, ``cover``), ``wip_limit``. A file without views has one table. Raises ValueError when the text
- is not a YAML mapping

**Example:**

```python
v = vues_parse(open("Projets.vues", encoding="utf-8").read())
[view["name"] for view in v["views"]]
```


## `vues_apply(text, edits)`

Applies changes of the configuration of a ``.vues`` to its text and returns the new text. **Only the lines of what
changes are written again** (a map of a view, ``columnSize``, ``summaries`` or ``wipLimit``, is written again whole);
the comments, the unknown keys and the line endings stay. The result is read again; a text that would not read back, or a
file of a newer version, is refused. `vues_view` returns the changes asked by its toolbar as ``("config", edit)`` events.

**Args**

- `text` (str): the text of the ``.vues``
- `edits` (list[tuple]): applied in order. The target: ``("set_roots", [root, ...])``, ``("set_target_kind", "files" | "folders" | "all")``, ``("set_recursive", bool)``, ``("set_target_filters", filter)``, ``("set_target_limit", None or int)``. Every view (``view`` is its index): ``("set_sort", view, [(property, "ASC" or "DESC"), ...])``, ``("set_group", view, None or (property, direction))``, ``("set_view_filters", view, filter)``, ``("set_limit", view, None or int)``, ``("rename_view", view, name)``, ``("add_view", kind, name)``, ``("duplicate_view", view, name)``, ``("delete_view", view)``, ``("set_view_type", view, kind)``, ``("set_display_name", id, None or str)``, ``("set_formula", name, None or expression)``, ``("rename_formula", old, new)``. A table: ``("set_order", view, [id, ...])``, ``("set_column_size", view, id, None or width)``, ``("set_pinned", view, n)``, ``("set_summary", view, id, None or name)``. A calendar: ``("set_calendar_field", view, "date" | "end" | "title" | "color", None or id)``, ``("set_calendar_mode", view, "month" | "week" | "agenda")``, ``("set_week_start", view, "monday" | "sunday")``, ``("set_calendar_fields", view, [id, ...])``. A kanban: ``("set_column_source", view, None or id or 'tags.children("Parent")')``, ``("set_columns", view, None or [label, ...])``, ``("set_show_empty", view, bool)``, ``("set_card_title", view, None or id)``, ``("set_card_fields", view, [id, ...])``, ``("set_card_cover", view, None or "thumbnail")``, ``("set_wip_limit", view, label, None or int)``. A filter is None, an expression ``str`` or ``{"and": [filter, ...]}`` (``"or"``, ``"not"``)

**Returns**

- `str`: the new text. Raises ValueError with the reason

**Example:**

```python
text = vues_apply(text, [("set_calendar_mode", 1, "week"), ("set_recursive", False)])
```


## `vues_validate(text)`

Reads the text of a ``.vues`` and lists what is wrong: the YAML that does not parse (with the line and the column of the
parser), the formulas and the filters that are not expressions. The warnings (no ``version``, a calendar without ``date``...)
are in `vues_parse`.

**Args**

- `text` (str): the text of the ``.vues``

**Returns**

- list[tuple]: ``(line, column, message)``, both from 1; empty when the file reads

**Example:**

```python
for line, col, message in vues_validate(text):
    print(f"{line}:{col} {message}")
```
