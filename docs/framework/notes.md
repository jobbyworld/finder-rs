# Notes and properties

The properties of a markdown note, the YAML block at its top, as Obsidian shows and keeps them. `frontmatter_read` lists them, `frontmatter_write` changes them by editing only the lines of the keys that change (comments, order, line endings and body stay as they are), `note_properties` draws the folding Properties block above the text and returns the changes to give to `frontmatter_write`. The types of the properties come from `.obsidian/types.json` of the vault.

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
