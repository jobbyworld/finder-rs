# Shell: the window of a quick app

`macshell` lays the whole window out in one call, in the right order: a sidebar as tall as the window made of a top bar, a body and a bottom bar, then a body column made of a top bar, a `Dock` and a bottom bar. The bars are `macbar`s: three slots, a left one, a center that is really centered and a right one; the background of a top bar moves the window. The chrome (the frame of the system or a window drawn by the app), the place of the window buttons, the background (a native backdrop or a picture) and its effects are the `shell.*` style tokens, which a style sheet can give (see `Context.load_style_sheet`). A value is looked up in the values of the user (`Context.set_shell`), then in the call of `macshell`, then in the rules (`Context.set_layout(shell=...)`), then in the tokens `shell.*`, then in the defaults; `Context.shell_values` gives the values resolved and the error of a picture that cannot be shown. `macshell_state` and `macshell_restore` keep the width of the sidebar, the layout of the dock and the values of the user between two runs.

## `macshell(sidetopbar=None, sidebody=None, sidebottombar=None, bodytopbar=None, body=None, bodybottombar=None, **kwargs)`

The whole window of a quick app in one call, laid out in the right order (it draws panels: call it first in
the update function, see rule 4): a sidebar as tall as the window at the left, made of three slots
(`sidetopbar`, `sidebody`, `sidebottombar`), then the body column: `bodytopbar`, `body` and `bodybottombar`. A
slot that is None is not drawn (the sidebar is not drawn when its three slots are None). The boxes are the ones
of the layout rules (sidebar_panel, topbar_panel, bottombar_panel: gap, margin, rounding, outline and its parts
outline_width, outline_color, outline_shown, sheet, see Context.set_layout): the sidebar is the region
`sidebar`, `bodytopbar` the region `topbar` and `bodybottombar` the region `bottombar`; the bars of the sidebar
(`sidetopbar`, `sidebottombar`) are inside its box and have no box of their own. All of them can be changed at
any frame (Context.set_layout(merge=True, sidebar=dict(...)) or the tokens `layout.<region>.*`).

A slot is a function, or a list (or tuple) of functions drawn one after another in the same ui (in a row for a
bar). A bar slot (`sidetopbar`, `sidebottombar`, `bodytopbar`, `bodybottombar`) may also be a dict
`{"left": f, "center": g, "right": h}`, drawn as a macbar, whose values are functions or lists of functions too. The four bars are `shell.bar_height` high (40). The
background of the two top bars moves the window and a double click zooms it (on macOS as the settings of the
system say); the widgets keep their clicks.

The body is a Dock: give `dock=` (a Dock created once outside update_func; the central view is a
DockPane(..., central=True) of it, which the user can redock around the other panes or merge in tabs), or `body`
a Dock or a function drawn in the central area. `hide_single_tab_bar=True` hides the tab bar of a zone that holds
a single tab (DockPane(..., hide_tab=True) does it for one pane).

The window: with `shell.chrome = "custom"` (the token, or chrome="custom") the app draws the whole window: give
chrome="custom" to run_native too, which makes the window transparent and removes the title bar of the system. On
macOS the window buttons of the system stay (fullsize_content) and their room is kept at the left of the first top
bar (the one of the sidebar, or the one of the body when the sidebar is hidden); elsewhere macshell draws them
there (window_controls) and the edges of the window resize it (Windows). With run_native(fullsize_content=True)
on macOS the room of the buttons is kept too.

**Args**

- sidetopbar, sidebody, sidebottombar (Callable[[], None] | dict): the slots of the sidebar
- bodytopbar, body, bodybottombar (Callable[[], None] | dict | Dock): the slots of the body column

**Keyword args**

- `dock` (Dock): the body. Default is `body`
- `hide_single_tab_bar` (bool): sets the option of the dock, see Dock. Default leaves the dock as it is
- `sidebar_shown` (Bool): the sidebar is shown when sidebar_shown.value is True (a toggle button sets it). Default is always shown
- `sidebar_width` (float): the width of the sidebar the first time. Default is 240
- sidebar_min, sidebar_max (float): the narrowest and the widest the user can make it. Default is 180 and 480
- `sidebar_resizable` (bool): the right edge of the sidebar resizes it. Default is True
- `id` (str): the prefix of the ids of the panels, for two shells in one app (windows). Default is "macshell"
- chrome, controls_offset, controls_size, controls_gap, background, bar_height, tint, opacity, blur, luminance, contrast, saturation, transparency, window_shadow: the values of the shell the app gives (its defaults). A value is looked up in this order: the values of the user (Context.set_shell, given back by macshell_restore), then this call, then the rules (Context.set_layout(shell=dict(...))), then the style tokens `shell.*` (see Context.set_style_tokens, Context.load_style_sheet), then the defaults. Context.shell_values() gives the values resolved:
- - chrome (str): "system" (the frame of the system) or "custom" (the app draws the window)
- - controls_offset (tuple[float, float]): moves the window buttons (close, minimize, zoom) by (x, y): on macOS the buttons of the system, elsewhere the ones macshell draws. Default is (0, 0)
- - controls_size (float), controls_gap (float): the diameter of the drawn buttons (12) and the space between two buttons (8; on macOS the system buttons keep their spacing unless it is given)
- - background (str): "backdrop" (the native effect of the platform: liquid glass on macOS 26, vibrancy on an older macOS, mica on Windows), the name of a backdrop (see Backdrop: "vibrancy", "acrylic"...), the path of a picture, or "none". A backdrop needs a transparent window (chrome="custom", transparent=True or a backdrop in run_native)
- - bar_height (float): the height of the four bars. Default is 40
- - tint (color | tuple[color, color]): a color laid over the whole window under the content, the glass tint; a pair is (light, dark)
- - opacity (float): the opacity of the picture of the background, 0 to 1. Default is 1
- - blur (float): the blur of the picture, or of what is behind the window for a backdrop (macOS)
- - luminance, contrast, saturation (float | tuple[float, float]): the filters of the picture (the ones of Context.set_backdrop_image); contrast and saturation also act on what is behind a backdrop (macOS). A pair is (light, dark)
- - window_shadow (bool): the shadow the system draws around the window (macOS). False for none. Default is True
- - transparency (float): how much of the sheet of the boxes lets the background through, 0 (the opacity of the rules) to 1 (clear). Default is 0

What changes the window (the backdrop, the picture, the filters) is applied when it changes, not at every frame.

An almost transparent window (the desktop seen through it, the boxes drawn over it) needs these three values
**together, in a style sheet or in the call:**

```python
"shell.background": "none",
"shell.effect.tint": "#00000001",
"shell.window_shadow": false,
```

`"none"` removes the native effect and the picture. A tint of `#00000001` (alpha 1 of 255) and not `#00000000`:
with an alpha of 0 there is no tint at all, with an alpha of 1 the tint is laid over the whole surface, which stays
clear to the eye. `window_shadow` false is needed with that tint: the system draws the shadow and the dark edge of
the window from the pixels that are not clear, so a tint of any alpha over the whole window gives the shadow and
the edge of an opaque window when the shadow is not turned off (macOS).

What the user changes (a background, a tint, a slider of blur) goes to Context.set_shell(...), not to this call:
those values are the user's, they win over the call and are kept between runs. The keyword args of this call
are what the app wants when the user chose nothing. A picture that cannot be shown is told by
Context.shell_values()["error"].

Keeping it between runs (run_native(..., persist_id=...)): the width of the sidebar is kept by egui on its own;
macshell_state(dock) gives the width, the layout of the dock and the values of the user, to put in
ctx.save_state(), and macshell_restore(saved, dock, panes=all_panes) gives them back on the first frame.

**Example:**

```python
files = DockPane("Files", files_ui, central=True, hide_tab=True)
all_panes = [files, DockPane("Info", info_ui, closable=True)]
dock = Dock(DockContainer("horizontal", all_panes))
shown = Bool(True)

def update_func(ctx):
    if not started:
        macshell_restore((ctx.load_state() or {}).get("shell"), dock, panes=all_panes)
    macshell(
        sidetopbar=lambda: label(""),
        sidebody=lambda: sidebar_section("Favoris", favorites_ui),
        sidebottombar={"left": lambda: small("12 Go libres")},
        bodytopbar={"left": [back_button, forward_button], "center": lambda: strong("Documents"), "right": search_field},
        dock=dock,
        hide_single_tab_bar=True,
        sidebar_shown=shown,
        background="backdrop",
        transparency=0.3,
    )
    ctx.save_state({"shell": macshell_state(dock)})

run_native("App", update_func, chrome="custom", persist_id="me.app")
```


## `macbar(left=None, center=None, right=None, **kwargs)`

A bar of three slots that takes the width of the ui: `left` at the left, `center` in the middle of the bar
whatever the widths of the two others (pushed aside only when it would cover one of them, cut when there is not
room enough), `right` against the right edge. The widgets of a slot are put in a row, centered in the height of
the bar. In a top bar (in the top bars of macshell, or alone in a topbar_panel near the top of the window) every
place of the bar that no widget covers moves the window, and a double click zooms it like the title bar of the
system (on macOS what the settings of the system say: zoom, minimize or nothing).

A slot is a function, or a list (or tuple) of functions drawn one after another in its row.

**Args**

- `left` (Callable[[], None] | list[Callable[[], None]]): draws the left slot. Default is none
- `center` (Callable[[], None] | list[Callable[[], None]]): draws the centered slot, a title for example. Default is none
- `right` (Callable[[], None] | list[Callable[[], None]]): draws the right slot. Default is none

**Keyword args**

- `height` (float): the height of the bar. Default is the height left in the ui when it is the one of a bar (80 at most, as in a topbar_panel(exact_size=...) or a bar of macshell), else the height of a row
- `spacing` (float): the space between the slots. Default is the item spacing
- `margin` (float): the space at the left and at the right of the bar. Default is 0
- `drag` (bool): the background moves the window. Default is True when the top of the bar is near the top of the window (48 points at most), else False
- `id` (str): an id for the bar, when two bars are drawn in the same ui. Default is from the place of the bar

**Example:**

```python
def toolbar():
    macbar(
        left=[lambda: button_clicked("Back"), lambda: button_clicked("Forward")],
        center=lambda: strong("Documents"),
        right=lambda: text_edit_singleline(search),
    )

def update_func(ctx):
    topbar_panel(toolbar, exact_size=40)
```


## `macshell_state(dock=None)`

What macshell keeps between two runs, to give to ctx.save_state(): the width of the sidebar, the layout of the
dock (dock.save()), the values of the user (Context.set_shell: the background, the tint, the filters... the user
chose) and the background the shell shows. Give it back with macshell_restore on the first frame.

The keyword args of macshell and the tokens of a style sheet are not saved: they are the app's and it gives them
again at the next run. Only what went through Context.set_shell is the user's.

The layout of the dock names its panes by their titles; a pane the user closed is not in it (see the `panes`
of macshell_restore).

**Args**

- `dock` (Dock): the dock of the body. Default is none: no layout in the state

**Returns**

- `dict`: {"sidebar_width": float | None, "dock": dict | None, "values": dict (the keyword args of Context.set_shell), "background": str | None (the background shown, for information)}

**Example:**

```python
ctx.save_state({"shell": macshell_state(dock), "theme": theme.value})
```


## `macshell_restore(state, dock=None, panes=None)`

Gives back what macshell_state kept: the width of the sidebar (at the next macshell), the layout of the dock
(dock.load(layout, panes=panes)) and the values of the user (they replace the ones of Context.set_shell). The
values of the user come before the keyword args of macshell, so a restored background wins over the one the app
passes at every frame; Context.shell_values() gives them back (its "user" dict) to set the widgets of the app. A
state that is None, damaged or from an older version is ignored; its "background" (the one shown) is not given
back, only its "values".

`panes` is for the dock: the saved layout names its panes by their titles and is rebuilt from the panes of the
dock as it is now plus the ones of `panes`; a pane of the layout found in neither is left out. Give the panes the
app can add to the dock later (dock.add_pane), the ones that are not in the Dock it creates at startup: without
them, a pane the user had opened is lost at the next run. A pane the user had closed is not in the layout, so it
is closed after the restore too (the app brings it back with dock.add_pane). Giving every pane of the app (a
DockPane list made once, like the dock) is the simple way.

**Args**

- `state` (dict | None): what macshell_state returned
- `dock` (Dock): the dock of the body. Default is none
- `panes` (list[DockPane]): the panes the layout may use besides the ones of the dock, see Dock.load. Default is none: only the panes of the dock

**Returns**

- `bool`: the layout of the dock was applied

**Example:**

```python
if not started.value:
    macshell_restore((ctx.load_state() or {}).get("shell"), dock, panes=all_panes)
    started.value = True
```


## `Context.set_shell(**kwargs)`

Sets the values of the shell chosen by the user (a background, a tint, a blur picked in the settings of the
app): they come before the keyword args of `macshell` (the app's defaults, given at every frame), the rules
(`set_layout(shell=...)`) and the tokens `shell.*`. They are kept by `macshell_state` and given back by
`macshell_restore`. The given values are merged with the ones set before; a value None forgets it (the
call of macshell, the rules or the tokens give it again). Call it when the user changes a value, not at every
frame (it is cheap, though: the window is changed only when the values change).

**Keyword args**

- `reset` (bool): forgets all the values of the user first, e.g. to let a style sheet give them. Default is False
- chrome, controls_offset, controls_size, controls_gap, background, bar_height, tint, opacity, blur, luminance, contrast, saturation, transparency: the values, the keyword args of macshell

**Example:**

```python
if slider_float(blur, 0.0, 40.0, "Flou"):
    ctx.set_shell(blur=blur.value)
if button_clicked("Valeurs par défaut"):
    ctx.set_shell(reset=True)
```


## `Context.shell_values(**kwargs)`

The values the shell shows, resolved: the values of the user (`set_shell`), then the keyword args of the last
call of `macshell`, then the rules, the tokens `shell.*` and the defaults. Use it to set the widgets of a
settings pane after `macshell_restore`, and to show why a picture cannot be the background.

**Keyword args**

- `dark` (bool): the values of the dark theme (True) or of the light one (False). Default is the theme in use

**Returns**

- `dict`: chrome (str), controls_offset (tuple), controls_size, controls_gap, bar_height, opacity, blur, luminance, contrast, saturation, transparency (float), background (str: a backdrop name, the path of a picture, or "none"), background_kind ("backdrop", "image" or "none"), tint (str "#rrggbbaa" or None), error (str or None: the picture of the background cannot be read or its file does not exist; the error of `backdrop_image_error` for the picture of the shell) and user (dict: the values of `set_shell`, the keyword args to give back)

**Example:**

```python
values = ctx.shell_values()
if values["error"]:
    label("Image: " + values["error"])
```
