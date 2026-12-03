











# Sommaire

[TOC]

# Markdown: usage and examples







This page is written by hand (the other files of this folder are generated from the docstrings, see
[text.md](text.md) for the list of the keyword arguments of `markdown()`). It is also a test document:
open it in `examples/finder.py`, which draws it with the options described below.

## Show a text

```python
from pyegui import markdown, run_native

TEXT = open("README.md", encoding="utf-8").read()

def update(ctx):
    markdown(TEXT, scrollable=True, id="viewer")

run_native("Viewer", update)
```

`scrollable=True` draws only the visible part of a long text. Without `id`, two scrollable texts in the
same window share their scroll position: give each its own.

`markdown()` returns the url of the link clicked in the frame (`open_links=False` leaves the opening to the
app, e.g. a link to another `.md` file).

## Limit the width of the document

A long line is hard to read on a wide window. `max_width` limits the document to a column, and `align`
places it (`"left"` by default, `"center"` or `"right"`).

```python
markdown(TEXT, scrollable=True, id="viewer", max_width=800)                  # a column on the left
markdown(TEXT, scrollable=True, id="viewer", max_width=800, align="center")  # centered
```

A window narrower than `max_width` gets the whole width. The text follows the window when it is resized.

## Tables

`table_width` tells what a table does when it is wider than the document:

| Value | Behavior |
|---|---|
| `"scroll"` (default) | its natural width, with a horizontal scroll |
| `"reformat"` | the cells wrap their text so that the table fits the document |
| `"full_width"` | the same, but the table fits the whole window, out of the column of `max_width` |

```python
markdown(TEXT, max_width=800, table_width="reformat")
```

A table with long cells, to see them wrap. The columns share the room by what their texts need, and never
get narrower than their longest word:

| Function | What it does | When to use it | Notes |
|---|---|---|---|
| `markdown(text, **kwargs)` | Shows markdown text: headings, lists, tables, quotes, code blocks, links and images | Any text that comes from a file or from the user and has a structure of its own | Returns the url of the link clicked during the frame, so that the app can open it itself |
| `markdown_to_pdf(text, path)` | Turns a markdown text into a PDF with the look of `markdown()` | Export of what is shown, with a cover, a table of contents and bookmarks | No window is needed: it can be called from a thread |
| `code_view(text, language)` | A code with syntax highlighting, in a scroll area | A source file, a log, a `.feature` file | The code is not wrapped: the area scrolls sideways |

A narrow table keeps its natural width:

| Key | Value |
|---|---|
| `max_width` | 800 |
| `align` | `"center"` |
| `table_width` | `"reformat"` |

The cells keep **bold**, *italic*, `code`, [links](https://github.com/emilk/egui) and images, because
each of them is drawn by the same viewer as the text.

## Mermaid diagrams

A code block marked `mermaid` is drawn as a diagram: flowcharts, sequence, class, state, ER, pie, gantt and
more. The theme follows the app; `mermaid_theme` forces one of `"default"`, `"dark"`, `"forest"`,
`"neutral"` or `"base"`.

````markdown
```mermaid
flowchart LR
    A[Start] --> B{OK?}
    B -->|Yes| C[Done]
    B -->|No| A
```
````

```mermaid
flowchart LR
    A[Text] --> B{max_width?}
    B -->|no| C[Whole width]
    B -->|yes| D{Block}
    D -->|paragraph| E[Column]
    D -->|table| F{table_width}
    F -->|scroll| E
    F -->|reformat| E
    F -->|full_width| C
```

A sequence diagram:

```mermaid
sequenceDiagram
    participant App
    participant Viewer as markdown()
    participant Cache
    App->>Viewer: text, max_width, table_width
    Viewer->>Cache: images and highlighted code
    Cache-->>Viewer: textures
    Viewer-->>App: url of the link clicked
```

A state diagram:

```mermaid
stateDiagram-v2
    [*] --> Text
    Text --> Column: max_width
    Column --> Text: window narrower
    Column --> Wide: full_width block
    Wide --> Column
```

A diagram that does not parse shows its error and its source instead of the picture.

## Blocks out of the column

`code_width`, `image_width` and `mermaid_width` take `"reformat"` (default: the block stays in the column
of `max_width`) or `"full_width"` (the block takes the whole window). A wide diagram is the usual case:

```python
markdown(TEXT, max_width=720, mermaid_width="full_width", table_width="full_width")
```

```mermaid
flowchart LR
    A1[Parse] --> A2[Cut around the blocks] --> A3[Column parts] --> A4[Draw] --> A5[Wide parts] --> A6[Draw] --> A7[Done] --> A8[Next frame] --> A9[Again]
```

## Links

What `markdown()` and the notes of the Finders (Rendu and Édition modes) understand. A click follows a link, in Rendu
and in Édition. In the Édition mode a link shows its source (`[text](target)`) while the cursor is in it, which is
how it is edited: reach it with the arrow keys, or click it once the cursor is in it. The second column is the text to
write, the third one is the same text outside a code span, so the link is alive: the notes it points at (`autre.md`)
are in this folder.

| Kind | Example | Live link | A click opens |
|---|---|---|---|
| Web link | `[egui](https://github.com/emilk/egui)` | [egui](https://github.com/emilk/egui) | the browser |
| Bare address | `https://example.org` | https://example.org | the browser |
| Mail | `[write](mailto:name@example.org)` | [write](mailto:name@example.org) | the mail application |
| Note next to this one | `[autre](autre.md)` | [autre](autre.md) | the note in the viewer |
| Heading of another note | `[part](autre.md#une-partie)` | [part](autre.md#une-partie) | the note, at the heading |
| Heading of this note | `[links](#links)` | [links](#links) | this note, at the heading |
| Wikilink | `[[autre]]` | [[autre]] | the note named `autre`, found by name (no folder, no extension) |
| Wikilink with a label | `[[autre\|the label]]` | [[autre\|the label]] | the same, shown as `the label` |
| Wikilink to a heading | `[[autre#Une partie]]` | [[autre#Une partie]] | the note, at the heading |
| Wikilink to a block | `[[autre#^bloc]]` | [[autre#^bloc]] | the note, at the block |
| Wikilink to this note | `[[#Links]]` | [[#Links]] | this note, at the heading |
| File with its extension | `[[links-example.md]]` | [[links-example.md]] | the file |
| Note that does not exist | `[[new idea]]` | [[new idea]] | asks "Créer la note" (never created without the answer) |
| Several links in a cell | `[egui](https://egui.rs) and [[autre]]` | [egui](https://egui.rs) and [[autre]] | the browser, then the note |

An embed is not a link but a box with the content: `![[autre]]` (a note), `![[autre#Une partie]]` (a section),
`![[autre#^bloc]]` (a block), `![[photo.png]]` and `![alt](photo.png)` (an image).

With `open_links=True` (default) `markdown()` opens the web links itself; with `open_links=False` it only returns
the url, and the app decides. The notes of the Finders (`note_body`) always take the relative links and the
wikilinks themselves and give only the web links to the browser.
[[autre#Une partie]]





## Limits

- Only the blocks at the top level of the text are concerned by the width options: a table, a code block
  or an image inside a list or a quote stays in the document as it is.
- A reference link (`[text][ref]`) must be defined in the same part of the text as its use, when the text is
  cut around blocks of their own width.
- With `scrollable=True` and a `"full_width"` block or a table `"reformat"`, the whole text is laid out, not
  only its visible part: slower for very long texts.
- The alignment of the columns of a table (`:---:`) is not applied when its cells wrap.
