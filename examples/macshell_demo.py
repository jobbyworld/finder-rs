"""A quick app on `macshell` + `macbar`: test demo and template to copy.

    .venv/bin/python examples/macshell_demo.py

The whole window is drawn by the app (run_native(chrome="custom")): a sidebar (top bar with a title, sections, bottom
bar with a settings button) and a body (top bar of three slots, a Dock with four panes, bottom bar with a status).
The "Fond" pane tries the shell values live (ctx.set_shell: background, tint, opacity, blur, filters, transparency,
place of the window buttons) with a combo of the style sheets (default: macshell_finder). The width of
the sidebar, the layout of the dock and the choices of "Fond" (macshell_state) come back at the
next run (persist_id). Written for macOS first; the same code runs elsewhere (the buttons are then drawn by macshell).
"""

import json
import os
import sys
from functools import lru_cache
from pathlib import Path

from pyegui import (
    Bool,
    Dock,
    DockContainer,
    DockPane,
    Float,
    Int,
    RGBA,
    Str,
    button_clicked,
    checkbox,
    combo_box,
    color_edit_button_rgba,
    heading,
    label,
    macbar,
    macshell,
    macshell_restore,
    macshell_state,
    run_native,
    separator,
    sidebar_section,
    slider_float,
    small,
    strong,
    text_edit_singleline,
    weak,
    window,
)

SHEETS_DIR = Path(__file__).resolve().parent / "style_sheets"
DEFAULT_SHEET = "macshell_finder"  # finder.json + shell.* and layout.<region>.* tokens ("finder" stays selectable)

# ---- state: created once, outside update_func (rule 2) ----

# What the app wants when the user chose nothing: the keyword args of macshell (given at every frame). What the user
# changes in "Fond" goes to ctx.set_shell and is kept by macshell_state, so it is not in the snapshot of the app.
APP_DEFAULTS = dict(
    background="backdrop",
    tint="#3366e600",
    opacity=1.0,
    blur=0.0,
    luminance=1.0,
    contrast=1.0,
    saturation=1.0,
    transparency=0.3,
    controls_offset=(0.0, 0.0),
)
MODES = ["backdrop", "image", "none"]
mode = Int(0)
# the picture proposed in the field of "Image" (the reference picture of the author; any path can be typed)
REFERENCE_IMAGE = "/Users/ubiqus/Pictures/one-piece-season-2-3840x2160-23673.jpg"
image_typed, image_applied = Str(REFERENCE_IMAGE if os.path.exists(REFERENCE_IMAGE) else ""), Str("")
tint = RGBA(0.2, 0.4, 0.9, 0.0)
FLOATS = ("opacity", "blur", "luminance", "contrast", "saturation", "transparency")
vals = {k: Float(APP_DEFAULTS[k]) for k in FLOATS}
offset = {"x": Float(0.0), "y": Float(0.0)}
REGIONS = ["sidebar", "topbar", "bottombar"]
box = {  # per region: the holders of the margin, the outline and the rounding
    r: dict(margin=Float(8.0), width=Float(1.0), rounding=Float(12.0), color=RGBA(0.5, 0.5, 0.5, 0.27), shown=Bool(True))
    for r in REGIONS
}
# sheet (background) of each box, and the dock: margin around it, gap between the panes, outline of a pane to its content
sheet_color = {r: RGBA(0.5, 0.5, 0.5, 0.0) for r in REGIONS + ["dock"]}
sheet_given = {r: False for r in REGIONS + ["dock"]}  # a sheet comes from the rules or the tokens (else the theme decides)
dock_vals = dict(margin=Float(8.0), gap=Float(4.0), inner_margin=Float(8.0))
user_layout = {r: {} for r in REGIONS + ["dock"]}  # what the user changed (the app's own: kept in the snapshot, given to set_layout)
theme = Int(2)  # 0 light, 1 dark, 2 system

SHEETS = sorted(f[:-5] for f in os.listdir(SHEETS_DIR) if f.endswith(".json"))
sheet = Int(SHEETS.index(DEFAULT_SHEET) if DEFAULT_SHEET in SHEETS else 0)

sidebar_shown = Bool(True)
settings_open = Bool(False)
section_open = {"Favoris": Bool(True), "Réglages": Bool(True)}
started = Bool(False)
selected = Str("Accueil")
notes = Str("Notes libres.\nCe panneau est un pane du Dock: glissez son onglet.")
log = []  # lines of the "Journal" pane
status = Str("Prêt")
save_name = Str(DEFAULT_SHEET)  # the sheet "Enregistrer dans la feuille" writes to
context = [None]  # the Context, for the panes that call ctx.set_shell
clear_bg = [False]  # the layout background is clear (a picture is the background)
resync = [True]  # the holders of "Fond" are filled from ctx.shell_values() after the next macshell call
restyle = [False]  # asks for apply_theme on the next frame


def say(text):
    status.value = text
    log.append(text)
    del log[:-200]


# ---- the style sheet and the values of "Fond" ----


def sheet_path():
    return SHEETS_DIR / (SHEETS[sheet.value] + ".json")


@lru_cache(maxsize=None)
def gives_shell(name):
    """the sheet has shell.* tokens: then the app does not pass its defaults, they would come before the tokens"""
    try:
        data = json.loads((SHEETS_DIR / (name + ".json")).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return False
    return any(str(k).startswith("shell.") for w in ("light", "dark") for k in (data.get(w) or {}))


def apply_theme(ctx):
    """on the first frame and when the user changes the theme or the sheet (ctx.set_* are not called at every frame).
    load_style_sheet forgets the tokens of the previous sheet, so the sheets do not add up: the values of the shell
    come from the user (set_shell), then from the call of macshell, then from the tokens of this one sheet."""
    (ctx.set_light_theme, ctx.set_dark_theme, ctx.set_system_theme)[theme.value]()
    ctx.reset_style()
    try:
        unknown = ctx.load_style_sheet(str(sheet_path()))
    except (OSError, ValueError) as e:
        say(f"Feuille: {e}")
        return
    if unknown:
        say("Jetons inconnus: " + ", ".join(unknown[:3]))


def set_rgba(holder, text):
    if text and text.startswith("#") and len(text) in (7, 9):
        text = text.ljust(9, "f")
        holder.r, holder.g, holder.b, holder.a = (int(text[i : i + 2], 16) / 255 for i in (1, 3, 5, 7))


def fill_from_layout(ctx):
    """the holders of the regions from the layout values drawn now (rules, then tokens of the sheet, then defaults)"""
    for r in REGIONS:
        v, h = ctx.layout_values(r), box[r]
        m = v.get("margin")
        h["margin"].value = float(max(m) if m else v.get("gap", 8.0))
        h["width"].value = float(v["outline_width"])
        h["rounding"].value = float(v["rounding"])
        h["shown"].value = bool(v["outline_shown"])
        set_rgba(h["color"], v["outline_color"])
        fill_sheet(r, v)
    v = ctx.layout_values("dock")
    m = v.get("margin")
    dock_vals["margin"].value = float(max(m) if m else v.get("gap", 8.0))
    dock_vals["gap"].value = float(v.get("gap", 4.0))
    dock_vals["inner_margin"].value = float(v.get("inner_margin", 8.0))
    fill_sheet("dock", v)


def fill_sheet(r, v):
    """the sheet picker of a region: the color given, or transparent when the theme decides"""
    sheet_given[r] = bool(v.get("sheet"))
    if sheet_given[r]:
        set_rgba(sheet_color[r], v["sheet"])
    else:
        sheet_color[r].a = 0.0


def apply_layout(ctx):
    """gives the rules of the user to the layout (on the first frame, after a restore)"""
    rules = {r: dict(v) for r, v in user_layout.items() if v}
    if rules:
        ctx.set_layout(merge=True, **rules)


def forget_layout(ctx):
    """a new sheet or a reset: the tokens of the sheet give the layout again"""
    ctx.set_layout(merge=True, **{r: None for r in REGIONS + ["dock"]})
    for v in user_layout.values():
        v.clear()


def set_region(ctx, r, **values):
    user_layout[r].update(values)
    ctx.set_layout(merge=True, **{r: values})


def fill_from_shell(ctx):
    """the holders of "Fond" from the values the shell shows (after macshell_restore, a new sheet or a reset)"""
    v = ctx.shell_values()
    mode.value = {"backdrop": 0, "image": 1, "none": 2}.get(v["background_kind"], 0)
    if mode.value == 1:
        image_applied.value = image_typed.value = v["background"]
    t = v["tint"]
    if t:
        tint.r, tint.g, tint.b, tint.a = (int(t[i : i + 2], 16) / 255 for i in (1, 3, 5, 7))
    else:
        tint.a = 0.0
    for k in FLOATS:
        vals[k].value = float(v[k])
    offset["x"].value, offset["y"].value = (float(x) for x in v["controls_offset"])
    fill_from_layout(ctx)


def hex_of(c):
    return "#%02x%02x%02x%02x" % tuple(round(max(0.0, min(1.0, x)) * 255) for x in (c.r, c.g, c.b, c.a))


def snapshot():
    """what is the app's own; the values of "Fond" are kept by macshell_state"""
    return {
        "theme": theme.value,
        "sheet": SHEETS[sheet.value],
        "sections": {k: v.value for k, v in section_open.items()},
        "selected": selected.value,
        "notes": notes.value,
        "layout": {r: dict(v) for r, v in user_layout.items()},  # the rules of the regions, given to set_layout at start
    }


def restore(saved):
    if not isinstance(saved, dict):
        return
    try:
        theme.value = int(saved.get("theme", theme.value)) % 3
        if saved.get("sheet") in SHEETS:
            sheet.value = SHEETS.index(saved["sheet"])
        for k, v in (saved.get("sections") or {}).items():
            if k in section_open:
                section_open[k].value = bool(v)
        selected.value = str(saved.get("selected", selected.value))
        notes.value = str(saved.get("notes", notes.value))
        for r, v in (saved.get("layout") or {}).items():
            if r in user_layout and isinstance(v, dict):
                user_layout[r] = {k: v[k] for k in ("margin", "outline_width", "rounding", "outline_color", "outline_shown", "sheet", "gap", "inner_margin") if k in v}
    except (TypeError, ValueError):
        pass  # a damaged state is ignored


# ---- the slots of the shell ----

ENTRIES = ["Accueil", "Projets", "Archives", "Corbeille"]


def favorites():
    for name in ENTRIES:
        if button_clicked(("▸ " if name == selected.value else "   ") + name, frame=False):
            selected.value = name
            say(f"Sélection: {name}")


def reglages_section():
    checkbox(sidebar_shown, "Barre latérale visible")
    if button_clicked("Fond…"):
        show_pane("Fond")


def sidebody():
    for title, ui in (("Favoris", favorites), ("Réglages", reglages_section)):
        sidebar_section(title, ui, open=section_open[title])


def flip(holder):
    holder.value = not holder.value


# ---- the panes of the dock ----


def view_ui():
    heading(selected.value)
    label("La vue centrale est un pane du Dock (central=True, hide_tab=True): sans onglet tant qu'elle est seule.")
    label("Faites glisser l'onglet d'un autre pane au bord de cette zone pour le redocker.")
    separator()
    if button_clicked("Écrire dans le journal"):
        say(f"Clic sur {selected.value}")


def notes_ui():
    text_edit_singleline(notes)


def log_ui():
    for line in reversed(log[-50:]):
        label(line)


def _state(holder):
    return (holder.r, holder.g, holder.b, holder.a) if hasattr(holder, "r") else holder.value


def edited(widget, holder, *args):
    """True when the widget changed the holder: slider_float, checkbox, combo_box and color_edit_button_rgba return None.
    The color picker gives back a color a little off (premultiplied alpha: the red, green and blue are lost at
    alpha 0, the others drift by one level): that is not an edit, the holder keeps its value (else the app would
    write the user's value over the style sheet at every start)"""
    before = _state(holder)
    widget(holder, *args)
    after = _state(holder)
    if after == before:
        return False
    if hasattr(holder, "r"):
        if (before[3] < 1 / 255 and after[3] < 1 / 255) or max(abs(x - y) for x, y in zip(before, after)) < 3 / 255:
            holder.r, holder.g, holder.b, holder.a = before
            return False
    return True


def save_to_sheet(ctx):
    """writes the values shown now (shell and the three regions) as tokens in the light or dark dict of the sheet,
    keeps every other key, then loads the sheet again so that it gives the values"""
    name = save_name.value.strip().removesuffix(".json") or DEFAULT_SHEET
    if name == "finder":  # finder.json is read by finder.py and finder-rs
        name = "macshell_finder"
    if "/" in name or "\\" in name or name.startswith("."):
        say("Nom de feuille invalide: " + name)
        return
    side = "dark" if ctx.is_dark_theme else "light"
    path = SHEETS_DIR / (name + ".json")
    try:
        data = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {"name": name}
        v = ctx.shell_values()
        tokens = data.setdefault(side, {})
        tokens["shell.background"] = v["background"] if v["background_kind"] == "image" else v["background_kind"]
        tokens["shell.effect.tint"] = v["tint"] or "#00000000"
        for k in FLOATS:
            tokens["shell.effect." + k] = float(v[k])
        tokens["shell.controls.offset"] = [float(x) for x in v["controls_offset"]]
        for r in REGIONS:
            lv = ctx.layout_values(r)
            m = lv.get("margin")
            tokens[f"layout.{r}.margin"] = float(max(m) if m else lv.get("gap", 8.0))
            tokens[f"layout.{r}.outline_width"] = float(lv["outline_width"])
            tokens[f"layout.{r}.outline_color"] = lv["outline_color"]
            tokens[f"layout.{r}.outline_shown"] = bool(lv["outline_shown"])
            tokens[f"layout.{r}.rounding"] = float(lv["rounding"])
            if lv.get("sheet"):
                tokens[f"layout.{r}.sheet"] = lv["sheet"]
            else:
                tokens.pop(f"layout.{r}.sheet", None)  # reset to the default: no stale color left in the file
        dv = ctx.layout_values("dock")
        tokens["layout.dock.gap"] = float(dv.get("gap", 4.0))
        tokens["layout.dock.inner_margin"] = float(dv.get("inner_margin", 8.0))
        m = dv.get("margin")
        tokens["layout.dock.margin"] = float(max(m) if m else dv.get("gap", 8.0))
        if dv.get("sheet"):
            tokens["layout.dock.sheet"] = dv["sheet"]
        else:
            tokens.pop("layout.dock.sheet", None)
        # what is not a color, an effect or a background of the theme (the shape of the boxes, the offset of the window
        # buttons) is the same in both themes: write it to the other one too, else it is lost when the
        # app starts with that theme
        other = data.setdefault("light" if side == "dark" else "dark", {})
        shared = ("shell.controls.offset", "layout.dock.margin", "layout.dock.gap", "layout.dock.inner_margin")
        for key, value in tokens.items():
            if key in shared or key.endswith((".margin", ".outline_width", ".outline_shown", ".rounding")):
                other[key] = value
        tmp = path.with_name(path.name + ".tmp")
        tmp.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        os.replace(tmp, path)
    except (OSError, ValueError, KeyError) as e:
        say(f"Enregistrement impossible: {e}")
        return
    gives_shell.cache_clear()
    if name not in SHEETS:
        SHEETS.append(name)
        SHEETS.sort()
    sheet.value = SHEETS.index(name)
    save_name.value = name
    ctx.set_shell(reset=True)
    forget_layout(ctx)
    restyle[0] = resync[0] = True
    say(f"Feuille enregistrée: {name}.json (fond, teinte, effets et couleurs: {side}; formes et décalage: clair et sombre)")


def fond_ui():
    ctx = context[0]
    strong("Boutons de la fenêtre (décalage)")
    moved = edited(slider_float, offset["x"], -20.0, 40.0, "x")
    moved = edited(slider_float, offset["y"], -10.0, 20.0, "y") or moved
    if moved:
        ctx.set_shell(controls_offset=(offset["x"].value, offset["y"].value))
    separator()
    strong("Fond de la fenêtre")
    if edited(combo_box, sheet, list(range(len(SHEETS))), SHEETS, "Feuille de style"):
        if gives_shell(SHEETS[sheet.value]):
            ctx.set_shell(reset=True)  # the sheet gives the values of the shell, not the user's older choices
        forget_layout(ctx)
        restyle[0] = resync[0] = True
    if edited(combo_box, mode, [0, 1, 2], ["Matière native (backdrop)", "Image", "Aucun"], "Fond"):
        if mode.value != 1:
            ctx.set_shell(background=MODES[mode.value])
        elif image_applied.value:
            ctx.set_shell(background=image_applied.value)
    if mode.value == 1:
        text_edit_singleline(image_typed)
        if button_clicked("Appliquer l'image"):
            image_applied.value = image_typed.value
            ctx.set_shell(background=image_applied.value or "none")
            say("Image: " + image_applied.value)
        error = ctx.shell_values()["error"]
        if error:
            label("Image: " + error)
    separator()
    label("Teinte (voile sous le contenu)")
    if edited(color_edit_button_rgba, tint):
        ctx.set_shell(tint=hex_of(tint))
    for key, text, lo, hi in (
        ("opacity", "Opacité de l'image", 0.0, 1.0),
        ("blur", "Flou", 0.0, 40.0),
        ("luminance", "Luminance", 0.0, 3.0),
        ("contrast", "Contraste", 0.0, 2.0),
        ("saturation", "Saturation", 0.0, 2.0),
        ("transparency", "Transparence des boîtes", 0.0, 1.0),
    ):
        if edited(slider_float, vals[key], lo, hi, text):
            ctx.set_shell(**{key: vals[key].value})
    separator()
    strong("Boîtes (barre latérale, barre du haut, barre du bas)")
    h = box["sidebar"]  # one set of controls for the three boxes, shown from the values of the sidebar

    def all_boxes(**values):
        for name in REGIONS:
            set_region(ctx, name, **values)

    if edited(slider_float, h["margin"], 0.0, 40.0, "Marge (bord au trait)"):
        all_boxes(margin=h["margin"].value)
    if edited(checkbox, h["shown"], "Trait visible"):
        all_boxes(outline_shown=h["shown"].value)
    if edited(slider_float, h["width"], 0.0, 8.0, "Épaisseur du trait"):
        all_boxes(outline_width=h["width"].value)
    if edited(slider_float, h["rounding"], 0.0, 40.0, "Rayon (arrondi)"):
        all_boxes(rounding=h["rounding"].value)
    label("Couleur du trait")
    if edited(color_edit_button_rgba, h["color"]):
        all_boxes(outline_color=hex_of(h["color"]))
    for names, title in ((["sidebar"], "Fond de la barre latérale"), (["topbar", "bottombar"], "Fond de la barre du haut et du bas")):
        key = names[0]  # the picker shows the first one
        label(title)
        if edited(color_edit_button_rgba, sheet_color[key]):
            sheet_given[key] = True
            for name in names:
                set_region(ctx, name, sheet=hex_of(sheet_color[key]))
        if sheet_given[key] and button_clicked("défaut", frame=False):
            for name in names:
                set_region(ctx, name, sheet=None)
                user_layout[name].pop("sheet", None)
            fill_sheet(key, ctx.layout_values(key))
    separator()
    strong("Dock")
    for key, text, hi in (
        ("margin", "Marge autour du dock", 40.0),
        ("gap", "Écart entre les panes", 20.0),
        ("inner_margin", "Trait du pane au contenu", 30.0),
    ):
        if edited(slider_float, dock_vals[key], 0.0, hi, text):
            set_region(ctx, "dock", **{key: dock_vals[key].value})
    label("Contenu du dock (feuille)")
    if edited(color_edit_button_rgba, sheet_color["dock"]):
        sheet_given["dock"] = True
        set_region(ctx, "dock", sheet=hex_of(sheet_color["dock"]))
    if sheet_given["dock"] and button_clicked("défaut", frame=False):
        set_region(ctx, "dock", sheet=None)
        user_layout["dock"].pop("sheet", None)
        fill_sheet("dock", ctx.layout_values("dock"))
    separator()
    if edited(combo_box, theme, [0, 1, 2], ["Clair", "Sombre", "Système"], "Thème"):
        restyle[0] = True
    if button_clicked("Valeurs par défaut"):
        ctx.set_shell(reset=True)
        forget_layout(ctx)
        resync[0] = True
    separator()
    strong("Feuille de style")
    label("Nom de la feuille (thème actuel seulement)")
    text_edit_singleline(save_name)
    if button_clicked("Enregistrer dans la feuille"):
        save_to_sheet(ctx)
    label(status.value)


PANES = {
    "Vue": lambda: DockPane("Vue", view_ui, central=True, hide_tab=True),
    "Fond": lambda: DockPane("Fond", fond_ui, closable=True),
    "Notes": lambda: DockPane("Notes", notes_ui, closable=True),
    "Journal": lambda: DockPane("Journal", log_ui, closable=True),
}
all_panes = [make() for make in PANES.values()]
dock = Dock(
    DockContainer(
        "horizontal",
        [
            all_panes[0],
            DockContainer("tabs", all_panes[1:]),
        ],
    ),
    id="macshell-demo",
)


def show_pane(title):
    """brings a pane back when the user closed it"""
    if title not in dock.titles:
        dock.add_pane(PANES[title]())
    dock.set_active(title)


# ---- the window ----


def settings_ui():
    label("Fenêtre de réglages (un window ordinaire sur le shell).")
    checkbox(sidebar_shown, "Barre latérale visible")
    if button_clicked("Fermer"):
        settings_open.value = False


def update_func(ctx):
    context[0] = ctx
    if not started.value:
        saved = ctx.load_state() or {}
        restore(saved.get("app"))
        macshell_restore(saved.get("shell"), dock, panes=all_panes)
        restyle[0] = True
        started.value = True
    if restyle[0]:
        restyle[0] = False
        clear_bg[0] = False
        apply_theme(ctx)
        apply_layout(ctx)
        resync[0] = True
    macshell(
        sidetopbar={"center": lambda: strong("macshell")},  # the window buttons are at the left (room kept)
        sidebody=sidebody,
        sidebottombar={"left": lambda: small("v0.1"), "right": lambda: button_clicked("⚙") and flip(settings_open)},
        bodytopbar={
            "left": [
                lambda: button_clicked("☰") and flip(sidebar_shown),
                lambda: button_clicked("‹") and say("Précédent"),
                lambda: button_clicked("›") and say("Suivant"),
            ],
            "center": lambda: strong(selected.value),
            "right": lambda: button_clicked("Fond") and show_pane("Fond"),
        },
        bodybottombar={"left": lambda: small(status.value), "right": lambda: weak(f"{len(log)} événements")},
        dock=dock,
        hide_single_tab_bar=True,
        sidebar_shown=sidebar_shown,
        sidebar_width=240,
        **({} if gives_shell(SHEETS[sheet.value]) else APP_DEFAULTS),
    )
    # a picture, or the tint, is seen only where nothing is drawn over it: the background of the layout is clear for a
    # picture; with no background at all the tint is blended over the color of the window (an opaque background)
    sv = ctx.shell_values()
    want = None
    if sv["background_kind"] == "image":
        want = (0, 0, 0, 0)
    elif sv["background_kind"] == "none" and sv["tint"]:
        t = [int(sv["tint"][i : i + 2], 16) for i in (1, 3, 5, 7)]
        base = (24, 26, 31) if ctx.is_dark_theme else (249, 249, 255)
        a = t[3] / 255
        want = tuple(round(t[i] * a + base[i] * (1 - a)) for i in range(3)) + (255,)
    if want != clear_bg[0]:
        clear_bg[0] = want
        ctx.set_layout(merge=True, background=want)
    if resync[0]:
        resync[0] = False
        fill_from_shell(ctx)
    window("Réglages", settings_ui, settings_open)
    ctx.save_state({"app": snapshot(), "shell": macshell_state(dock)})


if __name__ == "__main__":
    run_native(
        "macshell demo",
        update_func,
        inner_width=1100,
        inner_height=700,
        chrome="custom",
        fullsize_content=sys.platform == "darwin",
        persist_id="me.pyegui.macshell-demo",
    )
