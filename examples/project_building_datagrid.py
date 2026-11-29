"""Exemple de DataGrid pour une arborescence Projet > Bâtiment > Niveau > Espace.

Lancer avec : python examples/project_building_datagrid.py
"""

from pyegui import *
from pathlib import Path


SPACE_TYPES = ["T1", "T2", "T3", "T4", "T5", "T6", "Duplex", "Hall", "Escalier", "Ascenseur"]
TREE_INDENT = 16.0
DUPLICATE_ICON = (Path(__file__).resolve().parent / "icons" / "duplicate.svg").as_uri()
NODES = {}
CHILDREN = {None: []}
PENDING_DROP = []
next_id = 1
SEARCH = Str("")
search_state = {"active": False, "expanded": []}


def room_count(node_id):
    return sum(
        1 if NODES[child_id]["kind"] == "room" else room_count(child_id)
        for child_id in CHILDREN[node_id]
    )


def house_type(node_id):
    count = room_count(node_id)
    return f"T{count}" if count else ""


def refresh_house_type(node_id):
    while node_id is not None:
        if NODES[node_id]["kind"] == "house":
            type_name = house_type(node_id)
            NODES[node_id]["space_types"][:] = [type_name] if type_name else []
            return
        node_id = NODES[node_id]["parent"]


def add_node(
    kind,
    parent,
    name,
    space_types=None,
    private=False,
    pmr=False,
    shared_state=None,
    duplicate=False,
):
    global next_id
    node_id = f"node-{next_id}"
    next_id += 1
    state = shared_state
    if state is None:
        state = {
            "entity_id": node_id,
            "space_types": list(space_types or []),
            "private": Bool(private),
            "pmr": Bool(pmr),
            "selected": Bool(False),
        }
    NODES[node_id] = {
        "kind": kind,
        "parent": parent,
        "name": name,
        "entity_id": state["entity_id"],
        "space_types": state["space_types"],
        "private": state["private"],
        "pmr": state["pmr"],
        "selected": state["selected"],
        "icon": DUPLICATE_ICON if duplicate else None,
    }
    CHILDREN.setdefault(parent, []).append(node_id)
    CHILDREN[node_id] = []
    if kind == "room":
        refresh_house_type(parent)
    return node_id


def seed_tree():
    root_project = add_node("project", None, "Résidence des Tilleuls")
    project = root_project
    building = add_node("building", project, "Bâtiment A")
    level = add_node("level", building, "Rez-de-chaussée")
    add_node("space", level, "Logement 001", ["T2"], private=True)
    add_node("space", level, "Logement 002", ["T2", "T3"], private=True, pmr=True)

    building = add_node("building", project, "Bâtiment B")
    level = add_node("level", building, "Niveau 1")
    add_node("space", level, "Logement 101", ["T1"], private=True)

    project = add_node("project", None, "Résidence du Parc")
    floor_names = ["Rez-de-chaussée", "1er étage", "2e étage"]
    for building_name, building_code in (("Bâtiment C", "C"), ("Bâtiment D", "D")):
        building = add_node("building", project, building_name)
        stairs = {
            "entity_id": f"{building_code}-stairs",
            "space_types": ["Escalier"],
            "private": Bool(False),
            "pmr": Bool(False),
            "selected": Bool(False),
        }
        elevator = {
            "entity_id": f"{building_code}-elevator",
            "space_types": ["Ascenseur"],
            "private": Bool(False),
            "pmr": Bool(False),
            "selected": Bool(False),
        }
        duplex = {
            "entity_id": "apartment-C30",
            "space_types": ["Duplex"],
            "private": Bool(True),
            "pmr": Bool(False),
            "selected": Bool(False),
        }
        for floor_index, floor_name in enumerate(floor_names):
            level = add_node("level", building, floor_name)
            if floor_index == 0:
                add_node("common", level, "Hall d'entrée", ["Hall"])
            add_node("common", level, "Escalier", shared_state=stairs, duplicate=True)
            add_node("common", level, "Ascenseur", shared_state=elevator, duplicate=True)
            for apartment_index in range(1, 3):
                apartment_number = floor_index * 10 + apartment_index
                apartment_type = "T2" if apartment_index == 1 else "T3"
                add_node(
                    "space",
                    level,
                    f"Appartement {building_code}-{apartment_number:02}",
                    [apartment_type],
                    private=True,
                    pmr=floor_index == 0 and apartment_index == 1,
                )
            if building_code == "C" and floor_index in (1, 2):
                apartment = add_node(
                    "space",
                    level,
                    "Appartement C-30 (duplex)",
                    shared_state=duplex,
                    duplicate=True,
                )
                room_names = (
                    ("Séjour", "Cuisine")
                    if floor_index == 1
                    else ("Chambre 1", "Chambre 2")
                )
                for room_name in room_names:
                    add_node("room", apartment, room_name)

    for house_number, upstairs_room_count in enumerate((1, 2, 3, 4), start=1):
        house = add_node("house", project, f"Maison {house_number}")
        ground_floor = add_node("level", house, "Rez-de-chaussée")
        add_node("room", ground_floor, "Séjour")
        add_node("room", ground_floor, "Cuisine")
        first_floor = add_node("level", house, "1er étage")
        for room_number in range(1, upstairs_room_count + 1):
            add_node("room", first_floor, f"Chambre {room_number}")
    return root_project


ROOT_PROJECT = seed_tree()
GRID = DataGrid(
    [
        dict(key="name", title="Projet / bâtiment / niveau / espace", width=300, editable=True, custom=True),
        dict(key="space_type", title="Type", type="choice", width=120, custom=True),
        dict(key="private", title="Privé", type="choice", width=80, custom=True),
        dict(key="pmr", title="PMR", type="choice", width=70, custom=True),
    ],
    id="project-building-tree",
)
GRID.sort_by = ""
GRID.expanded = [
    node_id
    for node_id, children in CHILDREN.items()
    if node_id is not None and children
]
GRID.selected = [ROOT_PROJECT]


def grid_rows(query=""):
    rows = []
    matching = set()
    if query:
        for node_id, node in NODES.items():
            if query in node["name"].casefold():
                current = node_id
                while current is not None and current not in matching:
                    matching.add(current)
                    current = NODES[current]["parent"]

    ordered_ids = []

    def append_children(parent_id):
        for child_id in CHILDREN.get(parent_id, []):
            ordered_ids.append(child_id)
            append_children(child_id)

    append_children(None)
    for node_id in ordered_ids:
        node = NODES[node_id]
        if query and node_id not in matching:
            continue
        is_space = node["kind"] == "space"
        rows.append(
            {
                "id": node_id,
                "parent": node["parent"],
                "cells": {
                    "name": node["name"],
                    "space_type": ", ".join(node["space_types"]),
                    "private": "Oui" if is_space and node["private"].value else "Non" if is_space else "",
                    "pmr": "Oui" if is_space and node["pmr"].value else "Non" if is_space else "",
                },
                "icon": node["icon"],
            }
        )
    return rows


def draw_custom_cell(node_id, column):
    node = NODES.get(node_id)
    if node is None:
        label("")
        return

    if column == "name":
        def draw_name():
            dnd_drag_source(
                f"project-node-{node_id}",
                node_id,
                lambda: label(node["name"]),
            )

        def draw_name_cell():
            depth = 0
            parent_id = node["parent"]
            while parent_id is not None:
                depth += 1
                parent_id = NODES[parent_id]["parent"]
            add_space(18 + depth * TREE_INDENT + (20 if node["icon"] else 0))
            checkbox(node["selected"], "")
            dropped_id = dnd_drop_zone(draw_name, frame=False)
            if dropped_id is not None:
                PENDING_DROP.append((dropped_id, node_id))

        horizontal(draw_name_cell)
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
            node["space_types"][:] = change[1]
        elif change[0] == "clear":
            node["space_types"].clear()
        elif change[0] == "add_option":
            value = change[1].strip()
            if value:
                existing = next((option for option in SPACE_TYPES if option.casefold() == value.casefold()), None)
                if existing is None:
                    SPACE_TYPES.append(value)
                    existing = value
                if existing not in node["space_types"]:
                    node["space_types"].append(existing)
    elif node["kind"] == "space" and column == "private":
        checkbox(node["private"], "")
    elif node["kind"] == "space" and column == "pmr":
        checkbox(node["pmr"], "")
    else:
        label("")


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
    parent_id = NODES[node_id]["parent"]
    CHILDREN.get(parent_id, []).remove(node_id)
    CHILDREN.pop(node_id, None)
    NODES.pop(node_id, None)
    refresh_house_type(parent_id)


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
        if NODES[node["parent"]]["kind"] == "house":
            if button_clicked("Ajouter une pièce"):
                add_node("room", selected_id, f"Nouvelle pièce {next_id}")
                GRID.expand(selected_id)
        elif button_clicked("Ajouter un espace"):
            add_node("space", selected_id, f"Nouveau logement {next_id}")
            GRID.expand(selected_id)

    if node and button_clicked("Supprimer la branche"):
        remove_branch(selected_id)
        GRID.selected = []


def update(ctx):
    heading("Arborescence de projet")
    weak("Sélectionnez un élément pour ajouter son niveau enfant. Le type des espaces accepte plusieurs choix et de nouvelles valeurs.")
    weak("Glissez un élément sur un autre pour le déplacer avant lui, au même niveau.")
    horizontal(toolbar)

    horizontal(lambda: text_edit_singleline(SEARCH, hint_text="Rechercher un projet, bâtiment, niveau ou espace"))
    query = SEARCH.value.strip().casefold()
    if query and not search_state["active"]:
        search_state["expanded"] = GRID.expanded
        search_state["active"] = True
    if query:
        GRID.expanded = list({node["parent"] for node in NODES.values() if node["parent"] is not None})
    elif search_state["active"]:
        GRID.expanded = search_state["expanded"]
        search_state["active"] = False

    PENDING_DROP.clear()
    data_grid(
        GRID,
        grid_rows(query),
        tree=True,
        indent=TREE_INDENT,
        settings=True,
        sortable=False,
        row_height=36,
        cell=draw_custom_cell,
    )
    if PENDING_DROP:
        dragged_id, target_id = PENDING_DROP[-1]
        if dragged_id != target_id and NODES[dragged_id]["parent"] == NODES[target_id]["parent"]:
            siblings = CHILDREN[NODES[target_id]["parent"]]
            siblings.remove(dragged_id)
            siblings.insert(siblings.index(target_id), dragged_id)

    selected_count = len(
        {
            node["entity_id"]
            for node in NODES.values()
            if node["selected"].value
        }
    )
    label(f"{selected_count} élément(s) coché(s)")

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
