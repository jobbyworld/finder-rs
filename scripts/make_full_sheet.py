"""Writes examples/style_sheets/macshell_full.json: a style sheet with every token of the framework, for both themes.

The values come from macshell_finder.json first, then from the plain style (`Context.style_snapshot`), then from the
defaults of the shell and the regions, so that every key is there to edit in a text editor next to macshell_demo.py
(which reloads the sheet each time the file is saved).

    .venv/bin/python scripts/make_full_sheet.py
"""
import json
import os
import sys

from pyegui import run_native

DIR = os.path.join(os.path.dirname(__file__), "..", "examples", "style_sheets")
BASE = os.path.join(DIR, "macshell_finder.json")
OUT = os.path.join(DIR, "macshell_full.json")
REGIONS = ["sidebar", "topbar", "bottombar", "dock", "central"]


def listed(v):
    return list(v) if isinstance(v, tuple) else v


def flatten(snap):
    out = {}
    for group, content in snap.items():
        if group in ("theme", "fonts", "layout"):
            continue
        if group == "widgets":
            for state, d in content.items():
                for name, value in d.items():
                    out[f"widgets.{state}.{name}"] = listed(value)
        else:
            for name, value in content.items():
                if value is not None and name != "chevron":
                    out[f"{group}.{name}"] = listed(value)
    for name, (size, family) in snap["fonts"].items():
        out[f"fonts.{name}"] = [size, family]
    return out


def defaults(dark):
    d = {
        "shell.background": "backdrop", "shell.bar_height": 40, "shell.chrome": "custom",
        "shell.controls.offset": [0.0, 0.0], "shell.controls.size": 12.0, "shell.controls.gap": 8.0,
        "shell.effect.tint": "#00000000", "shell.effect.opacity": 1.0, "shell.effect.blur": 0.0,
        "shell.effect.luminance": 1.0, "shell.effect.contrast": 1.0, "shell.effect.saturation": 1.0,
        "shell.effect.transparency": 0.3 if dark else 0.0, "shell.window_shadow": True,
        "section.text": "#8e8e93ff", "section.font_size": 11.0, "section.height": 24.0, "section.gap": 6.0,
        "section.uppercase": False, "section.chevron": "hover", "section.chevron_size": 8.0,
        "spacing.button_padding_radius": 0.8, "menu.button_padding_radius": 0.8,
        "popups.dropdown_fill": "#2a2a2eff" if dark else "#fdfdffff",
        "popups.menu_fill": "#2a2a2eff" if dark else "#fdfdffff",
        "popups.tooltip_fill": "#303035ff" if dark else "#ffffffff",
        "popups.window_fill": "#232326ff" if dark else "#ffffffff",
        "layout.gap": 8.0, "layout.inner_margin": 8.0,
    }
    for r in REGIONS:
        d.update({
            f"layout.{r}.margin": 8.0, f"layout.{r}.rounding": 12.0, f"layout.{r}.inner_margin": 8.0,
            f"layout.{r}.outline_width": 1.0, f"layout.{r}.outline_color": "#8080803c",
            f"layout.{r}.outline_shown": True, f"layout.{r}.sheet": "#00000000",
        })
    d["layout.dock.gap"] = 8.0
    return d


def update(ctx):
    base = json.load(open(BASE, encoding="utf-8"))
    sheet = {"name": "macshell_full", "description": "Toutes les clés: à éditer à côté de macshell_demo.py (rechargée à chaque enregistrement)", "opacity": base.get("opacity", 1.0)}
    for theme in ("light", "dark"):
        ctx.reset_style()
        tokens = flatten(ctx.style_snapshot(theme))
        tokens.update(defaults(theme == "dark"))
        tokens.update(base.get(theme, {}))
        sheet[theme] = dict(sorted(tokens.items()))
    json.dump(sheet, open(OUT, "w", encoding="utf-8"), indent=2, ensure_ascii=False)
    open(OUT, "a").write("\n")
    ctx.reset_style()
    unknown = ctx.load_style_sheet(OUT)
    print({t: len(sheet[t]) for t in ("light", "dark")}, "unknown:", unknown)
    sys.stdout.flush()
    os._exit(0)


run_native("sheet", update, inner_width=200, inner_height=100)
