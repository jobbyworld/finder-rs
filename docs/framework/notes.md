# Notes and properties

The properties of a markdown note, the YAML block at its top, as Obsidian shows and keeps them. `frontmatter_read` lists them, `frontmatter_write` changes them by editing only the lines of the keys that change (comments, order, line endings and body stay as they are), `note_properties` draws the folding Properties block above the text and returns the changes to give to `frontmatter_write`. The types of the properties come from `.obsidian/types.json` of the vault. The sub documents of Obsidian are read only: `LinkIndex` resolves a name to a file (the app answers, from its database; `link_pick` ranks the candidates as Obsidian does), `embeds_parse` and `wikilinks_parse` find the `![[...]]` and `[[...]]`, `note_extract` cuts a section or a block, `note_body` draws the body of a note with its embeds in boxes (a note, a section, a block, an image, a PDF as a link, a `.vues` as a box) and returns what was clicked, and `body_with_front` puts an edited body back under the properties of the note. The views of the database are the `.vues` files, see [vues.md](vues.md).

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


## `LinkIndex`


Where the links and the embeds of a note are resolved: it asks a function of the app, which answers from its own
database (the Finder reads the table ``files`` of its SQLite file; nothing walks the disk). Create it once, outside
the update function, and give it to `note_body`.

**Args**

- `resolve` (Callable[[str, str | None], str | None]): ``resolve(name, from_path)`` gives the path of the file a link `name` of the note `from_path` points at, or None. The name is as written (``Note``, ``dossier/Note``, ``photo.png``); `link_pick` ranks the candidates the way Obsidian does

Attributes (read only):
    generation (int): changes at each `invalidate`

**Methods**

- `resolve` (name, from_path=None): the path of the file `name` points at, or None
- `invalidate` (): the files changed: what was resolved is read again at the next frame

**Example:**

```python
index = LinkIndex(lambda name, source: store.link(name, source))
index.resolve("Mon projet", "/Users/me/Notes/a.md")
```


- `LinkIndex.generation` (attribute)
- `LinkIndex.invalidate()` (method)
- `LinkIndex.resolve(name, from_path=None)` (method)

## `link_pick(candidates, name, from_path=None)`

Of the candidates found for a link, the file it points at: the files whose name is `name` (a note also without its
``.md``, case and accents do not count), or whose path ends with ``dossier/name``; of several, the nearest to the
note `from_path` (the most folders in common, then the shortest path). For the ``resolve`` function of a
`LinkIndex` that asks a database for the files of that name.

**Args**

- `candidates` (list[str]): the paths found
- `name` (str): the target of the link
- `from_path` (str | None): the note that holds the link

**Returns**

- str | None: the path, None if no candidate is that name

**Example:**

```python
rows = db.execute("SELECT path FROM files WHERE name = ? COLLATE NOCASE", (name,))
link_pick([r[0] for r in rows], name, source)
```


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
link to the file (it is not drawn), a ``.vues`` as a box "Vues: name" with a link to the file.

It edits and writes nothing. Edit the body with a multiline field and write it with `body_with_front`.

**Args**

- `index` (LinkIndex): finds the targets of the links and of the embeds (keeps what was resolved between frames, per ``id``)
- `text` (str): the text of the note (the whole file: the properties are not drawn)
- `path` (str): the path of the note (the embeds are found from it, and its cycles)

**Keyword args**

- `id` (str): tells two bodies drawn with one index apart (default "body")
- `max_depth` (int): how many notes can be embedded in one another (default 5)
- `refresh` (float): seconds between two reads of the embedded files (default 1.0)
- `open_links` (bool): default True: a link ``https://`` (a bare url too) is opened in the browser by the core and is NOT returned; False: it is returned once as ``("url", url, None)`` and the app opens it
- max_image_width (int), max_width (float), align (str), mermaid_theme (str): as for `markdown`
- heading_numbers (bool), fold_sections (bool): the headings numbered in the margin, their sections folded by a chevron; the
- folded ones are kept under ``fold_key`` (default: ``path``). Default is False
- `vues_func` (callable): draws a ``![[x.vues]]`` in its box: called as ``vues_func(path, section, height)`` (``section`` is the
- view named after ``#``, or None; ``height`` is the one of the link, ``![[x.vues|400]]`` gives 400 points and
- ``![[x.vues|auto]]`` gives 0, as tall as the content, None when the link says nothing) inside the box, like any
- nested function; without it the box is empty
- vues_label (str), missing_text (str), circular_text (str), too_deep_text (str): the texts, to translate

**Returns**

- list[tuple]: what was clicked in this frame: ``("open", path, anchor)`` (a note or a file to open: the title
- of a box, a double click on a box, an image, a link ``[[...]]``; ``anchor`` is the title to go to, ``"^id"`` for
- a block, None for none), ``("missing", name, anchor)`` (a link to a note that does not exist: ``name`` is
- what to create) and ``("url", url, None)`` (a link ``https://``)

**Example:**

```python
index = LinkIndex(lambda name, source: store.link(name, source))

def update_func(ctx):
    for kind, target, anchor in note_body(index, text, path):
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
