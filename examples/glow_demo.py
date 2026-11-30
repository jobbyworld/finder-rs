"""A neon/glow interface demo built with pyegui."""

from pyegui import (
    Bool,
    Float,
    Int,
    Str,
    button_clicked,
    colored_label,
    frame,
    heading,
    horizontal,
    progress,
    run_native,
    scroll_area_vertical,
    slider_float,
    strong,
    switch,
    text_edit_singleline,
    weak,
)


power = Bool(True)
name = Str("Nova")
intensity = Float(72)
mode = Int(0)


def glow_card(title, update_func, cyan=True):
    color = "#67e8f9" if cyan else "#c084fc"
    glow = "#22d3ee66" if cyan else "#a855f766"

    def card():
        strong(title)
        update_func()

    frame(
        card,
        fill=(12, 20, 36, 230),
        stroke=(1.5, color),
        rounding=18,
        inner_margin=16,
        outer_margin=(12, 10, 12, 10),
        shadow=(26, glow),
    )


def glow_button(text, cyan=True, action=None):
    fill = "#0891b2" if cyan else "#7c3aed"
    stroke = "#67e8f9" if cyan else "#c4b5fd"
    glow = "#22d3ee66" if cyan else "#a855f766"

    def button():
        if button_clicked(
            text,
            fill=fill,
            text_color="#ffffff",
            stroke=(1.5, stroke),
            rounding=12,
            min_size=(150, 38),
        ) and action is not None:
            action()

    frame(
        button,
        fill=(fill + "55"),
        stroke=(1, stroke),
        rounding=14,
        inner_margin=3,
        shadow=(18, glow),
    )


def controls_card():
    switch(power, "Neon power")
    colored_label("#67e8f9" if power.value else "#64748b", "SYSTEM ONLINE" if power.value else "SYSTEM OFFLINE")
    text_edit_singleline(name, hint_text="Project name", desired_width=260)
    slider_float(intensity, 0, 100, "Intensity")
    progress(intensity.value / 100)


def actions_card():
    def actions():
        glow_button(
            "Deploy",
            cyan=True,
            action=lambda: colored_label("#4ade80", "DEPLOYED"),
        )
        glow_button(
            "Scan",
            cyan=False,
            action=lambda: setattr(mode, "value", (mode.value + 1) % 3),
        )

    actions()
    weak(["CALIBRATION", "SCANNING", "STANDBY"][mode.value])


def metrics_card():
    def metrics():
        heading("72")
        weak("active nodes")
        progress(0.72)
        colored_label("#4ade80", "Latency  18 ms")

    metrics()


def demo():
    heading("NOVA CONTROL")
    weak("Glow interface / realtime console")

    glow_card("PROJECT", controls_card)

    def middle():
        horizontal(
            lambda: (
                glow_card("ACTIONS", actions_card, cyan=True),
                glow_card("NETWORK", metrics_card, cyan=False),
            )
        )

    middle()

    glow_card(
        "STATUS",
        lambda: colored_label(
            "#67e8f9" if power.value else "#64748b",
            f"{name.value or 'Unnamed'}  /  intensity {intensity.value:.0f}%"
        ),
    )


def update(ctx):
    ctx.set_dark_theme()
    scroll_area_vertical(demo)


if __name__ == "__main__":
    run_native(
        "pyegui Glow Demo",
        update,
        inner_width=560,
        inner_height=760,
    )
