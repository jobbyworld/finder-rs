# Request: scroll the note body to a title or a block

- **From**: app-python (feat/obsidian-note-view)
- **Status**: open

## Need
`note_body` returns `("open", path, anchor)` with a title (`"Section B"`) or a block (`"^id"`). The Finder opens the
target note in the viewer but cannot scroll to the anchor: neither `markdown()` nor `note_body()` can scroll to a heading.

## API wished
```python
note_body(index, text, path, scroll_to="Section B")   # or "^bloc1"; the frame it is given, once
```

## Usage
`open_target(path, anchor)` of `examples/finder.py` keeps the anchor and passes it to `note_body` on the first frames
of the note.

## Substitute meanwhile
The note opens at its top, the anchor is ignored.
