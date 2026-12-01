# Implemented functions

The functions of `egui::Ui`, crossed out when pyegui has them. Some have a Python name ending with
`_clicked` when they return the click, like `radio_clicked` or `selectable_label_clicked`.

The rest is mostly not planned: allocating space and rects, painters, ids, memory, raw input and
output, clip rects and cursors are for writing new widgets in Rust, not for Python apps.

* add?
* ~~add_enabled~~
* ~~add_enabled_ui~~
* add_sized?
* ~~add_space~~
* add_visible?
* advance_cursor_after_rect
* allocate_at_least?
* allocate_exact_size?
* allocate_new_ui?
* allocate_painter?
* allocate_rect?
* allocate_response?
* allocate_space
* allocate_ui?
* allocate_ui_with_layout?
* auto_id_with
* ~~available_height~~
* available_rect_before_wrap
* available_size
* available_size_before_wrap
* ~~available_width~~
* ~~button~~
* ~~centered_and_justified~~
* ~~checkbox~~
* clip_rect
* ~~close_menu~~
* ~~code~~
* ~~code_editor~~
* ~~collapsing~~
* color_edit_button_hsva
* ~~color_edit_button_rgb~~
* color_edit_button_rgba_premultiplied
* ~~color_edit_button_rgba_unmultiplied~~
* color_edit_button_srgb
* color_edit_button_srgba
* color_edit_button_srgba_premultiplied
* color_edit_button_srgba_unmultiplied
* ~~colored_label~~
* ~~columns~~
* columns_const
* ctx
* cursor
* data?
* data_mut?
* debug_paint_cursor
* ~~disable~~
* ~~dnd_drag_source~~
* ~~dnd_drop_zone~~
* ~~drag_angle~~
* drag_angle_tau
* ~~end_row~~
* expand_to_include_rect
* expand_to_include_x
* expand_to_include_y
* fonts
* ~~group~~
* ~~heading~~
* ~~horizontal~~
* ~~horizontal_centered~~
* ~~horizontal_top~~
* ~~horizontal_wrapped~~
* ~~hyperlink~~
* ~~hyperlink_to~~
* id
* ~~image~~
* ~~indent~~
* input?
* input_mut?
* interact?
* ~~is_enabled~~
* is_rect_visible
* is_sizing_pass
* ~~is_visible~~
* ~~label~~
* layer_id
* layout
* ~~link~~
* make_persistent_id
* max_rect
* memory?
* memory_mut?
* ~~menu_button~~
* ~~menu_image_button~~
* ~~menu_image_text_button~~
* min_rect
* min_size
* ~~monospace~~
* multiply_opacity
* new?
* new_child?
* next_auto_id
* next_widget_position
* opacity
* output?
* output_mut?
* painter
* painter_at
* ~~pixels_per_point~~
* push_id?
* put?
* ~~radio~~
* ~~radio_value~~
* rect_contains_pointer
* reset_style
* response?
* ~~scope~~
* ~~scroll_to_cursor~~
* scroll_to_cursor_animation
* scroll_to_rect
* scroll_to_rect_animation
* scroll_with_delta
* scroll_with_delta_animation
* ~~selectable_label~~
* ~~selectable_value~~
* ~~separator~~
* set_clip_rect
* ~~set_height~~
* set_height_range
* ~~set_invisible~~
* ~~set_max_height~~
* set_max_size
* ~~set_max_width~~
* ~~set_min_height~~
* set_min_size
* ~~set_min_width~~
* ~~set_opacity~~
* set_row_height
* set_style
* ~~set_width~~
* set_width_range
* shrink_clip_rect
* shrink_height_to_current
* shrink_width_to_current
* skip_ahead_auto_ids
* ~~small~~
* ~~small_button~~
* spacing
* spacing_mut
* ~~spinner~~
* stack?
* ~~strong~~
* style
* style_mut
* ~~text_edit_multiline~~
* ~~text_edit_singleline~~
* text_style_height
* text_valign
* ~~toggle_value~~
* ~~ui_contains_pointer~~
* unique_id
* ~~vertical~~
* ~~vertical_centered~~
* ~~vertical_centered_justified~~
* visuals
* visuals_mut
* ~~weak~~
* with_layout
* with_visual_transform
* wrap_mode

# Planned

## Dock tab bar styling

egui_tiles exposes the tab bar through the `Behavior` trait, already implemented in `src/dock.rs`.

1. ~~Colors and sizes: options on `Dock` (and `Dock.set_style`) for the tab bar height and color,
   active/inactive tab fill, tab text and outline colors, title spacing, gap width, resize stroke,
   drag preview color, hiding the tab bar with a single pane. Glass style defaults (`glass=True`).~~
   Done, except the hovered tab fill: egui_tiles does not give the hover state to the color hooks,
   so it moves to 3.
2. ~~Contents in the tab bar: Python callbacks `tab_bar_left`, `tab_bar_trailing` and `tab_bar_right`
   (also `Dock.set_tab_bar`), taking a `DockTabBar` that adds, activates and closes the panes of its
   own tabs, e.g. a "+" button or a menu listing the tabs.~~
3. Tab shapes: a custom `tab_ui` keeping click, drag, close button and middle click.
   ~~Top corners rounded with the radius of the theme (`ctx.set_style(rounding=...)`), active tab with
   the background of its pane, tinted inactive tabs, space between tabs (`tab_spacing`), hovered tab fill
   (`hovered_tab_fill`).~~ ~~`tab_style="classic" | "pill"`: pill tabs rounded on every corner,
   the active one filled with the selection color.~~ Still to do: `tab_style="underline"`
   (underlined active tab) and icons in the tabs.

Next: the presets of 3.

## Markdown

* ~~the copy button of code blocks shows a missing glyph: add an icon font~~
* ~~mermaid diagrams in ```mermaid code blocks~~ (mermaid-svg, chosen over mermaid-rs-renderer,
  ferrigura and merman: complete diagrams, correct ER notation, dark theme, only thiserror as
  dependency; ferrigura and merman output css or html labels that resvg does not draw)

## To decide

* Icon view of `examples/finder.py` on Windows: a large gap between the icon and its name. The
  shell icons (folders above all) have about 8 px of transparent margin in the bitmap, so the
  56 point square of `image(..., size=56)` is not filled, plus the normal item spacing of the label.
  Options: crop the transparent margins of the PNG in `native_icon_png` (`src/icons.rs`, fixes it for
  every user of `file_icon`, but the icons may change scale a little), or tighten the spacing
  around the icon in the example only.

# Obsidian notes and bases: what is left

Branches: `feat/obsidian-properties` (PR 50, properties block), `feat/obsidian-note-view` (PR 51, embeds, modes,
breadcrumb), `feat/obsidian-base` (`.base` files, in progress). Decisions: embeds are read only, PDF files are not
drawn (a link opens them), a missing `[[link]]` creates its note only after a confirmation.

## Bases (`.base`), tranche 3

* core: parser, filters, formulas, `base_view`, `note_body` draws `![[x.base]]` (done: `base`, `base_expr`, `base_view` in the core, `BaseView` / `base_view` / `base_parse` / `base_eval` in Python)
* `finder.py` and `finder-rs`: open a `.base` from the file list in the viewer, cell edits written with the guarded
  queue of the notes, the open view kept in the history
* review (data loss on cell edits, formula errors shown), commit, push, PR
* formulas: only a subset of the functions of Obsidian; cards and list views are simple; summaries and `columnSize`
  are read but not drawn

## Not seen on screen (only tests, scripts or captures)

* real clicks in `finder.py` and `finder-rs`: the Vue / Édition / Source control of the top bar, the breadcrumb (last
  segment click, Enter, Escape, `⌘L`, red path), the conflict banner and its two buttons, the confirmed creation of a
  note, Précédent / Suivant over the followed links, the scroll area of the rendered note
* `finder.py` Source mode, the properties block collapsed, rename of a property, fast typing in a text field, CRLF
* Windows and Linux (only macOS was run); `file://` images with spaces in the path on Windows

## Known problems

* the properties block once emptied the lists `tags` and `test` of a note on a first launch, not reproduced; guards
  were added (a list change needs a click or a key inside the block, nothing on the first frame of a note) but the
  cause is unknown: keep notes in a copy or under git until it is understood
* `sheet::tests::gap_and_inner_margin_tokens_by_region_then_global` fails once in a while when the tests of the core
  run together (shared global state), it passes alone
* an embed in the middle of a sentence splits the paragraph in two blocks of markdown
* `VaultIndex` scans on the interface thread (capped at 20 000 files and 16 levels, a folder without `.obsidian`
  only gives its direct files): an asynchronous scan would remove the pause on a big vault
* `types_set` rewrites `types.json` without comments; `Entry` comments at the end of a line are lost when the value
  of that key changes
* the chips of a list in the properties block have no cross (the cells of a base do: `chips_edit` of the core could replace them)

## Requests to the framework (`docs/requests/`)

* `markdown_scroll_to_anchor.md`: scroll to a heading or a block (`[[note#Heading]]`, `![[note#^id]]` open the note
  at the top today, and the scroll position of the viewer cannot be kept by `finder.py`)
* `text_edit_multiline_size.md`: width, rows and font of `text_edit_multiline` (`finder.py` uses `code_editor`)

## Ideas

* `[[#Heading]]` links inside a note, backlinks panel, a search of the vault in the Notes panes
* a `Notes` pane in the dock of the Finder: the properties of the selected note and the bases of the vault
* the `finder-rs` Appearance panel and the sheets for the new tokens of the notes (`note_*` keys)
