# Notes and properties

The properties of a markdown note, the YAML block at its top, as Obsidian shows and keeps them. `frontmatter_read` lists them, `frontmatter_write` changes them by editing only the lines of the keys that change (comments, order, line endings and body stay as they are), `note_properties` draws the folding Properties block above the text and returns the changes to give to `frontmatter_write`. The types of the properties come from `.obsidian/types.json` of the vault. The sub documents of Obsidian are read only: `VaultIndex` finds a file by its name as Obsidian does, `embeds_parse` and `wikilinks_parse` find the `![[...]]` and `[[...]]`, `note_extract` cuts a section or a block, `note_body` draws the body of a note with its embeds in boxes (a note, a section, a block, an image, a PDF as a link, a base as a table of its views) and returns what was clicked, and `body_with_front` puts an edited body back under the properties of the note. The Bases of Obsidian (`.base` files): `BaseView` and `base_view` draw one (tabs of its views, a table with the groups, cards or a list; the filters, the formulas and the sort of the file; an edited cell is returned, never written), `base_parse` reads the file and `base_eval` evaluates one formula, for scripts. The toolbar of `base_view` edits the base itself (columns, sort, group, filters, formulas, views): it returns the edits and `base_apply` writes them into the text of the file, line by line; `base_validate` lists the errors of a text with their line, for a Source mode.

## `frontmatter_split(text)`

Cuts the text of a note into its properties and its body.

The properties are the lines between a first line ``---`` and the next line ``---`` (or ``...``). A ``---`` in
the body is not looked at. Without a closing line there are no properties.

**Args**

- `text` (str): the text of the note

**Returns**

- tuple[str | None, str]: ``(properties, body)``: the YAML between the two lines (None when the note has none)
- and what follows the closing line. ``front + body`` is not the text: the two ``---`` lines are left out

**Example:**

```python
front, body = frontmatter_split(open("note.md", encoding="utf-8").read())
```


## `frontmatter_read(text, **kwargs)`

Reads the properties of a note.

**Args**

- `text` (str): the text of the note

**Keyword args**

- `types` (dict[str, str]): the type of each property, as in ``.obsidian/types.json`` (``"text"``, ``"multitext"``, ``"number"``, ``"checkbox"``, ``"date"``, ``"datetime"``, ``"tags"``, ``"aliases"``); see `frontmatter_types`. A property that has none gets the type of its value

**Returns**

- `dict`: ``present`` (bool: the note has properties), ``error`` (str | None: what is wrong with the YAML; the keys
- that could be read are listed anyway) and ``properties``, a list in the order of the file. Each one is a dict
- with ``key``, ``value`` (None for an empty value, a str, an int or float, a bool, a list of str; a date is
- a str ``"2024-01-31"``), ``kind`` (``"empty"``, ``"text"``, ``"number"``, ``"bool"``, ``"date"``, ``"datetime"``,
- ``"list"`` or ``"other"``: a map, shown but not written), ``type`` (the type of the property), ``line`` and ``end``
- (its lines, counted from the first line after the opening ``---``) and ``duplicate`` (True when the key is
- already above)

**Example:**

```python
info = frontmatter_read(text)
lists = [p["key"] for p in info["properties"] if p["kind"] == "list"]
```


## `frontmatter_write(text, changes)`

Applies changes to the text of a note and returns the new text. **Only the lines of the keys that change are
written again**: the comments, the blank lines, the order of the other properties, the line endings (LF or CRLF)
and the body stay as they were. A key that is not there is added at the end of the properties; a note without
properties gets them at its top.

**Args**

- `text` (str): the text of the note
- `changes` (list[tuple]): applied in order, each one of - ``("set", key, value)`` or ``("set", key, value, kind)``: the value is None (empty), a str, an int or a float, a bool or a list of str. A str that has the shape of a date (``"2024-01-31"``) or of a datetime (``"2024-01-31T10:30"``) is written as one; ``kind`` ("text", "date", "datetime") says it otherwise - ``("remove", key)`` - ``("rename", old, new)``: raises ValueError when ``new`` is already there - ``("type", key, type)`` is ignored: the type is kept by the vault (`frontmatter_types_set`). This lets the list returned by `note_properties` be given as it is

**Returns**

- `str`: the new text

**Example:**

```python
text = frontmatter_write(text, [("set", "status", "done"), ("set", "tags", ["a", "b"]), ("remove", "draft")])
```


## `frontmatter_types(vault)`

The types of the properties of a vault, read from ``<vault>/.obsidian/types.json``.

**Args**

- `vault` (str): the folder of the vault

**Returns**

- dict[str, str]: the type of each property that has one (empty when the file is missing)

**Example:**

```python
types = frontmatter_types("/Users/me/Documents/Vault")
```


## `frontmatter_types_set(json, key, type)`

The text of a ``types.json`` with the type of one property set (or removed). The caller reads and writes the file
(``<vault>/.obsidian/types.json``): this returns the new text, the other entries of the file are kept.

**Args**

- `json` (str): the text of the file ("" when it does not exist yet)
- `key` (str): the property
- `type` (str | None): ``"text"``, ``"multitext"``, ``"number"``, ``"checkbox"``, ``"date"``, ``"datetime"``, ``"tags"`` or ``"aliases"``; None removes the entry

**Returns**

- `str`: the new text of the file

**Example:**

```python
path = os.path.join(vault, ".obsidian", "types.json")
old = open(path, encoding="utf-8").read() if os.path.exists(path) else ""
open(path, "w", encoding="utf-8").write(frontmatter_types_set(old, "done", "checkbox"))
```


## `frontmatter_vault(path)`

The vault of a note: the nearest folder above it that has a ``.obsidian`` folder.

**Args**

- `path` (str): the path of the note

**Returns**

- str | None: the folder of the vault, None when the note is in none

**Example:**

```python
vault = frontmatter_vault(path)
types = frontmatter_types(vault) if vault else {}
```


## `NoteProperties`


The state of a properties block: whether it is open, the field being typed in. Create it once, outside the update
function, and draw it with note_properties().

**Args**

- `open` (bool): the block is open (True, default)

Attributes (read and write):
    open (bool): the block is open

**Usage:**

```python
props = NoteProperties()

def update_func(ctx):
    changes = note_properties(props, text)
```


- `NoteProperties.open` (attribute)

## `note_properties(state, text, **kwargs)`

Draws the "Properties" block of a note, as Obsidian shows it above the text, and returns what the person changed.

A folding block with a row for each property of the note: the name, then an editor chosen by the type of the
property (a text field, a number field, a check box, a date field that understands "demain" and "12/03/2026", chips
for the lists, tags and aliases with a field to add one). A click on a name opens its menu (rename, type, remove),
the last row adds a property. It is built on `property_set`, so it takes the look of the theme.

The block keeps no text and writes no file. Give it the text of the note at each frame, apply the changes it returns
with `frontmatter_write` and save the note; a ``"type"`` change is for ``types.json``, see `frontmatter_types_set`.

**Args**

- `state` (NoteProperties): the state (create it once, outside the update function)
- `text` (str): the text of the note (the whole file: the properties are read from its top)

**Keyword args**

- `types` (dict[str, str]): the types of the vault, see `frontmatter_types` (read them once, not at each frame)
- `key` (str): what the note is, its path: when it changes, what was being typed is dropped
- `title` (str): the title of the block (default "Properties")
- `editable` (bool): False to show the properties without editing them (default True)
- `max_height` (float): the rows scroll beyond this height (default 360)
- `row_height` (float): default 28
- `suggestions` (dict[str, list[str]]): the values offered to a list, by property (the tags of the vault for ``tags``)
- `id` (str): tells two blocks with one state apart
- `type_labels` (dict[str, str]): the names of the types, by type (``{"checkbox": "Case à cocher"}``)
- add_label, name_hint, rename_label, remove_label, type_menu_label, empty_text, invalid_text, exists_text,
- date_hint, datetime_hint, list_hint (str): the texts of the widget, to translate it

**Returns**

- list[tuple]: the changes of this frame, in order: ``("set", key, value, kind)`` (the value as for
- `frontmatter_write`, ``kind`` is "empty", "text", "number", "bool", "date", "datetime" or "list"; a new property
- is a ``set`` with an empty value), ``("remove", key)``, ``("rename", old, new)`` and ``("type", key, type)``.
- The list can be given to `frontmatter_write` as it is

**Example:**

```python
state = NoteProperties()
text = open(path, encoding="utf-8").read()
types = frontmatter_types(frontmatter_vault(path) or "")

def update_func(ctx):
    global text
    changes = note_properties(state, text, types=types, key=path)
    if changes:
        text = frontmatter_write(text, changes)
        open(path, "w", encoding="utf-8").write(text)
        for kind, *args in changes:
            if kind == "type":
                types[args[0]] = args[1]
```


## `VaultIndex`


The files of a vault by name, to find what a link or an embed of a note points at, as Obsidian does: the name
without folder, extension or case (and without accents), a folder allowed (``dossier/note``), the nearest to the
note when two files have one name. Create it once, outside the update function, and give it to `note_body`.

**Args**

- `root` (str | None): the folder of the vault, walked at once (the folders that start with a dot are not). Without it the index is empty until `scan`

Attributes (read only):
    root (str | None): the folder walked

    is_vault (bool): the root has a ``.obsidian`` folder. A vault is walked down (16 folders, 20000 files); any
        other folder is not: only its own files are indexed (give the folder of the note)

    truncated (bool): the 20000 files were reached, some files are missing

    generation (int): changes at each scan

**Methods**

- `scan` (root): walks a folder and builds the index again
- `refresh` (min_interval=None): walks the root again (after a file was added, renamed or removed); with ``min_interval`` (seconds) it does nothing if the last walk is more recent. Returns True if it walked (what was resolved is read again only if the list of files changed)
- `resolve` (name, from_path=None): the path of the file `name` points at, or None
- `files` (): the paths of all the files

**Example:**

```python
vault = VaultIndex("/Users/me/Vault")
vault.resolve("Mon projet", "/Users/me/Vault/Notes/a.md")
```


- `VaultIndex.files()` (method)
- `VaultIndex.generation` (attribute)
- `VaultIndex.is_vault` (attribute)
- `VaultIndex.refresh(min_interval=None)` (method)
- `VaultIndex.resolve(name, from_path=None)` (method)
- `VaultIndex.root` (attribute)
- `VaultIndex.scan(root)` (method)
- `VaultIndex.truncated` (attribute)

## `embeds_parse(text)`

Cuts the body of a note into pieces of markdown and embeds (``![[...]]``), in order. What is in a code block or in
inline code is not an embed.

**Args**

- `text` (str): the body (without the properties, see `frontmatter_split`)

**Returns**

- list[dict]: ``{"kind": "text", "text": str}`` for the markdown between the embeds, and ``{"kind": "embed",
- "name": str, "heading": str | None, "block": str | None, "width": int | None, "height": int | None,
- "alt": str | None, "start": int, "end": int}`` for an embed (``![[img.png|300]]`` has a width,
- ``![[note#Title]]`` a heading, ``![[note#^id]]`` a block; ``start`` and ``end`` are byte offsets)

**Example:**

```python
for piece in embeds_parse("Avant ![[Autre note#Intro]] après"):
    print(piece["kind"], piece.get("name"))
```


## `wikilinks_parse(text)`

The links ``[[note]]``, ``[[note|alias]]``, ``[[note#Title]]`` of a text, in order (not the embeds, not what is in
code).

**Args**

- `text` (str): the text of the note

**Returns**

- list[dict]: ``{"name": str, "heading": str | None, "block": str | None, "alias": str | None, "start": int,
- "end": int}``

**Example:**

```python
[l["name"] for l in wikilinks_parse(body)]
```


## `note_extract(text, **kwargs)`

A part of a note: a section (from a title to the next title of the same level or above, the title included) or a
block (the paragraph or the list item that ends with ``^id``). A title in a code block is not one.

**Args**

- `text` (str): the note (its properties are skipped)

**Keyword args**

- `heading` (str): the title looked for (case and accents do not count)
- `block` (str): the id of the block, with or without the ``^``

**Returns**

- str | None: the text, the whole body when neither is given, None if it is not found

**Example:**

```python
intro = note_extract(text, heading="Introduction")
```


## `note_body(index, text, path, **kwargs)`

Draws the body of a note as Obsidian shows it, in read only: the markdown, the links ``[[...]]`` as links, and
each embed ``![[...]]`` in a box with a title that opens its source: a note (or a section ``![[note#Title]]``, or
a block ``![[note#^id]]``) drawn as markdown, with its own embeds up to a depth of 5 (a cycle gives a box
"Circular embed", a missing target a box "Not found"), an image (``![[img.png|300]]`` sets its width), a PDF as a
link to the file (it is not drawn), a ``.base`` as a box "Base: name" that holds its table (`base_view`, read only: no cell is edited in an embed; ``this`` in its formulas is the note).

It edits and writes nothing. Edit the body with a multiline field and write it with `body_with_front`.

**Args**

- `index` (VaultIndex): the files of the vault (keeps what was resolved between frames, per ``id``)
- `text` (str): the text of the note (the whole file: the properties are not drawn)
- `path` (str): the path of the note (the embeds are found from it, and its cycles)

**Keyword args**

- `id` (str): tells two bodies drawn with one index apart (default "body")
- `max_depth` (int): how many notes can be embedded in one another (default 5)
- `refresh` (float): seconds between two reads of the embedded files (default 1.0)
- `open_links` (bool): default True: a link ``https://`` (a bare url too) is opened in the browser by the core and is NOT returned; False: it is returned once as ``("url", url, None)`` and the app opens it
- max_image_width (int), max_width (float), mermaid_theme (str): as for `markdown`
- number_headings (bool | dict), toc (bool | int), scroll_to (str): as for `markdown`. The headings are numbered and the ``[TOC]`` made for the whole note, not for each piece between two embeds
- base_label (str), missing_text (str), circular_text (str), too_deep_text (str): the texts, to translate

**Returns**

- list[tuple]: what was clicked in this frame: ``("open", path, anchor)`` (a note or a file to open: the title
- of a box, a double click on a box, an image, a link ``[[...]]``; ``anchor`` is the title to go to, ``"^id"`` for
- a block, None for none), ``("missing", name, anchor)`` (a link to a note that does not exist: ``name`` is
- what to create) and ``("url", url, None)`` (a link ``https://``)

**Example:**

```python
vault = VaultIndex(vault_dir)

def update_func(ctx):
    for kind, target, anchor in note_body(vault, text, path):
        if kind == "open":
            open_note(target, anchor)
```


## `body_with_front(original, new_body)`

The text of a note with its body replaced: the properties of the original as they are (the line endings too)
followed by the new body. A note in CRLF stays in CRLF.

It writes nothing. The app that saves must keep the guards of the properties (read the file twice and write
nothing if the two reads differ, nothing if it reads empty, write through a temporary file next to the note, bind
the pending change to the path of its note), and do not write a body the person did not change.

**Args**

- `original` (str): the text of the note as it was read
- `new_body` (str): the body as edited (what ``frontmatter_split(original)`` gave, edited)

**Returns**

- `str`: the text to save

**Example:**

```python
props, body = frontmatter_split(text)
body_edit = Str(body)
# ... text_edit_multiline(body_edit) ...
text = body_with_front(text, body_edit.value)
```


## `sanitize_note_name(name)`

The name of a note to create from the target of a link (``Note``, ``dossier/Note``, ``Note.md``).

The characters a file name cannot have (``\\ : * ? " < > | # ^ [ ]``, control characters) are dropped, a space or a
dot at the end of a part too. A name that is empty or ``.md`` alone, with a part ``.`` or ``..``, or that Windows
reserves (CON, PRN, AUX, NUL, COM1-9, LPT1-9) is refused. The caller puts the folder under the vault, checks that
the file stays under it and never writes over a file.

**Args**

- `name` (str): the target of the link

**Returns**

- tuple[str | None, str] | None: ``(folder, file)``, the folder with ``/`` (None when there is none), the file
- with its ``.md``; None when the name is refused

**Example:**

```python
sanitize_note_name("Projets/Idée: 1")   # ("Projets", "Idée 1.md")
```


## `BaseView`


The state of the view of a base: the base read, the last result, the table of each view, the groups folded. Create
it once, outside the update function, one per base drawn, and give it to `base_view`.

Attributes (read and write):
    view (int): the index of the view shown (a click on a tab changes it)

Attributes (read only):
    view_names (list[str]): the names of the views of the base (empty until it was read)

    row_count (int): the rows of the last result of the view shown

**Methods**

- `invalidate` (): reads the files and evaluates the formulas again at the next frame, and forgets the changes of the configuration that are shown but not in the file yet (see ``drop_overlay``)
- `drop_overlay` (): forgets those changes only. Call it when the app refused or failed to write the edits of a ``("config", edit)`` event: the view shows the file again and its view indices are the file's (until then it shows the changes for 8 seconds)

**Example:**

```python
base = BaseView()

def update_func(ctx):
    for event in base_view(base, "/Vault/Tasks.base", vault):
        ...
```


- `BaseView.drop_overlay()` (method)
- `BaseView.invalidate()` (method)
- `BaseView.row_count` (attribute)
- `BaseView.view` (attribute)
- `BaseView.view_names` (attribute)

## `base_view(view, path, index, **kwargs)`

Draws a `.base` file of an Obsidian vault: a bar of tabs with its views and, under it, the view as a table (the
columns of ``order``, the groups of ``groupBy`` as rows that fold, the sort, the filters and the formulas of the
file), as cards (``type: cards``) or as a list (``type: list``). A view of another type (a plugin's, such as
``tasknotesKanban``) is drawn as a table and says its type. Clicking the name of a note opens it.

**It writes nothing.** The cells of the properties of a note are edited by their type (``types.json``): a check box for a boolean, a date picker for a date or a datetime, chips with a cross and a field to add one for a list (a click opens them), a text field (a double click, Enter to confirm) for a text or a number; the edit
is returned for the app to write with `frontmatter_write` through its own queue of writes. An edit is returned only
when the person types in a cell and the text is not the one the cell showed: a list that is left alone is never
written. The cells of ``file.*`` and of formulas, the values that are maps and the lists with a comma in an item are
not edited.

The formulas are those of Obsidian (see `base_eval` for the functions that are supported); a formula that fails shows
its message in its cell, a filter that fails leaves the note out and the message is shown once above the table. The
notes are read and evaluated by a thread, the view keeps drawing the last result. ``summaries`` are read but not
drawn; ``columnSize`` is the first width of a column.

**Args**

- `view` (BaseView): the state, created once
- `path` (str): the ``.base`` file
- `index` (VaultIndex): the files of the vault, which gives the notes

**Keyword args**

- `this` (str): the file that ``this`` is in the formulas (``this.file``): the note that holds the base. Default the base file
- `editable` (bool): the cells can be edited (default True)
- `max_height` (float): the height of the table or the list; the rows scroll beyond it (default: all the room)
- `card_width` (float): the width of a card (default 240)
- `refresh` (float): seconds between two looks at the files (default 2.0)
- `status` (bool): show the count of notes and the errors under the tabs (default True)
- `id` (str): tells two views of one ui apart
- `configurable` (bool): draw the toolbar of the configuration of the base (columns, sort, group, filters, formulas, views and
- the button of the new note; default True)
- loading_text, no_rows_text, foreign_view_text, empty_group_text, count_text, excluded_text (str): the texts, to translate
- (``foreign_view_text`` has ``{kind}``, ``count_text`` has ``{n}`` and ``{total}``, ``excluded_text`` has ``{n}``)
- `texts` (dict[str, str]): the other texts of the toolbar and of the editors, by name (an unknown name raises ValueError
- that lists them): ``properties``, ``sort``, ``group``, ``filters``, ``formulas``, ``view_options``, ``new_note``,
- ``new_note_hint``, ``invalid_note_name``, ``create``, ``cancel``, ``add``, ``remove``, ``hide``, ``add_property``,
- ``add_sort``, ``ascending``, ``descending``, ``none``, ``all_of``, ``any_of``, ``none_of``, ``condition_hint``,
- ``add_condition``, ``add_group``, ``view_filters``, ``global_filters``, ``show_column``, ``invalid_name``,
- ``name_exists``, ``delete_formula``, ``add_formula``, ``formula_name_hint``, ``formula_expr_hint``, ``preview_busy``,
- ``view_name``, ``view_type``, ``type_table``, ``type_cards``, ``type_list``, ``limit``, ``no_limit``, ``duplicate``,
- ``copy_suffix``, ``new_view``, ``new_view_name``, ``delete_view``, ``confirm_delete``, ``add_item_hint``,
- ``remove_item`` (also ``loading``, ``no_rows``, ``foreign_view``, ``empty_group``, ``count``, ``excluded``)

**Returns**

- list[tuple]: what was done in this frame: ``("open", path, None)`` (the name of a note was clicked, or a double click
- on a row: open it), ``("change", path, key, value, kind, previous)`` (a property was edited; ``previous`` is the value the cell showed, in the shape of ``value``: compare it with the file before writing, and refuse the write if the file changed meanwhile; give ``[("set", key, value,
- kind)]`` to `frontmatter_write` with the text of the note, and write the file; ``kind`` is "empty", "text",
- "number", "bool", "date", "datetime" or "list") and ``("rejected", path, key, reason)`` (a text that is not a value
- of the type of the property: nothing is to be written), ``("config", edit)`` (the person changed the configuration of the
- base, e.g. ``("set_sort", 0, [("file.name", "DESC")])``: read the ``.base`` text, give ``[edit]`` to `base_apply` and write the
- result with the same guarded write as the notes; the view already shows the change) and ``("create", name, folder, properties)``
- (a new note was asked: create ``folder/name.md`` (folder from the vault, or None) with ``properties``, a list of ``(key, value,
- kind)`` that the filters imply, e.g. ``file.hasTag("x")`` gives ``("tags", ["x"], "list")``, and open it; the core creates nothing)

**Example:**

```python
base = BaseView()

def update_func(ctx):
    for event in base_view(base, base_path, vault, max_height=400):
        if event[0] == "open":
            open_note(event[1])
        elif event[0] == "change":
            _, path, key, value, kind, previous = event
            text = open(path, encoding="utf-8").read()
            open(path, "w", encoding="utf-8").write(frontmatter_write(text, [("set", key, value, kind)]))
```


## `base_parse(text)`

Reads the text of a ``.base`` file. Keys that are not known are ignored.

**Args**

- `text` (str): the YAML of the base

**Returns**

- `dict`: ``filters`` (an expression ``str`` or a dict ``{"and": [...]}`` / ``"or"`` / ``"not"``, or None), ``formulas``
- (dict name to expression), ``properties`` (dict property id to its ``displayName``) and ``views``: a list of dicts
- with ``type``, ``name``, ``filters``, ``order`` (list), ``sort`` (list of ``{"property", "direction"}``),
- ``group_by`` (``{"property", "direction"}`` or None), ``limit``, ``summaries`` and ``column_size`` (dicts).
- A base without views has one table. Raises ValueError when the text is not a YAML mapping

**Example:**

```python
base = base_parse(open("Tasks.base", encoding="utf-8").read())
[v["name"] for v in base["views"]]
```


## `base_eval(expression, properties=None, **kwargs)`

Evaluates an expression of the formula language of the Bases of Obsidian for a note with the given properties, for
scripts and tests.

Supported: literals, ``status`` / ``note.status`` / ``note["status"]``, ``file.name`` ``.basename`` ``.path``
``.folder`` ``.ext`` ``.ctime`` ``.mtime`` ``.size`` ``.tags`` ``.links``, ``formula.x``, ``this``, the operators
``== != < <= > >= && || ! + - * / %``, a date plus or minus a duration (``today() + "7 days"``, ``now() - "1d"``);
the functions ``if`` (lazy), ``now``, ``today``, ``date``, ``duration``, ``number``, ``list``, ``max``, ``min``, ``file``,
``link``, ``abs``, ``floor``, ``ceil``, ``round``; the methods ``isEmpty``, ``isType``, ``toString``, ``contains``,
``containsAny``, ``containsAll``, ``startsWith``, ``endsWith``, ``lower``, ``upper``, ``trim``, ``title``, ``replace``
(a text or a ``/regex/flags``), ``split``, ``slice``, ``repeat``, ``reverse``, ``length``, ``round``, ``toFixed``, ``join``,
``sort``, ``unique``, ``flat``, ``map`` / ``filter`` / ``reduce`` (with ``value``, ``index``, ``acc``), ``format`` (moment
tokens, ``[literal]``), ``relative``, ``year`` ``month`` ``day`` ..., ``keys``, ``values``, and of a file ``hasTag``,
``hasLink``, ``inFolder``, ``hasProperty``, ``asLink``. A method called on an empty value gives an empty value.

**Args**

- `expression` (str): the expression
- `properties` (dict | None): the properties of the note (a str that has the shape of a date is a date)

**Keyword args**

- `formulas` (dict[str, str]): the formulas of the base, by name (``formula.name``)
- `file_name` (str): the file name of the note (default ``note.md``)
- `tags` (list[str]): the tags of the note
- `links` (list[str]): the targets of the links of the note

**Returns**

- the value: None, bool, int or float, str, list, dict; a date, a duration or a link is its text. Raises ValueError
- with the message when the expression cannot be read or evaluated

**Example:**

```python
base_eval('if(n > 2, "big", "small")', {"n": 3})     # "big"
base_eval('(today() + "7 days").format("YYYY-MM-DD")')
```


## `base_apply(text, edits)`

Applies changes of the configuration of a base to the text of its ``.base`` file and returns the new text. **Only the
lines of what changes are written again**: the other keys, the comments, the quoting, the formulas (the TaskNotes ones
are a thousand characters long), the line endings and the options of the plugin views that are not known (``showScheduled``,
``calendarView``...) stay byte for byte. The result is read again; a text that would not read back is refused.
`base_view` returns the changes asked by its toolbar as ``("config", edit)`` events: give the edits to this function with
the text you have just read, and write the result with your guarded write.

**Args**

- `text` (str): the text of the ``.base``
- `edits` (list[tuple]): applied in order, each one of ``("set_order", view, [id, ...])``, ``("set_sort", view, [(property, "ASC" or "DESC"), ...])``, ``("set_group", view, None or (property, direction))``, ``("set_view_filters", view, filter)``, ``("set_filters", filter)`` (``filter`` is None, an expression ``str`` or ``{"and": [filter, ...]}``, ``"or"``, ``"not"``, as `base_parse` gives them), ``("set_limit", view, None or int)``, ``("rename_view", view, name)``, ``("add_view", kind, name)``, ``("duplicate_view", view, name)``, ``("delete_view", view)``, ``("set_view_type", view, kind)``, ``("set_display_name", id, None or str)``, ``("set_formula", name, None or expression)`` (adds, changes or deletes), ``("rename_formula", old, new)`` (also in the places that name it). ``view`` is the index in the views

**Returns**

- `str`: the new text. Raises ValueError with the reason (no such view, a name taken, a layout of the file that cannot
- be edited such as ``views: [...]``)

**Example:**

```python
text = open(path, encoding="utf-8").read()
text = base_apply(text, [("set_limit", 0, 20), ("set_formula", "double", "price * 2")])
```


## `base_validate(text)`

Reads the text of a ``.base`` and lists what is wrong, for a Source mode that shows the YAML: the YAML that does not
parse (with the line and the column of the parser) and the formulas and filters that are not expressions (on the line of
the formula, or of the filter). The view reads the file again by itself when the app writes it.

**Args**

- `text` (str): the text of the ``.base``

**Returns**

- list[tuple]: ``(line, column, message)``, both from 1; empty when the base reads

**Example:**

```python
for line, col, message in base_validate(text):
    print(f"{line}:{col} {message}")
```
