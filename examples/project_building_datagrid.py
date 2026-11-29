"""Exemple de DataGrid pour une arborescence Projet > Bâtiment > Niveau > Espace.

Lancer avec : python examples/project_building_datagrid.py
"""

from pyegui import *


SPACE_TYPES = ["T1", "T2", "T3"]
NODES = {}
next_id = 1


def add_node(kind, parent, name, space_types=None, private=False, pmr=False):
    global next_id
    node_id = f"node-{next_id}"
    next_id += 1
    NODES[node_id] = {
        "kind": kind,
        "parent": parent,
        "name": name,
        "space_types": list(space_types or []),
        "private": Bool(private),
        "pmr": Bool(pmr),
    }
    return node_id


def seed_tree():
    project = add_node("project", None, "Résidence des Tilleuls")
    building = add_node("building", project, "Bâtiment A")
    level = add_node("level", building, "Rez-de-chaussée")
    add_node("space", level, "Logement 001", ["T2"], private=True)
    add_node("space", level, "Logement 002", ["T2", "T3"], private=True, pmr=True)

    building = add_node("building", project, "Bâtiment B")
    level = add_node("level", building, "Niveau 1")
    add_node("space", level, "Logement 101", ["T1"], private=True)
    return project


ROOT_PROJECT = seed_tree()
GRID = DataGrid(
    [
        dict(key="name", title="Projet / bâtiment / niveau / espace", width=300, editable=True),
        dict(key="space_type", title="Type", type="choice", width=120, custom=True),
        dict(key="private", title="Privé", type="choice", width=80, custom=True),
        dict(key="pmr", title="PMR", type="choice", width=70, custom=True),
    ],
    id="project-building-tree",
)
GRID.expanded = [
    node_id
    for node_id, node in NODES.items()
    if node["kind"] in ("project", "building", "level")
]
GRID.selected = [ROOT_PROJECT]


def grid_rows():
    rows = []
    for node_id, node in NODES.items():
        is_space = node["kind"] == "space"
        rows.append(
            {
                "id": node_id,
                "parent": node["parent"],
                "cells": {
                    "name": node["name"],
                    "space_type": ", ".join(node["space_types"]) if is_space else "",
                    "private": "Oui" if is_space and node["private"].value else "Non" if is_space else "",
                    "pmr": "Oui" if is_space and node["pmr"].value else "Non" if is_space else "",
                },
            }
        )
    return rows


def draw_custom_cell(node_id, column):
    node = NODES.get(node_id)
    if node is None or node["kind"] != "space":
        label("")
        return

    if column == "space_type":
        change = choice_edit(
            SPACE_TYPES,
            node["space_types"],
            multiple=True,
            open=True,
            id=f"space-type-{node_id}",
            add_hint="Nouveau type",
            flat=True,
        )
        if change is None:
            return
        if change[0] == "choose":
            node["space_types"] = change[1]
        elif change[0] == "clear":
            node["space_types"] = []
        elif change[0] == "add_option":
            value = change[1].strip()
            if value:
                existing = next((option for option in SPACE_TYPES if option.casefold() == value.casefold()), None)
                if existing is None:
                    SPACE_TYPES.append(value)
                    existing = value
                if existing not in node["space_types"]:
                    node["space_types"].append(existing)
    elif column == "private":
        checkbox(node["private"], "")
    elif column == "pmr":
        checkbox(node["pmr"], "")


def selected_node():
    selected = GRID.selected
    return NODES.get(selected[-1]) if selected else None


def remove_branch(node_id):
    children = [
        child_id
        for child_id, node in NODES.items()
        if node["parent"] == node_id
    ]
    for child_id in children:
        remove_branch(child_id)
    NODES.pop(node_id, None)


def toolbar():
    selected_id = GRID.selected[-1] if GRID.selected else None
    node = selected_node()

    if button_clicked("Ajouter un projet"):
        project_id = add_node("project", None, f"Nouveau projet {next_id}")
        GRID.selected = [project_id]
        GRID.expand(project_id)

    if node and node["kind"] == "project":
        if button_clicked("Ajouter un bâtiment"):
            building_id = add_node("building", selected_id, f"Nouveau bâtiment {next_id}")
            GRID.expand(selected_id)
            GRID.selected = [building_id]
    elif node and node["kind"] == "building":
        if button_clicked("Ajouter un niveau"):
            level_id = add_node("level", selected_id, f"Nouveau niveau {next_id}")
            GRID.expand(selected_id)
            GRID.selected = [level_id]
    elif node and node["kind"] == "level":
        if button_clicked("Ajouter un espace"):
            add_node("space", selected_id, f"Nouveau logement {next_id}")
            GRID.expand(selected_id)

    if node and button_clicked("Supprimer la branche"):
        remove_branch(selected_id)
        GRID.selected = []


def update(ctx):
    heading("Arborescence de projet")
    weak("Sélectionnez un élément pour ajouter son niveau enfant. Le type des espaces accepte plusieurs choix et de nouvelles valeurs.")
    horizontal(toolbar)

    data_grid(GRID, grid_rows(), tree=True, settings=True, cell=draw_custom_cell)

    edit = GRID.take_edited()
    if edit:
        node_id, column, text = edit
        if column == "name" and node_id in NODES:
            NODES[node_id]["name"] = text


run_native(
    "Projets et espaces",
    update,
    inner_width=900,
    inner_height=620,
    persist_id="pyegui.project_building_datagrid",
)
