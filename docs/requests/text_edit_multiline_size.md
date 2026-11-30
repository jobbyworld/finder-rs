# Request: width and rows for text_edit_multiline

- **From**: app-python (feat/obsidian-note-view)
- **Status**: open

## Need
The body editor of a note (Édition mode of the viewer) has to fill the width and the height of the pane in a proportional
font, like Obsidian. `text_edit_multiline` takes only `hint_text`; it is 280 points wide.

## API wished
```python
text_edit_multiline(text, hint_text="", desired_width=float("inf"), desired_rows=20, font="proportional", frame=False)
```

## Usage
The editor of the body in `note_edit_body` of `examples/finder.py`.

## Substitute meanwhile
`code_editor(text, desired_width=float("inf"), desired_rows=n)` (monospace font).
