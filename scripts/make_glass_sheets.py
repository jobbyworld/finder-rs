"""Writes the style sheets glass, glassclear and vibrancy in examples/style_sheets: macshell_full with a native
background (liquid glass, clear liquid glass, vibrancy) and a window that lets it through.

Why the window was opaque with the plain macshell_finder: `colors.window` (the fill under the whole window) is opaque
in the light theme and the sheet of the dock is nearly opaque, so the native background is hidden. Here the fill of
the window is clear, the sheets of the boxes are clear or faint and `shell.effect.transparency` lets the rest through.

    python scripts/make_glass_sheets.py
"""
import json
import os

DIR = os.path.join(os.path.dirname(__file__), "..", "examples", "style_sheets")
BASE = os.path.join(DIR, "macshell_full.json")

VARIANTS = {
    "glass": ("liquid_glass", "Verre liquide (macOS 26): le bureau flouté derrière une fenêtre claire"),
    "glassclear": ("liquid_glass_clear", "Verre liquide clair: à peine flouté, les fenêtres derrière restent lisibles"),
    "vibrancy": ("vibrancy", "Vibrancy (NSVisualEffectView): la matière de la barre latérale de macOS"),
}
CLEAR = {
    "light": {"colors.window": "#f9f9ff00", "layout.dock.sheet": "#ffffff55", "popups.window_fill": "#ffffffe6"},
    "dark": {"colors.window": "#13151d00", "layout.dock.sheet": "#00000040", "popups.window_fill": "#232326f2"},
}

base = json.load(open(BASE, encoding="utf-8"))
for name, (background, description) in VARIANTS.items():
    sheet = {"name": name, "description": description, "opacity": base.get("opacity", 1.0)}
    for theme in ("light", "dark"):
        tokens = dict(base[theme])
        tokens.update(CLEAR[theme])
        for region in ("sidebar", "topbar", "bottombar", "central"):
            tokens[f"layout.{region}.sheet"] = "#00000000"
        tokens.update({
            "shell.background": background,
            "shell.effect.tint": "#00000000",
            "shell.effect.transparency": 0.3,
            "shell.window_shadow": True,
        })
        sheet[theme] = dict(sorted(tokens.items()))
    with open(os.path.join(DIR, name + ".json"), "w", encoding="utf-8") as f:
        json.dump(sheet, f, indent=2, ensure_ascii=False)
        f.write("\n")
    print("written", name)
