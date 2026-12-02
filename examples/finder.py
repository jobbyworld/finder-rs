"""A mini Finder written only with the Python API of pyegui.

Sidebar with favorites, toolbar with back / forward, list, icon and tree views, search, a preview
panel and a path bar. The icons are the ones of the Finder on macOS.

The views are the file views of pyegui (FileListView, FileIconView, FileTreeView) sharing one
FileWatcher: what any program changes in the folder shows at once. The title of the toolbar is a
path_combo (a menu of the parent folders) and the path bar a path_breadcrumb.

Mouse: click to select, double click to open (folders here, files with their app). Right-click
opens the action palette. In the tree view, the arrow of a folder shows its contents in the tree.
Keyboard: arrows to select, Enter or Cmd+Down to open, Backspace or Cmd+Up for the parent folder,
Cmd+Left and Cmd+Right to go back and forward, Escape to clear the search and the selection,
Space or Cmd+P to open the action palette (search and run an action for the current selection).

    python finder.py [folder]
"""

import atexit
import bisect
import fnmatch
import json
import os
import queue
import re
import shlex
import shutil
import sqlite3
import unicodedata
import subprocess
import sys
import threading
import time
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import quote, unquote, urlsplit

import pyegui

# `--debug` keeps the events in the terminal and in a file (`--log FILE`, by default
# ~/.local/share/finder-py/debug.log): files recorded in the SQL base, PDF metadata read, mermaid diagrams
# pre-rendered. FINDER_DEBUG=1 does the same. The flags are taken out of sys.argv: the path comes first.
def _debug_flags():
    args = sys.argv[1:]
    log = None
    if "--log" in args:
        i = args.index("--log")
        log = Path(args[i + 1]).expanduser() if i + 1 < len(args) else None
        del args[i : i + 2]
    debug = "--debug" in args or os.environ.get("FINDER_DEBUG", "0") not in ("", "0")
    args = [a for a in args if a != "--debug"]
    sys.argv[1:] = args
    if debug or log:
        log = log or Path.home() / ".local" / "share" / "finder-py" / "debug.log"
        try:
            pyegui.debug_log_enable(str(log))
            print(f"debug log: {log}", file=sys.stderr)
        except OSError as error:
            print(f"debug log: cannot write {log}: {error}", file=sys.stderr)
            pyegui.debug_log_enable()


_debug_flags()


def dlog(category, message):
    """one line of the debug log (does nothing without --debug)"""
    pyegui.debug_log(category, message)


from pyegui import (
    NoteProperties,
    BaseView,
    base_view,
    base_apply,
    VuesFile,
    vues_view,
    vues_apply,
    vues_parse,
    vues_validate,
    base_validate,
    VaultIndex,
    sanitize_note_name,
    note_body,
    body_with_front,
    code_editor,
    note_properties,
    frontmatter_split,
    frontmatter_write,
    frontmatter_read,
    frontmatter_types,
    frontmatter_types_set,
    frontmatter_vault,
    RGB,
    RGBA,
    drag_float,
    color_edit_button_rgba,
    table,
    TableView,
    FileTransfer,
    drop_operation,
    dropped_files,
    hovered_files,
    human_day,
    parse_date,
    parse_date_range,
    Backdrop,
    Bool,
    Dock,
    Viewport,
    DockContainer,
    DockPane,
    FileIconView,
    FileListView,
    FileTreeView,
    FileWatcher,
    Float,
    Int,
    PdfDocument,
    PdfView,
    Str,
    TagTreeView,
    Tags,
    Terminal,
    add_enabled,
    add_space,
    available_height,
    available_width,
    bar,
    bottom_panel,
    button_clicked,
    close_menu,
    checkbox,
    code,
    code_view,
    colored_label,
    color_edit_button_rgb,
    collapsing,
    columns,
    combo_box,
    dock_area,
    dock_menu,
    draw_rect,
    end_row,
    file_icon,
    file_icon_view,
    file_list_view,
    file_tree_view,
    frame,
    grid,
    horizontal,
    horizontal_centered,
    horizontal_wrapped,
    ImageView,
    image,
    image_view,
    image_button_clicked,
    interactive,
    key_pressed,
    heading,
    label,
    progress,
    left_panel,
    macshell,
    markdown,
    markdown_to_pdf,
    menu_button,
    menu_image_button,
    modal,
    path_breadcrumb,
    path_breadcrumb_edit,
    path_combo,
    pdf_thumbnail,
    pdf_view,
    pointer_pos,
    pointer_pressed,
    mouse_button_pressed,
    PropertySet,
    property_set,
    SettingsWindow,
    settings_window,
    choice_edit,
    radio_value,
    run_native,
    window_controls,
    window_drag_area,
    set_blue_folders,
    set_file_icon,
    scroll_area_both,
    scroll_area_vertical,
    scroll_to_rect,
    segmented_buttons,
    segmented_control,
    selectable_label_clicked,
    selectable_label_response,
    separator,
    spinner,
    set_max_height,
    set_text_scale,
    set_min_height,
    set_min_width,
    set_width,
    slider_int,
    scope,
    sidebar_section,
    small,
    small_button_clicked,
    strong,
    tag_tree_view,
    tags_edit,
    terminal,
    text_edit_multiline,
    text_edit_singleline,
    date_picker_at,
    text_width,
    toggle_value,
    tooltip,
    top_panel,
    ui_contains_pointer,
    vertical,
    vertical_centered,
    weak,
    window,
    slider_float,
)

# ==================================================================================================
# the tags database (a SQLite file shared with finder-rs)
# ==================================================================================================

# The tags of the Finder example, and the files it knows, kept in a SQLite database.
#
# A tag has a name, a color and an optional parent tag, so the tags form a tree. A tag is put on
# files and folders. Two rules of inheritance, both computed when asked, never copied in the base:
#
# * an item has the tags of the folders that contain it (every file of a tagged folder has its tag);
# * an item with a tag also has all the parent tags of that tag (what is "Invoice" is also "Work").
#
#     tags = TagStore()                       # the default database, see default_path()
#     work = tags.create("Work", "#3b82f6")
#     invoice = tags.create("Invoice", "#ef4444", parent=work)
#     tags.tag("/docs/2026", invoice)
#     tags.effective("/docs/2026/march.pdf")  # {invoice: "folder", work: "parent"}
#     tags.tagged_with(work)                  # ["/docs/2026"]
#
# Any file or folder can also be referenced in the base (table files), to remember when it was last
# opened: reference() adds it, opened() stamps it, last_opened() and recently_opened() read it.
#
# A whole folder can be indexed: index_folder() records it and everything it contains (name, parent,
# kind, size, date) in the same table, search() finds the indexed items by name.
# index_pdfs() then reads the PDF it found with pyegui.pdf_info (pages, protections, metadata) into pdf_info,
# only those that are new or changed.
#

HOW = ("own", "folder", "parent")  # where an effective tag comes from, strongest first
INDEX_BATCH = 5000  # rows written per transaction by index_folder()
# the columns of files filled by index_folder(), added to the bases created before it
INDEX_COLUMNS = {
    "name": "TEXT",
    "parent": "TEXT",
    "is_dir": "INTEGER",
    "size": "INTEGER",
    "modified": "REAL",
    "last_seen": "REAL",  # files: when a walk last found it
    "last_full_scan": "REAL",  # folders: when a walk last read all its entries
}

SCHEMA = """
CREATE TABLE IF NOT EXISTS tags (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    color TEXT NOT NULL,
    parent_id INTEGER REFERENCES tags(id) ON DELETE SET NULL,
    position INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS items (
    path TEXT NOT NULL,
    tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (path, tag_id)
);
CREATE INDEX IF NOT EXISTS items_tag ON items(tag_id);
CREATE TABLE IF NOT EXISTS files (
    path TEXT PRIMARY KEY,
    last_opened REAL,
    open_count INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS files_last_opened ON files(last_opened);
CREATE TABLE IF NOT EXISTS pdf_info (
    path TEXT PRIMARY KEY,
    size INTEGER, mtime REAL,  -- of the file when it was read: another one means read again
    pages INTEGER, encrypted INTEGER, needs_password INTEGER,
    can_print INTEGER, can_copy INTEGER, can_modify INTEGER,
    can_annotate INTEGER, can_fill_forms INTEGER, can_assemble INTEGER,
    title TEXT, author TEXT, subject TEXT, keywords TEXT, creator TEXT, producer TEXT,
    created REAL, modified REAL, pdf_version TEXT, error TEXT, read_at REAL
);
CREATE TABLE IF NOT EXISTS favorites (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    label TEXT NOT NULL,
    icon TEXT NOT NULL DEFAULT 'folder',
    position INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS meta_defs (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    type TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    config TEXT NOT NULL DEFAULT '{}',
    position INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS meta_values (
    path TEXT NOT NULL,
    def_id INTEGER NOT NULL REFERENCES meta_defs(id) ON DELETE CASCADE,
    value TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT 'user',
    PRIMARY KEY (path, def_id)
);
CREATE INDEX IF NOT EXISTS meta_values_def ON meta_values(def_id);
CREATE TABLE IF NOT EXISTS meta_rules (
    id INTEGER PRIMARY KEY,
    root TEXT NOT NULL,
    pattern TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    name TEXT NOT NULL DEFAULT ''
);
"""


def default_path():
    """tags.db in the folder of the user data of the OS; PYEGUI_FINDER_TAGS overrides it"""
    if os.environ.get("PYEGUI_FINDER_TAGS"):
        return Path(os.environ["PYEGUI_FINDER_TAGS"])
    if sys.platform == "darwin":
        base = Path.home() / "Library" / "Application Support"
    elif sys.platform == "win32":
        base = Path(os.environ.get("APPDATA", Path.home() / "AppData" / "Roaming"))
    else:
        base = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local" / "share"))
    return base / "Finder" / "tags.db"


def default_favorites():
    """what a new database starts with: the home folder and its usual folders that exist, as (label, icon, path)"""
    home = Path.home()
    favorites = [(home.name or "Départ", "home", str(home))]
    movies = "Movies" if sys.platform == "darwin" else "Videos"
    for title, icon, name in (
        ("Bureau", "desktop", "Desktop"),
        ("Documents", "document", "Documents"),
        ("Téléchargements", "download", "Downloads"),
        ("Images", "image", "Pictures"),
        ("Musique", "folder", "Music"),
        ("Vidéos", "folder", movies),
    ):
        if (home / name).is_dir():
            favorites.append((title, icon, str(home / name)))
    if sys.platform == "darwin":
        favorites.append(("Applications", "folder", "/Applications"))
    return favorites


IMAGE_EXTENSIONS = {"png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "svg"}


def fold_text(text):
    """lower case without the accents, to compare names and metadata (SQLite's LIKE only ignores the
    case of the ASCII letters)"""
    if text is None:
        return None
    return "".join(c for c in unicodedata.normalize("NFD", str(text).lower()) if not unicodedata.combining(c))


def like_inside(stored):
    """the LIKE pattern (ESCAPE backslash) of everything inside a stored folder path"""
    escaped = stored.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
    return escaped.rstrip(os.sep) + ("\\\\" if os.sep == "\\" else os.sep) + "%"


def tag_key(path):
    """how a path is stored: absolute, and in the case of the OS for the comparison (Windows)"""
    return os.path.normcase(os.path.abspath(str(path)))


# Criteria on the meta properties in the search of the index. A criterion is (def id, type, operator, text); the
# value tested is the own one of the item or the one of its nearest folder that has one (as the pane shows it).
META_OPS = {
    "text": ("contains", "equals", "has", "missing"), "longtext": ("contains", "equals", "has", "missing"),
    "number": ("equals", "atleast", "atmost", "has", "missing"), "date": ("equals", "atleast", "atmost", "has", "missing"),
    "bool": ("yes", "no", "has", "missing"), "choice": ("equals", "has", "missing"),
}
META_OP_LABELS = {"contains": "contient", "equals": "=", "has": "a une valeur", "missing": "est vide", "atleast": "≥",
                  "atmost": "≤", "yes": "oui", "no": "non"}
META_OP_DATE = {"equals": "le", "atleast": "à partir du", "atmost": "jusqu'au"}
META_OP_CHOICE = {"equals": "est"}


def meta_op_label(kind, op):
    return (META_OP_DATE if kind == "date" else META_OP_CHOICE if kind == "choice" else {}).get(op) or META_OP_LABELS[op]


META_NEAREST = (
    "(SELECT m.value FROM meta_values m WHERE m.def_id = ? AND (m.path = f.path OR "
    "substr(f.path, 1, length(m.path) + 1) = m.path || ?) ORDER BY length(m.path) DESC LIMIT 1)"
)


def meta_conditions(criteria, today=None):
    """the (conditions, arguments) of the criteria for the rows `f` of `files`. A criterion that needs a typed
    value and has none, or a number or a day that cannot be read, is left out. Needs the function fold."""
    where, args = [], []
    for def_id, kind, op, text in criteria:
        text = (text or "").strip()
        value, params = META_NEAREST, [def_id, os.sep]
        if op in ("contains", "equals", "atleast", "atmost") and not text:
            continue
        if op == "has":
            cond = f"{value} IS NOT NULL"
        elif op == "missing":
            cond = f"{value} IS NULL"
        elif op in ("yes", "no"):
            cond = f"{value} = '{'1' if op == 'yes' else '0'}'"
        elif op == "contains":
            cond = f"fold({value}) LIKE ? ESCAPE '\\'"
            params.append("%" + fold_text(text).replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_") + "%")
        else:
            compare = {"atleast": ">=", "atmost": "<=", "equals": "="}[op]
            if kind in ("number", "date"):
                try:
                    if kind == "date":
                        day = parse_date(text, today) if today else parse_date(text)
                        number = day_seconds(day) if day else None
                    else:
                        number = float(text.replace(",", "."))
                except ValueError:
                    number = None
                if number is None:
                    continue
                cond = f"CAST({value} AS REAL) {compare} ?"
                params.append(number)
            elif kind == "choice":
                if not text.lstrip("-").isdigit():
                    continue
                # one id (3) or a list ([3,5])
                cond = f"(',' || replace(replace(replace({value}, '[', ''), ']', ''), ' ', '') || ',') LIKE ?"
                params.append(f"%,{int(text)},%")
            else:
                cond = f"{value} = ?"
                params.append(text)
        where.append(cond)
        args += params
    return where, args


class TagStore:
    def __init__(self, path=None):
        self.path = ":memory:" if path == ":memory:" else Path(path or default_path())
        if self.path != ":memory:":
            self.path.parent.mkdir(parents=True, exist_ok=True)
        self.db = sqlite3.connect(str(self.path), timeout=2)  # the window never waits long for a thread that indexes
        if self.path != ":memory:":
            # write-ahead log: the window reads and writes tags while a thread indexes, and a reader
            # no longer blocks the commit of the walk ("database is locked" with the default journal)
            self.db.execute("PRAGMA journal_mode = WAL")
        self.db.execute("PRAGMA foreign_keys = ON")
        # a base without the table of the favorites (new, or older) starts with the usual ones
        had_favorites = bool(
            self.db.execute("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'favorites'").fetchone()[0]
        )
        self.db.executescript(SCHEMA)
        if not had_favorites and self.path != ":memory:":
            for title, icon, path in default_favorites():
                self.db.execute(
                    "INSERT OR IGNORE INTO favorites (path, label, icon, position) VALUES (?, ?, ?, "
                    "(SELECT COALESCE(MAX(position) + 1, 0) FROM favorites))",
                    (path, title, icon),
                )
        # bases made before the rules had a name
        rule_columns = {row[1] for row in self.db.execute("PRAGMA table_info(meta_rules)")}
        if rule_columns and "name" not in rule_columns:
            self.db.execute("ALTER TABLE meta_rules ADD COLUMN name TEXT NOT NULL DEFAULT ''")
        # bases made before the index have only the first columns of files
        have = {row[1] for row in self.db.execute("PRAGMA table_info(files)")}
        for column, kind in INDEX_COLUMNS.items():
            if column not in have:
                self.db.execute(f"ALTER TABLE files ADD COLUMN {column} {kind}")
        self.db.executescript(
            "CREATE INDEX IF NOT EXISTS files_parent ON files(parent);"
            "CREATE INDEX IF NOT EXISTS files_name ON files(name);"
        )
        self.db.commit()
        self.version = 0  # grows at every change, so a view can tell its cache is stale

    def changed(self):
        self.db.commit()
        self.version += 1

    # the favorites of the sidebar: a folder or a file with the name and the icon it is shown with

    def favorites(self):
        """the favorites in the order of the sidebar, as dicts with id, path, label and icon"""
        rows = self.db.execute("SELECT id, path, label, icon FROM favorites ORDER BY position, id").fetchall()
        return [{"id": i, "path": path, "label": label, "icon": icon} for i, path, label, icon in rows]

    def add_favorite(self, path):
        """a folder or a file added last, named after it; None if it already is a favorite"""
        path = Path(path)
        cursor = self.db.execute(
            "INSERT OR IGNORE INTO favorites (path, label, icon, position) VALUES (?, ?, ?, "
            "(SELECT COALESCE(MAX(position) + 1, 0) FROM favorites))",
            (str(path), path.name or str(path), "folder" if path.is_dir() else "document"),
        )
        if cursor.rowcount == 0:
            return None
        dlog("sqlite", f"tags: tag {name!r} created (color {color}, parent {parent})")
        self.changed()
        return cursor.lastrowid

    def remove_favorite(self, favorite_id):
        self.db.execute("DELETE FROM favorites WHERE id = ?", (favorite_id,))
        self.changed()

    def set_favorite_order(self, ids):
        """puts the favorites in this order; the ones that are not named follow, in their order"""
        order = list(ids) + [f["id"] for f in self.favorites() if f["id"] not in ids]
        for position, favorite_id in enumerate(order):
            self.db.execute("UPDATE favorites SET position = ? WHERE id = ?", (position, favorite_id))
        self.changed()

    # the tags

    def create(self, name, color, parent=None):
        """a new tag, last among its siblings; returns its id"""
        last = self.db.execute(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM tags WHERE parent_id IS ?", (parent,)
        ).fetchone()[0]
        cursor = self.db.execute(
            "INSERT INTO tags (name, color, parent_id, position) VALUES (?, ?, ?, ?)",
            (name, color, parent, last),
        )
        self.changed()
        return cursor.lastrowid

    def rename(self, tag, name):
        self.db.execute("UPDATE tags SET name = ? WHERE id = ?", (name, tag))
        self.changed()

    def recolor(self, tag, color):
        self.db.execute("UPDATE tags SET color = ? WHERE id = ?", (color, tag))
        self.changed()

    def move(self, tag, parent):
        """puts a tag under another one (None: at the root). False if that would make a loop"""
        if parent is not None and parent in self.subtree(tag):
            return False
        last = self.db.execute(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM tags WHERE parent_id IS ?", (parent,)
        ).fetchone()[0]
        self.db.execute(
            "UPDATE tags SET parent_id = ?, position = ? WHERE id = ?", (parent, last, tag)
        )
        self.changed()
        return True

    def move_at(self, tag, parent=None, before=None):
        """puts a tag under a parent (None: at the root), before one of its children (None: last); the
        siblings are numbered again. False if that would make a loop"""
        if (parent is not None and parent in self.subtree(tag)) or before == tag:
            return False
        siblings = [
            row[0]
            for row in self.db.execute(
                "SELECT id FROM tags WHERE parent_id IS ? AND id != ? ORDER BY position, id", (parent, tag)
            )
        ]
        siblings.insert(siblings.index(before) if before in siblings else len(siblings), tag)
        self.db.execute("UPDATE tags SET parent_id = ? WHERE id = ?", (parent, tag))
        for position, tag_id in enumerate(siblings):
            self.db.execute("UPDATE tags SET position = ? WHERE id = ?", (position, tag_id))
        self.changed()
        return True

    def delete(self, tag):
        """removes a tag and what was tagged with it; its children go up to its parent"""
        parent = self.db.execute("SELECT parent_id FROM tags WHERE id = ?", (tag,)).fetchone()
        self.db.execute("UPDATE tags SET parent_id = ? WHERE parent_id = ?", (parent and parent[0], tag))
        self.db.execute("DELETE FROM tags WHERE id = ?", (tag,))
        self.changed()

    def all(self):
        """every tag as a dict (id, name, color, parent, depth), in the order of the tree"""
        rows = self.db.execute(
            "SELECT id, name, color, parent_id FROM tags ORDER BY position, id"
        ).fetchall()
        children = {}
        for id_, name, color, parent in rows:
            children.setdefault(parent, []).append(
                {"id": id_, "name": name, "color": color, "parent": parent}
            )
        ordered = []

        def walk(parent, depth):
            for tag in children.get(parent, []):
                ordered.append({**tag, "depth": depth})
                walk(tag["id"], depth + 1)

        walk(None, 0)
        return ordered

    def get(self, tag):
        row = self.db.execute("SELECT id, name, color, parent_id FROM tags WHERE id = ?", (tag,)).fetchone()
        return row and {"id": row[0], "name": row[1], "color": row[2], "parent": row[3]}

    def subtree(self, tag):
        """a tag and all the tags under it"""
        rows = self.db.execute(
            """WITH RECURSIVE sub(id) AS (
                   SELECT ? UNION SELECT tags.id FROM tags JOIN sub ON tags.parent_id = sub.id)
               SELECT id FROM sub""",
            (tag,),
        ).fetchall()
        return {row[0] for row in rows}

    def lineage(self, tag):
        """the parent tags of a tag, from its parent up to the root"""
        rows = self.db.execute(
            """WITH RECURSIVE up(id, parent_id, level) AS (
                   SELECT id, parent_id, 0 FROM tags WHERE id = ?
                   UNION SELECT tags.id, tags.parent_id, level + 1 FROM tags JOIN up ON tags.id = up.parent_id)
               SELECT id FROM up WHERE level > 0 ORDER BY level""",
            (tag,),
        ).fetchall()
        return [row[0] for row in rows]

    # the items

    def tag(self, path, tag):
        self.db.execute("INSERT OR IGNORE INTO items (path, tag_id) VALUES (?, ?)", (tag_key(path), tag))
        dlog("sqlite", f"items: tag {tag} put on {tag_key(path)}")
        self.changed()

    def untag(self, path, tag):
        self.db.execute("DELETE FROM items WHERE path = ? AND tag_id = ?", (tag_key(path), tag))
        self.changed()

    def own(self, path):
        """the ids of the tags put on this very item"""
        rows = self.db.execute("SELECT tag_id FROM items WHERE path = ?", (tag_key(path),)).fetchall()
        return {row[0] for row in rows}

    def effective(self, path):
        """every tag of an item, as {tag id: where it comes from}: "own" (put on the item),
        "folder" (put on a folder that contains it) or "parent" (the parent of another tag)"""
        path = Path(path)
        folders = [tag_key(p) for p in path.parents]
        marks = ",".join("?" * len(folders))
        found = {}
        for tag in self.own(path):
            found[tag] = "own"
        if folders:
            rows = self.db.execute(f"SELECT DISTINCT tag_id FROM items WHERE path IN ({marks})", folders)
            for (tag,) in rows:
                found.setdefault(tag, "folder")
        for tag in list(found):
            for parent in self.lineage(tag):
                found.setdefault(parent, "parent")
        return found

    def tagged_with(self, tag):
        """the paths that have a tag, or a tag under it, put on them: the roots of what the tag
        covers. The files inside a tagged folder are not listed, they inherit it"""
        marks = ",".join("?" * len(self.subtree(tag)))
        rows = self.db.execute(
            f"SELECT DISTINCT path FROM items WHERE tag_id IN ({marks}) ORDER BY path",
            list(self.subtree(tag)),
        ).fetchall()
        return [row[0] for row in rows]

    # the files: any file or folder can be referenced, to remember when it was last opened

    def reference(self, path):
        """puts a file or a folder in the base, without opening it"""
        self.db.execute("INSERT OR IGNORE INTO files (path) VALUES (?)", (tag_key(path),))
        self.changed()

    def opened(self, path, when=None):
        """the item was opened now (or at `when`, seconds since the epoch): referenced if it was not.
        A base kept busy by an indexation only loses this date, the window is not blocked"""
        try:
            self.db.execute(
                """INSERT INTO files (path, last_opened, open_count) VALUES (?, ?, 1)
                   ON CONFLICT(path) DO UPDATE SET last_opened = excluded.last_opened,
                                                   open_count = open_count + 1""",
                (tag_key(path), time.time() if when is None else when),
            )
            dlog("sqlite", f"files: {tag_key(path)} opened")
            self.changed()
        except sqlite3.OperationalError:  # database is locked
            self.db.rollback()

    def last_opened(self, path):
        """when the item was last opened, in seconds since the epoch, or None if never"""
        row = self.db.execute("SELECT last_opened FROM files WHERE path = ?", (tag_key(path),)).fetchone()
        return row[0] if row else None

    def opened_dates(self):
        """when every item opened was last opened, as {tag_key(path): seconds since the epoch}: one
        query for a whole view instead of one per row"""
        rows = self.db.execute("SELECT path, last_opened FROM files WHERE last_opened IS NOT NULL")
        return dict(rows.fetchall())

    def recently_opened(self, limit=20):
        """the paths last opened, the latest first, as [(path, seconds since the epoch)]"""
        return self.db.execute(
            "SELECT path, last_opened FROM files WHERE last_opened IS NOT NULL "
            "ORDER BY last_opened DESC LIMIT ?",
            (limit,),
        ).fetchall()

    # the index: a whole folder and everything it contains, with name, size and date

    def index_folder(self, root, progress=None, cancel=None, workers=1, on_folder=None, ignore=None):
        """walks a folder and records every file and sub-folder in the table files (name, parent,
        kind, size, modification date). A file gets last_seen, the time of the walk that found it;
        a folder gets last_full_scan, the time of the walk that read all its entries (a folder
        that could not be read keeps its old value). What was recorded under the folder and no
        longer exists is dropped. Safe to call from a thread: a file base is opened again for the
        walk (call changed() from the GUI thread to refresh the views). Symbolic links are listed
        but not followed. Returns (number of items, number of removed rows), or None if cancelled.

        `workers` threads read the folders while this thread alone writes (SQLite has one writer).
        On a local disk one reader is the fastest (measured on 166 000 items: 5.2 s with 1, 6.5 s
        with 4 or 8, the threads fight for the GIL, the system already caches the listings); more
        readers are for a slow or distant disk (network share, USB drive, cold hard disk), where the
        time goes in waiting for the answers.
        `progress(count)` is called about every thousand items, `cancel()` tells to stop,
        `on_folder(path)` is called with each folder as its entries are received."""
        root = Path(root).resolve()
        if self.path == ":memory:":
            db = self.db
        else:
            db = sqlite3.connect(str(self.path), timeout=30)
            # the index can be rebuilt: no fsync at each commit (a power cut during a walk only
            # costs the walk), which is what made the writes slower than the reading
            db.execute("PRAGMA synchronous = OFF")
        started = time.time()
        count = 0
        rows = []  # entries found, written by batches
        scanned = []  # folders whose entries were all read, not yet written
        seen_folders = {tag_key(root)}
        done = set()  # every folder fully read in this walk
        todo = queue.Queue()  # folders to read
        results = queue.Queue(maxsize=256)  # bounded: the readers wait for the writer. What the readers found, for the writer: (folder, rows, complete)
        stop = threading.Event()

        def read(folder):
            found, subfolders = [], []
            parent = tag_key(folder)  # once per folder, not per item
            try:
                entries = list(os.scandir(folder))
            except OSError:
                return found, subfolders, False  # no right to read it, or it vanished
            for item in entries:
                if stop.is_set():
                    return found, subfolders, False
                try:
                    is_dir = item.is_dir(follow_symlinks=False)
                    info = item.stat(follow_symlinks=False)
                except OSError:
                    continue
                if ignore and ignore(item.path, item.name, is_dir):  # not recorded, and a folder is not entered
                    dlog("sqlite", f"files: ignored {item.path}")
                    continue
                found.append(
                    (os.path.normcase(item.path), item.name, parent, int(is_dir),
                     0 if is_dir else info.st_size, info.st_mtime, None if is_dir else started)
                )
                if is_dir:
                    subfolders.append(item.path)
            return found, subfolders, True

        def reader():
            while (folder := todo.get()) is not None:
                try:
                    if not stop.is_set():
                        found, subfolders, complete = read(folder)
                        # the result first: a folder is always written after the one that holds it
                        results.put((folder, found, complete))
                        for sub in subfolders:
                            todo.put(sub)
                except Exception as error:  # reported by the writer
                    results.put(error)
                finally:
                    todo.task_done()

        def closer():
            todo.join()  # every folder read, the sub-folders being queued before task_done
            results.put(None)

        def flush():
            db.executemany(
                """INSERT INTO files (path, name, parent, is_dir, size, modified, last_seen)
                   VALUES (?, ?, ?, ?, ?, ?, ?)
                   ON CONFLICT(path) DO UPDATE SET name = excluded.name, parent = excluded.parent,
                       is_dir = excluded.is_dir, size = excluded.size,
                       modified = excluded.modified, last_seen = excluded.last_seen""",
                rows,
            )
            db.executemany(
                "UPDATE files SET last_full_scan = ? WHERE path = ?", [(started, f) for f in scanned]
            )
            db.commit()
            dlog("sqlite", f"index walk of {root}: {len(rows)} entries written, {len(scanned)} folders fully read")
            rows.clear()
            scanned.clear()

        threads = [threading.Thread(target=reader, daemon=True) for _ in range(max(1, workers))]
        failure = None
        cancelled = False
        try:
            # the root itself: a folder, so no last_seen
            db.execute(
                """INSERT INTO files (path, name, parent, is_dir, size, modified) VALUES (?, ?, ?, 1, 0, ?)
                   ON CONFLICT(path) DO UPDATE SET name = excluded.name, parent = excluded.parent,
                       is_dir = 1, modified = excluded.modified""",
                (tag_key(root), root.name or str(root), tag_key(root.parent), root.stat().st_mtime),
            )
            for thread in threads:
                thread.start()
            todo.put(root)  # before the closer, whose join() returns at once on an empty queue
            threading.Thread(target=closer, daemon=True).start()
            while (got := results.get()) is not None:
                if isinstance(got, Exception):
                    failure = failure or got
                    stop.set()
                    continue
                folder, found, complete = got
                if on_folder:
                    on_folder(str(folder))
                rows.extend(found)
                count += len(found)
                seen_folders.update(r[0] for r in found if r[3])
                if complete:
                    scanned.append(tag_key(folder))
                    done.add(tag_key(folder))
                if len(rows) >= INDEX_BATCH:
                    flush()
                    if progress:
                        progress(count)
                if not stop.is_set() and cancel and cancel():
                    cancelled = True
                    stop.set()
            for _ in threads:
                todo.put(None)
            if failure:
                raise failure
            if cancelled:
                db.rollback()
                return None
            flush()
            gone = self._drop_vanished(db, root, started, seen_folders, done)
            db.commit()
            dlog("sqlite", f"index walk of {root} done: {count} entries, {gone} removed")
            if progress:
                progress(count)
            self._checkpoint(db)
            return count, gone
        finally:
            stop.set()
            if db is not self.db:
                db.close()

    def index_children(self, folder):
        """records a folder and its direct entries (no walk below) in the table files: what
        navigation does when a folder is shown. The entries that vanished from it are dropped.
        Meant for a thread (its own connection); returns the number of entries, or None when the
        folder cannot be read or the base is busy (a walk holds the write lock): nothing is lost,
        the next visit tries again"""
        folder = Path(folder)
        key = tag_key(folder)
        started = time.time()
        try:
            entries = list(os.scandir(folder))
            rows = []
            for item in entries:
                try:
                    is_dir = item.is_dir(follow_symlinks=False)
                    info = item.stat(follow_symlinks=False)
                except OSError:
                    continue
                rows.append(
                    (os.path.normcase(item.path), item.name, key, int(is_dir),
                     0 if is_dir else info.st_size, info.st_mtime, None if is_dir else started)
                )
            if self.path == ":memory:":
                db = self.db
            else:
                db = sqlite3.connect(str(self.path), timeout=2)
        except OSError:
            return None
        try:
            before = None
            if pyegui.debug_enabled():  # what was recorded of the folder, to log what is new and what changed
                before = {p: (s, m) for p, s, m in db.execute("SELECT path, COALESCE(size, 0), COALESCE(modified, 0) FROM files WHERE parent = ? AND path != ?", (key, key))}
            db.execute(
                """INSERT INTO files (path, name, parent, is_dir, size, modified, last_full_scan)
                   VALUES (?, ?, ?, 1, 0, ?, ?)
                   ON CONFLICT(path) DO UPDATE SET name = excluded.name, parent = excluded.parent,
                       is_dir = 1, modified = excluded.modified, last_full_scan = excluded.last_full_scan""",
                (key, folder.name or str(folder), tag_key(folder.parent), folder.stat().st_mtime, started),
            )
            db.executemany(
                """INSERT INTO files (path, name, parent, is_dir, size, modified, last_seen)
                   VALUES (?, ?, ?, ?, ?, ?, ?)
                   ON CONFLICT(path) DO UPDATE SET name = excluded.name, parent = excluded.parent,
                       is_dir = excluded.is_dir, size = excluded.size,
                       modified = excluded.modified, last_seen = excluded.last_seen""",
                rows,
            )
            found = {r[0] for r in rows}
            added = updated = removed = 0
            if before is not None:
                shown = 15
                for path, name, _, is_dir, size, modified, _ in rows:
                    kind = "folder" if is_dir else "file"
                    if path not in before:
                        added += 1
                        if added <= shown:
                            dlog("sqlite", f"files: + {kind} {path}")
                    elif before[path][0] != size or abs(before[path][1] - modified) > 1e-3:
                        updated += 1
                        if updated <= shown:
                            dlog("sqlite", f"files: ~ {kind} {name} changed ({before[path][0]} -> {size} bytes) in {key}")
                if added > shown or updated > shown:
                    dlog("sqlite", f"files: ... only the first {shown} added and the first {shown} updated are listed")
            for path, is_dir in db.execute("SELECT path, is_dir FROM files WHERE parent = ? AND path != ?", (key, key)).fetchall():
                if path in found:
                    continue
                removed += 1
                dlog("sqlite", f"files: - {'folder' if is_dir else 'file'} {path} is gone")
                db.execute("DELETE FROM files WHERE path = ?", (path,))
                if is_dir:  # a vanished folder takes what was recorded below it
                    db.execute("DELETE FROM files WHERE path LIKE ? ESCAPE '\\'", (like_inside(path),))
            db.commit()
            if before is not None:
                dlog("sqlite", f"folder {key} recorded: {len(rows)} entries, {added} new, {updated} changed, {removed} removed")
            return len(rows)
        except (sqlite3.Error, OSError):
            return None
        finally:
            if db is not self.db:
                db.close()

    @staticmethod
    def _checkpoint(db):
        """gives the write-ahead log back to the base file and empties it (it grows with a long
        walk); skipped without error when a reader of the window is using it"""
        try:
            db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        except sqlite3.OperationalError:
            pass

    @staticmethod
    def _drop_vanished(db, root, started, seen_folders, done):
        """removes the rows under root that the walk did not find again: the folders it did not
        meet (with all they contained), then the files that its fully read folders no longer hold"""
        inside = like_inside(tag_key(root))
        gone = 0
        folders = db.execute(
            "SELECT path FROM files WHERE is_dir = 1 AND path LIKE ? ESCAPE '\\'", (inside,)
        ).fetchall()
        for (folder,) in folders:
            if folder not in seen_folders:
                below = like_inside(folder)
                gone += db.execute(
                    "DELETE FROM files WHERE path = ? OR path LIKE ? ESCAPE '\\'", (folder, below)
                ).rowcount
                db.commit()  # one folder at a time: the write lock is never held for long
        stale = db.execute(
            "SELECT path, parent FROM files WHERE is_dir = 0 AND last_seen < ? "
            "AND path LIKE ? ESCAPE '\\'",
            (started, inside),
        ).fetchall()
        gone_paths = [(path,) for path, parent in stale if parent in done]
        for start in range(0, len(gone_paths), INDEX_BATCH):
            gone += db.executemany(
                "DELETE FROM files WHERE path = ?", gone_paths[start : start + INDEX_BATCH]
            ).rowcount
            db.commit()
        return gone

    def search(self, text, limit=200):
        """the indexed items whose name contains the text, as [(path, is_dir, size, modified)]"""
        escaped = text.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
        return self.db.execute(
            "SELECT path, is_dir, size, modified FROM files WHERE name LIKE ? ESCAPE '\\' "
            "ORDER BY name LIMIT ?",
            (f"%{escaped}%", limit),
        ).fetchall()

    def find(self, name="", ext="", under=None, folders=True, limit=500, pdf=None, kind=0,
             size_min=None, size_max=None, days=None, sort=0, desc=False, meta=None):
        """the indexed items matching all the given criteria, as
        [(path, is_dir, size, modified, name, pages, encrypted, title, author, error, needs_password)]
        (the PDF columns are None for what is not a PDF read by index_pdfs).
        name: a text the name contains (without the case nor the accents); ext: one or more
        extensions, separated by spaces or commas, with or without the dot (a filter on the extension
        leaves out the folders); under: only what is inside this folder, at any depth (None:
        everywhere); folders: False leaves out the folders; kind: 0 all, 1 files, 2 folders, 3 PDF,
        4 images; size_min / size_max: bytes (files only); days: modified within this many days;
        sort: 0 name, 1 size, 2 modified, 3 pages (without pages last), desc: reversed.
        pdf: criteria on what pdf_info read, which keep only the PDF that were read: a dict with any of
        pages_min, pages_max, protected (True: encrypted, False: not), needs_password and error (True
        or False), no_copy / no_print / no_modify (True: forbidden), text (title, author, subject or
        keywords), title, author, keywords (keywords or subject), producer (producer or creator),
        version (starts with), created_days (created within this many days).
        meta: criteria on the meta properties, a list of (def id, type, operator, text), all must hold: see
        meta_conditions. See find_sql for the query."""
        sql, args = self.find_sql(name, ext, under, folders, limit, pdf, kind, size_min, size_max, days, sort, desc, meta)
        # own connection outside memory: safe to call from a thread while the window draws
        db = self.db if self.path == ":memory:" else sqlite3.connect(str(self.path), timeout=30)
        try:
            db.create_function("fold", 1, fold_text, deterministic=True)
            return db.execute(sql, args).fetchall()
        finally:
            if db is not self.db:
                db.close()

    def find_sql(self, name="", ext="", under=None, folders=True, limit=500, pdf=None, kind=0,
                 size_min=None, size_max=None, days=None, sort=0, desc=False, meta=None):
        """the (sql, arguments) of find()"""

        def contains(text):  # a LIKE pattern, ESCAPE backslash, of a text folded like the column
            return "%" + fold_text(text).replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_") + "%"

        like = r" LIKE ? ESCAPE '\'"
        where, args = ["f.name IS NOT NULL"], []
        if name.strip():
            where.append("fold(f.name)" + like)
            args.append(contains(name.strip()))
        exts = [e.strip().lstrip(".") for e in ext.replace(",", " ").split() if e.strip(". ")]
        if kind == 3:
            exts = exts or ["pdf"]
        elif kind == 4:
            exts = exts or sorted(IMAGE_EXTENSIONS)
        if exts:
            where.append("f.is_dir = 0 AND (" + " OR ".join(["fold(f.name)" + like] * len(exts)) + ")")
            args += ["%." + contains(e)[1:-1] for e in exts]  # ends with .ext
        elif kind == 1 or not folders and kind != 2:
            where.append("f.is_dir = 0")
        elif kind == 2:
            where.append("f.is_dir = 1")
        if under is not None:
            where.append(r"f.path LIKE ? ESCAPE '\'")
            args.append(like_inside(tag_key(under)))
        if size_min:
            where.append("(f.is_dir = 1 OR f.size >= ?)")
            args.append(size_min)
        if size_max:
            where.append("(f.is_dir = 1 OR f.size <= ?)")
            args.append(size_max)
        if days:
            where.append("f.modified >= ?")
            args.append(time.time() - days * 86400)
        pdf = pdf or {}
        for key, column, op in (("pages_min", "pages", ">="), ("pages_max", "pages", "<=")):
            if pdf.get(key) is not None:
                where.append(f"p.{column} {op} ?")
                args.append(pdf[key])
        for key, column in (("protected", "encrypted"), ("needs_password", "needs_password")):
            if pdf.get(key) is not None:
                where.append(f"p.{column} = ?")
                args.append(int(pdf[key]))
        if pdf.get("error") is not None:
            where.append("p.error IS NOT NULL AND p.error != ''" if pdf["error"] else "p.path IS NOT NULL AND (p.error IS NULL OR p.error = '')")
        for key, column in (("no_copy", "can_copy"), ("no_print", "can_print"), ("no_modify", "can_modify")):
            if pdf.get(key):
                where.append(f"p.{column} = 0")
        if (pdf.get("text") or "").strip():
            columns = ("title", "author", "subject", "keywords")
            where.append("(" + " OR ".join(f"fold(p.{c})" + like for c in columns) + ")")
            args += [contains(pdf["text"].strip())] * len(columns)
        for key, columns in (("title", ("title",)), ("author", ("author",)), ("keywords", ("keywords", "subject")),
                             ("producer", ("producer", "creator"))):
            if (pdf.get(key) or "").strip():
                where.append("(" + " OR ".join(f"fold(p.{c})" + like for c in columns) + ")")
                args += [contains(pdf[key].strip())] * len(columns)
        if (pdf.get("version") or "").strip():
            where.append("p.pdf_version LIKE ?")
            args.append(pdf["version"].strip() + "%")
        if pdf.get("created_days"):
            where.append("p.created >= ?")
            args.append(time.time() - pdf["created_days"] * 86400)
        meta_where, meta_args = meta_conditions(meta or [])
        where += meta_where
        args += meta_args
        direction = "DESC" if desc else "ASC"
        order = {
            0: f"f.name COLLATE NOCASE {direction}",
            1: f"f.size {direction}",
            2: f"f.modified {direction}",
            3: f"p.pages IS NULL, p.pages {direction}",  # the PDF without pages known come last
        }.get(sort, "f.name COLLATE NOCASE")
        sql = (
            "SELECT f.path, f.is_dir, f.size, f.modified, f.name, p.pages, p.encrypted, p.title, p.author, p.error, "
            "p.needs_password FROM files f LEFT JOIN pdf_info p ON p.path = f.path "
            f"WHERE {' AND '.join(where)} ORDER BY {order}, f.name COLLATE NOCASE, f.path LIMIT ?"
        )
        return sql, (*args, limit)

    def index_pdfs(self, root=None, progress=None, cancel=None, on_file=None):
        """reads, with pdf_info, the PDF indexed under a folder (None: the whole index) that are new or
        changed since they were last read (their size or date is not the one of pdf_info), into the
        table pdf_info. Without a new walk: it also reads the PDF indexed before pdf_info existed.
        Returns (read, with an error, up to date), or None if cancelled. Run index_folder first.
        Safe to call from a thread, like index_folder. `progress(done, total)` after each file, `on_file(path)` before reading one."""
        db = self.db if self.path == ":memory:" else sqlite3.connect(str(self.path), timeout=30)
        inside = "%" if root is None else like_inside(tag_key(root))
        try:
            if db is not self.db:
                db.execute("PRAGMA synchronous = OFF")
            todo = db.execute(
                """SELECT f.path, f.size, f.modified FROM files f LEFT JOIN pdf_info p ON p.path = f.path
                   WHERE f.is_dir = 0 AND f.name LIKE '%.pdf' AND f.path LIKE ? ESCAPE '\\'
                     AND (p.path IS NULL OR p.size IS NOT f.size OR p.mtime IS NOT f.modified)
                   ORDER BY f.path""",
                (inside,),
            ).fetchall()
            total_pdf = db.execute(
                "SELECT COUNT(*) FROM files WHERE is_dir = 0 AND name LIKE '%.pdf' AND path LIKE ? ESCAPE '\\'",
                (inside,),
            ).fetchone()[0]
            errors = read = 0
            marks = ",".join("?" * (len(COLUMNS) + 4))
            for done, (path, size, modified) in enumerate(todo, 1):
                if cancel and cancel():
                    db.commit()
                    return None
                if not os.path.exists(path):  # in the index, but gone since: the next walk drops it
                    continue
                if on_file:
                    on_file(path)
                info = read_pdf_info(path)
                read += 1
                errors += bool(info["error"])
                dlog("sqlite", f"pdf_info: {path} recorded ({info['pages']} pages{', error: ' + info['error'] if info['error'] else ''})")
                db.execute(
                    f"INSERT OR REPLACE INTO pdf_info (path, size, mtime, read_at, {', '.join(COLUMNS)}) "
                    f"VALUES ({marks})",
                    (path, size, modified, time.time(), *(info[c] for c in COLUMNS)),
                )
                if done % 50 == 0:
                    db.commit()
                if progress:
                    progress(done, len(todo))
            # what is no longer in the index (deleted, or moved out of it) is forgotten
            db.execute("DELETE FROM pdf_info WHERE path NOT IN (SELECT path FROM files)")
            db.commit()
            return read, errors, total_pdf - len(todo)
        finally:
            if db is not self.db:
                db.close()

    def pdf_info(self, path):
        """what pdf_info read of a PDF at the last indexation, as a dict, or None if it was not read"""
        cursor = self.db.execute("SELECT * FROM pdf_info WHERE path = ?", (tag_key(path),))
        row = cursor.fetchone()
        return dict(zip((c[0] for c in cursor.description), row)) if row else None

    def pdf_summary(self, paths):
        """for many PDF at once: {path: (pages, protected)} of those read at an indexation;
        protected = asks a password, or forbids a right (print, copy, modify...)"""
        wanted = {tag_key(p): p for p in paths}
        found = {}
        keys = list(wanted)
        for start in range(0, len(keys), 500):  # SQLite limits the number of parameters
            chunk = keys[start : start + 500]
            marks = ",".join("?" * len(chunk))
            rows = self.db.execute(
                "SELECT path, pages, needs_password, can_print, can_copy, can_modify, can_annotate,"
                f" can_fill_forms, can_assemble FROM pdf_info WHERE path IN ({marks})",
                chunk,
            )
            for path, pages, *rights in rows:
                found[wanted[path]] = (pages, rights[0] == 1 or any(r == 0 for r in rights[1:]))
        return found

    def indexed_count(self):
        """how many items the index holds"""
        return self.db.execute("SELECT COUNT(*) FROM files WHERE name IS NOT NULL").fetchone()[0]

    def forget(self, path):
        """takes an item out of the base, with what it remembers (its tags too)"""
        self.db.execute("DELETE FROM files WHERE path = ?", (tag_key(path),))
        self.db.execute("DELETE FROM pdf_info WHERE path = ?", (tag_key(path),))
        self.db.execute("DELETE FROM items WHERE path = ?", (tag_key(path),))
        self.changed()

    def moved(self, old, new):
        """an item was renamed or moved: what the base knows of it, and of what it contains, follows"""
        old, new = tag_key(old), tag_key(new)
        escaped = old.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
        inside = escaped.rstrip(os.sep) + ("\\\\" if os.sep == "\\" else os.sep) + "%"
        for table in ("items", "files", "pdf_info", "meta_values"):
            self.db.execute(
                f"UPDATE {table} SET path = ? || substr(path, ?) WHERE path = ? OR path LIKE ? ESCAPE '\\'",
                (new, len(old) + 1, old, inside),
            )
        self.changed()

    # the meta properties: definitions (meta_defs) and the values put on files and folders (meta_values).
    # What a value means is in the functions after this class, the same as pyegui_core::meta of finder-rs.

    def meta_defs(self):
        """the properties in their order, as dicts: id, name, type, description and config (see meta_config)"""
        rows = self.db.execute("SELECT id, name, type, description, config FROM meta_defs ORDER BY position, id").fetchall()
        return [
            {"id": i, "name": name, "type": kind, "description": description, "config": meta_config(config)}
            for i, name, kind, description, config in rows
            if kind in META_LABELS
        ]

    def meta_def(self, def_id):
        return next((d for d in self.meta_defs() if d["id"] == def_id), None)

    def create_meta(self, name, kind):
        """a new property, last in the list; its id, or None if the name is empty or taken (case ignored)"""
        name = name.strip()
        if not name or any(d["name"].lower() == name.lower() for d in self.meta_defs()) or kind not in META_LABELS:
            return None
        position = self.db.execute("SELECT COALESCE(MAX(position) + 1, 0) FROM meta_defs").fetchone()[0]
        cursor = self.db.execute(
            "INSERT INTO meta_defs (name, type, config, position) VALUES (?, ?, ?, ?)",
            (name, kind, meta_config_json(meta_config("{}")), position),
        )
        self.changed()
        return cursor.lastrowid

    def update_meta(self, d):
        """writes the name, the description and the config of a property (its type stays); False if the name
        is empty or another property has it"""
        name = d["name"].strip()
        if not name or any(o["id"] != d["id"] and o["name"].lower() == name.lower() for o in self.meta_defs()):
            return False
        self.db.execute(
            "UPDATE meta_defs SET name = ?, description = ?, config = ? WHERE id = ?",
            (name, d["description"], meta_config_json(d["config"]), d["id"]),
        )
        self.changed()
        return True

    def delete_meta(self, def_id):
        """a property and, with it, all its values"""
        self.db.execute("DELETE FROM meta_defs WHERE id = ?", (def_id,))
        self.changed()

    def move_meta(self, def_id, delta):
        ids = [d["id"] for d in self.meta_defs()]
        if def_id not in ids:
            return
        at = ids.index(def_id)
        ids.insert(max(0, min(len(ids) - 1, at + delta)), ids.pop(at))
        for position, i in enumerate(ids):
            self.db.execute("UPDATE meta_defs SET position = ? WHERE id = ?", (position, i))
        self.changed()

    def meta_values_of(self, path):
        """all the own values of an item, by property id"""
        rows = self.db.execute("SELECT def_id, value FROM meta_values WHERE path = ?", (tag_key(path),))
        return dict(rows.fetchall())

    def meta_value(self, path, def_id):
        """the stored value of a property on an item (its own, not an inherited one), or None"""
        return self.meta_values_of(path).get(def_id)

    def meta_all(self, def_id):
        """every own value of a property by stored path: what inheritance and summaries are computed from"""
        return dict(self.db.execute("SELECT path, value FROM meta_values WHERE def_id = ?", (def_id,)).fetchall())

    def set_meta_value(self, path, def_id, value):
        """puts a value on an item; None or a blank text removes it"""
        if value is None or not str(value).strip():
            self.db.execute("DELETE FROM meta_values WHERE path = ? AND def_id = ?", (tag_key(path), def_id))
        else:
            self.db.execute(
                "INSERT INTO meta_values (path, def_id, value, source) VALUES (?, ?, ?, 'user') "
                "ON CONFLICT(path, def_id) DO UPDATE SET value = excluded.value, source = 'user'",
                (tag_key(path), def_id, str(value)),
            )
        self.changed()

    def meta_usage(self, def_id):
        """how many items hold a value of a property"""
        return self.db.execute("SELECT COUNT(*) FROM meta_values WHERE def_id = ?", (def_id,)).fetchone()[0]

    def add_choice_option(self, def_id, label):
        """adds an option to a choice (an open list grows as people type): its id, or the one that exists"""
        d = self.meta_def(def_id)
        if not d or d["type"] != "choice":
            return None
        option = cfg_add(d["config"], label)
        return option if option is not None and self.update_meta(d) else None

    def choice_usage(self, def_id, option):
        """how many items hold an option: how many would lose it"""
        return sum(1 for _, value in self.meta_all(def_id).items() if option in decode_ids(value))

    def remove_choice_option(self, def_id, option):
        """removes an option from the list and from the values that hold it (a value left empty goes away)"""
        self._replace_choice_option(def_id, option, None)

    def merge_choice_option(self, def_id, source, target):
        """the items that held `source` hold `target` (once) and `source` leaves the list"""
        if source != target:
            self._replace_choice_option(def_id, source, target)

    def _replace_choice_option(self, def_id, source, target):
        d = self.meta_def(def_id)
        if not d or d["type"] != "choice":
            return
        multiple = d["config"]["multiple"]
        for path, value in self.meta_all(def_id).items():
            ids = decode_ids(value)
            if source not in ids:
                continue
            at = ids.index(source)
            if target is not None and target not in ids:
                ids[at] = target
            else:
                del ids[at]
            text = encode_ids(ids, multiple)
            if text:
                self.db.execute("UPDATE meta_values SET value = ? WHERE path = ? AND def_id = ?", (text, path, def_id))
            else:
                self.db.execute("DELETE FROM meta_values WHERE path = ? AND def_id = ?", (path, def_id))
        cfg_remove(d["config"], source)
        self.update_meta(d)

    # the rules of the indexation: under `root` the folders are read with `pattern` ({project}/{entreprise})
    # and what they are called goes in the properties of those names

    def meta_rules(self):
        rows = self.db.execute("SELECT id, root, pattern, enabled, name FROM meta_rules ORDER BY id").fetchall()
        return [{"id": i, "root": root, "pattern": pattern, "enabled": bool(enabled), "name": name} for i, root, pattern, enabled, name in rows]

    def add_meta_rule(self, root, pattern):
        """a rule; None if the pattern names nothing"""
        if parse_pattern(pattern) is None:
            return None
        cursor = self.db.execute(
            "INSERT INTO meta_rules (root, pattern, enabled) VALUES (?, ?, 1)", (tag_key(root), pattern.strip())
        )
        self.changed()
        return cursor.lastrowid

    def update_meta_rule(self, rule):
        self.db.execute(
            "UPDATE meta_rules SET root = ?, pattern = ?, enabled = ?, name = ? WHERE id = ?",
            (rule["root"], rule["pattern"].strip(), int(rule["enabled"]), rule.get("name", "").strip(), rule["id"]),
        )
        self.changed()

    def delete_meta_rule(self, rule_id):
        """a rule and the values it wrote"""
        self.db.execute("DELETE FROM meta_values WHERE source = ?", (f"auto:{rule_id}",))
        self.db.execute("DELETE FROM meta_rules WHERE id = ?", (rule_id,))
        self.changed()

    def apply_meta_rules(self):
        """reads the folders known to the index with every rule and writes the values they give, on the folders
        themselves (the items below inherit them). A value typed by the person is never replaced: the values a
        rule wrote (source auto:<id>) are removed first and put again. Returns the number of values written
        and the names of the properties that a pattern uses and that do not exist."""
        defs = self.meta_defs()
        today = datetime.now().date()
        written, unknown = 0, []
        rules = self.meta_rules()
        for rule in rules:
            self.db.execute("DELETE FROM meta_values WHERE source = ?", (f"auto:{rule['id']}",))

        def precision(rule):  # the most precise rule writes first (OR IGNORE leaves the folder to it)
            levels = parse_pattern(rule["pattern"])
            return (-(pattern_specificity(levels) if levels else 0), -len(rule["root"]), rule["id"])

        for rule in sorted(rules, key=precision):
            source = f"auto:{rule['id']}"
            levels = parse_pattern(rule["pattern"]) if rule["enabled"] else None
            if levels is None:
                continue
            for name in pattern_names(levels):
                if not any(d["name"].lower() == name.lower() for d in defs) and name.lower() not in (u.lower() for u in unknown):
                    unknown.append(name)
            prefix = rule["root"].rstrip(os.sep) + os.sep
            rows = self.db.execute(
                "SELECT path FROM files WHERE is_dir = 1 AND substr(path, 1, ?) = ?", (len(prefix), prefix)
            ).fetchall()
            for (folder,) in rows:
                for name, text in pattern_assign(levels, rule["root"], folder):
                    d = next((d for d in defs if d["name"].lower() == name.lower()), None)
                    if d is None:
                        continue
                    before = meta_config_json(d["config"])
                    value = parse_input(d, text, today)
                    if meta_config_json(d["config"]) != before:
                        self.db.execute("UPDATE meta_defs SET config = ? WHERE id = ?", (meta_config_json(d["config"]), d["id"]))
                    if value is None:
                        continue
                    # OR IGNORE: a value that is already there (typed, or from another rule) stays
                    written += self.db.execute(
                        "INSERT OR IGNORE INTO meta_values (path, def_id, value, source) VALUES (?, ?, ?, ?)",
                        (folder, d["id"], value, source),
                    ).rowcount
        self.changed()
        return written, unknown


# ==================================================================================================
# meta properties: what a value means
# ==================================================================================================

# The same rules as pyegui_core::meta of finder-rs. The values are kept as text in meta_values.value:
#
#   text, longtext  as typed              number  a decimal number ("12", "3.5")      bool  "1" or "0"
#   date            seconds since 1970    formula nothing: computed from config.formula when shown
#   choice          the id of an option ("3"), or with `multiple` a JSON list of ids ("[3,5]")
#
# A choice keeps the id of an option, never its label, so renaming or merging options leaves the values alone.

META_TYPES = [
    ("text", "Texte"),
    ("longtext", "Texte long"),
    ("number", "Nombre"),
    ("bool", "Oui / non"),
    ("date", "Date"),
    ("choice", "Liste de choix"),
    ("formula", "Formule"),
]
META_LABELS = dict(META_TYPES)
META_COLUMN_TYPE = {"text": "text", "longtext": "text", "formula": "text", "number": "number", "date": "date", "bool": "choice", "choice": "choice"}


def meta_config(text):
    """the configuration of a property (meta_defs.config, JSON) with its defaults: mode ("closed" or "open"),
    multiple, options [{id, label, color}], next_id, unit, decimals, formula, group (the category in the pane) and, for
    a date, time (a time of day) and range (a start and an end, stored as `start..end` in seconds)"""
    try:
        raw = json.loads(text)
    except (TypeError, ValueError):
        raw = {}
    if not isinstance(raw, dict):
        raw = {}
    options = [
        {"id": int(o["id"]), "label": str(o.get("label", "")), "color": str(o.get("color") or "")}
        for o in raw.get("options") or []
        if isinstance(o, dict) and isinstance(o.get("id"), int)
    ]
    decimals = raw.get("decimals")
    return {
        "group": str(raw.get("group") or ""),
        "mode": "open" if raw.get("mode") == "open" else "closed",
        "multiple": bool(raw.get("multiple")),
        "options": options,
        "next_id": raw["next_id"] if isinstance(raw.get("next_id"), int) else 0,
        "unit": str(raw.get("unit") or ""),
        "decimals": decimals if isinstance(decimals, int) and not isinstance(decimals, bool) else None,
        "formula": str(raw.get("formula") or ""),
        "time": bool(raw.get("time")),
        "range": bool(raw.get("range")),
    }


def meta_config_json(config):
    return json.dumps(config, separators=(",", ":"), ensure_ascii=False)


def cfg_find(config, label):
    wanted = label.strip().lower()
    return next((o["id"] for o in config["options"] if o["label"].lower() == wanted), None)


def cfg_label(config, option):
    return next((o["label"] for o in config["options"] if o["id"] == option), None)


def cfg_add(config, label):
    """adds an option (the id of the one already there if its label exists, case ignored); None for an empty label"""
    label = label.strip()
    if not label:
        return None
    found = cfg_find(config, label)
    if found is not None:
        return found
    new = max(config["next_id"], max((o["id"] for o in config["options"]), default=0) + 1)  # ids are never reused
    config["next_id"] = new + 1
    config["options"].append({"id": new, "label": label, "color": ""})
    return new


def cfg_rename(config, option, label):
    """renames an option; False if the label is empty or another option has it"""
    label = label.strip()
    other = cfg_find(config, label)
    if not label or (other is not None and other != option):
        return False
    for o in config["options"]:
        if o["id"] == option:
            o["label"] = label
            return True
    return False


def cfg_remove(config, option):
    config["options"] = [o for o in config["options"] if o["id"] != option]


def cfg_move(config, option, delta):
    """moves an option by `delta` places (the order of the list is the order of the sort)"""
    ids = [o["id"] for o in config["options"]]
    if option in ids:
        at = ids.index(option)
        config["options"].insert(max(0, min(len(ids) - 1, at + delta)), config["options"].pop(at))


def decode_ids(text):
    """the ids a stored choice holds: one id ("3") or a list ("[3,5]")"""
    text = str(text).strip()
    try:
        if text.startswith("["):
            ids = json.loads(text)
            return [i for i in ids if isinstance(i, int)] if isinstance(ids, list) else []
        return [int(text)]
    except ValueError:
        return []


def encode_ids(ids, multiple):
    """the stored form of the ids of a choice; none gives an empty text (no value)"""
    if not ids:
        return ""
    return json.dumps(list(ids), separators=(",", ":")) if multiple else str(ids[0])


def number_text(n):
    return str(int(n)) if float(n).is_integer() else repr(float(n))


def day_text(seconds):
    """a stored date as the columns write it"""
    try:
        return datetime.fromtimestamp(float(seconds), timezone.utc).strftime("%d/%m/%Y")
    except (ValueError, OverflowError, OSError):
        return ""


def day_seconds(day):
    """the seconds since 1970 of a day: midnight UTC, a date has no time zone"""
    return int(datetime(day.year, day.month, day.day, tzinfo=timezone.utc).timestamp())


def date_parts(text):
    """the start and the end of a stored date: `1700000000` is one date, `1700000000..1700086400` a range"""

    def seconds(part):
        try:
            n = float(part)
        except ValueError:
            return None
        return n if n == n and abs(n) != float("inf") else None

    start, found, end = str(text).strip().partition("..")
    return seconds(start), (seconds(end) if found else None)


def date_label(d, text):
    """a stored date written by the configuration of its property: 12/03/2026, 12/03/2026 14:30, and
    12/03/2026 → 20/03/2026 for a range"""
    fmt = "%d/%m/%Y %H:%M" if d["config"].get("time") else "%d/%m/%Y"

    def one(n):
        try:
            return datetime.fromtimestamp(n, timezone.utc).strftime(fmt)
        except (ValueError, OverflowError, OSError):
            return ""

    start, end = date_parts(text)
    if start is None:
        return ""
    return one(start) if end is None else f"{one(start)} → {one(end)}"


def date_typed(d, text):
    """the stored form of a date typed (a day, a day and a time, or a range by the configuration), None when it
    is not one"""
    t = text.strip()
    config = d["config"]

    def one(part):
        clock = re.search(r"\s(\d{1,2})[:h](\d{2})$", part.strip()) if config.get("time") else None
        day = parse_date(part.strip()[: clock.start()] if clock else part.strip())
        if not day:
            return None
        return day_seconds(day) + (int(clock.group(1)) * 3600 + int(clock.group(2)) * 60 if clock else 0)

    if config.get("range") and config.get("time"):
        # "12/03/2026 09:30 → 20/03/2026 18:00" (what the calendar writes), or one date with its time
        a, _, b = t.partition("→")
        start, end = one(a), one(b) if b.strip() else None
        start = start if start is not None else end
        if start is None:
            return None
        if end is None or end == start:
            return str(start)
        return f"{min(start, end)}..{max(start, end)}"
    if config.get("range"):
        start, end = parse_date_range(t) or (None, None)
        start = start or end
        if start is None:
            return None
        if end is None or end == start:
            return str(day_seconds(start))
        return f"{day_seconds(start)}..{day_seconds(end)}"
    clock = re.search(r"\s(\d{1,2})[:h](\d{2})$", t) if config.get("time") else None
    day = parse_date(t[: clock.start()] if clock else t)
    if not day:
        return None
    return str(day_seconds(day) + (int(clock.group(1)) * 3600 + int(clock.group(2)) * 60 if clock else 0))


def meta_display(d, text):
    """a value as the person reads it (a date is written by day_text)"""
    kind, config = d["type"], d["config"]
    if kind == "number":
        try:
            n = float(text)
        except ValueError:
            return text
        digits = config["decimals"] if config["decimals"] is not None else (0 if n.is_integer() else 2)
        body = f"{n:.{digits}f}"
        return f"{body} {config['unit']}" if config["unit"] else body
    if kind == "bool":
        return "Oui" if text.strip() == "1" else "Non"
    if kind == "choice":
        return ", ".join(cfg_label(config, i) or "?" for i in decode_ids(text))
    return text


def meta_one(d, text):
    return date_label(d, text) if d["type"] == "date" else meta_display(d, text)


def meta_column_value(d, text):
    """the value of a row in a column, to sort and filter: a number or a date by its seconds, the rest as text"""
    if text is None:
        return None
    if d["type"] == "date":
        return date_parts(text)[0]
    if d["type"] == "number":
        try:
            return float(text)
        except ValueError:
            return None
    return meta_display(d, text)


# inheritance and summary


def meta_parent(path):
    """the folder that holds a path, None at the root"""
    trimmed = path.rstrip(os.sep)
    at = trimmed.rfind(os.sep)
    return path[:at] if at > 0 else None


def meta_resolve(values, keys, path, is_dir, virt=None):
    """what an item has for a property once the folders around it are taken into account. `values` holds the own
    values by stored path, `keys` the same paths sorted. Returns ("own", value), ("inherited", value, folder),
    ("summary", {value: count}, items) or None: the path itself wins, then its nearest folder; a folder that has
    neither gets the summary of what is below it. `virt(path, is_self)` gives a folder with no stored value the
    one of the rules of the indexation (see rule_value), so a folder the index does not know is read like the others."""
    value = values.get(path)
    if value is None and virt:
        value = virt(path, True)
    if value is not None:
        return ("own", value)
    at = path
    while True:
        parent = meta_parent(at)
        if parent is None:
            break
        value = values.get(parent)
        if value is None and virt:
            value = virt(parent, False)
        if value is not None:
            return ("inherited", value, parent)
        at = parent
    if not is_dir():
        return None
    start = path.rstrip(os.sep) + os.sep
    end = path.rstrip(os.sep) + chr(ord(os.sep) + 1)  # what comes after every path that starts with `folder/`
    counts, items = {}, 0
    for i in range(bisect.bisect_left(keys, start), bisect.bisect_left(keys, end)):
        value = values[keys[i]]
        counts[value] = counts.get(value, 0) + 1
        items += 1
    return ("summary", counts, items) if items else None


def meta_more(items):
    shown = ", ".join(items[:3])
    return f"{shown} (+{len(items) - 3})" if len(items) > 3 else shown


def meta_summary_text(d, counts, items):
    kind = d["type"]
    numbers = []
    for value in counts:
        try:
            numbers.append(float(value))
        except ValueError:
            pass
    if kind in ("number", "date"):
        if not numbers:
            return ""
        low, high = min(numbers), max(numbers)
        write = (lambda n: meta_display(d, number_text(n))) if kind == "number" else day_text
        return write(low) if low == high else f"{write(low)} – {write(high)}"
    if kind == "bool":
        return f"{sum(n for v, n in counts.items() if v.strip() == '1')}/{items} oui"
    if kind == "choice":
        used = {i for value in counts for i in decode_ids(value)}  # in the order of the list
        return meta_more([o["label"] for o in d["config"]["options"] if o["id"] in used])
    return meta_more([v.splitlines()[0] if v.splitlines() else "" for v in counts])


def meta_resolved_text(d, resolved):
    """the text of a resolved value (empty for none)"""
    if resolved is None:
        return ""
    if resolved[0] == "summary":
        return meta_summary_text(d, resolved[1], resolved[2])
    return meta_one(d, resolved[1])


def meta_resolved_value(d, resolved):
    """the value of a resolved property in a column: a summary of numbers or dates sorts by its lowest"""
    if resolved is None:
        return None
    if resolved[0] != "summary":
        return meta_column_value(d, resolved[1])
    if d["type"] in ("number", "date"):
        numbers = []
        for value in resolved[1]:
            try:
                numbers.append(float(value))
            except ValueError:
                pass
        return min(numbers) if numbers else None
    return meta_summary_text(d, resolved[1], resolved[2])


# formulas: the text of a template where {name} is replaced by the value of name, like an f-string


def file_var(path, name):
    """the variables every item has: filename (name), stem, ext, parent (folder), path, size and modified; None for
    another name"""
    path = Path(path)
    name = name.lower()
    if name in ("filename", "name", "file"):
        return path.name
    if name == "stem":
        return path.stem
    if name == "ext":
        return path.suffix.lstrip(".")
    if name in ("parent", "folder"):
        return path.parent.name
    if name == "path":
        return str(path)
    try:
        if name == "size":
            return str(path.stat().st_size) if path.is_file() else ""
        if name == "modified":
            return datetime.fromtimestamp(path.stat().st_mtime, timezone.utc).strftime("%d/%m/%Y")
    except OSError:
        return ""
    return None


def formula_spec(value, spec):
    if spec == "":
        return value
    if spec == "upper":
        return value.upper()
    if spec == "lower":
        return value.lower()
    if spec == "trim":
        return value.strip()
    if spec == "title":
        return " ".join(w[:1].upper() + w[1:].lower() for w in value.split(" "))
    try:
        n = float(value.strip().replace(",", "."))
    except ValueError:
        return value
    if spec.startswith(".") and spec.endswith("f") and spec[1:-1].isdigit():
        return f"{n:.{int(spec[1:-1])}f}"
    if spec.endswith("d") and spec[:-1].isdigit():
        width = int(spec[:-1])
        return format(int(n), f"0{width}d") if spec.startswith("0") else format(int(n), f">{width}d")
    return value


def eval_formula(template, var):
    """`{name}` is replaced by var(name) (None gives nothing); `{name:spec}` formats it: upper, lower, title, trim,
    .2f (decimals), 03d (zeros in front). `{{` and `}}` are a brace."""
    out, i = [], 0
    while i < len(template):
        c = template[i]
        if c == "{" and template[i + 1 : i + 2] == "{":
            out.append("{")
            i += 2
        elif c == "}" and template[i + 1 : i + 2] == "}":
            out.append("}")
            i += 2
        elif c == "{":
            end = template.find("}", i + 1)
            if end < 0:
                out.append(template[i:])  # an unclosed brace stays as it is
                break
            name, _, spec = template[i + 1 : end].partition(":")
            out.append(formula_spec(var(name.strip()) or "", spec.strip()))
            i = end + 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


# rules of the indexation: a folder structure that names properties, {project}/{entreprise}/{chapter}.
# The first folder under the root is the project, the one under it the entreprise, and so on. A part that is
# not {name} (*, _, or any text) is a level that gives nothing.


def parse_pattern(text):
    """the levels of a pattern: (kind, text, sets) where kind is "name" for {n}, "any" for * or _, "fixed" for a
    folder name the level must have (case ignored), and sets the [name=value] pairs the level gives to its folder.
    None when the text names no property at all"""
    levels = []
    for part in (p.strip() for p in text.replace("\\", "/").split("/")):
        if not part:
            continue
        sets = []
        if part.endswith("]") and "[" in part:
            head, _, inside = part[:-1].rpartition("[")
            part = head.strip()
            for one in inside.split(";"):
                name, eq, value = one.partition("=")
                if eq and name.strip() and value.strip():
                    sets.append((name.strip(), value.strip()))
        inside, except_ = (part[1:-1].strip() if part.startswith("{") and part.endswith("}") else None), ()
        if inside and "!" in inside:
            inside, _, refused = inside.partition("!")
            inside = inside.strip()
            except_ = tuple(x.strip().lower() for x in refused.split("|") if x.strip())
        if inside:
            levels.append(("name", inside, sets, except_))
        elif part in ("", "*", "_") or inside is not None:
            levels.append(("any", None, sets, except_))
        else:
            levels.append(("fixed", part, sets, except_))
    return levels if any(k == "name" or sets for k, _, sets, _e in levels) else None


def pattern_names(levels):
    """the properties a pattern fills or sets, in order of level"""
    out = []
    for kind, text, sets, _except in levels:
        if kind == "name":
            out.append(text)
        out.extend(n for n, _ in sets)
    return out


def pattern_specificity(levels):
    """how many levels name a folder: of two rules that give the same folder a value, the more precise wins"""
    return sum(1 for k, _, _, _e in levels if k == "fixed")


def pattern_assign(levels, root, folder):
    """what a folder gives: a list of (property, text), if it is under `root` and the folders above it have the
    names the pattern asks: the name of the level filled with the name of the folder, and the values the level sets.
    `root` and `folder` are stored paths."""
    base = root.rstrip(os.sep)
    if not folder.startswith(base + os.sep):
        return []
    parts = [p for p in folder[len(base) + 1 :].split(os.sep) if p]
    if not parts or len(parts) > len(levels):
        return []
    for (kind, text, _, refused), part in zip(levels, parts):
        if (kind == "fixed" and text.lower() != part.lower()) or part.lower() in refused:
            return []
    kind, text, sets, _refused = levels[len(parts) - 1]
    return ([(text, parts[-1])] if kind == "name" else []) + list(sets)


def rules_by_precision(rules):
    """the enabled rules that have a valid pattern as (root, levels), the most precise first: more fixed names in
    the pattern, then a deeper root, then the older"""
    found = [(r, parse_pattern(r["pattern"])) for r in rules if r["enabled"]]
    found = [(r, lv) for r, lv in found if lv]
    found.sort(key=lambda x: (-pattern_specificity(x[1]), -len(x[0]["root"]), x[0]["id"]))
    return [(r["root"], lv) for r, lv in found]


def rule_value(rules, d, folder):
    """what the rules give a folder for a property without the index: the value of the first rule whose pattern
    names the property at the level of the folder. None for a list that does not have the label yet (indexing adds it)."""
    for root, levels in rules:
        for name, text in pattern_assign(levels, root, folder):
            if name.lower() != d["name"].lower():
                continue
            copy = {**d, "config": meta_config(meta_config_json(d["config"]))}
            before = meta_config_json(copy["config"])
            value = parse_input(copy, text)
            return value if value is not None and meta_config_json(copy["config"]) == before else None
    return None


def parse_input(d, text, today=None):
    """the stored value of a text for a property (a folder name read by a rule, say). For an open list a new label
    joins the list, so d["config"] may change: the caller saves it. None when the text is not a value of the type
    (a closed list that does not have it, a number that is not one...)."""
    t = text.strip()
    if not t:
        return None
    kind, config = d["type"], d["config"]
    if kind in ("text", "longtext"):
        return text
    if kind == "number":
        try:
            n = float(t.replace(",", "."))
        except ValueError:
            return None
        return number_text(n) if n == n and abs(n) != float("inf") else None
    if kind == "date":
        return date_typed(d, t)
    if kind == "bool":
        low = t.lower()
        return "1" if low in ("1", "oui", "yes", "true", "vrai") else "0" if low in ("0", "non", "no", "false", "faux") else None
    if kind == "choice":
        option = cfg_find(config, t)
        if option is None and config["mode"] == "open":
            option = cfg_add(config, t)
        return None if option is None else encode_ids([option], config["multiple"])
    return None


# ==================================================================================================
# what a PDF says about itself
# ==================================================================================================

# What a PDF says about itself, for the index of the Finder example: `pyegui.pdf_info`.
#
#     info = read_pdf_info("contract.pdf")
#     info["pages"], info["encrypted"], info["can_print"], info["title"], info["created"]
#
# Nothing is raised: a file that cannot be read gives the reason in info["error"]. The file is read
# and parsed by the Rust code of pyegui with the GIL released, so it can be called from any thread
# without the window stuttering (nothing to install, no worker process: it replaces pypdf).
#
# The permissions (can_print, can_copy...) are those of the PDF; only the viewers respect them. A
# PDF that asks a password to be opened (needs_password) gives neither its pages nor its metadata,
# the permissions are still read, they are not encrypted. One that has only an owner password opens
# with an empty one, which is how every viewer opens it.
#

# column -> its name for the window
PERMISSIONS = {
    "can_print": "impression",
    "can_copy": "copie du contenu",
    "can_modify": "modification",
    "can_annotate": "annotations",
    "can_fill_forms": "remplissage des formulaires",
    "can_assemble": "assemblage des pages",
}
TEXT_FIELDS = ("title", "author", "subject", "keywords", "creator", "producer")
COLUMNS = (
    "pages", "encrypted", "needs_password", *PERMISSIONS, *TEXT_FIELDS,
    "created", "modified", "pdf_version", "error",
)


def read_pdf_info(path):
    """the information of a PDF as a dict with the keys of COLUMNS (None where unknown). Safe to
    call from any thread."""
    info = pyegui.pdf_info(str(path))
    return {column: info.get(column) for column in COLUMNS}


def restrictions(info):
    """the names of what the PDF forbids, as a list (empty: everything is allowed or unknown)"""
    return [name for column, name in PERMISSIONS.items() if info.get(column) == 0]



BACKDROP = {"win32": Backdrop.ACRYLIC, "darwin": Backdrop.LIQUID_GLASS}.get(
    sys.platform
)
MACOS = sys.platform == "darwin"
CUSTOM_TITLEBAR = sys.platform == "win32"  # no title bar of the system: the window buttons are drawn at the left like on macOS
# the id the taskbar groups the windows of the app by: scripts/make_shortcut_windows.py gives the
# same one to the shortcut, so a pinned Finder opens its window under its own icon
APP_USER_MODEL_ID = "pyegui.Finder"
# the window icon; the green one for the bundle "Finder Py.app" (made by scripts/make_app_macos.py), to tell it from the Rust Finder
APP_ICON = Path(__file__).resolve().parent / "app_icon" / "finder_green_256.png"  # always the green one: the blue one is the Rust Finder
HOME = Path.home()
ICONS_DIR = (
    Path(__file__).resolve().parent / "icons"
)  # white SVG icons, tinted to the theme

GAP = 4  # between two boxes
H = GAP // 2  # each box gives half of the gap on the sides that face another box
TREE, LIST, ICONS = 0, 1, 2  # the order of the segmented control of the toolbar
LIGHT, DARK, SYSTEM = 0, 1, 2
NO_GLASS, PARTIAL, FULL = 0, 1, 2
ACCENTS = {
    "Blue": "#3b82f6",
    "Violet": "#8b5cf6",
    "Green": "#10b981",
    "Orange": "#f97316",
}

TEXT_SUFFIXES = {
    ".py",
    ".rs",
    ".md",
    ".txt",
    ".toml",
    ".rst",
    ".feature",
    ".json",
    ".yml",
    ".yaml",
    ".cfg",
    ".lock",
    ".sh",
    ".js",
    ".css",
    ".html",
}
IMAGE_SUFFIXES = {".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp"}
EMOJIS = {
    ".py": "🐍",
    ".rs": "🦀",
    ".md": "📝",
    ".txt": "📝",
    ".rst": "📝",
    ".feature": "🥒",
    ".pdf": "📕",
    ".png": "🖼",
    ".jpg": "🖼",
    ".jpeg": "🖼",
    ".gif": "🖼",
    ".svg": "🖼",
    ".webp": "🖼",
    ".zip": "🗜",
    ".gz": "🗜",
    ".toml": "⚙",
    ".json": "⚙",
    ".yml": "⚙",
    ".yaml": "⚙",
    ".lock": "🔒",
}
KINDS = {
    ".py": "Python script",
    ".rs": "Rust source",
    ".pq": "Power Query source",
    ".md": "Markdown",
    ".txt": "Plain text",
    ".rst": "reStructuredText",
    ".feature": "Gherkin feature",
    ".pdf": "PDF document",
    ".png": "PNG image",
    ".jpg": "JPEG image",
    ".jpeg": "JPEG image",
    ".svg": "SVG image",
    ".toml": "TOML",
    ".json": "JSON",
    ".lock": "Lock file",
    ".zip": "ZIP archive",
}
NEW_TAG_COLORS = [
    "#ef4444",
    "#f97316",
    "#22c55e",
    "#3b82f6",
    "#a855f7",
    "#eab308",
    "#14b8a6",
]

# state

tags = (
    TagStore()
)  # the tags and what they are put on, in a SQLite file, see TagStore
tag_filter = Int(0)  # id of the tag whose items are shown instead of a folder, or 0
tag_title = {"id": 0, "fresh": False}  # the tag whose name is edited in the title of its view
tag_title_text = Str("")
tag_picker_open = Bool(False)  # the window to put tags on the selected items
tag_edit = {
    "id": 0,
    "loaded": 0,
}  # the tag edited in the manager, and the one the fields hold
tag_name = Str("")
tag_color = RGB(0.0, 0.0, 0.0)  # channels between 0 and 1
tag_parent = Int(0)
tag_cache = {
    "version": -1,
    "own": {},
    "effective": {},
    "all": [],
    "by_id": {},
}
tags_query = Str("")  # the search or creation field of the Tags pane
tag_query = Str("")  # what is typed in the window to tag the selection
tag_index = Int(0)  # the highlighted row of that window
tag_picker_state = {"query": "", "pointer": None, "just_opened": False}
find_name = Str("")  # the Recherche pane: part of the name,
find_ext = Str("")  # the extensions (py, md pdf),
find_scope = Int(0)  # 0: from the current folder, 1: everywhere in the index
find_folders = Bool(True)  # folders among the results
find_pages_min = Str("")  # filters on what pdf_info read of the PDF: number of pages,
find_pages_max = Str("")
find_protect = Int(0)  # 0: all, 1: encrypted, 2: not encrypted
find_pdf_text = Str("")  # a text of the title, author, subject or keywords
find_kind = Int(0)  # 0 all, 1 files, 2 folders, 3 PDF, 4 images
find_size_min = Str("")  # in MB
find_size_max = Str("")
find_days = Str("")  # modified within N days
find_sort = Int(0)  # 0 name, 1 size, 2 modified, 3 pages
find_desc = Bool(False)
find_needs_pw = Int(0)  # tri-states: 0 any, 1 yes, 2 no
find_error = Int(0)
find_no_copy = Bool(False)
find_no_print = Bool(False)
find_no_modify = Bool(False)
find_title = Str("")
find_author = Str("")
find_keywords = Str("")
find_producer = Str("")
find_version = Str("")
find_created_days = Str("")
FIND_EXTRA = ("find_kind", "find_size_min", "find_size_max", "find_days", "find_sort", "find_desc", "find_needs_pw",
              "find_error", "find_no_copy", "find_no_print", "find_no_modify", "find_title", "find_author",
              "find_keywords", "find_producer", "find_version", "find_created_days")
find_meta = []  # the criteria on the properties: {"def", "type", "op": Int (place in META_OPS), "text": Str, "option": Int}
find_auto = Bool(True)  # search by itself once the typing paused, otherwise with the button
find_state = {  # applied: the criteria of the rows shown; typed: those of the fields last frame
    "applied": None, "typed": None, "changed_at": 0.0, "rows": [], "more": False,
    "index": None, "pin": None, "job": 0, "running": False,
}
FIND_LIMIT = 100  # results kept: more is not readable in a pane, refine the criteria instead
FIND_DELAY = 0.3  # seconds without typing before an automatic search
watched = []  # the folders watched for the Activités pane (the watcher below keeps them watched)
activity = []  # what happened in them, newest last: {"time", "kind", "path", "root", "text"}
MAX_ACTIVITY = 2000
SAME_WRITE = 0.5  # seconds: the "modified" events of one write on the disk are told once
last_modified = {}  # path -> time of the last "modified" told
CREATED, MODIFIED, DELETED, RENAMED = "créé", "modifié", "supprimé", "renommé"
WATCH_COLORS = {
    CREATED: (34, 197, 94), MODIFIED: (234, 179, 8), DELETED: (239, 68, 68), RENAMED: (59, 130, 246),
}
WATCH_PANES = ("Dossiers surveillés", "Activités")  # closed until a folder is watched
JOB_PANES = ("Indexation", "Base SQL")  # closed until an indexation starts / until opened from the palette
DEBUG_LIMIT = 200  # rows shown by the Base SQL pane
debug_choice = Int(0)  # the Base SQL pane: the table picked,
debug_query = Str("")  # the query shown (a SELECT: the base is opened read-only),
debug_state = {"choice": -1, "headers": [], "rows": [], "types": [], "view": None, "error": "", "more": False, "ms": 0.0}  # and what it gave
# the columns of the base that hold a date (seconds since the epoch): shown as YYYY-MM-DD HH:MM:SS
DEBUG_DATE_COLUMNS = {"last_opened", "modified", "last_seen", "last_full_scan", "created", "read_at", "updated", "mtime"}
DEBUG_CHOICE_MAX = 12  # a column with at most this many different values is filtered by choice
indexing = {"running": False, "count": 0, "folder": "", "result": None}  # the folder index job

def command_line_target():
    """the path given on the command line (`finder.py <path>`, also what the Explorer menu passes): the folder to
    show, and the file to select or read when a file was given. A path that does not exist is ignored"""
    if len(sys.argv) < 2:
        return HOME, None
    raw = sys.argv[1].strip().rstrip('"')  # "C:\" in a quoted command line leaves a stray quote after the drive
    if len(raw) == 2 and raw[1] == ":":
        raw += "\\"
    try:
        path = Path(raw).expanduser().resolve()
    except OSError:
        return HOME, None
    if path.is_dir():
        return path, None
    if path.is_file():
        return path.parent, path
    return HOME, None


start, start_file = command_line_target()
history = [start]
position = Int(0)
selected = Str("")  # the item the single-item commands act on: the last one clicked
picked = set()  # paths of all the selected items
vues_picked = {"owner": "", "paths": []}  # the items selected in the .vues shown (`owner`), told by its "select" event
anchor = Str("")  # where a range with Shift starts
scroll_target = Str("")  # path of the item the view has to scroll to this frame
view = Int(TREE)
search = Str("")
show_sidebar = Bool(True)
blue_folders = Bool(not MACOS)  # Windows: the folders in the blue of the Finder, not the yellow of the Explorer
# the look of the app, one for each theme (light, dark), like finder-rs: the background (the glass of the system, a
# picture or a color), the three glasses, the outlines, the text; and the fonts and the accent, for both themes
BACKGROUND_TYPES = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"}
LAYOUT_REGIONS = ("sidebar", "topbar", "bottombar", "dock")  # the regions of the layout that the panel changes
SHELL_KEYS = ("background", "window_shadow", "tint", "opacity", "blur", "luminance", "contrast", "saturation", "transparency", "controls_offset")
TAB_REGION_KEYS = ("tab_radius", "tab_outline")
REGION_KEYS = ("margin", "outline_shown", "outline_width", "outline_color", "rounding", "sheet", "gap", "inner_margin") + TAB_REGION_KEYS
EFFECTS = ("opacity", "blur", "luminance", "contrast", "saturation", "transparency")
BACKDROP_MODES = (("liquid_glass", "Glass"), ("liquid_glass_clear", "Glass clear"), ("vibrancy", "Vibrancy"))
WINDOWS_BACKDROP_MODES = (
    ("mica", "Mica"),
    ("mica_light", "Mica clair"),
    ("mica_dark", "Mica sombre"),
    ("tabbed", "Tabbed"),
    ("tabbed_light", "Tabbed clair"),
    ("tabbed_dark", "Tabbed sombre"),
    ("acrylic", "Acrylique"),
    ("blur", "Flou"),
)


def unit(color):
    return tuple(c / 255 for c in color)


def rgb_of(holder):
    return tuple(round(max(0.0, min(1.0, c)) * 255) for c in (holder.r, holder.g, holder.b))


class Look:
    """the settings of one theme. What is not chosen is not applied: the style sheet and the defaults of the shell stay.
    `shell` holds the values the user gave to ctx.set_shell (background, tint, effects, window buttons, shadow), `regions`
    the rules he gave to ctx.set_layout for each region (margin, outline, rounding, sheet), the names being the ones of the
    tokens `shell.*` and `layout.<region>.*`"""

    def __init__(self, dark):
        self.dark = dark
        self.reset()

    def reset(self):
        self.shell = {}
        self.image_wanted = False  # "Image" chosen in the panel, the path not given yet
        self.regions = {r: {} for r in LAYOUT_REGIONS}
        self.outline = [RGBA(0.5, 0.5, 0.5, 0.27), RGBA(0.5, 0.5, 0.5, 0.14)]  # active tabs and panes, inactive tabs
        self.outline_set = [False, False]
        self.outline_width = [Float(1.0), Float(1.0)]
        self.text = RGB(*unit((230, 230, 235) if self.dark else (30, 30, 34)))
        self.text_set = False

    def style_signature(self):
        """what the style of the app is made from"""
        return (
            tuple(o.to_tuple() if s else None for o, s in zip(self.outline, self.outline_set)),
            tuple(round(w.value, 2) for w in self.outline_width),
            rgb_of(self.text) if self.text_set else None,
        )

    def user_signature(self):
        """what is given to the shell and to the layout"""
        return json.dumps([self.shell, self.regions], sort_keys=True, default=list)

    def to_dict(self):
        return {
            "shell": self.shell,
            "regions": self.regions,
            "outline": [list(o.to_tuple()) if s else None for o, s in zip(self.outline, self.outline_set)],
            "outline_width": [w.value for w in self.outline_width],
            "text": list(rgb_of(self.text)) if self.text_set else None,
        }

    def load(self, saved):
        if not isinstance(saved, dict):
            return

        def numbers(value, count):
            return isinstance(value, (list, tuple)) and len(value) == count and all(isinstance(v, (int, float)) for v in value)

        if isinstance(saved.get("shell"), dict):
            self.shell = {k: v for k, v in saved["shell"].items() if k in SHELL_KEYS}
            if numbers(self.shell.get("controls_offset"), 2):
                self.shell["controls_offset"] = tuple(self.shell["controls_offset"])
            else:
                self.shell.pop("controls_offset", None)
        if isinstance(saved.get("regions"), dict):
            for r in LAYOUT_REGIONS:
                if isinstance(saved["regions"].get(r), dict):
                    self.regions[r] = {k: v for k, v in saved["regions"][r].items() if k in REGION_KEYS}
        dock_values = self.regions["dock"]
        if "tab_radius" in dock_values and (
            isinstance(dock_values["tab_radius"], bool) or not isinstance(dock_values["tab_radius"], (int, float))
        ):
            dock_values.pop("tab_radius")
        if dock_values.get("tab_outline") not in ("separate", "joined"):
            dock_values.pop("tab_outline", None)
        for i, value in enumerate(saved.get("outline") or []):
            if i < 2 and numbers(value, 4):
                r, g, b, a = value
                self.outline[i].r, self.outline[i].g, self.outline[i].b, self.outline[i].a = r / 255, g / 255, b / 255, a / 255
                self.outline_set[i] = True
        for i, value in enumerate(saved.get("outline_width") or []):
            if i < 2 and isinstance(value, (int, float)):
                self.outline_width[i].value = float(value)
        if numbers(saved.get("text"), 3):
            self.text.r, self.text.g, self.text.b = unit(saved["text"])
            self.text_set = True


looks = [Look(False), Look(True)]
font_choice = {"ui": Int(0), "terminal": Int(0)}  # the index in installed_fonts(), 0 for the default font
font_sizes = {
    "ui": Float(14.0),
    "terminal": Float(13.0),
    "files": Float(14.0),
    "tabs": Float(14.0),
    "section": Float(13.0),
    "breadcrumb": Float(14.0),
    "info": Float(12.0),
}
list_icon_size = Float(16.0)  # the side of the icons of the list view
tree_icon_size = Float(16.0)
icon_view_size = Float(56.0)
list_icon_set = Bool(False)  # the user chose it, else the style sheet decides
font_overrides = {which: Bool(False) for which in ("files", "tabs", "section", "breadcrumb", "info")}
accent_custom = Bool(False)  # the accent is the color of the picker, not one of ACCENTS
accent_rgb = RGB(*unit((0x3B, 0x82, 0xF6)))
term_opacity = Float(0.2)  # how opaque the background of the terminals is, 1 is opaque
bg_open = Bool(False)  # the panel of the look
look_applied = {"style": None}  # what was given to pyegui last


def current_look():
    return looks[1 if context[0].is_dark_theme else 0]


def accent_value():
    """the accent: the one of the style sheet, else the color of the picker, or one of the four first"""
    given = app("accent")
    if given:
        return given
    return "#%02x%02x%02x" % rgb_of(accent_rgb) if accent_custom.value else ACCENTS[accent_name.value]
md_number = Bool(False)  # the headings of the markdown notes are numbered (at the display only)
md_toc = Bool(True)  # [TOC], [[_TOC_]] and <!-- toc --> alone on a line become the table of contents
show_hidden = Bool(False)  # the hidden items (a name with a dot, a hidden flag), faded when shown
path_edit_asked = [False]  # Cmd+L: the path bar opens its field at its next frame (the breadcrumb edits itself)
ZONES = ["sidebar", "content", "dock"]  # F6 goes through them, left to right
focus_zone = Str(
    "content"
)  # the part of the window the keyboard acts on, see keyboard()
show_dock = Bool(True)  # the dock around the files: Actions, Preview and Tags
renaming = Str("")  # path being renamed, or ""
integration_note = Str("")  # the result of installing or removing the Explorer menu entries, shown in a dialog
new_name = Str("")
palette_open = Bool(False)  # the action palette: a searchable list of the actions below
palette_query = Str("")
palette_index = Int(0)  # the highlighted action, moved by the keyboard or the mouse
file_clipboard = {"paths": [], "cut": False}
theme = Int(LIGHT)
glass = Int(FULL)
# the layout, like the window of the Claude app: the sidebar runs along the whole height of the
# window, without gap nor corners; it and the body are cut in three bands of the same heights (top,
# content, bottom) whose lines continue from one to the other
TOP_H, BOTTOM_H = 40, 40  # the heights of the top and bottom bands, in the sidebar and the body
CLEAR = (0, 0, 0, 0)
# the boxes layout: the margins outside the sidebar (left, top, right, bottom) and its corners
accent_name = Str("Blue")
pill_tabs = Bool(False)
started = Bool(False)
context = []  # the Context, kept on the first frame

listing_cache = {}  # folder -> (version of the watcher, entries): read again when the disk changed

# the views of the files: state objects of pyegui, sharing one watcher of the disk
watcher = FileWatcher()
reading = Str("")  # a markdown or source file shown in the central view instead of the files, "" for none
reading_cache = {"path": None, "text": ""}
# a PDF shown in the central view like a markdown file: its document and its view, read again when it is saved
zoom_pick = Int(-1)  # the segment of the zoom controls just clicked
image_state = ImageView()  # the zoom and the place of the image read
pdf_reader = {"path": None, "doc": None, "view": None}
pdf_query = Str("")  # the text searched in it
pdf_searched = [""]
pdf_password = Str("")
pdf_dark = Bool(False)
pdf_continuous = Bool(True)  # all the pages one after the other, or one page at a time
pdf_grid = Bool(False)  # the thumbnails of all the pages instead of the pages
pdf_tool = Int(0)  # what a drag does on the pages: 0 selects text, 1 moves the pages (pan)
pdf_thumb_size = Int(150)  # their size
pdf_preview = {"key": None, "doc": None}  # the first page shown in the Preview pane
tree = FileTreeView("tree", start, watcher=watcher, activatable_dirs=True)
# navigate=False: a double click or Enter comes back in activated, the Finder opens it itself
files_list = FileListView("list", start, watcher=watcher, navigate=False)
files_icons = FileIconView("icons", start, watcher=watcher, navigate=False)
files_icons.icon_size = 56
tree_menu = {"paths": None}  # the items right-clicked in a view this frame


# files


def current():
    return history[position.value]


def human_size(size):
    for unit in ["bytes", "KB", "MB", "GB"]:
        if size < 1000 or unit == "GB":
            return f"{size:.0f} {unit}" if unit == "bytes" else f"{size:.1f} {unit}"
        size /= 1000


def entry(path):
    try:
        stat = path.stat()
    except OSError:
        return None
    is_dir = path.is_dir()
    suffix = path.suffix.lower()
    return {
        "path": path,
        "name": path.name or str(path),
        "is_dir": is_dir,
        "emoji": "📁" if is_dir else EMOJIS.get(suffix, "📄"),
        "kind": "Folder"
        if is_dir
        else KINDS.get(suffix, f"{suffix[1:].upper()} file" if suffix else "Document"),
        "size": "--" if is_dir else human_size(stat.st_size),
        "modified": datetime.fromtimestamp(stat.st_mtime).strftime("%d %b %Y at %H:%M"),
    }


def listing(folder):
    """the items of a folder, from the watcher: read again only when something changed on the disk"""
    cached = listing_cache.get(folder)
    stamp = (watcher.version, show_hidden.value)
    if cached is None or cached[0] != stamp:
        entries = [
            e
            for e in (entry(Path(d["path"])) for d in watcher.list_dir(folder, hidden=show_hidden.value))
            if e
        ]
        # folders first, then by name like the Finder
        listing_cache[folder] = (
            stamp,
            sorted(entries, key=lambda e: (not e["is_dir"], e["name"].lower())),
        )
    return listing_cache[folder][1]


def listing_here():
    """what the content shows: the folder, or the items of the tag chosen in the sidebar"""
    if not tag_filter.value:
        return listing(current())
    key = ("tag", tag_filter.value, tags.version, watcher.version)
    if key not in listing_cache:
        entries = [
            e for e in (entry(Path(p)) for p in tags.tagged_with(tag_filter.value)) if e
        ]
        for old in [k for k in listing_cache if isinstance(k, tuple)]:
            del listing_cache[old]  # the views of the tag in its former states
        listing_cache[key] = sorted(
            entries, key=lambda e: (not e["is_dir"], e["name"].lower())
        )
    return listing_cache[key]


def visible_entries():
    query = search.value.lower()
    return [e for e in listing_here() if query in e["name"].lower()]


def selected_entry():
    return entry(Path(selected.value)) if selected.value else None


def chosen():
    """the selected paths that still exist, in name order"""
    return sorted(
        (Path(p) for p in picked if Path(p).exists()), key=lambda p: p.name.lower()
    )


def deselect():
    picked.clear()
    selected.value = anchor.value = ""


def select_path(path):
    picked.clear()
    picked.add(str(path))
    selected.value = anchor.value = str(path)


def icon(item, size):
    """the icon of the Finder, or an emoji where the platform gives none"""
    uri = file_icon(str(item["path"]), size)
    if uri:
        image(uri, size=size)  # the room is kept while the icon loads
    else:
        # not selectable: inside icon_view's interactive() tile, a selectable label would
        # steal the click as a text selection instead of letting the tile's own click through
        label(item["emoji"], size=size * 0.8, selectable=False)


# navigation


def newest_python():
    """the most recent Python found: since 3.13 its prompt has colors, since 3.14 it colors the code"""
    # an app started from the Dock has a short PATH: look in the usual folders of Homebrew and python.org too
    extra = os.pathsep.join(["/opt/homebrew/bin", "/usr/local/bin", "/Library/Frameworks/Python.framework/Versions/Current/bin"])
    path = os.environ.get("PATH", "") + os.pathsep + extra
    for minor in range(20, sys.version_info.minor, -1):
        found = shutil.which(f"python3.{minor}", path=path)
        if found:
            return found
    return sys.executable


def nerd_font():
    """an installed Nerd Font, its Mono variant (icons one cell wide), for the icons of the prompt"""
    folders = [HOME / "Library" / "Fonts", Path("/Library/Fonts"), HOME / ".local" / "share" / "fonts"]
    if sys.platform == "win32":
        folders = [Path(os.environ.get("LOCALAPPDATA", "")) / "Microsoft" / "Windows" / "Fonts", Path(r"C:\Windows\Fonts")]
    for folder in folders:
        found = sorted(folder.glob("*NerdFontMono-Regular.[ot]tf")) if folder.is_dir() else []
        if found:
            return str(found[0])
    return None  # the monospace font of egui


# the colors of the terminals with the light theme and with the dark one (One Light, One Dark):
# the terminal takes those of the theme shown. Without them it is transparent, in the colors of egui
TERMINAL_LIGHT = dict(
    background="#fafafa",
    foreground="#383a42",
    cursor="#526fff",
    selection="#e5e5e6",
    palette=[
        "#383a42", "#e45649", "#50a14f", "#c18401", "#4078f2", "#a626a4", "#0184bc", "#a0a1a7",
        "#696c77", "#e45649", "#50a14f", "#c18401", "#4078f2", "#a626a4", "#0184bc", "#fafafa",
    ],
)
TERMINAL_DARK = dict(
    background="#282c34",
    foreground="#abb2bf",
    cursor="#528bff",
    selection="#3e4451",
    palette=[
        "#3f4451", "#e06c75", "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2", "#d7dae0",
        "#4f5666", "#be5046", "#98c379", "#d19a66", "#61afef", "#c678dd", "#56b6c2", "#e6e6e6",
    ],
)

# how opaque the background of the terminals is (`term_opacity`, set in the Apparence window):
# below 1 the sheet and the backdrop show through

# the terminals of the dock at the bottom: states, created once, outside the update function.
# They start in the folder the Finder opens
shell = Terminal(cwd=str(start), font=nerd_font(), light=TERMINAL_LIGHT, dark=TERMINAL_DARK)  # apply_style gives them the colors of the style sheet
python = Terminal(
    cwd=str(start), shell=newest_python(), args=["-q"], font=nerd_font(), light=TERMINAL_LIGHT, dark=TERMINAL_DARK
)
follow_folder = Bool(True)  # the shell goes to the folder shown, with cd
shell_folder = {"path": start}  # where the shell was sent last


def cd_command(folder):
    if sys.platform == "win32":
        # PowerShell, the shell of the terminal on Windows (`cd /d` is the syntax of cmd.exe): the quotes of the
        # path are doubled and nothing in it is read as a wildcard
        return "Set-Location -LiteralPath '" + str(folder).replace("'", "''") + "'"
    return f" cd {shlex.quote(str(folder))}"  # the leading space keeps it out of the history


def follow_in_shell():
    """the shell follows the folder of the Finder, while the option is on"""
    if follow_folder.value and current() != shell_folder["path"] and not tag_filter.value:
        shell_folder["path"] = current()
        shell.run(cd_command(current()))


def shell_pane():
    def bar():
        toggle_value(follow_folder, "Suivre le dossier")
        if small_button_clicked("cd ici"):
            shell.run(cd_command(current()))
        if small_button_clicked("Redémarrer"):
            shell.restart(cwd=str(current()))

    horizontal(bar)
    terminal(shell, opacity=term_opacity.value)


def python_pane():
    terminal(python, opacity=term_opacity.value)


probe_cache = {}  # what a call that may block (a disconnected network drive) answered last


def probe(key, call, default, every=5.0):
    """the last answer of call(), asked again in a thread at most every `every` seconds. A call
    on a disconnected network drive can block for many seconds: the window must never wait for
    it, so it draws with the last answer (`default` until the first one arrives)"""
    now = time.monotonic()
    known = probe_cache.setdefault(key, {"value": default, "at": -1e9, "busy": False})
    if not known["busy"] and now - known["at"] > every:
        known["busy"] = True

        def work():
            try:
                known["value"] = call()
            except OSError:
                known["value"] = default
            known["at"] = time.monotonic()
            known["busy"] = False  # stays True while the system blocks: no thread piles up

        threading.Thread(target=work, daemon=True).start()
    return known["value"]


def is_dir_fast(path):
    """Path.is_dir() for what is drawn at every frame: never waits for a slow drive"""
    path = Path(path)
    return probe(("dir", str(path)), path.is_dir, True)


def exists_fast(path):
    path = Path(path)
    return probe(("exists", str(path)), path.exists, True)


def is_dir_within(path, seconds=1.5):
    """Path.is_dir() that gives up (False) after a while: for a click or the start of the app"""
    answer = []

    def work():
        try:
            answer.append(Path(path).is_dir())
        except OSError:
            answer.append(False)

    thread = threading.Thread(target=work, daemon=True)
    thread.start()
    thread.join(seconds)
    return bool(answer and answer[0])


def record_visit():
    """navigation records the folder shown and its files in the SQLite base (a thread, so the
    window never waits for the disk or the write lock)"""
    folder = current()

    def work():
        if tags.index_children(folder) is not None:
            tags.index_pdfs(folder)  # the page count and the metadata of the new or changed PDF

    threading.Thread(target=work, daemon=True).start()


# the .vues shown when a folder of the history was left, by the place of that folder in `history`: (the file, its view and
# its mode). Précédent and Suivant bring the preview back with the folder
history_views = {}


def remember_view():
    """what the viewer shows if it is a .vues: (the file, (its view, its mode)), else None"""
    path = reading.value
    if path and is_vues(path):
        return path, (vues_entry(path)["vf"].view, base_modes.get(path, 0))
    return None


def restore_view():
    """the .vues that was shown when the folder now shown was left, shown again"""
    shown = history_views.get(position.value)
    if shown and not reading.value and Path(shown[0]).is_file() and Path(shown[0]).parent == current():
        trail_show(shown[0], shown[1])


def go(folder):
    folder = Path(folder)
    shown = remember_view() if not trail["go"] else None
    close_reader()  # moving to a folder shows its files
    tag_filter.value = 0  # leaving a tag view
    if folder == current() or not is_dir_within(folder):
        return
    for place in [k for k in history_views if k > position.value]:
        del history_views[place]  # the stops after this one are dropped with the history
    if shown:
        history_views[position.value] = shown
    del history[position.value + 1 :]
    history.append(folder)
    position.value = len(history) - 1
    deselect()
    search.value = ""
    tags.opened(folder)
    record_visit()


def back():
    if reading.value:  # back from the viewer to the files first, after the notes followed by links
        if trail_step(-1):
            return
        leave_reader()
        return
    if position.value > 0:
        position.value -= 1
        deselect()
        record_visit()
        restore_view()


def up():
    """go to the parent folder and select the folder we come from, like the Finder"""
    child = current()
    go(child.parent)
    if current() != child:
        select_path(child)
        scroll_target.value = str(child)


def can_forward():
    return trail_can(1) or position.value < len(history) - 1


def forward():
    if trail_step(1):
        return
    if position.value < len(history) - 1:
        if reading.value:
            close_reader()
        position.value += 1
        deselect()
        record_visit()
        restore_view()


def open_file(path):
    """opens a file with the application the system associates with it (not the browser:
    open_url() hands file:// URIs to the default browser on Windows)"""
    if sys.platform == "win32":
        os.startfile(path)
    elif MACOS:
        subprocess.Popen(["open", str(path)])
    else:
        subprocess.Popen(["xdg-open", str(path)])


def open_item(item):
    if item["is_dir"]:
        go(item["path"])
    else:
        try:
            open_file(item["path"])
        except OSError:
            return  # no application for this file, or it vanished
        tags.opened(item["path"])  # remembered in the base


def open_palette():
    palette_pointer["tags"] = False
    palette_query.value = ""
    palette_index.value = 0
    palette_open.value = True


def popup_open():
    """a dialog is open: it has its own keyboard"""
    return bool(
        palette_open.value
        or renaming.value
        or tag_picker_open.value
        or meta_open["manager"]
        or meta_open["rules"]
        or delete_ask["paths"]
        or create_ask["file"]
    )


def cycle_zone(step):
    zones = [
        z
        for z in ZONES
        if (z != "sidebar" or show_sidebar.value) and (z != "dock" or show_dock.value)
    ]
    index = (
        zones.index(focus_zone.value)
        if focus_zone.value in zones
        else zones.index("content")
    )
    focus_zone.value = zones[(index + step) % len(zones)]


def sidebar_keys():
    """the keyboard of the sidebar: arrows go through the places and open them as they go, like the
    sidebar of the Finder; Enter or Right gives the focus to the content"""
    places = [path for _, _, path in favorites() + locations()]
    here = places.index(current()) if current() in places else -1
    if key_pressed("ArrowDown") and places:
        go(places[min(here + 1, len(places) - 1)])
    if key_pressed("ArrowUp") and places:
        go(places[max(here - 1, 0)])
    if key_pressed("Enter") or key_pressed("ArrowRight"):
        focus_zone.value = "content"


def keyboard():
    if popup_open():
        # those modals have their own Escape-closes-on-click-outside handling (see modal());
        # Escape uses when_typing=True below to work while a field has focus, so without this
        # guard it would also clear the background search/selection at the same time
        return
    if key_pressed("F6", when_typing=True):
        cycle_zone(1)
    if key_pressed("Shift+F6", when_typing=True):
        cycle_zone(-1)
    if shell.has_focus or python.has_focus:
        # the keys are for the shell: Escape (vim, less) must not send the focus back to the files
        return
    if key_pressed("Space"):
        open_palette()
    if key_pressed("Cmd+P"):
        open_palette()
    if reading.value and key_pressed("Backspace"):
        leave_reader()  # in the viewer Backspace only leaves it, it does not go up a folder
        return
    if key_pressed("Cmd+ArrowUp") or key_pressed("Backspace"):
        up()
    if key_pressed("Cmd+ArrowLeft"):
        back()
    if key_pressed("Cmd+ArrowRight"):
        forward()
    if key_pressed("Escape", when_typing=True):
        if reading.value:
            leave_reader()  # back to the file, selected and focused
            return
        search.value = ""
        deselect()
        focus_zone.value = "content"  # back to the list, even from the search field
    if focus_zone.value == "sidebar":
        sidebar_keys()
        return
    if focus_zone.value == "dock":
        return  # the panes of the dock have no keyboard of their own yet
    if key_pressed("Cmd+A"):
        picked.update(str(e["path"]) for e in visible_entries())
        selected.value = selected.value or next(iter(picked), "")
    # the arrows, Home, End, Enter and typing a name are handled by the view that has the focus


# style, as the View menu of app.py

SHEETS_DIR = Path(__file__).resolve().parent / "style_sheets"
sheet_name = Str("")  # the style sheet (tokens of both themes, see examples/style_sheets); empty is none
sheet_cache = {}


def style_sheet_names():
    """the names of the style sheets of examples/style_sheets, sorted"""
    try:
        return sorted(f[:-5] for f in os.listdir(SHEETS_DIR) if f.endswith(".json"))
    except OSError:
        return []


def style_sheet(name):
    """the content of a style sheet (read once), or None when it is missing or not valid"""
    if not name:
        return None
    if name not in sheet_cache:
        try:
            with open(SHEETS_DIR / (name + ".json"), encoding="utf-8") as f:
                data = json.load(f)
            sheet_cache[name] = data if isinstance(data, dict) else None
        except (OSError, ValueError):
            sheet_cache[name] = None
    return sheet_cache[name]


# the look of the app that is not a token of the framework: the strokes of the boxes, the roundings, the fills under the
# mouse, the glass, the terminals. A style sheet gives them under "app", for "light" and for "dark"; what it does not give
# stays as here. A color is "#rrggbb[aa]" or (r, g, b, a), a stroke is (width, color)
APP_STYLE = {
    "edge": (1, (127, 127, 127, 60)),  # the one outline of every box
    "line": (1, (127, 127, 127, 70)),  # the lines between the bands and between the sidebar and the body
    "hover_fill": (127, 127, 127, 30),  # an item under the mouse
    "select_fill": None,  # an item picked or dragged over: the accent at 25 % when None
    "card_fill": (127, 127, 127, 28),
    "card_selected_fill": (127, 127, 127, 60),
    "card_hover_fill": (127, 127, 127, 35),
    "item_rounding": 6,  # the rows of the lists, the palette, the sidebar
    "card_rounding": 8,
    "dialog_rounding": 12,
    "dialog_fill": None,  # nearly opaque, so what is behind does not show through the text: the sheet of the theme when None
    "dock_rounding": 9,  # the corners of the outline of a pane of the dock, the files alone have the same
    "pane_rounding": 6,  # the outline of a zone of the keyboard focus
    "pane_margin": 8,  # space between the outline of a pane and its contents
    "unified_gap": 8,  # around the dock and between its panes
    "danger": "#dc3c3c",  # the button that deletes
    "glass_opacity": 1.2,  # multiplies the opacity of the glass
    "glass_central": 0.3,  # the files and the docks are clear glass
    "glass_dock": 0.3,
    "glass_sidebar": None,  # opacity of the glass of the sidebar, 0 for no fill (its items sit on the background of the window); the default one when None
    "glass_bars": None,  # the same for the top and bottom bars
    "accent": None,  # the primary color of the style, "#rrggbb"; the choice of the user when None
    "background": None,  # the background of the window: "backdrop" (glass of the system), "image" or "color"; the choice of the user when None
    "background_color": None,  # the color of the plain background, "#rrggbb"
    "background_image": None,  # the picture of the background, a path
    "blur": 32,  # the blur of what is behind the window (macOS), in points
    "note_max_height": 360,  # the rows of the Properties block of a note scroll beyond this height
    "note_row_height": 28,
    "note_debounce": 0.6,  # seconds after the last edit of a property before the note is written
    "note_gap": 8,  # space under the Properties block
    "note_refresh": 1.5,  # seconds at least between two walks of the vault after the disk changed
    "note_embed_refresh": 1.0,  # seconds between two reads of the embedded files
    "note_embed_depth": 5,  # how many notes can be embedded in one another
    "note_modes_gap": 8,  # space between the modes of a note (Vue, Édition, Source) and the views of the files, in the topbar
    "note_edit_gap": 6,  # space between the bar of the note (Rendu / Édition) and what follows
    "note_edit_line_height": 15,  # points of one line of the body editor, to count its rows
    "note_edit_rows_margin": 24,  # points kept under the editor of the body
    "note_scan_files": 300,  # at most this many notes are read for the tags offered (more: none offered)
    "terminal": None,  # the colors of the terminals, see Terminal.set_colors; the One Light / One Dark ones when None
}


def app(name):
    """a value of the look of the app for the theme shown: the style sheet, then APP_STYLE"""
    dark = bool(context) and context[0].is_dark_theme
    data = style_sheet(sheet_name.value) or {}
    section = data.get("app")
    value = section.get("dark" if dark else "light", {}).get(name) if isinstance(section, dict) else None
    if value is None:
        value = APP_STYLE[name]
    return tuple(value) if isinstance(value, list) else value


def select_fill(accent):
    return app("select_fill") or accent + "40"


def terminal_colors():
    """(light, dark) colors of the terminals: the ones of the sheet, or One Light and One Dark"""
    data = (style_sheet(sheet_name.value) or {}).get("app")
    pick = lambda which, default: (data.get(which, {}).get("terminal") if isinstance(data, dict) else None) or default
    return pick("light", TERMINAL_LIGHT), pick("dark", TERMINAL_DARK)


def apply_style_sheet(ctx):
    """the tokens of the chosen sheet, over the accent and the glass: the colors, the strokes, the roundings, the
    fill of the popups and the paddings of the buttons"""
    data = style_sheet(sheet_name.value)
    if not data:
        return
    for which in ("light", "dark"):
        tokens = data.get(which)
        if isinstance(tokens, dict):
            ctx.set_style_tokens(which, {p: tuple(v) if isinstance(v, list) else v for p, v in tokens.items()})


def apply_style():
    ctx = context[0]
    if theme.value == LIGHT:
        ctx.set_light_theme()
    elif theme.value == DARK:
        ctx.set_dark_theme()
    else:
        ctx.set_system_theme()
    ctx.reset_style()
    accent = accent_value()
    if glass.value != NO_GLASS:
        ctx.set_glass_style(
            accent=accent,
            mode="full" if glass.value == FULL else "partial",
            opacity=app("glass_opacity"),
            central=app("glass_central"),
            dock=app("glass_dock"),
            sidebar=app("glass_sidebar"),
            bars=app("glass_bars"),
        )
    else:
        ctx.set_accent(accent)
    apply_style_sheet(ctx)
    # Independent overrides are optional: with no override, leave the style sheet's token unchanged.
    for theme_name in ("light", "dark"):
        tokens = {}
        if font_overrides["files"].value:
            tokens["files.name_size"] = font_sizes["files"].value
        if font_overrides["tabs"].value:
            tokens["tabs.font_size"] = font_sizes["tabs"].value
            tokens["pill_tabs.font_size"] = font_sizes["tabs"].value
        if font_overrides["section"].value:
            tokens["section.font_size"] = font_sizes["section"].value
        if font_overrides["breadcrumb"].value:
            tokens["path.breadcrumb_size"] = font_sizes["breadcrumb"].value
        if list_icon_set.value:
            tokens["files.list_icon_size"] = list_icon_size.value
            tokens["files.tree_icon_size"] = tree_icon_size.value
        if tokens:
            ctx.set_style_tokens(theme_name, tokens)
    apply_layout_tokens(ctx)
    look = current_look()
    changes = {}
    if look.text_set:
        changes["text_color"] = rgb_of(look.text)
    if abs(font_sizes["ui"].value - 14.0) > 0.05:
        changes["body_size"] = font_sizes["ui"].value
    if changes:
        ctx.set_style(**changes)
    ui_font = font_path("ui")
    if ui_font:
        try:
            ctx.set_font(ui_font)
        except OSError:
            pass
    light_colors, dark_colors = terminal_colors()
    for terminal_state in (shell, python):
        terminal_state.set_colors(light=light_colors, dark=dark_colors)
        terminal_state.font = font_path("terminal") or nerd_font()
        terminal_state.font_size = font_sizes["terminal"].value
    apply_dock_style()
    apply_gaps()
    ctx.set_backdrop_blur(app("blur"))  # macOS only, added to the blur of the backdrop


def apply_layout_tokens(ctx):
    """the gaps and margins of the app for the dock unless the style sheet gives them"""
    for dark in (False, True):
        theme_name = "dark" if dark else "light"
        tokens = (style_sheet(sheet_name.value) or {}).get(theme_name) or {}
        given = {}
        for key, value in (
            ("layout.dock.gap", app("unified_gap")),
            ("layout.dock.margin", app("unified_gap")),
            ("layout.dock.inner_margin", app("pane_margin")),
            ("layout.dock.rounding", app("dock_rounding")),
        ):
            if key not in tokens and "layout." + key.split(".")[2] not in tokens:
                given[key] = value
        if given:
            ctx.set_style_tokens(theme_name, given)


def apply_user_values(ctx):
    """gives the values the user chose in the panel to the shell and to the layout (the style sheet gives the others):
    on the first frame, when the theme, the sheet or a value changes"""
    look = current_look()
    ctx.set_shell(reset=True, **look.shell)
    # between the boxes the window is seen (the background of macshell), not the panel color of the theme, which
    # would draw a rectangle around each box
    ctx.set_layout(merge=True, background=(0, 0, 0, 0), **{r: None for r in LAYOUT_REGIONS})
    rules = {
        r: {k: v for k, v in values.items() if k not in TAB_REGION_KEYS}
        for r, values in look.regions.items()
        if any(k not in TAB_REGION_KEYS for k in values)
    }
    if rules:
        ctx.set_layout(merge=True, **rules)
    dock_values = look.regions["dock"]
    tab_tokens = {}
    if "tab_radius" in dock_values:
        tab_tokens["tabs.radius"] = float(dock_values["tab_radius"])
    if "tab_outline" in dock_values:
        tab_tokens["tabs.outline"] = dock_values["tab_outline"]
    if tab_tokens:
        ctx.set_style_tokens("dark" if look.dark else "light", tab_tokens)


def apply_dock_style():
    """the dock: its tabs and its outlines take the glasses and the outlines chosen in the look"""
    look = current_look()
    dock.reset_style()
    dock.set_style(
        tab_bar_height=TOP_H,
        tab_title_spacing=10,
        tab_style="pill" if pill_tabs.value else "classic",
        resize_stroke=(1, (0, 0, 0, 0)),
    )
    # the outlines chosen in the look panel; without a choice the tokens of the style sheet (tabs.active_stroke,
    # tabs.inactive_stroke, tabs.bar_height) and the defaults of the framework apply
    for key, k in (("active_tab_stroke", 0), ("pane_stroke", 0), ("inactive_tab_stroke", 1)):
        if look.outline_set[k]:
            dock.set_style(**{key: (look.outline_width[k].value, look.outline[k].to_tuple())})
    # the fills chosen in the look panel, unless the style sheet gives that tab token itself (the sheet is the style)
    tokens = (style_sheet(sheet_name.value) or {}).get("dark" if look.dark else "light") or {}
    inactive = layer_fill(1)
    if inactive and "tabs.bar_fill" not in tokens:
        dock.set_style(tab_bar_color=inactive)
    if inactive and "tabs.inactive_fill" not in tokens:
        dock.set_style(inactive_tab_fill=inactive)


def installed_fonts():
    """the font files installed (.ttf and .otf) by name, sorted: the choices of the fonts of the app"""
    if "list" not in font_cache:
        folders = [Path("/Library/Fonts"), Path("/System/Library/Fonts"), Path("/System/Library/Fonts/Supplemental"), Path("/usr/share/fonts")]
        folders += [Path(r"C:\Windows\Fonts"), HOME / "Library" / "Fonts", HOME / ".local" / "share" / "fonts"]
        if os.environ.get("LOCALAPPDATA"):
            folders.append(Path(os.environ["LOCALAPPDATA"]) / "Microsoft" / "Windows" / "Fonts")
        found = {}
        for folder in folders:
            if not folder.is_dir():
                continue
            try:
                for path in folder.rglob("*"):
                    if path.suffix.lower() in (".ttf", ".otf") and path.stem not in found:
                        found[path.stem] = str(path)
            except OSError:
                pass
        font_cache["list"] = sorted(found.items(), key=lambda item: item[0].lower())
    return font_cache["list"]


font_cache = {}


def font_path(which):
    """the file of the font chosen for the interface or the terminals, None for the default one"""
    index = font_choice[which].value
    fonts = installed_fonts()
    return fonts[index - 1][1] if 0 < index <= len(fonts) else None


def effective_body_size():
    """the effective size of TextStyle::Body after the theme and style sheet"""
    theme_name = "dark" if current_look().dark else "light"
    fonts = context[0].style_snapshot(theme_name).get("fonts", {})
    body = fonts.get("Body")
    if isinstance(body, (list, tuple)) and body:
        if isinstance(body[0], (int, float)):
            return float(body[0])
    return font_sizes["ui"].value


def snapshot_font_size(snapshot, font_name, fallback=("Body",)):
    """a text-style size, with named fallbacks"""
    fonts = snapshot.get("fonts", {})
    for name in (font_name,) + fallback:
        value = fonts.get(name)
        if isinstance(value, (list, tuple)) and value:
            if isinstance(value[0], (int, float)):
                return float(value[0])
    return font_sizes["ui"].value


def effective_override_size(which):
    """the currently effective size of an independent Finder text element"""
    snapshot = context[0].style_snapshot("dark" if current_look().dark else "light")
    if which == "files":
        value = snapshot.get("files", {}).get("name_size")
        if isinstance(value, (int, float)):
            return float(value)
        return snapshot_font_size(snapshot, "Body")
    if which == "tabs":
        group = snapshot.get("pill_tabs" if pill_tabs.value else "tabs", {})
        value = group.get("font_size")
        if isinstance(value, (int, float)):
            return float(value)
        return snapshot_font_size(snapshot, "Button")
    if which == "section":
        value = snapshot.get("section", {}).get("font_size")
        if isinstance(value, (int, float)):
            return float(value)
        return snapshot_font_size(snapshot, "Small", ("Body",))
    if which == "breadcrumb":
        value = snapshot.get("path", {}).get("breadcrumb_size")
        if isinstance(value, (int, float)):
            return float(value)
        return snapshot_font_size(snapshot, "Body")
    if which == "info":
        return effective_body_size()
    return font_sizes["ui"].value


def layer_fill(index):
    """the fill the user chose for the inactive tabs (the sheet of the bars), None while it has the one of the style"""
    sheet = current_look().regions["topbar"].get("sheet") if index == 1 else None
    return rgba_of_hex(sheet) if sheet else None


def rgba_of_hex(text):
    t = text.lstrip("#").ljust(8, "f")
    return tuple(int(t[i : i + 2], 16) for i in (0, 2, 4, 6))


def apply_look():
    """the style and the shell follow the choices of the panel; run at every frame, it acts when one changed"""
    look = current_look()
    fonts = (
        font_choice["ui"].value,
        font_choice["terminal"].value,
        round(font_sizes["ui"].value, 1),
        round(font_sizes["terminal"].value, 1),
        *(font_overrides[which].value for which in ("files", "tabs", "section", "breadcrumb", "info")),
        *(round(font_sizes[which].value, 1) for which in ("files", "tabs", "section", "breadcrumb", "info")),
        list_icon_set.value, round(list_icon_size.value), round(tree_icon_size.value),
    )
    wanted = (look.dark, theme.value, glass.value, accent_value(), pill_tabs.value, fonts, look.style_signature(), sheet_name.value)
    restyled = wanted != look_applied["style"]
    if restyled:
        look_applied["style"] = wanted
        apply_style()
    user = (look.dark, sheet_name.value, look.user_signature())
    if restyled or user != look_applied.get("user"):
        look_applied["user"] = user
        apply_user_values(context[0])


look_set = PropertySet()  # the look of the panel: by group or by name, the groups folded, the filter


def hex_of(color, alpha=False):
    return "#%02x%02x%02x" % tuple(color[:3]) + ("%02x" % color[3] if alpha else "")


def set_holder_color(holder, text, alpha=False):
    """the holder takes a "#rrggbb[aa]" color"""
    t = text.lstrip("#")
    values = [int(t[i : i + 2], 16) / 255 for i in range(0, len(t), 2)]
    holder.r, holder.g, holder.b = values[:3]
    if alpha and len(values) > 3:
        holder.a = values[3]


save_name = Str("")  # the name of the style sheet the panel writes
save_status = Str("")


def set_user_shell(**values):
    """a value of the shell chosen in the panel: kept in the look of the theme (it is saved) and given to the shell"""
    current_look().shell.update(values)
    context[0].set_shell(**values)


def save_to_sheet():
    """writes the values shown now (shell and regions) as tokens in the light or dark dict of the sheet named in the
    panel, keeps every other key of the file, then makes the sheet the current one: it gives the values from now on"""
    ctx = context[0]
    name = save_name.value.strip().removesuffix(".json") or sheet_name.value
    if name == "finder":  # finder.json is read by finder-rs too, which knows no shell tokens
        name = "macshell_finder"
    if not name or "/" in name or "\\" in name or name.startswith("."):
        save_status.value = "Nom de feuille invalide"
        return
    side = "dark" if ctx.is_dark_theme else "light"
    path = SHEETS_DIR / (name + ".json")
    try:
        data = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {"name": name}
        v = ctx.shell_values()
        tokens = data.setdefault(side, {})
        tokens["shell.background"] = v["background"] if v["background_kind"] != "none" else "none"
        tokens["shell.window_shadow"] = bool(v["window_shadow"])
        tokens["shell.effect.tint"] = v["tint"] or "#00000000"
        for key in EFFECTS:
            tokens["shell.effect." + key] = float(v[key])
        tokens["shell.controls.offset"] = [float(x) for x in v["controls_offset"]]
        for region in LAYOUT_REGIONS:
            lv = ctx.layout_values(region)
            m = lv.get("margin")
            tokens[f"layout.{region}.margin"] = float(max(m) if m else lv.get("gap", 8.0))
            if region != "dock":
                tokens[f"layout.{region}.outline_width"] = float(lv["outline_width"])
                tokens[f"layout.{region}.outline_color"] = lv["outline_color"]
                tokens[f"layout.{region}.outline_shown"] = bool(lv["outline_shown"])
            else:
                tokens["layout.dock.gap"] = float(lv.get("gap", 4.0))
                tokens["layout.dock.inner_margin"] = float(lv.get("inner_margin", 8.0))
            tokens[f"layout.{region}.rounding"] = float(lv["rounding"])
            if lv.get("sheet"):
                tokens[f"layout.{region}.sheet"] = lv["sheet"]
            else:
                tokens.pop(f"layout.{region}.sheet", None)
        tab_style = ctx.style_snapshot(side)["tabs"]
        tokens["tabs.radius"] = float(tab_style["radius"])
        tokens["tabs.outline"] = tab_style["outline"]
        other = data.setdefault("light" if side == "dark" else "dark", {})  # the shape of the boxes is the same in both
        for key, value in tokens.items():
            if (
                key == "shell.controls.offset"
                or key.startswith("layout.dock.") and key.endswith(("margin", "gap", "inner_margin"))
                or key.endswith((".margin", ".outline_width", ".outline_shown", ".rounding"))
                or key in ("tabs.radius", "tabs.outline")
            ):
                other[key] = value
        tmp = path.with_name(path.name + ".tmp")
        tmp.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        os.replace(tmp, path)
    except (OSError, ValueError, KeyError) as e:
        save_status.value = f"Enregistrement impossible: {e}"
        return
    sheet_cache.pop(name, None)
    look = current_look()
    look.shell.clear()
    for rules in look.regions.values():
        rules.clear()
    other_look = looks[0 if look.dark else 1]
    for key in ("rounding", "tab_radius", "tab_outline"):
        other_look.regions["dock"].pop(key, None)
    sheet_name.value = name
    look_applied["style"] = None
    save_status.value = f"Feuille enregistrée: {name}"


def chosen_image(look):
    """the picture to start from when "Image" is chosen: the one the sheet gives, else the selected file if it is a picture"""
    chosen = Path(selected.value) if selected.value else None
    return str(chosen) if chosen and chosen.suffix.lower() in BACKGROUND_TYPES else ""


def look_properties():
    """the rows of the panel of the look: the accent, the fonts, then for the theme shown the background, the glasses,
    the outlines and the text. A group is a set of properties of one subject: a property is added to its group"""
    look = current_look()
    theme_name = "thème sombre" if look.dark else "thème clair"
    fonts = installed_fonts()
    font_options = [dict(id="0", label="Par défaut")] + [dict(id=str(i + 1), label=name) for i, (name, _) in enumerate(fonts)]
    rows = []

    def add(id, name, group, type, value, description="", **more):
        rows.append(dict(id=id, name=name, group=group, type=type, value=value, description=description, **more))

    general = "Général"
    add("accent", "Accent", general, "color", hex_of(rgb_of(accent_rgb)), "La couleur de la sélection, des liens et des onglets actifs")
    sheets = style_sheet_names()
    if sheets:
        add("sheet", "Feuille de style", general, "choice", sheet_name.value or "-", "Les jetons de style d'un fichier de examples/style_sheets: couleurs, coins, popups, marges des boutons", options=[dict(id="-", label="Aucune")] + [dict(id=n, label=n) for n in sheets])
    add("tabs", "Onglets", general, "choice", "pill" if pill_tabs.value else "classic", options=[dict(id="classic", label="Classiques"), dict(id="pill", label="En pilule")])
    if not MACOS:
        add("blue", "Dossiers bleus", general, "bool", blue_folders.value, "Les dossiers de Windows dans le bleu du Finder, pas dans le jaune de l'Explorateur")
    fonts_group = "Polices"
    add("font.ui", "Police de l’interface", fonts_group, "choice", str(font_choice["ui"].value), "La police globale de l'interface", options=font_options)
    add("font.ui_size", "Taille de l’interface", fonts_group, "range", str(round(font_sizes["ui"].value)), "La taille globale des textes de l'interface", min=9, max=24, integer=True, unit=" pt")
    add("font.terminal", "Police des terminaux", fonts_group, "choice", str(font_choice["terminal"].value), "La police du terminal et de Python", options=font_options)
    add("text", f"Couleur du texte ({theme_name})", fonts_group, "color", hex_of(rgb_of(look.text)), "La couleur de tous les textes de l'interface dans ce thème")
    add("font.terminal_size", "Taille du terminal", fonts_group, "range", str(round(font_sizes["terminal"].value)), "La taille des caractères dans les terminaux", min=8, max=30, integer=True, unit=" pt")
    independent = {
        "files": ("Taille des noms de fichiers", "Taille des noms de fichiers", 10, 24),
        "tabs": ("Taille des titres d’onglets", "Taille des titres d’onglets", 9, 24),
        "section": ("Taille des titres de section", "Taille des titres de section", 9, 24),
        "breadcrumb": ("Taille du fil d’Ariane", "Taille du fil d’Ariane", 9, 24),
        "info": ("Taille des informations", "Taille des informations des barres du bas", 9, 20),
    }
    for which, (override_name, size_name, minimum, maximum) in independent.items():
        add(f"font.{which}_override", override_name, fonts_group, "bool", "1" if font_overrides[which].value else "0", "Personnaliser indépendamment; désactivé conserve la feuille de style")
        if font_overrides[which].value:
            add(f"font.{which}_size", size_name, fonts_group, "range", str(round(font_sizes[which].value)), "Dimension indépendante", min=minimum, max=maximum, integer=True, unit=" pt")
    add("files.tree_icon_size", "Icônes de l’arbre", "Fichiers", "range", str(round(tree_icon_size.value)), "La taille des icônes de la vue en arbre", min=12, max=64, integer=True, unit=" px")
    add("files.list_icon_size", "Icônes de la liste", "Fichiers", "range", str(round(list_icon_size.value)), "La taille des icônes de la vue en liste", min=12, max=64, integer=True, unit=" px")
    add("files.icon_view_size", "Icônes de la vue en icônes", "Fichiers", "range", str(round(icon_view_size.value)), "La taille des icônes de la vue en icônes", min=16, max=256, integer=True, unit=" px")
    ctx = context[0]
    v = ctx.shell_values()
    back = f"Fond ({theme_name})"
    kind = v["background_kind"]
    current = v["background"] if kind == "backdrop" else kind  # a backdrop name, "image" or "none"
    if look.image_wanted and kind != "image":
        current, kind = "image", "image"  # chosen, but there is no picture yet: the field of its path is shown
    backdrop_modes = BACKDROP_MODES if MACOS else WINDOWS_BACKDROP_MODES if sys.platform == "win32" else ()
    modes = [dict(id=name, label=label) for name, label in backdrop_modes]
    modes += [dict(id="image", label="Image"), dict(id="none", label="Aucun")]
    add("shell.background", "Fond", back, "choice", current, "shell.background : la vitre du système, une image ou rien", options=modes)
    if kind == "image":
        add("shell.image", "Image", back, "text", v["background"] if v["background_kind"] == "image" else "", "Le chemin d'une image (shell.background)", hint="Chemin")
    chosen = Path(selected.value) if selected.value else None
    if kind == "image" and chosen and chosen.suffix.lower() in BACKGROUND_TYPES:
        add("shell.pick", "Utiliser la sélection", back, "action", "", f"Prend « {chosen.name} » comme image", label=chosen.name)
    if v.get("error"):
        add("shell.error", "Erreur", back, "text", v["error"], "", readonly=True)
    add("shell.effect.tint", "Teinte", back, "color", v["tint"] or "#00000000", "shell.effect.tint : un voile sous le contenu, son opacité est sa force", alpha=True)
    for key, name, lo, hi in (
        ("opacity", "Opacité", 0.0, 1.0),
        ("blur", "Flou", 0.0, 40.0),
        ("luminance", "Luminance", 0.0, 3.0),
        ("contrast", "Contraste", 0.0, 2.0),
        ("saturation", "Saturation", 0.0, 2.0),
        ("transparency", "Transparence des boîtes", 0.0, 1.0),
    ):
        add("shell.effect." + key, name, back, "range", f"{v[key]:.2f}", "shell.effect." + key, min=lo, max=hi)
    add("shell.window_shadow", "Ombre de la fenêtre", back, "bool", bool(v["window_shadow"]), "shell.window_shadow")
    ox, oy = v["controls_offset"]
    add("shell.controls.offset.x", "Boutons de fenêtre: x", back, "range", f"{ox:.0f}", "shell.controls.offset", min=-20, max=40, integer=True, unit=" pt")
    add("shell.controls.offset.y", "Boutons de fenêtre: y", back, "range", f"{oy:.0f}", "shell.controls.offset", min=-10, max=20, integer=True, unit=" pt")
    boxes = f"Boîtes ({theme_name})"
    lv = ctx.layout_values("sidebar")  # one set of controls for the sidebar and the two bars, shown from the sidebar
    m = lv.get("margin")
    add("box.margin", "Marge", boxes, "range", f"{float(max(m) if m else lv.get('gap', 8.0)):.0f}", "layout.<région>.margin", min=0, max=40, integer=True, unit=" pt")
    add("box.outline_shown", "Trait visible", boxes, "bool", bool(lv["outline_shown"]), "layout.<région>.outline_shown")
    add("box.outline_width", "Épaisseur du trait", boxes, "range", f"{float(lv['outline_width']):.1f}", "layout.<région>.outline_width", min=0, max=8)
    add("box.rounding", "Rayon", boxes, "range", f"{float(lv['rounding']):.0f}", "layout.<région>.rounding", min=0, max=40, integer=True, unit=" pt")
    add("box.outline_color", "Couleur du trait", boxes, "color", lv["outline_color"], "layout.<région>.outline_color", alpha=True)
    for key, name, regions in (("sidebar", "Fond de la barre latérale", ("sidebar",)), ("bars", "Fond des barres", ("topbar", "bottombar"))):
        sheet_value = ctx.layout_values(regions[0]).get("sheet")
        add(f"sheet.{key}", name, boxes, "color", sheet_value or "#00000000", "layout." + regions[0] + ".sheet", alpha=True)
    dock_group = f"Dock ({theme_name})"
    dv = ctx.layout_values("dock")
    m = dv.get("margin")
    dock_values = look.regions["dock"]
    tab_style = ctx.style_snapshot("dark" if look.dark else "light")["tabs"]
    add("dock.margin", "Marge autour du dock", dock_group, "range", f"{float(max(m) if m else dv.get('gap', 8.0)):.0f}", "layout.dock.margin", min=0, max=40, integer=True, unit=" pt")
    add("dock.gap", "Écart entre les panes", dock_group, "range", f"{float(dv.get('gap', 4.0)):.0f}", "layout.dock.gap", min=0, max=20, integer=True, unit=" pt")
    add("dock.rounding", "Rayon des panes du dock", dock_group, "range", f"{float(dv['rounding']):.0f}", "layout.dock.rounding : rayon commun des panes", min=0, max=40, integer=True, unit=" pt")
    add("dock.inner_margin", "Marge intérieure du pane", dock_group, "range", f"{float(dv.get('inner_margin', 8.0)):.0f}", "layout.dock.inner_margin : espace entre le contour et le contenu (padding)", min=0, max=30, integer=True, unit=" pt")
    tab_radius = dock_values.get("tab_radius", tab_style["radius"])
    add("dock.tab_radius", "Rayon des onglets", dock_group, "range", f"{float(tab_radius):.0f}", "tabs.radius", min=0, max=40, integer=True, unit=" pt")
    tab_outline = dock_values.get("tab_outline", tab_style["outline"])
    add(
        "dock.tab_outline",
        "Contour des onglets",
        dock_group,
        "choice",
        tab_outline,
        "tabs.outline : contour droit séparé ou contour arrondi joint au pane",
        options=[
            dict(id="separate", label="Bord droit (séparé)"),
            dict(id="joined", label="Bord arrondi (joint au pane)"),
        ],
    )
    add("sheet.dock", "Contenu du dock", dock_group, "color", dv.get("sheet") or "#00000000", "layout.dock.sheet", alpha=True)
    outlines = f"Contours ({theme_name})"
    for k, name in enumerate(("Contour actif", "Contour inactif")):
        add(f"outline.{k}", name, outlines, "color", hex_of(look.outline[k].to_tuple(), True), alpha=True)
        add(f"outline_width.{k}", "Épaisseur " + ("active" if k == 0 else "inactive"), outlines, "range", str(look.outline_width[k].value), min=0, max=6, unit=" pt")
    add("reset", "Par défaut", outlines, "action", "", "Remet le fond, les boîtes, les contours et le texte de ce thème", label="Rétablir ce thème")
    saving = "Feuille de style"
    add("save.name", "Nom de la feuille", saving, "text", save_name.value or sheet_name.value, "Le fichier de examples/style_sheets (thème actuel seulement)", hint="Nom")
    add("save.go", "Enregistrer", saving, "action", "", "Écrit les valeurs montrées comme jetons de la feuille", label="Enregistrer dans la feuille")
    if save_status.value:
        add("save.status", "", saving, "text", save_status.value, "", readonly=True)
    add("terminal.opacity", "Opacité du terminal", "Terminal", "range", str(round(term_opacity.value * 100)), min=0, max=100, integer=True, unit=" %")
    return rows


def apply_look_change(change):
    """what the person changed in the panel goes to the holders; the style and the background follow at the next frame"""
    look = current_look()
    action, id = change[0], change[1]
    value = change[2] if action == "set" else None
    if action == "choose":
        value = change[2][0] if change[2] else "0"
    elif action == "set" and isinstance(value, bool):
        value = "1" if value else "0"
    if id == "accent":
        set_holder_color(accent_rgb, value)
        accent_custom.value = True
    elif id == "sheet":
        sheet_name.value = "" if value == "-" else value
    elif id == "tabs":
        set_tab_style(value == "pill")
    elif id == "blue":
        set_blue(value == "1")
    elif id in ("font.ui", "font.terminal"):
        font_choice[id.split(".")[1]].value = int(value)
    elif id in ("font.ui_size", "font.terminal_size"):
        font_sizes[id.split(".")[1].replace("_size", "")].value = float(value)
    elif id == "files.tree_icon_size":
        tree_icon_size.value = float(value)
        list_icon_set.value = True
    elif id == "files.icon_view_size":
        icon_view_size.value = float(value)
    elif id == "files.list_icon_size":
        list_icon_size.value = float(value)
        list_icon_set.value = True
    elif id.endswith("_override") and id.startswith("font."):
        which = id[len("font."):-len("_override")]
        if which in font_overrides:
            enabled = value == "1"
            if enabled and not font_overrides[which].value:
                font_sizes[which].value = effective_override_size(which)
            font_overrides[which].value = enabled
    elif id.startswith("font.") and id.endswith("_size"):
        which = id[len("font."):-len("_size")]
        if which in font_sizes:
            font_sizes[which].value = float(value)
    elif id == "shell.background":
        look.image_wanted = value == "image"
        if value == "image":
            path = look.shell.get("background", "")
            if path in [m for m, _ in BACKDROP_MODES + WINDOWS_BACKDROP_MODES] + ["none", ""]:
                path = chosen_image(look)
            if path:
                set_user_shell(background=path)
            else:
                set_user_shell(background="none")  # until a path is given
        else:
            set_user_shell(background=value)
    elif id in ("shell.image", "shell.pick"):
        path = (selected.value if id == "shell.pick" else value.strip().strip("'\""))
        if path:
            look.image_wanted = False
            set_user_shell(background=path)
    elif id == "shell.effect.tint":
        set_user_shell(tint=value if len(value) == 9 else value + "ff")
    elif id.startswith("shell.effect."):
        set_user_shell(**{id.split(".")[2]: float(value)})
    elif id == "shell.window_shadow":
        set_user_shell(window_shadow=value == "1")
    elif id.startswith("shell.controls.offset."):
        ox, oy = context[0].shell_values()["controls_offset"]
        number = float(value)
        set_user_shell(controls_offset=(number, oy) if id.endswith(".x") else (ox, number))
    elif id.startswith("box."):
        key = id[4:]
        convert = {"margin": float, "outline_width": float, "rounding": float, "outline_shown": lambda t: t == "1", "outline_color": lambda t: t}[key]
        for region in ("sidebar", "topbar", "bottombar"):
            look.regions[region][key] = convert(value)
    elif id.startswith("sheet."):
        regions = {"sidebar": ("sidebar",), "bars": ("topbar", "bottombar"), "dock": ("dock",)}[id[6:]]
        for region in regions:
            if value == "#00000000":
                look.regions[region].pop("sheet", None)
            else:
                look.regions[region]["sheet"] = value if len(value) == 9 else value + "ff"
    elif id in ("dock.rounding", "dock.tab_radius"):
        key = "rounding" if id == "dock.rounding" else "tab_radius"
        for theme_look in looks:
            theme_look.regions["dock"][key] = float(value)
    elif id == "dock.tab_outline":
        for theme_look in looks:
            theme_look.regions["dock"]["tab_outline"] = value
    elif id.startswith("dock."):
        look.regions["dock"][id[5:]] = float(value)
    elif id == "save.name":
        save_name.value = value
    elif id == "save.go":
        save_to_sheet()
    elif id.startswith("outline."):
        k = int(id.split(".")[1])
        set_holder_color(look.outline[k], value, alpha=True)
        look.outline_set[k] = True
    elif id.startswith("outline_width."):
        look.outline_width[int(id.split(".")[1])].value = float(value)
    elif id == "text":
        set_holder_color(look.text, value)
        look.text_set = True
    elif id == "reset":
        look.reset()
        context[0].set_shell(reset=True)
        look_applied["style"] = None
    elif id == "terminal.opacity":
        term_opacity.value = float(value) / 100


def background_window():
    """the panel of the look of the app, over the gear: a property set (see property_set) with a group for each subject
    (the accent, the fonts, the background, the glasses, the outlines, the text), the groups of the theme shown being
    those of the light or of the dark theme. A property is added to a group by adding a row to look_properties()"""
    set_width(460)
    set_text_scale(0.85)

    def rows():
        for change in property_set(
            look_set,
            look_properties(),
            key="look-dark" if current_look().dark else "look-light",
            default_group="Général",
            grouped_label="Par groupe",
            alphabetical_label="A–Z",
            filter_hint="Filtrer",
            empty_text="Aucune propriété",
            description=False,
            row_height=28,
        ):
            apply_look_change(change)

    def bounded():
        # never taller than the window: the room left in it, less the margin of the window and the gear below
        set_max_height(max(200, min(560, available_height() - 20)))
        scroll_area_vertical(rows)

    vertical(bounded)


def apply_gaps():
    """the layout lays out the gaps itself: no margin in the central panel, and the gap of the dock
    between its panes"""
    context[0].set_central_margin(0)


def snapshot():
    """what the next run starts from: the choices of the user, not the selection"""
    return {
        "theme": theme.value,
        "glass": glass.value,
        "accent": accent_name.value,
        "pill_tabs": pill_tabs.value,
        "style_sheet": sheet_name.value,
        "view": view.value,
        "show_sidebar": show_sidebar.value,
        "show_dock": show_dock.value,
        "closed_sections": sorted(t for t, o in section_open.items() if not o.value),
        "show_hidden": show_hidden.value,
        "md_number": md_number.value,
        "md_toc": md_toc.value,
        "blue_folders": blue_folders.value,
        "index_ignore": {"hidden": index_ignore_hidden.value, "names": list(index_ignore_names)},
        "meta_columns": list(meta_columns),
        "meta_seen": list(meta_seen),
        "looks": [look.to_dict() for look in looks],
        "fonts": {
            "ui": font_choice["ui"].value and font_path("ui"),
            "terminal": font_choice["terminal"].value and font_path("terminal"),
            "ui_size": font_sizes["ui"].value,
            "terminal_size": font_sizes["terminal"].value,
            "files_size": font_sizes["files"].value,
            "tabs_size": font_sizes["tabs"].value,
            "section_size": font_sizes["section"].value,
            "breadcrumb_size": font_sizes["breadcrumb"].value,
            "info_size": font_sizes["info"].value,
            "files_override": font_overrides["files"].value,
            "tabs_override": font_overrides["tabs"].value,
            "section_override": font_overrides["section"].value,
            "breadcrumb_override": font_overrides["breadcrumb"].value,
            "info_override": font_overrides["info"].value,
            "list_icon_size": list_icon_size.value if list_icon_set.value else None,
            "tree_icon_size": tree_icon_size.value,
            "icon_view_size": icon_view_size.value,
        },
        "accent_custom": "#%02x%02x%02x" % rgb_of(accent_rgb) if accent_custom.value else None,
        "terminal_opacity": term_opacity.value,
        "tag_tree_folded": tag_tree.folded,
        "folder": str(current()),
        "tree_open": tree.open_folders,
        "columns": {
            name: {
                "widths": v.column_widths,
                "order": v.column_order,
                "pinned_left": v.pinned_left,
                "pinned_right": v.pinned_right,
                "hidden": v.hidden_columns,
                "sort_by": v.sort_by,
                "ascending": v.ascending,
            }
            for name, v in (("tree", tree), ("list", files_list))
        },
        "dock": dock.save(),  # the panes still open, their tabs and sizes
        "tabs": tab_folders(),  # the tabs of folder (their pane is in the layout of the dock)
        "watched": [str(p) for p in watched],
    }


def restore(saved):
    """the reverse of snapshot(); a value that is missing or no longer valid keeps its default"""
    if not isinstance(saved, dict):
        return
    theme.value = saved.get("theme", theme.value)
    glass.value = saved.get("glass", glass.value)
    if saved.get("accent") in ACCENTS:
        accent_name.value = saved["accent"]
    pill_tabs.value = saved.get("pill_tabs", pill_tabs.value)
    if isinstance(saved.get("style_sheet"), str):
        sheet_name.value = saved["style_sheet"]
    if os.environ.get("FINDER_SHEET") is not None:  # to try a sheet without choosing it in the panel
        sheet_name.value = os.environ["FINDER_SHEET"]
    view.value = saved.get("view", view.value)
    show_sidebar.value = saved.get("show_sidebar", show_sidebar.value)
    show_dock.value = saved.get("show_dock", show_dock.value)
    for title in saved.get("closed_sections", []):
        if isinstance(title, str) and SECTION_TITLES.get(title, title) in section_open:
            section_open[SECTION_TITLES.get(title, title)].value = False
    ignore = saved.get("index_ignore")
    if isinstance(ignore, dict):
        index_ignore_hidden.value = bool(ignore.get("hidden", True))
        if isinstance(ignore.get("names"), list):
            index_ignore_names[:] = [n for n in ignore["names"] if isinstance(n, str)]
    if isinstance(saved.get("meta_seen"), list):
        meta_seen[:] = [i for i in saved["meta_seen"] if isinstance(i, int)]
    if isinstance(saved.get("meta_columns"), list):
        meta_columns[:] = [i for i in saved["meta_columns"] if isinstance(i, int)]
    set_hidden(bool(saved.get("show_hidden", show_hidden.value)))
    md_number.value = bool(saved.get("md_number", md_number.value))
    md_toc.value = bool(saved.get("md_toc", md_toc.value))
    set_blue(bool(saved.get("blue_folders", blue_folders.value)))
    for look, data in zip(looks, saved.get("looks") if isinstance(saved.get("looks"), list) else []):
        look.load(data)
    fonts = saved.get("fonts")
    if isinstance(fonts, dict):
        paths = [path for _, path in installed_fonts()]
        for which in ("ui", "terminal"):
            if fonts.get(which) in paths:
                font_choice[which].value = paths.index(fonts[which]) + 1
            size = fonts.get(which + "_size")
            if isinstance(size, (int, float)):
                font_sizes[which].value = float(size)
        icon = fonts.get("list_icon_size")
        if isinstance(icon, (int, float)):
            list_icon_size.value = float(min(64, max(12, icon)))
            list_icon_set.value = True
        for holder, key, low, high in ((tree_icon_size, "tree_icon_size", 12, 64), (icon_view_size, "icon_view_size", 16, 256)):
            value = fonts.get(key)
            if isinstance(value, (int, float)):
                holder.value = float(min(high, max(low, value)))
        for which in ("files", "tabs", "section", "breadcrumb", "info"):
            size = fonts.get(which + "_size")
            if isinstance(size, (int, float)):
                font_sizes[which].value = float(size)
            override = fonts.get(which + "_override")
            if isinstance(override, bool):
                font_overrides[which].value = override
    custom = saved.get("accent_custom")
    if isinstance(custom, str) and len(custom) == 7 and custom.startswith("#"):
        try:
            accent_rgb.r, accent_rgb.g, accent_rgb.b = unit(tuple(int(custom[i : i + 2], 16) for i in (1, 3, 5)))
            accent_custom.value = True
        except ValueError:
            pass
    if isinstance(saved.get("terminal_opacity"), (int, float)):
        term_opacity.value = float(saved["terminal_opacity"])
    tag_tree.folded = [p for p in saved.get("tag_tree_folded", []) if isinstance(p, str)]
    tree.open_folders = [p for p in saved.get("tree_open", []) if isinstance(p, str)]
    for name, v in (("tree", tree), ("list", files_list)):
        columns = saved.get("columns", {}).get(name)
        if isinstance(columns, dict):
            v.column_widths = columns.get("widths", {})
            v.column_order = columns.get("order", [])
            v.pinned_left = columns.get("pinned_left", [])
            v.pinned_right = columns.get("pinned_right", [])
            v.hidden_columns = columns.get("hidden", [])
            v.sort_by = columns.get("sort_by", v.sort_by)
            v.ascending = bool(columns.get("ascending", True))
    for folder in saved.get("watched", []):
        if isinstance(folder, str) and is_dir_within(folder):
            watch_folder_path(Path(folder))
    layout = saved.get("dock")
    if layout:
        # a pane that no longer exists is left out; a layout that no longer fits is ignored
        tabs = saved.get("tabs")
        panes = [
            make_tab(Path(folder), title)
            for title, folder in (tabs.items() if isinstance(tabs, dict) else [])
            if isinstance(title, str) and title.startswith("tab ") and isinstance(folder, str) and is_dir_within(folder)
        ]
        dock.load(layout, panes=panes)
    folder = Path(saved.get("folder", ""))
    if len(sys.argv) < 2 and is_dir_within(folder):  # a path given on the command line wins
        history[:] = [folder]
    if start_file is not None and not opened_start["done"]:  # `finder.py <file>`: the file of the first window
        opened_start["done"] = True
        if viewable(start_file):
            open_reader(start_file)
        else:
            select_path(start_file)
            scroll_target.value = str(start_file)


def set_hidden(show):
    """shows or hides the hidden items in the three views and in the lists of the Finder"""
    show_hidden.value = show
    tree.show_hidden = files_list.show_hidden = files_icons.show_hidden = show
    listing_cache.clear()


def edit_path():
    """the path bar becomes a field holding the full path (opened by path_bar at its next frame)"""
    path_edit_asked[0] = True


def set_theme(value):
    theme.value = value
    apply_style()


def set_glass(value):
    glass.value = value
    apply_style()


def set_accent_name(name):
    accent_name.value = name
    apply_style()


def set_blue(value):
    """the folders of Windows in blue (the style of the Finder) or in the yellow of the Explorer"""
    blue_folders.value = value
    set_blue_folders(value)


def set_tab_style(value):
    pill_tabs.value = value
    apply_style()


def set_view(value):
    view.value = value


# tags


def tag_data():
    """the tags, read again only when they changed: the content asks at every frame"""
    if tag_cache["version"] != tags.version:
        tag_cache.update(
            version=tags.version,
            own={},
            effective={},
            all=tags.all(),
        )
        tag_cache["by_id"] = {t["id"]: t for t in tag_cache["all"]}
    return tag_cache


def tags_of(path):
    """the tags of an item, as [(tag, how)]: own first, then those of its folders, then parents"""
    data = tag_data()
    key = str(path)
    if key not in data["effective"]:
        found = tags.effective(path)
        order = {"own": 0, "folder": 1, "parent": 2}
        data["effective"][key] = sorted(
            ((data["by_id"][t], how) for t, how in found.items() if t in data["by_id"]),
            key=lambda pair: (order[pair[1]], pair[0]["name"].lower()),
        )
    return data["effective"][key]


def dot(color, size=10):
    """a dot of a color, a tinted SVG so that it does not depend on the fonts"""
    image(svg("dot"), size=size, tint=color)


def tag_badges(path):
    """the colors of the tags of an item, drawn as dots by the views: pale when inherited"""
    return [
        hex_color(tag["color"]) + (255 if how == "own" else 110,)
        for tag, how in tags_of(path)
    ]


def hex_color(color):
    return tuple(int(color[i : i + 2], 16) for i in (1, 3, 5))


def to_hex(rgb):
    """the color of a color picker (RGB holds channels between 0 and 1) as "#rrggbb" """
    return "#{:02x}{:02x}{:02x}".format(
        *(min(max(round(c * 255), 0), 255) for c in (rgb.r, rgb.g, rgb.b))
    )


def tag_header():
    """above a tag view: which tag it is, and the way back to the folder"""
    tag = tag_data()["by_id"].get(tag_filter.value)
    if not tag_filter.value:
        return
    if not tag:  # the tag was deleted
        tag_filter.value = 0
        return

    def title():
        if tag_title["id"] != tag["id"]:
            if interactive(lambda: strong(tag["name"], selectable=False)).clicked:  # a click on the name edits it
                tag_title.update(id=tag["id"], fresh=True)
                tag_title_text.value = tag["name"]
            return
        fresh = tag_title["fresh"]
        tag_title["fresh"] = False
        field = text_edit_singleline(tag_title_text, desired_width=180, request_focus=fresh, select_all=fresh)
        if key_pressed("Escape", when_typing=True):
            tag_title["id"] = 0
        elif field.lost_focus and not fresh:
            name = tag_title_text.value.strip().replace("/", "-")  # a slash would make a path of tags
            if name and name != tag["name"] and key_pressed("Enter", when_typing=True):
                tags.rename(tag["id"], name)
            tag_title["id"] = 0

    def line():
        dot(hex_color(tag["color"]) + (255,))
        title()
        weak(f"{len(listing_here())} élément(s) avec ce tag ou ses sous-tags")
        if image_button_clicked(
            svg("close"), size=12, tint=icon_tint()
        ):  # an icon: the glyph ✕ is missing in some fonts
            tag_filter.value = 0

    horizontal(line)
    separator()


def toggle_tags(paths, tag_id):
    """the tag is on all of the items → off them; otherwise → on all of them"""
    if all(tag_id in tags.own(p) for p in paths):
        for p in paths:
            tags.untag(p, tag_id)
    else:
        for p in paths:
            tags.tag(p, tag_id)


def tag_path(tag):
    """the names from the top level tag down to this one"""
    by_id = tag_data()["by_id"]
    names = []
    while tag in by_id:
        names.append(by_id[tag]["name"])
        tag = by_id[tag]["parent"]
    return names[::-1]


def split_tag_path(text):
    """ "Work/ Invoice" -> ["Work", "Invoice"]: the "/" separate the levels of the tree of tags"""
    return [part.strip() for part in text.split("/") if part.strip()]


def find_tag(parts):
    """the tag at this path from the top level, or None"""
    parent = None
    for part in parts:
        siblings = [
            t
            for t in tag_data()["all"]
            if t["parent"] == parent and t["name"].lower() == part.lower()
        ]
        if not siblings:
            return None
        parent = siblings[0]["id"]
    return parent


def create_tag_path(parts):
    """the tag at this path, made with the levels above it that do not exist yet"""
    parent = None
    for i, part in enumerate(parts):
        existing = find_tag(parts[: i + 1])
        if existing is None:
            color = NEW_TAG_COLORS[len(tag_data()["all"]) % len(NEW_TAG_COLORS)]
            existing = tags.create(part, color, parent)
        parent = existing
    return parent


# the tags of the store as Tags objects of pyegui: tag_tree_view in the sidebar and tags_edit in the
# Tags pane. A tag is a path of names, "Work/Invoice"; the store keeps the ids, the colors and the items

library = Tags()  # every tag of the store, in its color
library_state = {"version": -1, "ids": {}, "counts": {}}  # path -> id, path -> items tagged
tags_pane_tree = TagTreeView()  # the tree of the tags pane: its own folded levels
tag_tree = TagTreeView()  # the tags of the sidebar: the levels folded and the one selected
def sync_library():
    """library, the ids of its paths and the counts, read again when the store changed"""
    if library_state["version"] == tags.version:
        return
    by_id = tag_data()["by_id"]
    ids = {"/".join(tag_path(t["id"])): t["id"] for t in tag_data()["all"]}
    library.tags = list(ids)
    library.colors = {path: by_id[i]["color"] for path, i in ids.items()}
    counts = {path: len(tags.tagged_with(i)) for path, i in ids.items()}
    library_state.update(version=tags.version, ids=ids, counts=counts)


def store_colors(widget):
    """the colors changed in a widget (its right click menu), written to the store"""
    sync_library()
    by_id = tag_data()["by_id"]
    levels = {"/".join(t.split("/")[: i + 1]) for t in widget.tags for i in range(t.count("/") + 1)}
    for path in levels:
        tag_id = library_state["ids"].get(path)
        if tag_id is not None and widget.color(path) != by_id[tag_id]["color"].lower():
            tags.recolor(tag_id, widget.color(path))


def tags_tree():
    """the tags of the sidebar: a click shows the items of a tag, a right click recolors it"""
    sync_library()
    paths = {i: path for path, i in library_state["ids"].items()}
    tag_tree.selected = paths.get(tag_filter.value)
    # the right click keeps the colors; the trash (a second click deletes the tag, and what it was put on)
    # and the mouse move the tags, in the order of the base
    clicked = tag_tree_view(
        tag_tree, library, counts=library_state["counts"], removable=False, deletable=True, movable=True, keep_order=True, icon=True,
        row_height=26, rounding=app("item_rounding"), selected_fill=select_fill(ACCENTS[accent_name.value]), hover_fill=app("hover_fill"),
        danger=(220, 90, 90),
    )
    ids = library_state["ids"]
    for path in tag_tree.take_deleted():
        if path in ids:
            tags.delete(ids[path])
            if tag_filter.value == ids[path]:
                tag_filter.value = 0
    moved = tag_tree.take_moved()
    if moved and moved[0] in ids:
        path, parent, before = moved
        tags.move_at(ids[path], ids.get(parent) if parent else None, ids.get(before) if before else None)
    if clicked and clicked in ids:
        tag_filter.value = ids[clicked]
        deselect()
    store_colors(library)


TAGS_COLUMN = 200  # the width of the Tags column of the tree


def tags_cell(path):
    """the Tags column of the tree and of the list: small chips, the tags of the item then those of its
    folders (desaturated). The mouse over the cell shows a cross on the own tags and an empty tag, a
    field with the list of the tags to choose one or to type a new one (Enter)"""
    sync_library()
    found = [("/".join(tag_path(tag["id"])), how) for tag, how in tags_of(path) if how != "parent"]
    inherited = [p for p, how in found if how == "folder"]  # desaturated: they come from a folder
    cell = Tags([p for p, _ in found], colors=library.colors)
    before = set(cell.tags)
    if tags_edit(
        cell,
        small=False,
        fill_height=True,
        icon=True,
        tree=True,
        fit=True,
        field_width=64,
        hint_text="Chercher ou créer un tag",
        on_hover=True,
        dropdown=True,
        suggestions=list(library_state["ids"]),
        muted=inherited,
        id=f"tree tags {path}",
    ):
        ids = library_state["ids"]
        now = set(cell.tags)
        for added in now - before:
            tags.tag(path, create_tag_path(split_tag_path(added)))
        for removed in before - now:
            if removed in ids:
                tags.untag(path, ids[removed])
        store_colors(cell)


def matching_tags(parts):
    """the tags found by what was typed: each typed level is a part of the name of the matching
    level, the last typed one against the tag itself ("w/inv" finds Work/Invoice)"""
    found = []
    for tag in tag_data()["all"]:
        names = [n.lower() for n in tag_path(tag["id"])]
        if len(parts) <= len(names) and all(
            part.lower() in name
            for part, name in zip(parts, names[len(names) - len(parts) :])
        ):
            found.append(tag)
    return found


def can_create_tag(parts):
    """a tag is offered for creation when the typed path does not exist; a single name that
    already exists somewhere in the tree is found, not offered again"""
    if not parts or find_tag(parts) is not None:
        return False
    return len(parts) > 1 or not any(
        t["name"].lower() == parts[0].lower() for t in tag_data()["all"]
    )


def tag_picker_ui():
    paths = chosen()
    set_width(440)
    names = ", ".join(p.name for p in paths[:3]) + (" …" if len(paths) > 3 else "")
    weak(f"Taguer « {names} »")
    text_edit_singleline(
        tag_query, hint_text="Chercher ou créer un tag", request_focus=True
    )
    parts = split_tag_path(tag_query.value)
    rows = [("tag", t) for t in (matching_tags(parts) if parts else tag_data()["all"])]
    if can_create_tag(parts):
        rows.append(("create", parts))
    if (
        tag_query.value != tag_picker_state["query"]
    ):  # a new search starts at its first row
        tag_picker_state["query"] = tag_query.value
        tag_index.value = 0
    tag_index.value = min(tag_index.value, max(len(rows) - 1, 0))

    moved_by_key = False
    if key_pressed("ArrowDown", when_typing=True):
        tag_index.value = min(tag_index.value + 1, len(rows) - 1)
        moved_by_key = True
    if key_pressed("ArrowUp", when_typing=True):
        tag_index.value = max(tag_index.value - 1, 0)
        moved_by_key = True

    def activate(row):
        kind, value = row
        if kind == "create":
            leaf = create_tag_path(value)
            for p in paths:
                tags.tag(p, leaf)
            tag_query.value = ""
        else:
            toggle_tags(paths, value["id"])

    just_opened, tag_picker_state["just_opened"] = (
        tag_picker_state["just_opened"],
        False,
    )
    if rows and key_pressed("Enter", when_typing=True) and not just_opened:
        activate(rows[tag_index.value])

    add_space(4)
    owned = [tags.own(p) for p in paths]
    accent = accent_value()
    row_width = (
        available_width() - 14
    )  # measured here, inside the scroll area it is unreliable

    def list_ui():
        for i, (kind, value) in enumerate(rows):

            def row(kind=kind, value=value):
                def line():
                    set_width(
                        row_width
                    )  # the highlight covers the whole row, not just the text
                    if kind == "create":
                        label(
                            f"+ Créer le tag « {' / '.join(value)} »", selectable=False
                        )
                        return
                    on = sum(value["id"] in o for o in owned)
                    names = tag_path(value["id"])
                    dot(hex_color(value["color"]) + (255,))
                    mark = "✓" if on == len(paths) else "–" if on else ""

                    def mark_column():
                        set_min_width(
                            12
                        )  # the names stay aligned whether or not they are checked
                        label(mark, selectable=False)

                    vertical(mark_column)
                    label(" / ".join(names), selectable=False)
                    if len(paths) == 1 and any(
                        t["id"] == value["id"] and how != "own"
                        for t, how in tags_of(paths[0])
                    ):
                        weak("hérité")

                horizontal(line)

            response = interactive(row)
            if i == tag_index.value:
                draw_rect(response.rect, fill=select_fill(accent), rounding=app("item_rounding"))
                if moved_by_key:
                    scroll_to_rect(response.rect)
            elif response.hovered:
                draw_rect(response.rect, fill=app("hover_fill"), rounding=app("item_rounding"))
            if response.hovered and pointer_pos() != tag_picker_state["pointer"]:
                tag_index.value = i  # the mouse takes over the highlight when it moves
            if response.clicked:
                activate((kind, value))
        tag_picker_state["pointer"] = pointer_pos()

    if not rows:
        weak("Aucun tag : tape un nom pour en créer un")

    def bounded():
        # set_max_height measures from the top of its own ui, so it needs a fresh one here
        set_max_height(300)
        scroll_area_vertical(list_ui)

    vertical(bounded)
    add_space(6)

    def footer():
        weak("Entrée : ajouter ou retirer · Parent/Enfant crée un chemin")

    horizontal(footer)


def dialog_fill():
    """the background of a dialog: nearly opaque, so what is behind does not show through the text"""
    return app("dialog_fill") or ((30, 31, 36, 245) if context[0].is_dark_theme else (248, 248, 250, 245))


def tags_panel():
    """the dock pane of the tags: a field to search or create a tag, then the tree of tags, each
    with the state for the selected items: on (all of them have it), off (none) or mixed (some
    have it, they diverge)"""
    paths = chosen()
    data = tag_data()
    text_edit_singleline(tags_query, hint_text="Chercher ou créer un tag")
    parts = split_tag_path(tags_query.value)
    searching = bool(parts)
    shown = matching_tags(parts) if searching else data["all"]
    creating = can_create_tag(parts)
    if paths:
        weak(
            paths[0].name if len(paths) == 1 else f"{len(paths)} éléments sélectionnés"
        )
    else:
        weak("Sélectionne des éléments pour les taguer")
    add_space(4)

    def create():
        leaf = create_tag_path(parts)
        for p in paths:
            tags.tag(p, leaf)
        tags_query.value = ""

    if key_pressed("Enter", when_typing=True) and searching:
        if shown:
            if paths:
                toggle_tags(paths, shown[0]["id"])
        elif creating:
            create()

    owned = [tags.own(p) for p in paths]
    def state_of(tag_id):
        on = sum(tag_id in o for o in owned)
        return "off" if not paths or on == 0 else "on" if on == len(paths) else "mixed"

    if not searching:
        # the same tree as the sidebar (drag and drop to order, trash with a second click), with a check box
        sync_library()
        ids = library_state["ids"]
        checks = {path: state_of(i) for path, i in ids.items()}
        clicked = tag_tree_view(
            tags_pane_tree, library, counts=library_state["counts"], removable=False, deletable=True,
            movable=True, keep_order=True, icon=True, checks=checks, row_height=26, rounding=app("item_rounding"),
            selected_fill=select_fill(ACCENTS[accent_name.value]), hover_fill=app("hover_fill"), danger=(220, 90, 90),
        )
        for path in tags_pane_tree.take_deleted():
            if path in ids:
                tags.delete(ids[path])
        moved = tags_pane_tree.take_moved()
        if moved and moved[0] in ids:
            path, parent, before = moved
            tags.move_at(ids[path], ids.get(parent) if parent else None, ids.get(before) if before else None)
        if clicked and clicked in ids and paths:
            toggle_tags(paths, ids[clicked])
        store_colors(library)
    else:
        accent = ACCENTS[accent_name.value]
        tint = icon_tint()
        for tag in shown:
            state = state_of(tag["id"])
            if image_button_clicked(svg(f"checkbox-{state}"), size=16, tint=tint if state == "off" else accent, frame=False) and paths:
                toggle_tags(paths, tag["id"])
            image(svg("tag"), size=14, tint=hex_color(tag["color"]) + (255,))
            if selectable_label_clicked(False, " / ".join(tag_path(tag["id"]))) and paths:
                toggle_tags(paths, tag["id"])
    if not shown and not creating:
        weak(
            "Aucun tag : tape un nom pour en créer un"
            if not searching
            else "Aucun tag trouvé"
        )
    if creating and button_clicked(f"+ Créer le tag « {' / '.join(parts)} »"):
        create()


def find_root():
    """the folder a search from the current folder covers. After a click on a result the current
    folder changes to the one of that result: the search keeps its root, or the results would
    shrink under the click"""
    pin = find_state["pin"]
    if pin and pin[0] == current():
        return pin[1]
    return current()


def find_params():
    """what the fields ask for now, as the keyword arguments of TagStore.find (without the limit)"""
    root = find_root() if find_scope.value == 0 else None

    def number(text):
        return int(text) if text.strip().isdigit() else None

    def decimal(text):
        try:
            return float(text.replace(",", ".")) if text.strip() else None
        except ValueError:
            return None

    def tri(holder):
        return {0: None, 1: True, 2: False}[holder.value]

    megabytes = lambda holder: None if decimal(holder.value) is None else int(decimal(holder.value) * 1_000_000)
    pdf = {
        "pages_min": number(find_pages_min.value), "pages_max": number(find_pages_max.value),
        "protected": tri(find_protect), "needs_password": tri(find_needs_pw), "error": tri(find_error),
        "no_copy": find_no_copy.value, "no_print": find_no_print.value, "no_modify": find_no_modify.value,
        "text": find_pdf_text.value, "title": find_title.value, "author": find_author.value,
        "keywords": find_keywords.value, "producer": find_producer.value, "version": find_version.value,
        "created_days": number(find_created_days.value),
    }
    return {
        "name": find_name.value, "ext": find_ext.value, "under": root, "folders": find_folders.value, "pdf": pdf,
        "kind": find_kind.value, "size_min": megabytes(find_size_min), "size_max": megabytes(find_size_max),
        "days": number(find_days.value), "sort": find_sort.value, "desc": find_desc.value,
        "meta": [
            (c["def"], c["type"], META_OPS[c["type"]][c["op"].value % len(META_OPS[c["type"]])],
             str(c["option"].value) if c["type"] == "choice" else c["text"].value)
            for c in find_meta
        ],
    }


def run_debug_query(sql):
    """runs a query on the base, opened read-only (nothing can be changed from the pane), and keeps
    the first DEBUG_LIMIT rows for the Base SQL pane"""
    started = time.time()
    debug_state.update(headers=[], rows=[], error="", more=False)
    db = None
    try:
        if tags.path == ":memory:":
            db = tags.db
        else:
            db = sqlite3.connect(Path(tags.path).as_uri() + "?mode=ro", uri=True, timeout=2)
        cursor = db.execute(sql)
        debug_state["headers"] = [d[0] for d in cursor.description or []]
        got = cursor.fetchmany(DEBUG_LIMIT + 1)
        debug_state["more"] = len(got) > DEBUG_LIMIT

        def cell(value):
            if value is None:
                return "NULL"
            if isinstance(value, bytes):
                return f"<{len(value)} octets>"
            return str(value).replace("\n", " ")[:300]

        got = got[:DEBUG_LIMIT]
        headers = debug_state["headers"]
        types = []
        for i, header in enumerate(headers):
            values = [row[i] for row in got if row[i] is not None]
            numbers = bool(values) and all(isinstance(v, (int, float)) for v in values)
            if numbers and header.lower() in DEBUG_DATE_COLUMNS and all(1e8 < v < 4e9 for v in values):
                types.append("date")
            elif numbers:
                types.append("number")
            elif values and len({str(v) for v in values}) <= DEBUG_CHOICE_MAX:
                types.append("choice")
            else:
                types.append("text")

        def decode(value, kind):
            if kind == "date" and value is not None:
                return datetime.fromtimestamp(value).strftime("%Y-%m-%d %H:%M:%S")
            return cell(value)

        debug_state["rows"] = [[decode(v, kind) for v, kind in zip(row, types)] for row in got]
        debug_state["types"] = types
        debug_state["view"] = TableView()  # the sort and the filters belong to the columns of this query
    except sqlite3.Error as error:
        debug_state["error"] = str(error)
    finally:
        if db is not None and db is not tags.db:
            db.close()
    debug_state["ms"] = (time.time() - started) * 1000


def debug_panel():
    """the Base SQL pane: the tables of the base of the tags and of the index, the rows of the one picked
    or of any query (read only), to see what the apps record"""
    names = [
        n for (n,) in tags.db.execute(
            "SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name"
        )
    ]
    if not names:
        weak("La base est vide")
        return
    small(str(tags.path))
    debug_choice.value = min(debug_choice.value, len(names) - 1)
    combo_box(debug_choice, list(range(len(names))), names, "Table")
    if debug_state["choice"] != debug_choice.value:  # another table: its first rows
        debug_state["choice"] = debug_choice.value
        debug_query.value = f'SELECT * FROM "{names[debug_choice.value]}" LIMIT {DEBUG_LIMIT}'
        run_debug_query(debug_query.value)
    text_edit_singleline(debug_query, hint_text="SELECT ...")

    def buttons():
        if button_clicked("Exécuter"):
            run_debug_query(debug_query.value)
        if button_clicked("Compter"):
            debug_query.value = f'SELECT COUNT(*) AS lignes FROM "{names[debug_choice.value]}"'
            run_debug_query(debug_query.value)
        if button_clicked("Schéma"):
            debug_query.value = f'PRAGMA table_info("{names[debug_choice.value]}")'
            run_debug_query(debug_query.value)

    horizontal(buttons)
    if debug_state["error"]:
        colored_label((239, 68, 68), debug_state["error"])
        return
    count = len(debug_state["rows"])
    weak(f"{count}{'+' if debug_state['more'] else ''} lignes · {debug_state['ms']:.0f} ms")
    if debug_state["headers"]:
        table(
            debug_state["headers"], debug_state["rows"], id="debug_sql",
            view=debug_state["view"], types=debug_state["types"],
        )


def run_find(params):
    find_state["job"] += 1
    job = find_state["job"]
    find_state.update(applied=params, index=find_index_key(), running=True)

    def work():
        try:
            rows = tags.find(limit=FIND_LIMIT + 1, **params)
        except Exception:  # base locked or busy: shown as no result
            rows = []
        if find_state["job"] == job:  # a newer search replaced this one: its result is dropped
            find_state.update(rows=rows[:FIND_LIMIT], more=len(rows) > FIND_LIMIT, running=False)

    threading.Thread(target=work, daemon=True).start()


def find_index_key():
    return (indexing["running"], indexing.get("done_at"), tags.version)


def find_update():
    """asks the base when needed. Automatic: once the fields stopped changing for FIND_DELAY
    seconds (a letter typed restarts the wait). Manual: only from the button or Enter. Whatever
    the mode, a change of the index runs again the search already shown. Returns the pending state
    for the pane: True while the fields differ from the search shown."""
    now = time.monotonic()
    params = find_params()
    if params != find_state["typed"]:
        find_state.update(typed=params, changed_at=now)
    if find_state["applied"] is None:
        run_find(params)  # the first frame: everything, or what the folder holds
    elif find_auto.value:
        if params != find_state["applied"]:
            wait = find_state["changed_at"] + FIND_DELAY - now
            if wait <= 0:
                run_find(params)
            else:
                context[0].request_repaint()  # nothing else wakes the window for the timer
    elif key_pressed("Enter", when_typing=True) and params != find_state["applied"]:
        run_find(params)
    if find_state["index"] != find_index_key():
        run_find(find_state["applied"])
    return params != find_state["applied"]


def show_found(path, open_it):
    """goes to the folder of a result and selects it; a double click opens it"""
    path = Path(os.path.realpath(path))  # the base keeps paths in the case of the comparison
    item = entry(path)
    if not item:
        return  # it was deleted since the index
    root = find_root()
    if path.parent != current():
        go(path.parent)
    find_state["pin"] = (current(), root)
    select_path(path)
    scroll_target.value = str(path)
    if open_it:
        open_item(item)


def find_meta_ui():
    """the criteria on the meta properties: one row per criterion (property, operator, value), all must hold"""
    defs = [d for d in tags.meta_defs() if d["type"] in META_OPS]
    by_id = {d["id"]: d for d in defs}
    find_meta[:] = [c for c in find_meta if c["def"] in by_id]  # a property deleted since leaves its criterion
    if not defs:
        weak("Aucune propriété définie (Gérer les propriétés).")
        return
    weak("La valeur est celle de l'élément ou, à défaut, celle de son dossier le plus proche.")
    remove = []
    for n, c in enumerate(find_meta):
        d = by_id[c["def"]]
        ops = META_OPS[c["type"]]

        def row(c=c, d=d, ops=ops, n=n):
            strong(d["name"])
            combo_box(c["op"], list(range(len(ops))), [meta_op_label(c["type"], op) for op in ops], f"op{n}")
            if ops[c["op"].value % len(ops)] in ("contains", "equals", "atleast", "atmost"):
                if c["type"] == "choice":
                    options = d["config"]["options"]
                    combo_box(c["option"], [o["id"] for o in options], [o["label"] for o in options], f"option{n}")
                else:
                    text_edit_singleline(c["text"], hint_text="15/03/2025, 3 derniers mois" if c["type"] == "date" else "")
            if image_button_clicked(svg("close"), size=12, tint=icon_tint(), tooltip="Retirer ce critère"):
                remove.append(n)

        horizontal(row)
    for n in reversed(remove):
        del find_meta[n]

    def add():
        for d in defs:
            if button_clicked(d["name"]):
                find_meta.append({"def": d["id"], "type": d["type"], "op": Int(0), "text": Str(""),
                                 "option": Int((d["config"]["options"] or [{"id": 0}])[0]["id"])})

    menu_button("+ Ajouter un critère", add)


def find_panel():
    """the dock pane of the advanced search in the SQLite index: by name, kind, size, date and, for
    the PDF already read, pages, protections and metadata; automatically (after a pause in the typing)
    or with a button"""
    text_edit_singleline(find_name, hint_text="Nom contient (sans accents ni casse)")
    text_edit_singleline(find_ext, hint_text="Extensions (py md pdf)")
    segmented_control(find_scope, [(None, "Dossier courant"), (None, "Partout")], tint=icon_tint())
    kinds = ["Tout", "Fichiers", "Dossiers", "PDF", "Images"]
    combo_box(find_kind, list(range(len(kinds))), kinds, "Type")
    checkbox(find_folders, "Inclure les dossiers")

    def pair(left, right, left_hint, right_hint, width=None):
        holders, hints = (left, right), (left_hint, right_hint)
        columns(2, lambda i: text_edit_singleline(holders[i], hint_text=hints[i]))

    pair(find_size_min, find_size_max, "Taille min (Mo)", "Taille max (Mo)", 110)
    pair(find_days, find_created_days, "Modifié (jours)", "PDF créé (jours)", 110)

    def sorting():
        names = ["Nom", "Taille", "Date", "Pages"]
        combo_box(find_sort, list(range(len(names))), names, "Tri")
        checkbox(find_desc, "Décroissant")

    horizontal(sorting)
    add_space(2)

    def pdf_filters():
        weak("Filtres PDF (les PDF déjà indexés)")
        pair(find_pages_min, find_pages_max, "Pages min", "Pages max")
        yes_no = [(None, "Tous"), (None, "Oui"), (None, "Non")]
        for holder, label in ((find_protect, "Chiffré"), (find_needs_pw, "Mot de passe requis"), (find_error, "Illisible")):
            weak(label)
            segmented_control(holder, yes_no, tint=icon_tint())
        weak("Protections interdites")

        def forbidden():
            checkbox(find_no_copy, "Copie")
            checkbox(find_no_print, "Impression")
            checkbox(find_no_modify, "Modification")

        horizontal(forbidden)
        text_edit_singleline(find_title, hint_text="Titre")
        text_edit_singleline(find_author, hint_text="Auteur")
        text_edit_singleline(find_keywords, hint_text="Mots-clés / sujet")
        text_edit_singleline(find_producer, hint_text="Producteur / créateur")
        text_edit_singleline(find_pdf_text, hint_text="Titre, auteur, sujet, mots-clés (au choix)")
        text_edit_singleline(find_version, hint_text="Version (1.7)")

    collapsing("Critères PDF avancés", pdf_filters)
    collapsing("Propriétés" + (f"  ● {len(find_meta)}" if find_meta else ""), find_meta_ui)
    add_space(2)
    checkbox(find_auto, "Recherche automatique")
    stale = find_update()
    if not find_auto.value:
        if button_clicked("Rechercher"):
            run_find(find_params())
            stale = False
    if not tags.indexed_count():
        weak("L'index est vide : lance « Indexer le dossier dans SQLite » (Outils).")
        return
    rows = find_state["rows"]
    count = f"{len(rows)}{'+' if find_state['more'] else ''} résultat{'s' if len(rows) != 1 else ''}"
    if find_state["running"]:
        context[0].request_repaint(after=0.1)  # the thread cannot wake the window

        def searching():
            spinner()
            weak("Recherche en cours…")

        horizontal(searching)
    elif stale:
        weak(f"Recherche en cours… ({count})" if find_auto.value else f"{count} · critères modifiés")
    else:
        weak(count + (f" · seuls les {FIND_LIMIT} premiers sont affichés, affine la recherche" if find_state["more"] else ""))
    add_space(4)
    current_key = tag_key(selected.value) if selected.value else None
    for path, is_dir, size, modified, name, pages, encrypted, title, author, error, needs_password in rows:
        def row(path=path, is_dir=is_dir, size=size, name=name, pages=pages, encrypted=encrypted, error=error):
            icon({"path": Path(path), "emoji": "📁" if is_dir else "📄"}, 16)
            response = selectable_label_response(path == current_key, name)
            if response.clicked:
                show_found(path, response.double_clicked)
            if not is_dir:
                weak(human_size(size))
            if pages:
                weak(f"{pages} p.")
            if encrypted:
                weak("chiffré")
            if error:
                weak("illisible")

        horizontal(row)
        details = [str(Path(path).parent)]
        if modified:
            details.append(datetime.fromtimestamp(modified).strftime("%d/%m/%Y"))
        if author:
            details.append(author)
        if title:
            details.append(f"« {title} »")
        weak(" · ".join(details))


pane_requests = []  # titles of the panes to bring back, done at the start of the next frame


def show_pane(title):
    """brings a pane of the dock back if it was closed, on the right of the files. It is done at
    the start of the next frame: the layout of the dock cannot be read while one of its panes
    is being drawn"""
    pane_requests.append(title)


def holds_pane(layout, title):
    """True if the layout (as dock.save() gives it) has a pane of this title somewhere"""
    if not isinstance(layout, dict):
        return False
    return layout.get("pane") == title or any(holds_pane(c, title) for c in layout.get("children", []))


def add_pane_right(layout, title):
    """the layout (as dock.save() gives it) with a new pane in the column on the right of the files,
    under the panes already there; the column is made if there is none. Dock.add_pane would put it
    in the tabs of the files"""
    new = {"pane": title}
    horizontal = isinstance(layout, dict) and layout.get("kind") == "horizontal"
    children = layout.get("children") if horizontal else None  # else: wrapped below
    beside = [c for c in (children or []) if isinstance(c, dict) and not holds_pane(c, CENTRAL)]
    if beside:
        column = beside[-1]
        if "pane" in column:  # a single pane: it becomes a column with the new one
            index = children.index(column)
            column = children[index] = {
                "kind": "vertical", "shares": [1.0, 1.0], "children": [column],
            }
            column["children"].append(new)
            return layout
        shares = column.get("shares")
        column.setdefault("children", []).append(new)
        if shares:  # the new pane takes the share of an average one
            shares.append(sum(shares) / len(shares))
        if column.get("kind") == "tabs":
            column["active"] = len(column["children"]) - 1
        return layout
    column = {"kind": "vertical", "shares": [1.0], "children": [new]}
    return {"kind": "horizontal", "shares": [4.0, 1.0], "children": [layout, column]}


def open_requested_panes():
    if layout_requests:
        layout_requests.clear()
        pane_requests.clear()
        dock.load(default_layout, panes=menu_panes())
    for title in dict.fromkeys(pane_requests):  # once each, in order
        if title in dock.titles:
            dock.set_active(title)
            continue
        pane = dock_pane(title)
        if title in BOTTOM_PANES:  # the terminals live under the files
            dock.add_pane(pane)
            continue
        layout = dock.save()
        if not layout or not dock.load(add_pane_right(layout, title), panes=[pane]):
            dock.add_pane(pane)  # no layout to build on: the tabs of the files, as a last resort
    pane_requests.clear()


def watch_folder_path(path):
    """watches a folder and everything in it: what happens there goes to the Activités pane"""
    if path not in watched:
        watched.append(path)
        watcher.watch(path)  # kept watched even when no view shows it


def watch_folder():
    """watches the selected folder, the folder of the selected file, or the current folder"""
    watch_folder_path(target_directory())
    for title in WATCH_PANES:
        show_pane(title)


def unwatch_folder_path(path):
    if path in watched:
        watched.remove(path)
        watcher.unwatch(path)


def unwatch_folder():
    unwatch_folder_path(target_directory())


def relative_to(root, path):
    try:
        return str(Path(path).relative_to(root))
    except ValueError:
        return str(path)


def collect_activity():
    """moves the events the system sent into the log of the Activités pane (each frame). Only what
    happens inside a watched folder is kept; a write makes several events, told once"""
    events = watcher.take_events()
    if not watched:
        return
    now = time.monotonic()
    for event in events:
        raw = event["kind"]
        if raw.startswith("Create"):
            kind = CREATED
        elif raw.startswith("Remove"):
            kind = DELETED
        elif raw.startswith("Modify(Name"):
            kind = RENAMED
        elif raw.startswith("Modify"):
            kind = MODIFIED
        else:
            continue  # Access...: only reading
        paths = [str(p) for p in event["paths"]]
        for root in watched:
            inside = [p for p in paths if Path(p) == root or root in Path(p).parents]
            if not inside:
                continue
            if kind == MODIFIED:
                if Path(inside[0]).is_dir():
                    continue  # a folder changes with its content
                before = last_modified.get(inside[0])
                last_modified[inside[0]] = now
                if before is not None and now - before < SAME_WRITE:
                    continue
            if kind == RENAMED and len(paths) == 2:
                text = " → ".join(relative_to(root, p) for p in paths)
            else:
                text = ", ".join(relative_to(root, p) for p in inside)
            activity.append(
                {"time": event["time"], "kind": kind, "path": inside[-1], "root": str(root),
                 "text": text, "where": root}
            )
            break
    del activity[:-MAX_ACTIVITY]
    if len(last_modified) > 5000:
        last_modified.clear()


def activity_count(root):
    return sum(1 for e in activity if e["where"] == root)


def watched_panel():
    """the dock pane of the watched folders: click one to go there, the cross stops watching it"""
    if button_clicked("Surveiller le dossier courant"):
        watch_folder_path(current())
        show_pane("Activités")
    add_space(4)
    if not watched:
        weak("Aucun dossier surveillé : les changements de leur contenu seront listés dans Activités.")
    for path in list(watched):
        def row(path=path):
            icon({"path": path, "emoji": "📁"}, 16)
            if selectable_label_clicked(False, path.name or str(path)) and path.is_dir():
                go(path)
            changes = activity_count(path)
            if changes:
                weak(f"{changes} changement{'s' if changes != 1 else ''}")
            if image_button_clicked(svg("close"), size=12, tint=icon_tint()):
                unwatch_folder_path(path)

        horizontal(row)
        weak(str(path))


def activity_panel():
    """the console of the watched folders: one line per change, the newest first. A click on a
    line shows the item in its folder"""
    events = activity[-200:][::-1]

    def header():
        weak(f"{len(events)} événement{'s' if len(events) != 1 else ''}" if events else "Aucune activité")
        if events and small_button_clicked("Effacer"):
            activity.clear()

    horizontal(header)
    if not watched:
        weak("Aucun dossier surveillé : action Outils › Surveiller le dossier.")
    for event in events:
        def line(event=event):
            weak(time.strftime("%H:%M:%S", time.localtime(event["time"])))
            colored_label(WATCH_COLORS[event["kind"]], event["kind"])
            name = Path(event["root"]).name or event["root"]
            if selectable_label_clicked(False, f"[{name}] {event['text']}"):
                path = Path(event["path"])
                if path.exists():
                    show_found(path, False)
                elif path.parent.is_dir():
                    go(path.parent)

        horizontal(line)


def tag_picker():
    if not chosen():
        tag_picker_open.value = False
    elif modal(
        "tag-picker", tag_picker_ui, rounding=app("dialog_rounding"), inner_margin=14, fill=dialog_fill()
    ):
        tag_picker_open.value = False


def new_tag(parent):
    color = NEW_TAG_COLORS[len(tag_data()["all"]) % len(NEW_TAG_COLORS)]
    tag_edit["id"] = tags.create("Nouveau tag", color, parent or None)
    return tag_edit["id"]


fav_cache = {"version": -1, "items": []}


def favorite_rows():
    """the favorites of the database that exist, read again when the base changed"""
    if fav_cache["version"] != tags.version:
        fav_cache.update(version=tags.version, items=tags.favorites())
    return [f for f in fav_cache["items"] if exists_fast(f["path"])]


def favorites():
    """(icon, name, path) of each favorite"""
    return [(f["icon"], f["label"], Path(f["path"])) for f in favorite_rows()]


# the favorites being moved with the mouse, where they would go, and the area of the section as drawn
fav_view = {"moving": None, "insert": None, "area": None, "rows": [], "ids": []}


def over_favorites():
    """the place (an index among the rows) under the pointer when it is over the section, else None"""
    pointer, area = pointer_pos(), fav_view["area"]
    if pointer is None or area is None:
        return None
    left, top, right, bottom = area
    if not (left <= pointer[0] <= right and top <= pointer[1] <= bottom):
        return None
    return sum(1 for y in fav_view["rows"] if y < pointer[1])


def favorites_section(accent):
    """the favorites, kept in the database like the ones of finder-rs: a click opens it, a right click
    opens the menu (new window, remove), a drag reorders them and a folder dropped on the section is added"""
    items = favorite_rows()
    width = available_width()
    rows, stopped, bounds = [], False, None
    for fav in items:
        path = Path(fav["path"])
        on = current() == path

        def line(fav=fav):
            set_width(width)
            image(svg(fav["icon"]), size=16, tint=accent)
            label(fav["label"], selectable=False)

        def menu(fav=fav, path=path):
            if button_clicked("Ouvrir dans une nouvelle fenêtre"):
                new_window(path if path.is_dir() else path.parent)
                close_menu()
            if button_clicked("Ouvrir dans un nouvel onglet"):
                new_tab(path if path.is_dir() else path.parent)
                close_menu()
            separator()
            if button_clicked("Retirer des favoris"):
                tags.remove_favorite(fav["id"])
                close_menu()

        response = interactive(lambda line=line: horizontal(line), drag=True, menu=menu)
        left, top, right, bottom = response.rect
        rows.append((top + bottom) / 2)
        bounds = (left, bounds[1] if bounds else top, right, bottom)
        if on:
            draw_rect(response.rect, fill=select_fill(accent), rounding=app("item_rounding"))
        elif response.hovered:
            draw_rect(response.rect, fill=app("hover_fill"), rounding=app("item_rounding"))
        if response.clicked:
            go_or_select(path)
        if response.drag_started:
            fav_view["moving"] = fav["id"]
        stopped |= response.drag_stopped
    ids = [f["id"] for f in items]
    fav_view.update(area=bounds, rows=rows, ids=ids)

    # moving a favorite with the mouse: the place is under the pointer, the release puts it there
    moving = fav_view["moving"]
    if moving is not None:
        pointer = pointer_pos()
        if not stopped and pointer is not None:
            fav_view["insert"] = sum(1 for y in rows if y < pointer[1])
        elif stopped:
            at = fav_view["insert"]
            if moving in ids and at is not None:
                order = ids[:]
                start = order.index(moving)
                order.pop(start)
                order.insert(min(at - 1 if at > start else at, len(order)), moving)
                if order != ids:
                    tags.set_favorite_order(order)
            fav_view.update(moving=None, insert=None)
    elif hovered_files():
        fav_view["insert"] = over_favorites()  # files dragged over the section: they go where the line is
    else:
        fav_view["insert"] = None
    # the line where the favorite goes
    at = fav_view["insert"]
    if at is not None and rows and bounds:
        y = rows[0] - 14 if at == 0 else rows[-1] + 14 if at >= len(rows) else (rows[at - 1] + rows[at]) / 2
        draw_rect((bounds[0] + 6, y - 1, bounds[2] - 6, y + 1), fill=accent)


def add_favorites():
    """puts the selected items among the favorites, or the item shown (the file of the viewer, else the folder)"""
    for path in chosen() or [Path(reading.value) if reading.value else current()]:
        tags.add_favorite(Path(path))


def locations():
    return [("drive", place_name(drive), drive) for drive in drives() if is_dir_fast(drive)]


def sidebar_top():
    """the top band of the sidebar, as high as the toolbar: the toggle of the sidebar, after the window buttons that
    macshell draws (or leaves the room of, on macOS) and moves the window by the band"""
    sidebar_button()


def sidebar_bottom():
    """the bottom band of the sidebar: the drive of the folder shown and its free space"""
    anchor = Path(current().anchor or "/")
    usage = probe(("usage", str(anchor)), lambda: shutil.disk_usage(anchor), None)
    if usage is None:  # not known yet, or the drive does not answer
        return

    def row():
        image(svg("drive"), size=16, tint=icon_tint())
        weak(f"{usage.free / 1e9:.0f} Go libres")

    def draw():
        horizontal_centered(row)

    if font_overrides["info"].value:
        def scaled():
            set_text_scale(font_sizes["info"].value / effective_body_size())
            draw()
        scope(scaled)
    else:
        draw()


def theme_control():
    """light, dark, system and the settings of the look: the four cells of one segmented control, the
    last one opens the panel of the look"""
    cells = [
        {"icon": svg("sun"), "on": theme.value == LIGHT, "tooltip": "Clair"},
        {"icon": svg("moon"), "on": theme.value == DARK, "tooltip": "Sombre"},
        {"icon": svg("theme-system"), "on": theme.value == SYSTEM, "tooltip": "Thème du système"},
        {"icon": svg("gear"), "on": bg_open.value, "tooltip": "" if bg_open.value else "Apparence"},
    ]
    picked_cell = segmented_buttons(cells, id="theme", size=14)
    if picked_cell == 3:  # the settings of the look: a button, not a theme
        bg_open.value = not bg_open.value
    elif picked_cell is not None:
        theme.value = picked_cell
        apply_style()


SECTION_TITLES = {"Favorites": "Favoris", "Locations": "Emplacements", "Tags": "Étiquettes"}  # the titles of finder-rs; the old keys of the saved state
section_open = {title: Bool(True) for title in SECTION_TITLES.values()}  # the sections of the sidebar: false when folded (saved)


def sidebar_content():
    accent = ACCENTS[accent_name.value]

    def place(icon_name, name, path):
        # SVG icons in the accent color, like the sidebar of the Finder; white when selected
        path = Path(path)
        if not is_dir_fast(path):
            return
        on = current() == path
        if image_button_clicked(
            svg(icon_name),
            name,
            size=16,
            tint=(255, 255, 255) if on else accent,
            selected=on,
            frame=False,
        ):
            go(path)

    def locations_ui():
        for icon_name, name, path in locations():
            place(icon_name, name, path)

    # the title, the chevron and the gap are the ones of the framework (tokens section.*), like finder-rs
    if not sidebar_section("Favoris", lambda: favorites_section(accent), open=section_open["Favoris"]):
        fav_view.update(area=None, rows=[], ids=[], moving=None, insert=None)
    sidebar_section("Emplacements", locations_ui, open=section_open["Emplacements"])
    # the tags are created in the preview, the Tags pane and the tag picker
    sidebar_section("Étiquettes", tags_tree, open=section_open["Étiquettes"])


# toolbar


def svg(name):
    return (ICONS_DIR / f"{name}.svg").as_uri()


def toggle_tint(on):
    """the icon of a toggle button: white on the accent color when on, like a selected item"""
    return (255, 255, 255) if on else icon_tint()


def icon_tint():
    """the color of the icons: light on the dark theme, dark on the light theme"""
    return (225, 227, 233) if context[0].is_dark_theme else (70, 73, 82)


def place_name(path):
    return path.name or ("Macintosh HD" if MACOS else path.drive)


def drives():
    """the mounted drives, for the Locations section of the sidebar: one on macOS, every
    connected drive letter on Windows (local disks and mapped network drives alike)"""
    if MACOS:
        return [Path("/")]
    import ctypes
    import string

    mask = ctypes.windll.kernel32.GetLogicalDrives()
    return [
        Path(f"{letter}:/")
        for i, letter in enumerate(string.ascii_uppercase)
        if mask & (1 << i)
    ]


TOOLBAR_FIXED = 550  # what the toolbar keeps for the navigation, the name, the view and the panes
COUNT_MIN_ROW = 560  # the width of the bottom band from which the count of items is shown
SEARCH_WIDTH, SEARCH_MIN = (
    240,
    90,
)  # the search field: its widest, and the least worth showing


def menu_panes():
    return [dock_pane(title, ui) for title, ui in ALL_PANES.items()]


def panes_menu():
    """the panes of the dock: a check box for each, to show it (on the right of the files, or under
    them for the terminals) or close it, and the button that goes back to the first layout"""
    toggle_value(show_dock, "Afficher / Masquer")
    separator()
    dock_menu(dock, menu_panes(), layout=default_layout, reset_text="Réinitialiser la disposition", show=show_pane)


def sidebar_button():
    """the toggle of the sidebar, just on the right of the window buttons"""
    if image_button_clicked(
        svg("sidebar-open" if show_sidebar.value else "sidebar-closed"),
        size=18,
        tint=icon_tint(),
        tooltip="Afficher / masquer la sidebar",
        frame=False,
    ):
        show_sidebar.value = not show_sidebar.value


layout_requests = []  # the layout of the dock is rebuilt at the start of the next frame


def tab_menu(tab_bar, title):
    """the menu of a right click on the tab of a pane: the same panes as the menu of the toolbar. The
    dock cannot be rebuilt while it is drawn, so the button of the first layout asks for it"""
    dock_menu(tab_bar, menu_panes(), show=show_pane)
    separator()
    if button_clicked("Réinitialiser la disposition"):
        layout_requests.append(True)
        close_menu()


def toolbar():
    """the top band: the navigation and the name of the folder at the left, the view, the search and the
    hidden panes at the right. `bar` lays the two sides out in one pass, the free space between them
    moves the window, and nothing depends on what a part took at a previous frame"""
    # the search shrinks with the window and disappears when it would be too small
    row = available_width()
    search_width = min(row - TOOLBAR_FIXED, SEARCH_WIDTH)
    show_search = search_width >= SEARCH_MIN
    show_view = row >= TOOLBAR_FIXED - 120
    if show_search:
        # what the right part takes (panes, search, view), and the left part before the name (navigation,
        # system open, and the toggle of the sidebar when it is hidden; macshell keeps the room of the window buttons)
        right_of = 2 * 34 + 12 + search_width + 8 + (3 * 32 + 8 if show_view else 0) + (3 * 32 + 8 if note_modes_shown() else 0)
        left_of = 3 * 34 + 8 + 34 + 8 + (0 if show_sidebar.value else 36)
        name = (Path(reading.value) if reading.value else current()).name or str(current())
        if row - left_of - right_of < text_width(name, size=15) + 60:  # the name, its icon, its chevron and its spacing
            show_search = False

    def left():
        if not show_sidebar.value:  # shown, the toggle is in the top band of the sidebar
            sidebar_button()
            add_space(6)
        # back, forward and up in one segmented control; in the viewer the last cell closes the file
        at_root = current().parent == current()
        step = segmented_buttons(
            [
                {"icon": svg("chevron-left"), "enabled": bool(reading.value) or position.value > 0, "tooltip": "Précédent"},
                {"icon": svg("chevron-right"), "enabled": can_forward(), "tooltip": "Suivant"},
                {"icon": svg("close"), "tooltip": "Fermer"}
                if reading.value
                else {"icon": svg("chevron-up"), "enabled": not at_root, "tooltip": "Dossier parent"},
            ],
            id="nav",
        )
        if step == 0:
            back()
        elif step == 1:
            forward()
        elif step == 2:
            if reading.value:
                leave_reader()
            else:
                up()
        add_space(8)
        # the item shown or selected with the application of the system (a file with its application, a
        # folder in the file manager)
        system_target = Path(reading.value) if reading.value else (Path(selected.value) if len(picked) == 1 and selected.value else current())
        if (
            segmented_buttons(
                [{"icon": svg("open"), "enabled": system_target.exists(), "tooltip": "Ouvrir avec l'app système"}],
                id="system",
            )
            == 0
        ):
            open_file(system_target)
        add_space(8)
        # the name of the folder, or of the file in the viewer; under the mouse its icon and a menu of its
        # parent folders
        chosen_folder = path_combo(
            Path(reading.value) if reading.value else current(),
            size=15,
            context_menu=path_menu,
            max_width=available_width(),
        )
        if chosen_folder:
            go(chosen_folder)

    def middle():
        window_drag_area(fill_height=True)  # the free space of the bar moves the window, a double click maximizes it

    def right():
        if note_modes_shown() and (is_base(reading.value) or is_vues(reading.value)):  # a base or a .vues: Vue and Source
            mode = segmented_buttons(
                [
                    {"icon": svg("eye"), "on": base_modes.get(reading.value, 0) == 0, "tooltip": "Vue"},
                    {"icon": svg("code"), "on": base_modes.get(reading.value, 0) == 1, "tooltip": "Source"},
                ],
                id="base-modes",
            )
            if mode is not None:
                mode_request["to"] = mode
            add_space(app("note_modes_gap"))
        elif note_modes_shown():  # a markdown note in the viewer: its modes, left of the views of the files
            mode = segmented_buttons(
                [
                    {"icon": svg("eye"), "on": edit_pick.value == 0, "tooltip": "Vue"},
                    {"icon": svg("pencil"), "on": edit_pick.value == 1, "tooltip": "Édition"},
                    {"icon": svg("code"), "on": edit_pick.value == 2, "tooltip": "Source"},
                ],
                id="note-modes",
            )
            if mode is not None:
                mode_request["to"] = mode  # applied by reader(), which draws after the bar: no typing is lost
            add_space(app("note_modes_gap"))
        if show_view:
            shown_view = segmented_buttons(
                [
                    {"icon": svg("tree"), "on": view.value == 0, "tooltip": "Arbre"},
                    {"icon": svg("list"), "on": view.value == 1, "tooltip": "Liste"},
                    {"icon": svg("grid"), "on": view.value == 2, "tooltip": "Icônes"},
                ],
                id="view",
            )
            if shown_view is not None:
                view.value = shown_view
        if show_search:

            def search_field():
                set_width(search_width)
                text_edit_singleline(search, hint_text="Rechercher")

            # in the unified layout the field is centered in the band like the other buttons
            horizontal_centered(search_field)
        # the terminal shows the Terminal pane of the dock; the docks: a click shows or hides them, a
        # right click opens the menu of the panes
        toggled = segmented_buttons(
            [
                {"icon": svg("terminal"), "tooltip": "Afficher le terminal"},
                {
                    "icon": svg("dock-open" if show_dock.value else "dock-closed"),
                    "tooltip": "Afficher / masquer les volets (clic droit : gérer)",
                    "menu": panes_menu,
                },
            ],
            id="panes",
            size=18,
        )
        if toggled == 0:
            show_dock.value = True
            show_pane("Terminal")
        elif toggled == 1:
            show_dock.value = not show_dock.value

    bar(left=left, center=middle, right=right, center_align="left", height=available_height())


# views


def view_menu(paths):
    """a right click in a view opens the actions panel, like the Space key"""
    close_menu()  # the panel replaces the menu
    tree_menu["paths"] = paths
    open_palette()


# when the items were last opened: the files opened with their app or in the viewer, the folders
# entered. Kept in the base of the tags (TagStore), read again when it changed

opened_cache = {"version": -1, "dates": {}, "recent": []}
RECENT_LIMIT = 30  # the items of the Recent pane at first, and what each "Charger plus" adds
recent_shown = [RECENT_LIMIT]  # how many the pane asks for now
OPENED_COLUMN = 112  # the width of the Last Opened column


def opened_data():
    key = (tags.version, recent_shown[0])
    if opened_cache["version"] != key:
        opened_cache.update(
            version=key,
            dates=tags.opened_dates(),
            recent=tags.recently_opened(recent_shown[0]),
        )
    return opened_cache


FR_MONTHS = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."]
FR_DAYS = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"]


def short_date(when):
    """a French date that fits a narrow column: "à l'instant", "il y a 5 min", "il y a 3 h", "hier",
    the day of the week within the week, then "23 nov." and, another year, "23 nov. 2024" """
    moment, now = datetime.fromtimestamp(when), datetime.now()
    seconds = (now - moment).total_seconds()
    days = (now.date() - moment.date()).days
    if 0 <= seconds < 60:
        return "à l'instant"
    if 0 <= seconds < 3600:
        return f"il y a {int(seconds // 60)} min"
    if days == 0:
        return f"il y a {int(seconds // 3600)} h" if seconds > 0 else moment.strftime("%H:%M")
    if days == 1:
        return "hier"
    if 1 < days < 7:
        return FR_DAYS[moment.weekday()]
    text = f"{moment.day} {FR_MONTHS[moment.month - 1]}"
    return text if moment.year == now.year else f"{text} {moment.year}"


def opened_cell(path):
    """the Last Opened column of the list and of the tree"""
    when = opened_data()["dates"].get(tag_key(Path(path)))
    if when:
        weak(short_date(when))


outline_goto = {}  # the heading the Sommaire pane asks to scroll to (its id), until the note shows it
outline_memo = {}


def outline_panel():
    """the Sommaire pane: the headings of the markdown note shown (numbered like the note when it is), a click brings
    one into view. The two settings are those of the notes: the numbering and the [TOC]"""
    checkbox(md_number, "Numéroter les titres")
    checkbox(md_toc, "Table des matières à la place de [TOC]")
    separator()
    if not (reading.value and is_markdown(reading.value)):
        weak("Aucune note ouverte")
        return
    text = reader_text()
    shown = note_apply(text, note["pending"]) if note["path"] == reading.value and note["pending"] else text
    key = (hash(shown), md_number.value)
    if outline_memo.get("key") != key:
        outline_memo.update(key=key, headings=markdown_outline(shown, number_headings=md_number.value))
    headings = outline_memo["headings"]
    if not headings:
        weak("Aucun titre")
        return
    top = min(h["level"] for h in headings)
    for n, h in enumerate(headings):
        name = (h["number"] + " " if h["number"] else "") + (h["text"] or "(sans titre)")

        def row(h=h, name=name, n=n):
            add_space((h["level"] - top) * 14)
            if link_clicked(name + "\u200b" * n):  # two headings of one text keep two ids: the suffix is not seen
                outline_goto["to"] = h["id"]

        horizontal(row)


def recent_panel():
    """the Recent pane: the items last opened, the latest first. A click shows the item in its
    folder (or enters the folder), the mouse over it gives its path"""
    items = [(Path(p), when) for p, when in opened_data()["recent"] if exists_fast(p)]
    if not items:
        weak("Les fichiers et dossiers ouverts s'afficheront ici")
        return
    # a card per item: icon, name and the date on the right, the folder under them in a smaller font.
    # The card stays within `width` (its margins, the spacing of 8 between its parts and the room of
    # the scrollbar are taken off), or the dates are cut at the right of the pane
    margin = 8
    width = available_width() - 2 * margin - 2 * 4 - 16
    for path, when in items:
        selected_card = selected.value == str(path)

        def card(path=path, when=when, selected_card=selected_card):
            def content():
                def line():
                    set_width(width)
                    uri = file_icon(str(path), 20)
                    if uri:
                        image(uri, size=20)
                    date = short_date(when)
                    date_width = text_width(date, size=11) + 4
                    room = width - (20 + 8 if uri else 0) - date_width - 8
                    name = path.name or str(path)
                    while len(name) > 1 and text_width(name) > room:
                        name = name[:-2] + "…" if name.endswith("…") else name[:-1] + "…"
                    label(name, selectable=False)
                    add_space(max(room - text_width(name), 0))
                    label(date, size=11)  # right-aligned: the space above takes what the name leaves

                horizontal(line)
                label(str(path.parent).replace(str(HOME), "~"), size=10, truncate=True, selectable=False)

            frame(
                content, fill=app("card_selected_fill") if selected_card else app("card_fill"), rounding=app("card_rounding"),
                inner_margin=margin, outer_margin=(0, 0, 0, 4),
            )

        result = []
        tooltip(str(path).replace(str(HOME), "~"), lambda card=card, result=result: result.append(interactive(card)))
        response = result[0]
        if response.hovered:
            draw_rect(response.rect, fill=app("card_hover_fill"), rounding=app("card_rounding"))
        if response.clicked:
            go_or_select(path)
    if len(opened_data()["recent"]) >= recent_shown[0]:  # the base may hold older ones
        def more():
            def content():
                def line():
                    set_width(width)
                    add_space(max(width / 2 - 40, 0))
                    weak("Charger plus")

                horizontal(line)

            frame(content, stroke=app("edge"), rounding=app("card_rounding"), inner_margin=margin, outer_margin=(0, 0, 0, 4))

        response = interactive(more)
        if response.hovered:
            draw_rect(response.rect, fill=app("card_hover_fill"), rounding=app("card_rounding"))
        if response.clicked:
            recent_shown[0] += RECENT_LIMIT


def tags_value(path):
    """the Tags column as a text, to filter and sort it"""
    sync_library()
    return " ".join("/".join(tag_path(tag["id"])) for tag, how in tags_of(path) if how != "parent")


def opened_value(path):
    """the Last Opened column as a date, to filter and sort it"""
    return opened_data()["dates"].get(tag_key(Path(path)))


def protected_value(path):
    return "Yes" if pdf_cell_info(path)[1] else "No"


def file_view():
    return {TREE: tree, LIST: files_list, ICONS: files_icons}[view.value]


def before_view(v):
    """gives the view what the Finder decided since the last frame: the folder, the items of a
    tag, the search, the selection, the scroll and the keyboard focus"""
    if view.value == TREE:
        if v.root != str(current()):
            v.root = current()
    elif v.folder != str(current()):
        v.go(current())
    v.paths = [str(e["path"]) for e in listing_here()] if tag_filter.value else None
    v.filter = search.value
    if set(v.selected) != picked:
        v.selected = sorted(
            picked, key=lambda p: p == selected.value
        )  # the last clicked last
    if scroll_target.value:
        v.scroll_to(scroll_target.value)
    # the view keeps the focus while the content is the zone of the keyboard: a click on a button
    # must not cut the arrows; a text field being edited and a dialog keep it
    v.keep_focus = focus_zone.value == "content" and not popup_open()
    if focus_zone.value != "content":
        v.focus(False)


def after_view(v):
    """what the user did in the view: the selection, the items opened"""
    icon = v.icon_clicked()  # the icon of a column shows the pane about it: the tags, or the properties
    if icon:
        show_pane("Tags" if icon == "Tags" else "Propriétés")
    middle = v.take_middle_clicked()  # the middle button opens an item in a new tab, like a link of a browser
    if middle:
        open_path_in_new_tab(Path(middle))
    paths, tree_menu["paths"] = tree_menu["paths"], None
    if paths and not set(paths) <= set(v.selected):
        v.selected = (
            paths  # a right click outside the selection acts on the item clicked
        )
    now = set(v.selected)
    if now != picked:
        picked.clear()
        picked.update(now)
        selected.value = anchor.value = v.selected[-1] if v.selected else ""
    opened = [p for p in (entry(Path(p)) for p in v.activated) if p]
    if len(opened) == 1 and opened[0]["is_dir"]:
        open_item(opened[0])  # into the folder
    elif len(opened) == 1 and viewable(opened[0]["path"]):
        open_reader(opened[0]["path"])  # shown here, in the central view
    elif opened:
        action_open()  # the files with their app, like the Open button


def seed_tree_selection():
    """the tree view moves from the selected node, so with none (at the start, after entering a
    folder, after Escape) the first arrow selects the first or the last item, like the other views.
    The tree is left without focus for that frame, or it would also move by one"""
    if picked or focus_zone.value != "content" or popup_open():
        return
    down, up = key_pressed("ArrowDown"), key_pressed("ArrowUp")
    entries = visible_entries()
    if (down or up) and entries:
        item = entries[0 if down else -1]
        select_path(item["path"])
        scroll_target.value = str(item["path"])
        tree.focus(False)


def is_markdown(path):
    return Path(path).suffix.lower() in (".md", ".markdown")


def is_pdf(path):
    return Path(path).suffix.lower() == ".pdf"


def is_base(path):
    return Path(path).suffix.lower() == ".base"


def is_vues(path):
    return Path(path).suffix.lower() == ".vues"


# the source files shown by the viewer of the central view, with their colors (code_view)
CODE_EXTENSIONS = {".py", ".pyw", ".js", ".mjs", ".cjs", ".ts", ".rs", ".ps1", ".psm1", ".sh", ".bash", ".zsh",
                   ".pq", ".sql", ".json", ".jsonc", ".toml", ".yaml", ".yml", ".ini", ".cfg", ".xml", ".html", ".htm",
                   ".css", ".scss", ".c", ".h", ".cpp", ".hpp", ".cc", ".cs", ".java", ".kt", ".go", ".rb", ".php",
                   ".swift", ".lua", ".r", ".bat", ".cmd", ".tsx", ".jsx", ".vue", ".rst", ".feature", ".txt", ".log", ".csv", ".env"}
IMAGE_EXTENSIONS = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".svg", ".ico", ".tif", ".tiff"}
READER_MAX = 2_000_000  # a larger file opens with its app


def is_image(path):
    return Path(path).suffix.lower() in IMAGE_EXTENSIONS


def is_code(path):
    return Path(path).suffix.lower() in CODE_EXTENSIONS


def open_reader(path):
    """shows a markdown, source or PDF file in the central view, read again when an editor saves it"""
    try:
        if not (is_pdf(path) or is_image(path)) and Path(path).stat().st_size > READER_MAX:  # a PDF is read by a thread, whatever its size
            context[0].open_url(Path(path).as_uri())
            return
    except OSError:
        return
    close_reader()
    reading.value = str(path)
    watcher.watch(reading.value)
    watcher.changed(reading.value)  # starts counting the changes
    reading_cache["path"] = None
    pdf_reader["path"] = None
    tags.opened(Path(path))  # remembered in the base, like a file opened with its app


def leave_reader():
    """back from the viewer to the files: the file that was read is selected and has the keyboard"""
    path = reading.value
    if not path:
        return
    close_reader()
    if Path(path).parent == current():
        select_path(path)
        scroll_target.value = path
    focus_zone.value = "content"


def close_reader():
    note_flush(final=True)
    if reading.value and (is_base(reading.value) or is_vues(reading.value)):
        base_leave(reading.value)
    if not trail["go"]:
        trail.update(items=[], pos=-1)  # a way out of the notes followed by links
    if reading.value:
        watcher.unwatch(reading.value)
        reading.value = ""
        pdf_reader.update(path=None, doc=None, view=None)  # the pages are drawn no more


def reader_text():
    path = reading.value
    if reading_cache["path"] != path or watcher.changed(path):
        try:
            reading_cache["text"] = Path(path).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as error:
            reading_cache["text"] = f"*Cannot read this file: {error}*"
        reading_cache["path"] = path
    return reading_cache["text"]


# The Properties block of a markdown note (front matter). What is typed is kept as a list of changes and written
# to the file a moment after the last one (and when the note is left), applied to the text the disk has then,
# so an edit made by another program meanwhile is not lost and a typing in progress is never overwritten.
NOTE_TYPE_LABELS = {
    "text": "Texte", "multitext": "Liste", "number": "Nombre", "checkbox": "Case à cocher",
    "date": "Date", "datetime": "Date et heure", "tags": "Étiquettes", "aliases": "Alias",
}
NOTE_INDEX_LIMIT = 20000  # the files the index of the core knows at most
NOTE_BODY_TEXTS = dict(
    base_label="Base", missing_text="Introuvable", circular_text="Intégration circulaire",
    too_deep_text="Intégration trop profonde",
)
NOTE_TEXTS = dict(
    add_label="Ajouter une propriété", name_hint="Nom de la propriété", rename_label="Renommer",
    remove_label="Supprimer", type_menu_label="Type de propriété", empty_text="Vide",
    invalid_text="Valeur non valide", exists_text="Cette propriété existe déjà",
    date_hint="jj/mm/aaaa", datetime_hint="jj/mm/aaaa hh:mm", list_hint="Ajouter…",
)
note = {
    "path": None, "pending": [], "since": 0.0, "types": {}, "vault": None, "suggest": {}, "loose_types": {},
    "seen": False, "message": ("", 0.0),
    "editing": False, "base": "", "last": None, "conflict": False, "edit_of": None,
    "indexes": {}, "vault_version": -1, "vault_last": 0.0,
}
body_edit = Str("")  # the body typed in the Édition mode
edit_pick = Int(0)  # 0 Rendu, 1 Édition
note_state = NoteProperties()
atexit.register(lambda: note_flush(final=True))  # what was typed last is written when the window closes


def note_say(text):
    """a line under the block for a few seconds (and on the terminal)"""
    note["message"] = (text, time.monotonic() + 8)
    print(f"note: {text}", file=sys.stderr)


def note_apply(text, changes):
    """the text with the changes written (the ones that cannot be were refused when they were queued)"""
    for change in changes:
        if change[0] == "body":
            text = body_with_front(text, change[1])
            continue
        try:
            text = frontmatter_write(text, [change])
        except ValueError:
            pass
    return text


def note_suggestions(root):
    """the values already used by the lists of the notes of a folder (the tags first): none for a big folder"""
    found = {}
    limit = app("note_scan_files")
    count = 0
    for folder, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if not d.startswith(".")]
        for name in files:
            if not name.lower().endswith((".md", ".markdown")):
                continue
            count += 1
            if count > limit:
                return {}
            try:
                with open(os.path.join(folder, name), encoding="utf-8", errors="replace") as handle:
                    head = handle.read(16384)
            except OSError:
                continue
            if not head.startswith("---"):
                continue
            for prop in frontmatter_read(head, types=note["types"])["properties"]:
                if prop["kind"] == "list" and isinstance(prop["value"], list):
                    values = found.setdefault(prop["key"], set())
                    values.update(v for v in prop["value"] if isinstance(v, str))
    return {key: sorted(values, key=str.lower) for key, values in found.items()}


def note_open(path):
    """the types of the vault and the values to offer for the note that is going to be shown. What waits for the
    note that was shown is written first, or dropped with a message: it is never applied to another file"""
    note_flush(final=True)
    vault = frontmatter_vault(str(path))
    note["path"] = path
    note["seen"] = False
    note["vault"] = vault
    note["types"] = frontmatter_types(vault) if vault else dict(note["loose_types"])
    note["suggest"] = note_suggestions(vault or str(Path(path).parent))
    note.update(editing=False, base="", last=None, conflict=False, edit_of=None)
    mode_request.clear()  # a mode asked for another note is not applied to this one
    edit_pick.value = 0


def note_set_type(key, type_):
    """the type of a property: in the types.json of the vault, in memory only when the note is in none"""
    note["types"][key] = type_
    vault = note["vault"]
    if not vault:
        note["loose_types"][key] = type_
        return
    target = Path(vault) / ".obsidian" / "types.json"
    try:
        old = target.read_text(encoding="utf-8") if target.exists() else ""
        target.write_text(frontmatter_types_set(old, key, type_), encoding="utf-8")
    except (OSError, ValueError) as error:
        print(f"types.json: {error}", file=sys.stderr)


def note_queue(changes, shown):
    """keeps the changes to write; one the text refuses (a name already there, a key that cannot be written) is
    dropped with a message"""
    for change in changes:
        if change[0] == "type":
            note_set_type(change[1], change[2])
            continue
        try:
            shown = frontmatter_write(shown, [change])
        except ValueError as error:
            if change[0] == "rename":
                note_say(f"« {change[2]} » existe déjà : propriété non renommée")
            else:
                note_say(f"Propriété « {change[1]} » non modifiée : {error}")
            continue
        pending = note["pending"]
        if change[0] == "set" and pending and pending[-1][0] == "set" and pending[-1][1] == change[1]:
            pending[-1] = change  # the keystrokes of one field make one change
        else:
            pending.append(change)
        note["since"] = time.monotonic()


def note_read(path):
    """the whole file as it is (line endings kept), read twice: None when the two reads differ (a program is
    writing it) or when it cannot be read"""
    texts = []
    for _ in range(2):
        with open(path, encoding="utf-8", newline="") as handle:
            texts.append(handle.read())
        if len(texts) == 1:
            time.sleep(0.02)
    return texts[0] if texts[0] == texts[1] else None


def note_norm(text):
    return text.replace("\r\n", "\n")


def note_aside(path, body, suffix=None):
    """a body that could not be written is kept in a file next to the note, so that what was typed is never lost:
    created with O_EXCL, and numbered (` 2`, ` 3`...) when the name is taken, never written over another file"""
    target = Path(path)
    stem = f"{target.stem} (saisie non enregistrée {time.strftime('%H%M%S')})"
    if suffix:  # a draft of a .base must not be a .base: `Tasks.base (saisie non enregistrée 101530).txt`
        stem = f"{target.name} (saisie non enregistrée {time.strftime('%H%M%S')})"
    try:
        for number in range(1, 1000):
            aside = target.with_name(f"{stem}{'' if number == 1 else f' {number}'}{suffix or target.suffix}")
            try:
                fd = os.open(aside, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o644)
            except FileExistsError:
                continue
            with os.fdopen(fd, "w", encoding="utf-8", newline="") as handle:
                handle.write(body)
            note_say(f"Saisie de « {target.name} » gardée dans « {aside.name} »")
            return aside
        raise OSError("trop de fichiers de saisie")
    except OSError as error:
        print(f"note: saisie perdue : {error}\n{body}", file=sys.stderr)


def note_flush(final=False):
    """writes the changes waiting to the note they were made on. Nothing is written when the file looks
    half-written (empty while it was not, read twice differently, a front matter that is not closed): the changes
    wait and are tried again, unless `final` (the note is left): then they are dropped with a message.
    The body typed is written only when the body of the disk is still the one it was typed from (else the disk
    changed meanwhile: the person chooses, and on `final` the body goes to a file next to the note)"""
    if not note["pending"] or not note["path"]:
        return
    path = note["path"]
    problem = None
    body = next((c for c in note["pending"] if c[0] == "body"), None)
    try:
        disk = note_read(path)
        if disk is None:
            problem = "le fichier change pendant la lecture"
        elif not disk.strip() and note["seen"]:
            problem = "le fichier est vide"
        elif disk.startswith("---") and frontmatter_split(disk)[0] is None:
            problem = "le front matter n'est pas fermé"
        else:
            todo = list(note["pending"])
            if body:
                disk_body = note_norm(frontmatter_split(disk)[1])
                if disk_body == body[1]:
                    todo.remove(body)  # already what was typed
                    note["base"] = disk_body
                    body = None
                elif disk_body != note["base"]:
                    todo.remove(body)  # the disk changed under the typing: not written over
                    note["conflict"] = True
                    if not final:
                        note_say("Le fichier a changé sur le disque : votre saisie est gardée, choisissez")
            text = note_apply(disk, todo)
            if text != disk:
                target = os.path.realpath(path)  # a link is followed: it stays a link
                temp = target + ".tmp-finder"
                try:
                    with open(temp, "w", encoding="utf-8", newline="") as handle:
                        handle.write(text)
                    shutil.copymode(target, temp)
                    os.replace(temp, target)
                finally:
                    if os.path.exists(temp):
                        os.remove(temp)
            if body and not note["conflict"]:
                note["base"] = body[1]
            kept = [body] if body and note["conflict"] else []
            if final and kept:
                note_aside(path, kept[0][1])
                kept = []
            note["pending"] = kept
            reading_cache["path"] = None  # read again with the new properties
            return
    except (OSError, UnicodeDecodeError) as error:
        problem = str(error)
    if final:
        if body:
            note_aside(path, body[1])
        note["pending"] = []
        note_say(f"Modifications de « {Path(path).name} » perdues : {problem}")
    else:
        note["since"] = time.monotonic() + 3  # tried again a little later
        note_say(f"Enregistrement de « {Path(path).name} » reporté : {problem}")


def note_tick():
    """each frame: the pending changes are written once the debounce time has passed"""
    if not [c for c in note["pending"] if not (c[0] == "body" and note["conflict"])]:
        return  # a body that waits for the person to choose (the disk changed) is not tried again
    wait = app("note_debounce") - (time.monotonic() - note["since"])
    if wait <= 0:
        note_flush()
    elif context:
        context[0].request_repaint(after=wait + 0.02)  # nothing else wakes an idle window


def note_root(path):
    """the folder whose files the embeds and the links of a note are looked for in: its vault, else its folder"""
    return frontmatter_vault(str(path)) or str(Path(path).parent)


def note_index(path):
    """the VaultIndex of the vault of the note: made once per vault, walked again after the disk changed (the
    watcher says it, at most once in `note_refresh` seconds)"""
    root = note_root(path)
    now = time.monotonic()
    entry = note["indexes"].get(root)
    if entry is None:
        watcher.watch(root)
        entry = note["indexes"][root] = {"index": VaultIndex(root), "version": watcher.version, "time": now}
    elif watcher.version != entry["version"]:
        entry["index"].refresh(min_interval=app("note_refresh"))
        entry["version"] = watcher.version
    return entry["index"]


def note_queue_body(new_body):
    """the body typed: one change waits, the last one; none when it is back to what the disk has"""
    pending = note["pending"]
    pending[:] = [c for c in pending if c[0] != "body"]
    if new_body != note["base"]:
        pending.append(("body", new_body))
        note["since"] = time.monotonic()


def note_view(text, props=True):
    """the Properties block above the body of a note (in the Vue mode only, like finder-rs); returns the text to draw
    (the whole file, with what waits to be written)"""
    path = reading.value
    if note["path"] != path:
        note_open(path)
    if text.strip():
        note["seen"] = True  # a file that has had a text is not written over when it reads empty
    shown = note_apply(text, note["pending"]) if note["pending"] else text
    changes = note_properties(
        note_state, shown, types=note["types"], key=path, suggestions=note["suggest"], title="Propriétés",
        max_height=app("note_max_height"), row_height=app("note_row_height"), type_labels=NOTE_TYPE_LABELS, **NOTE_TEXTS,
    ) if props else None
    if changes:
        note_queue(changes, shown)
        shown = note_apply(text, note["pending"])
    message, until = note["message"]
    if message and time.monotonic() < until:
        colored_label(app("danger"), message)
        context[0].request_repaint(after=until - time.monotonic() + 0.05)
    add_space(app("note_gap"))
    return shown


def note_edit_start(text, shown):
    """enters the Édition mode: the body typed so far (if a change waits) or the one of the disk"""
    note.update(editing=True, base=note_norm(frontmatter_split(text)[1]))
    body_edit.value = note["last"] = note_norm(frontmatter_split(shown)[1])


def note_edit_stop():
    note["editing"] = False
    note_flush()  # the body typed goes to the file now


def note_conflict_bar(text):
    """the message and the two choices while the disk changed under a body that waits (Rendu or Édition). The conflict
    is over when the disk is back to what the typing started from, or equal to the typing"""
    disk_body = note_norm(frontmatter_split(text)[1])
    waiting = next((c[1] for c in note["pending"] if c[0] == "body"), None)
    mine = waiting if waiting is not None else (body_edit.value if note["editing"] else None)
    if note["conflict"] and (mine is None or disk_body in (note["base"], mine)):
        note["conflict"] = False
        if mine is not None and disk_body == mine:
            note["base"] = disk_body
    if not note["conflict"]:
        return
    colored_label(app("danger"), "Le fichier a changé sur le disque : votre saisie est gardée, non enregistrée.")

    def choices():
        if button_clicked("Écraser avec ma saisie"):
            note["base"] = disk_body  # what is typed is written over the new text, the person said so
            note["conflict"] = False
            note["since"] = 0.0
        if button_clicked("Recharger le fichier"):
            note["base"] = body_edit.value = note["last"] = disk_body
            note["pending"][:] = [c for c in note["pending"] if c[0] != "body"]
            note["conflict"] = False

    horizontal(choices)


def note_edit_body(text):
    """the multiline field of the body; what is typed is queued to be written, never written at once"""
    disk_body = note_norm(frontmatter_split(text)[1])
    typed = body_edit.value != note["base"]
    if disk_body != note["base"]:
        if typed:
            note["conflict"] = True  # the file changed elsewhere while there is a typing: neither is lost
        else:
            note["base"] = body_edit.value = note["last"] = disk_body  # nothing typed: the new text is shown
    elif not typed:
        note["conflict"] = False
    note_conflict_bar(text)

    def editor():
        code_editor(body_edit, desired_width=float("inf"),
                    desired_rows=max(6, int((available_height() - app("note_edit_rows_margin")) / app("note_edit_line_height"))))

    scroll_area_vertical(editor)
    if body_edit.value != note["last"]:
        note["last"] = body_edit.value
        note_queue_body(body_edit.value)


mode_request = {}  # the mode chosen in the topbar, until reader() applies it


def note_modes_shown():
    return bool(reading.value) and (is_markdown(reading.value) or is_base(reading.value) or is_vues(reading.value))


def viewable(path):
    return is_markdown(path) or is_code(path) or is_image(path) or is_pdf(path) or is_base(path) or is_vues(path)


# The notes followed by links (a [[link]], the title of an embed, a created note) are a trail next to the history of the
# folders: Précédent / Suivant walk it while a note is shown, then fall back to the history of the folders. An item is
# the note and the mode it was left in (Rendu or Édition). Another way of opening a file or of leaving the viewer
# starts a new trail.
trail = {"items": [], "pos": -1, "go": False}


def trail_here():
    items = trail["items"]
    return bool(reading.value and items and 0 <= trail["pos"] < len(items) and items[trail["pos"]]["path"] == reading.value)


def trail_can(step):
    return trail_here() and 0 <= trail["pos"] + step < len(trail["items"])


def trail_mark():
    """the mode the note shown is in (or the view of the base shown), kept in its item"""
    if trail_here():
        if is_base(reading.value):
            trail["items"][trail["pos"]]["edit"] = (base_state(reading.value).view, base_modes.get(reading.value, 0))
        elif is_vues(reading.value):
            trail["items"][trail["pos"]]["edit"] = (vues_entry(reading.value)["vf"].view, base_modes.get(reading.value, 0))
        else:
            trail["items"][trail["pos"]]["edit"] = edit_pick.value if note["path"] == reading.value else 0


def trail_show(path, edit=0):
    """the note in the viewer, selected in its folder (the trail is kept while it does)"""
    path = Path(path)
    trail["go"] = True
    try:
        if path.parent != current():
            go(path.parent)
        select_path(path)
        scroll_target.value = str(path)
        open_reader(path)
        note["want_mode"] = edit if is_markdown(path) else 0
        if is_base(path) or is_vues(path):
            view_, mode_ = edit if isinstance(edit, tuple) else (edit, 0)
            if is_base(path):
                base_state(path).view = view_  # the view and the mode the base was left on
            else:
                vues_entry(path)["vf"].view = view_
            base_modes[str(path)] = mode_
    finally:
        trail["go"] = False


def trail_step(step):
    """Précédent (-1) or Suivant (+1) in the notes followed by links; False when there is none that way. A note that
    is gone is skipped with a message. What waits to be written for the note left goes first (open_reader flushes)"""
    if not trail_can(step):
        return False
    trail_mark()
    items, pos = trail["items"], trail["pos"]
    i = pos + step
    while 0 <= i < len(items):
        if Path(items[i]["path"]).exists():
            trail["pos"] = i
            trail_show(items[i]["path"], items[i]["edit"])
            return True
        note_say(f"« {Path(items[i]['path']).name} » n'existe plus : ignorée")
        del items[i]
        if step < 0:
            pos -= 1
            i -= 1
    trail["pos"] = pos
    return False


def open_target(path, anchor=None):
    """what a click on a box or a link [[...]] of a note opens: the file is selected in its folder and shown in the
    viewer (a note, a source, an image, a PDF) and put in the trail; another kind stays selected. The anchor (a title,
    a block) is not followed: the markdown view cannot scroll to it yet"""
    path = Path(path)
    if not path.exists():
        return
    if path.is_dir():
        go(path)  # a folder is opened: its files are shown
        return
    if not viewable(path):
        if path.parent != current():
            go(path.parent)
        select_path(path)
        scroll_target.value = str(path)
        return
    if reading.value == str(path):
        return  # the same note: no duplicate in the trail
    if not trail_here():
        trail.update(items=[{"path": reading.value, "edit": 0}] if reading.value else [], pos=0 if reading.value else -1)
    trail_mark()
    del trail["items"][trail["pos"] + 1 :]
    trail["items"].append({"path": str(path), "edit": 0})
    trail["pos"] = len(trail["items"]) - 1
    trail_show(path)


create_ask = {"file": None, "name": "", "fresh": False}  # the note a link points at, to create once confirmed
NOTE_FORBIDDEN = set('\\:*?"<>|#^[]')


def note_create_target(name):
    """(the file to create, the problem): next to the note shown, or under the vault when the name has a path
    (`dossier/nom`); the name is cleaned by the core (`sanitize_note_name`: no `..`, no forbidden character, no
    reserved name), and what leaves its folder is refused"""
    clean = sanitize_note_name(name)
    if clean is None:
        return None, "nom refusé"
    folder, filename = clean
    base = Path(note_root(reading.value)) if folder else Path(reading.value).parent
    file = base / folder / filename if folder else base / filename
    try:
        if os.path.commonpath([os.path.realpath(base), os.path.realpath(file)]) != os.path.realpath(base):
            return None, "nom refusé (hors du dossier)"
    except ValueError:
        return None, "nom refusé"
    return file, None


def note_create_ask(name):
    file, problem = note_create_target(name)
    if problem:
        note_say(f"« {name} » : {problem}")
    elif file.exists():
        open_target(file)  # never written over: it is opened
    else:
        create_ask.update(file=file, name=name, fresh=True)


def note_create_do():
    """creates the empty note (never over a file: O_EXCL), refreshes the index and opens it"""
    file = Path(create_ask["file"])
    create_ask["file"] = None
    try:
        file.parent.mkdir(parents=True, exist_ok=True)
        try:
            os.close(os.open(file, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o644))
        except FileExistsError:
            pass  # created meanwhile: opened as it is
    except OSError as error:
        note_say(f"Note non créée : {error}")
        return
    entry = note["indexes"].get(note_root(reading.value))
    if entry:
        entry["index"].refresh()
        entry.update(version=watcher.version, time=time.monotonic())
    open_target(file)


def create_dialog():
    """the question of a link to a note that does not exist: nothing is created without the answer"""

    def form():
        set_width(420)
        heading(f"Créer la note « {create_ask['name']} » ?")
        file = Path(create_ask["file"])
        label(f"Dossier : {file.parent}")
        label(f"Fichier : {file.name}")
        first = create_ask["fresh"]
        create_ask["fresh"] = False

        def buttons():
            if button_clicked("Annuler"):
                create_ask["file"] = None
            if create_ask["file"] and button_clicked("Créer", request_focus=first):
                note_create_do()

        horizontal(buttons)

    if modal("create-note", form, rounding=app("dialog_rounding"), inner_margin=14, fill=dialog_fill()):
        create_ask["file"] = None


def note_clicks(clicks):
    for kind, target, anchor in clicks:
        if kind == "open":
            open_target(target, anchor)
        elif kind == "url":
            context[0].open_url(target)
        elif kind == "missing":
            note_create_ask(target)


def follow_link(url):
    """a link of the markdown viewer: a markdown file opens here, the web in the browser, another
    file with its app"""
    parts = urlsplit(url)
    if parts.scheme in ("http", "https", "mailto"):
        context[0].open_url(url)
        return
    if not parts.path:
        return  # an anchor in the same file: the viewer shows the whole text
    target = Path(unquote(parts.path)) if parts.scheme == "file" else (Path(reading.value).parent / unquote(parts.path)).resolve()
    if target.is_file() and is_markdown(target):
        open_reader(target)
    elif target.exists():
        context[0].open_url(target.as_uri())


# The Bases of Obsidian (.base): one BaseView per base opened (it keeps the view chosen), drawn by the core. A cell edit
# comes back as a ("change", ...) event and is written at once to the note it belongs to (the person edited a cell: it
# is the only way a note is written from here), through base_write.
BASE_TEXTS = {
    "loading": "Lecture des notes…", "no_rows": "Aucune note ne correspond",
    "foreign_view": "Vue de type {kind}, affichée en tableau", "empty_group": "(vide)", "count": "{n} notes",
    "excluded": "{n} notes écartées par un filtre en erreur", "properties": "Propriétés", "sort": "Trier",
    "group": "Grouper", "filters": "Filtres", "formulas": "Formules", "view_options": "Vue",
    "new_note": "Nouvelle note", "new_note_hint": "Nom de la note", "invalid_note_name": "Nom de note invalide",
    "create": "Créer", "cancel": "Annuler", "add": "Ajouter", "remove": "Retirer", "hide": "Masquer",
    "add_property": "Ajouter une propriété", "add_sort": "Ajouter un tri", "ascending": "Croissant",
    "descending": "Décroissant", "none": "Aucun", "all_of": "Toutes les conditions",
    "any_of": "Au moins une condition", "none_of": "Aucune des conditions",
    "condition_hint": 'Expression, ex. status == "todo"', "add_condition": "Ajouter une condition",
    "add_group": "Ajouter un groupe", "view_filters": "Filtres de cette vue",
    "global_filters": "Filtres de toutes les vues", "show_column": "Afficher la colonne",
    "invalid_name": "Nom invalide", "name_exists": "Ce nom existe déjà", "delete_formula": "Supprimer la formule",
    "add_formula": "Ajouter une formule", "formula_name_hint": "Nom", "formula_expr_hint": "Formule",
    "preview_busy": "Calcul…", "view_name": "Nom de la vue", "view_type": "Type", "type_table": "Tableau",
    "type_cards": "Cartes", "type_list": "Liste", "limit": "Limite", "no_limit": "Sans limite",
    "duplicate": "Dupliquer", "copy_suffix": " (copie)", "new_view": "Nouvelle vue", "new_view_name": "Vue",
    "delete_view": "Supprimer la vue", "confirm_delete": "Supprimer ?", "add_item_hint": "Ajouter…",
    "remove_item": "Retirer",
}
base_views = {}
base_modes = {}  # path -> 0 Vue, 1 Source
base_src = {}  # path -> the Source mode: text (Str), raw (the disk text it came from), saved (what was last saved), eol, conflict
base_errors = {"text": None, "list": []}


def base_put(path, text, before):
    """writes the whole file through a temp file and os.replace, unless the file moved (mtime, size) since `before`, the
    stat taken before it was read. Returns None when written, else the reason it was not"""
    target = os.path.realpath(path)  # a link is followed: it stays a link
    temp = target + ".tmp-finder"
    try:
        with open(temp, "w", encoding="utf-8", newline="") as handle:
            handle.write(text)
        shutil.copymode(target, temp)
        after = os.stat(path)
        if (after.st_mtime_ns, after.st_size) != (before.st_mtime_ns, before.st_size):
            return "le fichier a changé sur le disque, recommencez"
        os.replace(temp, target)
        return None
    except OSError as error:
        return str(error)
    finally:
        if os.path.exists(temp):
            os.remove(temp)


def base_config_write(path, edits):
    """the edits of the toolbar applied to the .base as the disk has it now (read twice), written only if it did not move
    meanwhile. Returns True when written (or nothing to write)"""
    name = Path(path).name
    try:
        before = os.stat(path)
        disk = note_read(path)
        if disk is None or not disk.strip():
            note_say(f"« {name} » non modifiée : " + ("le fichier change pendant la lecture" if disk is None else "le fichier est vide"))
            return False
        try:
            text = base_apply(disk, edits)
        except ValueError as error:
            note_say(f"« {name} » non modifiée : {error}")
            return False
        if text == disk:
            return True
        problem = base_put(path, text, before)
        if problem:
            note_say(f"« {name} » non modifiée : {problem}")
            return False
        reading_cache["path"] = None
        return True
    except (OSError, UnicodeDecodeError) as error:
        note_say(f"« {name} » non modifiée : {error}")
        return False


def base_create(base_path, name, folder, props):
    """the note asked by the button of the base: created next to the base (or under `folder` of the vault), never over a
    file (O_EXCL), with the properties the filters imply. Returns the file or None"""
    clean = sanitize_note_name(name)
    if clean is None:
        note_say(f"« {name} » : nom refusé")
        return None
    sub, filename = clean
    root = Path(note_root(base_path))
    where = root / folder / sub if folder else (root / sub if sub else Path(base_path).parent)
    file = where / filename
    try:
        if os.path.commonpath([os.path.realpath(root), os.path.realpath(file)]) != os.path.realpath(root):
            note_say(f"« {name} » : nom refusé (hors du dossier)")
            return None
    except ValueError:
        note_say(f"« {name} » : nom refusé")
        return None
    shown = filename.removesuffix(".md")
    if file.exists():
        note_say(f"La note « {shown} » existe déjà")
        return None
    text = ""
    try:
        for key, value, kind in props:
            text = frontmatter_write(text, [("set", key, value, kind)])
        file.parent.mkdir(parents=True, exist_ok=True)
        fd = os.open(file, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o644)
    except FileExistsError:
        note_say(f"La note « {shown} » existe déjà")
        return None
    except (OSError, ValueError) as error:
        note_say(f"Note non créée : {error}")
        return None
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="") as handle:
            handle.write(text)
    except OSError as error:
        try:
            os.close(fd)  # (already closed when the write itself failed)
        except OSError:
            pass
        try:
            os.remove(file)  # no empty note is left behind
        except OSError:
            pass
        note_say(f"Note non créée : {error}")
        return None
    return file


def source_validate(path, text):
    """the errors of the text of a .base or of a .vues, as (line, column, message)"""
    return vues_validate(text) if is_vues(path) else base_validate(text)


def source_changed(path):
    """the file was written by the Source mode: the view reads it again"""
    if is_vues(path):
        vues_entry(path)["stat"] = None
    else:
        base_state(path).invalidate()


def base_source_load(path):
    """the Source mode shows the file as the disk has it (what was typed and not saved is kept when there is some)"""
    src = base_src.get(path)
    if src and src["text"].value != src["saved"]:
        return src
    if src and src.get("loaded"):
        return src
    try:
        raw = note_read(path)
    except (OSError, UnicodeDecodeError) as error:
        note_say(f"« {Path(path).name} » : {error}")
        raw = None
    if raw is None:
        raw = ""
    text = raw.replace("\r\n", "\n")
    base_src[path] = {"text": Str(text), "raw": raw, "saved": text, "eol": "\r\n" if "\r\n" in raw else "\n",
                      "conflict": False, "loaded": True}
    return base_src[path]


def base_source_save(path, force=False):
    """writes the text typed. Only when the disk is still the text it was typed from (else a conflict: the person chooses)"""
    src = base_src[path]
    name = Path(path).name
    try:
        before = os.stat(path)
        disk = note_read(path)
        if disk is None:
            note_say(f"« {name} » non enregistrée : le fichier change pendant la lecture")
            return False
        if not force and disk != src["raw"]:
            src["conflict"] = True
            return False
        new = src["text"].value.replace("\n", src["eol"])
        problem = base_put(path, new, before)
        if problem:
            note_say(f"« {name} » non enregistrée : {problem}")
            return False
    except (OSError, UnicodeDecodeError) as error:
        note_say(f"« {name} » non enregistrée : {error}")
        return False
    src.update(raw=new, saved=src["text"].value, conflict=False)
    reading_cache["path"] = None
    source_changed(path)
    return True


def base_leave(path):
    """the base is left: a Source typed and not saved is written if the disk did not change, else kept in a file next to it"""
    src = base_src.get(path)
    base_modes.pop(path, None)
    if src and src["text"].value != src["saved"]:
        text = src["text"].value
        if source_validate(path, text) or not base_source_save(path):  # a text with errors is never written over the file
            note_aside(path, text, suffix=".txt")
    base_src.pop(path, None)


def base_source_view(path):
    """the Source mode: the YAML of the base in the code editor, the errors under it, a save button"""
    src = base_src[path]
    dirty = src["text"].value != src["saved"]
    if not dirty and watcher.changed(path):
        base_src.pop(path, None)  # another program saved it: read again
        src = base_source_load(path)
    if src["conflict"]:
        colored_label(app("danger"), "Le fichier a changé sur le disque : votre saisie est gardée, non enregistrée.")

        def choices():
            if button_clicked("Écraser avec ma saisie"):
                base_source_save(path, force=True)
            if button_clicked("Recharger le fichier"):
                base_src.pop(path, None)
                base_source_load(path)

        horizontal(choices)
        if path not in base_src:
            return
        src = base_src[path]

    def bar():
        if button_clicked("Enregistrer", enabled=dirty and not src["conflict"]):
            base_source_save(path)
        if dirty:
            weak("Non enregistré")

    horizontal(bar)
    value = src["text"].value
    if base_errors["text"] != (is_vues(path), value):
        base_errors.update(text=(is_vues(path), value), list=source_validate(path, value))
    errors = base_errors["list"][:6]
    line = app("note_edit_line_height")
    rows = max(6, int((available_height() - app("note_edit_rows_margin") - len(errors) * line) / line))

    def editor():
        code_editor(src["text"], desired_width=float("inf"), desired_rows=rows)

    scroll_area_vertical(editor)
    for line_no, col, message in errors:
        colored_label(app("danger"), f"Ligne {line_no}, col {col} : {message}")




def base_state(path):
    return base_views.setdefault(str(path), BaseView())


def base_props(text):
    """the properties of a note as {key: value}, to compare what a write changed"""
    return {p["key"]: p["value"] for p in frontmatter_read(text)["properties"]}


def base_same(a, b):
    """two values of a property as the same one: an absent key, an empty text and an empty list are all the empty value;
    a list is compared item by item (a block list and a flow list read the same)"""
    def norm(v):
        if v is None or v == "" or v == []:
            return None
        if isinstance(v, list):
            return [norm(x) for x in v]
        return v
    a, b = norm(a), norm(b)
    return a == b and isinstance(a, bool) == isinstance(b, bool)


def base_write(path, key, value, kind, previous):
    """writes one property of a note edited in a base. Applied to the text the disk has now (never to the text the cell
    was drawn from), read twice, and refused (with a message, nothing written) when the file looks half-written, when
    the front matter is not closed, when the value of `key` on the disk is no more the one the cell showed (`previous`),
    when the file changed while it was written, or when the write would touch another property than `key`.
    Returns True when written"""
    path = str(path)
    name = Path(path).name
    if note["path"] == path:
        note_flush()  # what waits for this note goes first
    try:
        before = os.stat(path)
        disk = note_read(path)
        if disk is None:
            note_say(f"« {name} » non modifiée : le fichier change pendant la lecture")
            return False
        if not disk.strip():
            note_say(f"« {name} » non modifiée : le fichier est vide")
            return False
        if disk.startswith("---") and frontmatter_split(disk)[0] is None:
            note_say(f"« {name} » non modifiée : le front matter n'est pas fermé")
            return False
        if not base_same(base_props(disk).get(key), previous):
            note_say(f"« {name} » non modifiée : la note a changé depuis l'affichage de la cellule")
            return False
        try:
            text = frontmatter_write(disk, [("set", key, value, kind)])
        except ValueError as error:
            note_say(f"Propriété « {key} » non modifiée : {error}")
            return False
        old, new = base_props(disk), base_props(text)
        if any(new.get(k) != v for k, v in old.items() if k != key) or set(new) - set(old) - {key}:
            note_say(f"« {name} » non modifiée : l'écriture aurait changé une autre propriété")
            return False
        if text == disk:
            return True
        target = os.path.realpath(path)  # a link is followed: it stays a link
        temp = target + ".tmp-finder"
        try:
            with open(temp, "w", encoding="utf-8", newline="") as handle:
                handle.write(text)
            shutil.copymode(target, temp)
            after = os.stat(path)
            if (after.st_mtime_ns, after.st_size) != (before.st_mtime_ns, before.st_size):
                note_say(f"« {name} » non modifiée : le fichier a changé sur le disque, recommencez")
                return False
            os.replace(temp, target)
        finally:
            if os.path.exists(temp):
                os.remove(temp)
        return True
    except (OSError, UnicodeDecodeError) as error:
        note_say(f"« {name} » non modifiée : {error}")
        return False


def base_reader():
    """the base in the central view: its tabs and its view, drawn by the core; nothing is written unless a cell was edited"""
    path = reading.value
    state = base_state(path)
    index = note_index(path)
    message, until = note["message"]
    if message and time.monotonic() < until:
        colored_label(app("danger"), message)
        context[0].request_repaint(after=until - time.monotonic() + 0.05)
    if index.truncated:
        weak(f"Index tronqué : seuls les {NOTE_INDEX_LIMIT:,} premiers fichiers sont connus".replace(",", " "))
    wanted = mode_request.pop("to", None)
    if wanted is not None:
        base_modes[path] = 1 if wanted == 1 else 0
        src = base_src.get(path)
        if wanted == 1 and src and src["text"].value == src["saved"]:
            base_src.pop(path)  # Source shows the file as it is now
    if base_modes.get(path, 0) == 1:
        base_source_load(path)
        base_source_view(path)
        return
    events = base_view(state, path, index, id=f"base {path}", refresh=app("note_embed_refresh"), texts=BASE_TEXTS)
    edits = [e[1] for e in events if e[0] == "config"]
    if edits:
        if not base_config_write(path, edits):
            state.drop_overlay()  # refused: the view shows what the disk has, not the edit
        state.invalidate()
    for event in events:
        if event[0] == "open":
            open_target(event[1])
        elif event[0] == "change":
            if len(event) != 6:
                note_say("Modification refusée : événement de cellule sans valeur précédente")
                continue
            _, target, key, value, kind, previous = event
            if base_write(target, key, value, kind, previous):
                state.invalidate()
            else:
                state.invalidate()  # the cell shows what the disk has again
        elif event[0] == "rejected":
            note_say(f"Valeur refusée pour « {event[2]} » : {event[3]}")
        elif event[0] == "create":
            _, name, folder, props = event
            file = base_create(path, name, folder, props)
            if file:
                entry = note["indexes"].get(note_root(path))
                if entry:
                    entry["index"].refresh()
                    entry.update(version=watcher.version, time=time.monotonic())
                state.invalidate()
                open_target(file)
    if events:
        context[0].request_repaint()


# The .vues files (docs/vues-format.md): views over this database. One VuesFile per file opened (it keeps the view
# chosen, the query and its rows). The core builds the SQL of the target and of the view, run here read on the
# connection of the TagStore; the meta values and the tags of each row are the ones the panes show (inheritance
# included). The core writes nothing: a cell is a meta value, a card moved between tags is an own tag, a change of
# the configuration is written into the file with the same guarded write as a .base.
vues_files = {}
VUES_REFRESH = 10.0  # seconds between two readings of the rows of a .vues shown

VUES_TEMPLATE = """# Vues : un modèle à corriger (un tableau, un calendrier et un kanban sur les fichiers de ce dossier)
# Le format est décrit dans docs/vues-format.md
version: 1
target:
  roots: ["."]       # le dossier de ce fichier ; "~/Documents" ou un chemin absolu marchent aussi
  kind: files        # files, folders ou all
  recursive: false   # true : avec les sous-dossiers
  # filters: 'file.ext == "pdf"'
views:
  - type: table
    name: Tableau
    order: [file.name, file.ext, file.size, file.mtime]
    sort:
      - property: file.mtime
        direction: desc
    # groupBy:
    #   property: file.ext
  - type: calendar
    name: Calendrier
    date: file.mtime
  - type: kanban
    name: Kanban
    # column: meta.Statut   # une propriété à choix, créée dans le panneau Propriétés
"""


def vues_entry(path):
    return vues_files.setdefault(str(path), {"vf": VuesFile(str(path)), "stat": None, "text": "", "version": None})


def vues_roots(path, text):
    """the roots of the target in the stored form of the base: "." and the relative ones from the folder of the file,
    "~" from the home folder"""
    try:
        roots = vues_parse(text)["target"]["roots"]
    except ValueError:
        return []
    folder = Path(path).parent
    out = []
    for r in roots:
        r = r.strip()
        p = Path(os.path.expanduser(r)) if r.startswith("~") else Path(r)
        if not p.is_absolute():
            p = folder / p
        key = tag_key(p)
        if key not in out:
            out.append(key)
    return out


def vues_metas(path):
    """the meta values of a row as the core wants them: name -> stored text, own or inherited (a formula: its text)"""
    out = {}
    for d in meta_refresh()["defs"]:
        if d["type"] == "formula":
            out[d["name"]] = meta_formula(d, path)
            continue
        resolved = meta_resolved(d, path)
        if resolved and resolved[0] in ("own", "inherited"):
            out[d["name"]] = resolved[1]
    return out


def vues_tags(path):
    """the tags of a row as paths "Parent/Child": all of them (own, of the folders above, the parents), and the own ones"""
    found = tags_of(path)
    every = ["/".join(tag_path(t["id"])) for t, _ in found]
    own = ["/".join(tag_path(t["id"])) for t, how in found if how == "own"]
    return every, own


def vues_config_write(path, edits):
    """the edits of the toolbar applied to the .vues as the disk has it now (read twice), written only if it did not
    move meanwhile"""
    name = Path(path).name
    try:
        before = os.stat(path)
        disk = note_read(path)
        if disk is None or not disk.strip():
            note_say(f"« {name} » non modifiée : " + ("le fichier change pendant la lecture" if disk is None else "le fichier est vide"))
            return False
        try:
            text = vues_apply(disk, edits)
        except ValueError as error:
            note_say(f"« {name} » non modifiée : {error}")
            return False
        if text == disk:
            return True
        problem = base_put(path, text, before)
        if problem:
            note_say(f"« {name} » non modifiée : {problem}")
            return False
        return True
    except (OSError, UnicodeDecodeError) as error:
        note_say(f"« {name} » non modifiée : {error}")
        return False


def vues_reader():
    """a .vues in the central view: its tabs, its toolbar and its view, drawn by the core"""
    path = reading.value
    entry = vues_entry(path)
    vf = entry["vf"]
    wanted = mode_request.pop("to", None)
    if wanted is not None:
        base_modes[path] = 1 if wanted == 1 else 0
        src = base_src.get(path)
        if wanted == 1 and src and src["text"].value == src["saved"]:
            base_src.pop(path)  # Source shows the file as it is now
    if base_modes.get(path, 0) == 1:
        message, until = note["message"]
        if message and time.monotonic() < until:
            colored_label(app("danger"), message)
            context[0].request_repaint(after=until - time.monotonic() + 0.05)
        base_source_load(path)
        base_source_view(path)
        return
    try:
        stat = os.stat(path)
        key = (stat.st_mtime_ns, stat.st_size)
        if entry["stat"] != key:
            text = note_read(path)
            if text is not None:
                entry.update(stat=key, text=text)
    except (OSError, UnicodeDecodeError) as error:
        colored_label(app("danger"), f"« {Path(path).name} » illisible : {error}")
        return
    text = entry["text"]
    message, until = note["message"]
    if message and time.monotonic() < until:
        colored_label(app("danger"), message)
        context[0].request_repaint(after=until - time.monotonic() + 0.05)
    if entry["version"] != tags.version:  # a value, a tag or a property changed: the rows are read again
        vf.set_meta(tags.db.execute("SELECT id, name, type, config FROM meta_defs").fetchall())
        vf.set_tags(tags.db.execute("SELECT id, name, parent_id FROM tags").fetchall())
        entry["version"] = tags.version
    # the index is written by threads that tell nothing: the rows are read again when the disk changed, and every
    # VUES_REFRESH seconds
    now = time.monotonic()
    if entry.get("watched") != watcher.version or now - entry.get("checked", 0.0) > VUES_REFRESH:
        entry.update(watched=watcher.version, checked=now)
        vf.invalidate()
    context[0].request_repaint(after=VUES_REFRESH)
    if vf.needs_query(text):
        try:
            sql, params = vf.query(text, roots=vues_roots(path, text), sep=os.sep, fold_paths=os.name == "nt")
            started = time.monotonic()
            rows = tags.db.execute(sql, params).fetchall()
            vf.set_rows(rows, metas=vues_metas, tags=vues_tags)
            dlog("sqlite", f"vues: {len(rows)} rows read, {vf.row_count} kept, {time.monotonic() - started:.3f} s")
        except (ValueError, sqlite3.Error) as error:
            dlog("sqlite", f"vues: {error}")  # a file that does not read: the view says why
    events = vues_view(vf, text, id=f"vues {path}")
    if events:
        dlog("vues", f"{Path(path).name}: {events}")
    edits = [e[1] for e in events if e[0] == "config"]
    if edits and vues_config_write(path, edits):
        entry["stat"] = None  # read again at the next frame
    for event in events:
        kind = event[0]
        if kind == "cell":
            _, target, def_id, name, value, new_def = event
            if new_def is not None:
                current = tags.meta_def(new_def[0])
                if current:
                    tags.update_meta({**current, "config": meta_config(new_def[3])})
            tags.set_meta_value(target, def_id, value)
        elif kind == "tags":
            _, target, remove, add = event
            for t in remove:
                tags.untag(target, t)
            if add is not None:
                tags.tag(target, add)
        elif kind == "rejected":
            note_say(f"Valeur refusée pour « {event[2]} » : {event[4]}")
        elif kind == "open":
            open_target(event[1])
        elif kind == "tagpaths":
            _, target, added, removed = event
            for t in added:
                tags.tag(target, create_tag_path(split_tag_path(t)))
            for t in removed:
                found = find_tag(split_tag_path(t))
                if found is not None:
                    tags.untag(target, found)
        elif kind == "select":
            vues_picked.update(owner=path, paths=list(event[1]))
    if events:
        context[0].request_repaint()


def make_vues():
    """a new .vues in the target folder (the selected one, or the current one): a table, a calendar and a kanban of
    its files, opened at once. Never over a file"""
    folder = target_directory()
    for n in range(1, 100):
        file = folder / ("Vues.vues" if n == 1 else f"Vues {n}.vues")
        try:
            with open(file, "x", encoding="utf-8", newline="\n") as handle:
                handle.write(VUES_TEMPLATE)
        except FileExistsError:
            continue
        except OSError as error:
            print(f"make_vues: {file}: {error}", file=sys.stderr)
            return
        refresh(folder)
        open_target(file)
        return


def reader():
    """the viewer of the central view: a bar to go back to the files, then the markdown or the code"""
    tint = icon_tint()

    def bar():
        if is_image(reading.value):  # the zoom of the image: − / + and fit in one segmented control
            add_space(10)
            label(f"{round(image_state.zoom * 100)} %")
            zoom_pick.value = 2 if image_state.fit else -1
            if segmented_control(
                zoom_pick,
                [(svg("zoom-out"), None), (svg("zoom-in"), None), (svg("zoom-fit"), None)],
                tint=tint,
            ):
                if zoom_pick.value == 0:
                    image_state.zoom = image_state.zoom / 1.25
                elif zoom_pick.value == 1:
                    image_state.zoom = image_state.zoom * 1.25
                else:
                    image_state.reset()

    if is_image(reading.value):  # the bar only holds the zoom of an image: the rest is in the toolbar
        horizontal(bar)  # a row at the top: horizontal_centered would take the whole height
        separator()
    if is_pdf(reading.value):
        pdf_reader_view()
        return
    if is_image(reading.value):
        # fitted to the room; the wheel zooms, a drag moves it, a double click fits it again
        image_view(image_state, Path(reading.value).as_uri())
        return
    if is_base(reading.value):
        base_reader()
        return
    if is_vues(reading.value):
        vues_reader()
        return
    if is_code(reading.value):
        # the colors of the language, from the extension (.ps1 is shown with those of the shell)
        code_view(reader_text(), Path(reading.value).suffix, id=f"reader {reading.value}")
        return
    text = reader_text()
    if not is_markdown(reading.value):
        url = markdown(text, scrollable=True, id=f"reader {reading.value}", open_links=False, table_width="reformat")
        if url:
            follow_link(url)
        return
    if note["path"] != reading.value:
        note_open(reading.value)
    if note.get("want_mode"):  # a note reached by Précédent / Suivant that was left in a mode
        edit_pick.value = note.pop("want_mode")
        if edit_pick.value == 1:
            note_edit_start(text, note_apply(text, note["pending"]))
    wanted = mode_request.pop("to", None)  # the modes are chosen in the topbar, drawn before this
    if wanted is not None and wanted != edit_pick.value:
        edit_pick.value = wanted
        if wanted == 1:
            note_edit_start(text, note_apply(text, note["pending"]))
        elif note["editing"]:
            note_edit_stop()  # what was typed goes to the file first
        if wanted == 2:
            note_flush()  # Source shows the file as the disk has it
        text = reader_text()
    shown = note_view(text, props=edit_pick.value == 0)
    add_space(app("note_edit_gap"))
    if edit_pick.value == 2:
        note_conflict_bar(text)
        code_view(text, ".md", id=f"source {reading.value}")  # the file as it is, front matter included, read only
        return
    if note["editing"]:
        note_edit_body(text)
        return
    note_conflict_bar(text)  # a body left in conflict when Vue came back
    index = note_index(reading.value)
    if index.truncated:
        weak(f"Index tronqué : seuls les {NOTE_INDEX_LIMIT:,} premiers fichiers sont connus".replace(",", " "))

    def body():  # note_body draws no scroll area of its own: the rendered note scrolls here
        note_clicks(note_body(
            index, shown, reading.value, id=f"reader {reading.value}",
            max_depth=app("note_embed_depth"), refresh=app("note_embed_refresh"), open_links=True, **NOTE_BODY_TEXTS,
            number_headings=md_number.value, toc=md_toc.value, **({"scroll_to": outline_goto.pop("to")} if "to" in outline_goto else {}),
        ))

    scroll_area_vertical(body, persist_id=f"note scroll {reading.value}")


def pdf_session():
    """the document and the view of the PDF shown: opened by a thread, and read again, at the same place,
    when another program saves the file"""
    path = reading.value
    if pdf_reader["path"] != path:
        doc = PdfDocument(path, wait=False)
        pdf_reader.update(path=path, doc=doc, view=PdfView(doc))
        pdf_query.value = pdf_searched[0] = pdf_password.value = ""
        pdf_grid.value = False
    elif watcher.changed(path):
        doc = PdfDocument(path, wait=False)
        pdf_reader["view"].replace_doc(doc)
        pdf_reader["doc"] = doc
    return pdf_reader["doc"], pdf_reader["view"]


def pdf_tools(doc, view):
    """the rows of buttons over the pages of a PDF: pages, zoom, search"""
    if doc.loading:
        weak("Ouverture…")
        return
    if doc.error:
        label("⚠ " + doc.error)
        return
    if doc.needs_password:

        def ask():
            label("🔒 Mot de passe")
            text_edit_singleline(pdf_password)
            if button_clicked("Ouvrir") and not doc.unlock(pdf_password.value):
                pdf_password.value = ""
            view.doc = doc

        horizontal(ask)
        return

    tint = icon_tint()

    def tool(icon, tip, on=False):
        return image_button_clicked(svg(icon), size=15, tint=toggle_tint(on), selected=on, tooltip=tip)

    def pages():
        if tool("grid", "Pages" if pdf_grid.value else "Miniatures", pdf_grid.value):
            pdf_grid.value = not pdf_grid.value
        if pdf_grid.value:  # the size of the thumbnails is all there is to set
            add_space(10)
            weak(f"{doc.pages} pages")
            add_space(10)
            slider_int(pdf_thumb_size, 80, 320, "Taille")
            return
        add_space(10)
        if tool("chevron-left", "Page précédente"):
            view.previous_page()
        label(f"{view.page} / {view.pages}")
        if tool("chevron-right", "Page suivante"):
            view.next_page()
        add_space(10)
        if tool("zoom-out", "Réduire"):
            view.zoom = view.zoom / 1.25
        label(f"{round(view.zoom * 100)} %")
        if tool("zoom-in", "Agrandir"):
            view.zoom = view.zoom * 1.25
        if tool("fit-width", "Ajuster à la largeur"):
            view.fit = "width"
        if tool("zoom-fit", "Ajuster à la page"):
            view.fit = "page"
        if tool("rotate", "Pivoter de 90°"):
            view.rotate(90)
        segmented_control(
            pdf_tool,
            [(svg("text-select"), None), (svg("hand"), None)],
            size=15,
            tint=tint,
            tooltips=["Sélectionner du texte", "Déplacer la page"],
        )
        view.tool = "hand" if pdf_tool.value else "select"
        if tool("continuous", "Défilement continu", pdf_continuous.value):
            pdf_continuous.value = not pdf_continuous.value
        view.continuous = pdf_continuous.value
        if tool("moon", "Pages sombres", pdf_dark.value):
            pdf_dark.value = not pdf_dark.value
        view.dark = pdf_dark.value
        if view.busy:
            weak("…")

    def finding():
        add_space(4)
        image(svg("search"), max_width=15, max_height=15, tint=icon_tint())
        text_edit_singleline(pdf_query, hint_text="Rechercher dans le PDF")
        if pdf_query.value != pdf_searched[0]:  # a new text: a new search
            pdf_searched[0] = pdf_query.value
            view.search(pdf_query.value)
        if view.matches:
            label(f"{view.match_index} / {view.matches}" + ("+" if view.searching else ""))
        elif pdf_query.value:
            weak("recherche…" if view.searching else "aucun résultat")
        if tool("chevron-up", "Résultat précédent"):
            view.previous_match()
        if tool("chevron-down", "Résultat suivant"):
            view.next_match()
        if view.selected_text and tool("copy", "Copier la sélection"):
            view.copy_selection()

    horizontal(pages)
    if not pdf_grid.value:
        horizontal(finding)


def pdf_thumbnails_view(doc, view):
    """the thumbnails of all the pages: a click goes back to the pages, at that page, one at a time"""

    def thumbnails():
        for number in range(1, doc.pages + 1):
            if pdf_thumbnail(doc, number, size=pdf_thumb_size.value, selected=number == view.page, dark=pdf_dark.value):
                view.page = number
                pdf_continuous.value = False
                pdf_grid.value = False

    scroll_area_vertical(lambda: horizontal_wrapped(thumbnails))


def pdf_reader_view():
    """the PDF in the central view: the tools, then its pages (a drag selects text, the links work) or the
    thumbnails of all of them"""
    doc, view = pdf_session()
    pdf_tools(doc, view)
    if pdf_grid.value and doc.pages and not doc.needs_password:
        pdf_thumbnails_view(doc, view)
        return
    pdf_view(view, background="#4a4b50" if context[0].is_dark_theme else "#d4d5d9")


def pdf_first_page(path):
    """the document of the PDF selected, for its first page in the Preview pane: read by a thread, one at a time"""
    try:
        key_ = (str(path), path.stat().st_mtime_ns)
    except OSError:
        return None
    if pdf_preview["key"] != key_:
        pdf_preview.update(key=key_, doc=PdfDocument(str(path), wait=False))
    return pdf_preview["doc"]


TREE_COLUMNS = ("Name", "Tags", "Last Opened")  # the names a property column must not take
LIST_COLUMNS = ("Name", "Date Modified", "Size", "Kind", "Pages", "Prot.", "Tags", "Last Opened")


def content():
    if reading.value:
        reader()
        return
    if transfer.running:
        copy_progress()
    elif hovered_files():
        folder = drop_folder()
        verb = drop_operation(hovered_files(), str(folder))  # "move" or "copy", by the keys held now
        colored_label(ACCENTS[accent_name.value], f"Drop to {verb} into {folder.name or folder}")
    tag_header()
    if not listing_here() or (search.value and not visible_entries()):
        weak("No items" if not search.value else f"No items match “{search.value}”")
        return
    if view.value == TREE:
        seed_tree_selection()
    v = file_view()
    before_view(v)
    if view.value == TREE:
        scroll_area_both(
            lambda: file_tree_view(
                tree,
                extra_columns=[
                    ("Tags", TAGS_COLUMN, tags_cell, {"type": "text", "value": tags_value, "icon": str(ICONS_DIR / "tag.svg")}),
                    ("Last Opened", OPENED_COLUMN, opened_cell, {"type": "date", "value": opened_value}),
                ]
                + meta_extra_columns(TREE_COLUMNS),
                context_menu=view_menu,
            ),
            persist_id="files-tree",  # the same position with the dock or without
        )
    elif view.value == LIST:
        file_list_view(
            files_list,
            headers=["Name", "Date Modified", "Size", "Kind"],
            # columns drawn by the Finder: the tags as in the tree (editable on the
            # selected row)
            extra_columns=[
                ("Pages", 55, pages_cell, {"type": "number", "value": lambda p: pdf_cell_info(p)[0]}),
                ("Prot.", 45, protected_cell, {"type": "choice", "value": protected_value}),
                ("Tags", TAGS_COLUMN, tags_cell, {"type": "text", "value": tags_value, "icon": str(ICONS_DIR / "tag.svg")}),
                ("Last Opened", OPENED_COLUMN, opened_cell, {"type": "date", "value": opened_value}),
            ]
            + meta_extra_columns(LIST_COLUMNS),
            context_menu=view_menu,
            row_height=max(24, round(list_icon_size.value) + 8),
        )
    else:
        files_icons.icon_size = icon_view_size.value
        file_icon_view(files_icons, badges=tag_badges, context_menu=view_menu)
    after_view(v)
    scroll_target.value = ""  # scrolled once, the user can scroll away


# preview


def preview():
    item = selected_entry()
    if item is None:
        weak("Select an item to see its preview")
        return
    if len(picked) > 1:
        paths = chosen()
        total = sum(p.stat().st_size for p in paths if p.is_file())
        strong(f"{len(paths)} items selected")
        weak(f"{human_size(total)} in files")
        for path in paths[:12]:
            label(path.name)
        if len(paths) > 12:
            weak(f"and {len(paths) - 12} more")
        return

    def head():
        icon(item, 96)
        strong(item["name"])
        weak(f"{item['kind']} · {item['size']}")

    vertical_centered(head)
    add_space(8)
    separator()

    def rows():
        for name, value in [
            ("Kind", item["kind"]),
            ("Size", item["size"]),
            ("Modified", item["modified"]),
            ("Where", str(item["path"].parent).replace(str(HOME), "~")),
        ]:
            weak(name)
            label(value)
            end_row()

    grid("info", rows, num_columns=2, spacing=(12, 6))

    suffix = item["path"].suffix.lower()
    if suffix == ".pdf":
        first = pdf_first_page(item["path"])
        if first is not None and not first.error and not first.needs_password:
            if pdf_thumbnail(first, 1, size=220, label=False):  # a click opens it in the central view
                open_reader(item["path"])
            add_space(8)

        def pdf_grid():
            for name, value in pdf_rows(item["path"]):
                weak(name)
                label(value)
                end_row()

        grid("pdf-info", pdf_grid, num_columns=2, spacing=(12, 6))
        add_space(8)
    elif suffix in IMAGE_SUFFIXES:
        image(item["path"].as_uri(), max_width=260, max_height=220)
    elif suffix in TEXT_SUFFIXES:
        try:
            text = item["path"].read_text(errors="replace")[:1200]
        except OSError:
            text = ""
        if text:
            code("\n".join(text.splitlines()[:24]))
    elif item["is_dir"]:
        count = len(listing(item["path"]))
        label(f"{count} item{'s' if count != 1 else ''}")
    if button_clicked("Open"):
        open_item(item)


# actions: one registry read by the panel and by the keyboard, like the Actions dock of pyfinder


def targets():
    """the selected items, or the current folder when nothing is selected"""
    return chosen() or [current()]


def unique(path):
    """path, or "name copy", "name copy 2"... when it exists"""
    candidate, n = path, 1
    while candidate.exists():
        suffix = " copy" if n == 1 else f" copy {n}"
        candidate = path.with_name(f"{path.stem}{suffix}{path.suffix}")
        n += 1
    return candidate


def refresh(*folders):
    for folder in folders:
        listing_cache.pop(folder, None)


def copy_to_clipboard(cut):
    file_clipboard.update(paths=chosen(), cut=cut)


def paste():
    pasted = []
    for source in file_clipboard["paths"]:
        if not source.exists():
            continue
        target = unique(current() / source.name)
        if file_clipboard["cut"]:
            shutil.move(source, target)
            refresh(source.parent)
        elif source.is_dir():
            shutil.copytree(source, target)
        else:
            shutil.copy2(source, target)
        pasted.append(target)
    file_clipboard["paths"] = [] if file_clipboard["cut"] else file_clipboard["paths"]
    refresh(current())
    if pasted:
        picked.clear()
        picked.update(map(str, pasted))
        selected.value = anchor.value = str(pasted[-1])


transfer = FileTransfer()  # copies and moves the files dropped on the window, in a thread


def receive_drops():
    """files dropped on the window, from the Finder or from the views of this window: moved or copied
    into the folder under the pointer (else the folder shown) by the rules of the file managers
    (drop_operation), in a thread with a progress (FileTransfer). The way out is the drag of the
    views, which start a drag of the selection to the Finder (drag_out)"""
    # a folder of the views under the pointer takes the files (the value of the last frame, drawn
    # while the files hovered), else the folder shown
    folder = drop_folder()
    dropped = dropped_files()
    at = over_favorites() if dropped else None
    if at is not None:  # dropped on the favorites: added there, at the place of the line
        ids = fav_view["ids"]
        new = [tags.add_favorite(Path(p)) for p in dropped]
        tags.set_favorite_order(ids[:at] + [i for i in new if i] + ids[at:])
        dropped = []
    sources = [p for p in dropped if Path(p).parent != folder]
    if sources:
        # decided now, with the keys held at the drop
        transfer.start(sources, str(folder), operation=drop_operation(sources, str(folder)))
    for error in transfer.errors():
        print(f"drop: {error}", file=sys.stderr)
    done = transfer.finished()  # each item once
    if done:
        refresh(*{Path(f) for f, _ in done}, *{Path(p).parent for p in sources})
        shown = [Path(t) for f, t in done if Path(f) == current()]
        if shown:
            picked.clear()
            picked.update(map(str, shown))
            selected.value = anchor.value = str(shown[-1])


def copy_progress():
    """the bar of the files dropped, while they are copied or moved"""
    colored_label(
        ACCENTS[accent_name.value],
        f"{transfer.running} item(s)… {human_size(transfer.done)} of {human_size(transfer.total)}",
    )
    progress(transfer.progress)


def drop_folder():
    """where the files dropped now would go: the folder of the views under the pointer, else the
    folder shown"""
    over = {TREE: tree, LIST: files_list, ICONS: files_icons}.get(view.value)
    return Path(over.drop_target) if over is not None and over.drop_target else current()


def duplicate():
    copies = []
    for source in chosen():
        target = unique(source)
        shutil.copytree(source, target) if source.is_dir() else shutil.copy2(
            source, target
        )
        copies.append(target)
    refresh(current())
    picked.clear()
    picked.update(map(str, copies))
    selected.value = anchor.value = str(copies[-1])


def start_rename(path):
    renaming.value, new_name.value = str(path), path.name


def new_window(folder=None):
    """another window of the Finder in the same process (the system groups them under one icon of the Dock),
    on the folder given, or the folder shown"""
    window = FinderWindow(folder or current())
    window.viewport.open()
    finder_windows.append(window)


def selected_folders():
    return [p for p in chosen() if p.is_dir()]


def open_in_new_window():
    """a window for each selected folder"""
    for folder in selected_folders():
        new_window(folder)


def new_folder():
    target = unique(current() / "untitled folder")
    target.mkdir()
    refresh(current())
    select_path(target)
    start_rename(target)


def new_note():
    """an empty markdown note in the current folder (never over a file), selected, its renaming starts"""
    target = unique(current() / "untitled note.md")
    try:
        with open(target, "x", encoding="utf-8"):
            pass
    except OSError as error:
        print(f"new_note: {target}: {error}", file=sys.stderr)
        return
    refresh(current())
    select_path(target)
    start_rename(target)


def can_make_vault():
    """the target folder is in no Obsidian vault yet (neither it nor a folder above holds a .obsidian)"""
    return frontmatter_vault(str(target_directory() / "x")) is None


def make_vault():
    """makes the target folder (the selected one, or the current one) an Obsidian vault: an empty .obsidian folder,
    the only thing the notes and the bases look for (links, embeds and bases then see the whole tree)"""
    folder = target_directory()
    try:
        (folder / ".obsidian").mkdir()
    except OSError as error:
        print(f"make_vault: {folder}: {error}", file=sys.stderr)
        return
    note["indexes"].clear()  # an index of this folder made before was not a vault: it only held its direct files
    refresh(folder)


def trash_windows(paths):
    """sends the items to the Recycle Bin (SHFileOperation with FOF_ALLOWUNDO), so they can be restored"""
    import ctypes
    from ctypes import wintypes

    class SHFILEOPSTRUCTW(ctypes.Structure):
        _fields_ = [
            ("hwnd", wintypes.HWND),
            ("wFunc", wintypes.UINT),
            ("pFrom", wintypes.LPCWSTR),
            ("pTo", wintypes.LPCWSTR),
            ("fFlags", ctypes.c_ushort),
            ("fAnyOperationsAborted", wintypes.BOOL),
            ("hNameMappings", ctypes.c_void_p),
            ("lpszProgressTitle", wintypes.LPCWSTR),
        ]

    FO_DELETE, FOF_SILENT, FOF_NOCONFIRMATION, FOF_ALLOWUNDO, FOF_NOERRORUI = 3, 0x4, 0x10, 0x40, 0x400
    user32 = ctypes.windll.user32
    user32.GetForegroundWindow.restype = wintypes.HWND
    window = user32.GetForegroundWindow()  # the window of the Finder: it must keep the keyboard
    # the paths are separated by a nul character and the list ends with two
    names = "\0".join(os.path.abspath(p) for p in paths) + "\0\0"
    flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI
    op = SHFILEOPSTRUCTW(window, FO_DELETE, names, None, flags, False, None, None)
    done = ctypes.windll.shell32.SHFileOperationW(ctypes.byref(op)) == 0
    # the shell may take the activation of the window: without it the keys do not reach the app
    if window and user32.GetForegroundWindow() != window:
        user32.SetForegroundWindow(window)
    return done


def next_after(paths):
    """the item that follows the last of the items in the view (as shown, whatever the sort), or the
    one before the first when they end the list: the one to select once they are gone"""
    gone = {str(p) for p in paths}
    shown = file_view().items
    at = [i for i, p in enumerate(shown) if p in gone]
    if not at:
        return None
    after = [p for p in shown[max(at) + 1 :] if p not in gone]
    before = [p for p in shown[: min(at)] if p not in gone]
    return (after or before or [None])[0 if after else -1]


def trash():
    paths = chosen()
    try:
        following = next_after(paths)
    except Exception:  # never in the way of the deletion
        following = None
    if sys.platform == "win32":
        trash_windows(paths)
    else:
        # the Finder's own trash, so the items can be put back. The Finder is named by its bundle id: this
        # app is called "Finder" too, and `tell application "Finder"` would reach it instead of the system
        # all the items in one call: a process by item is slow, and the window waits for it
        files = ", ".join(f'POSIX file "{p}"' for p in paths)
        script = f'tell application id "com.apple.finder" to delete {{{files}}}'
        done = subprocess.run(["osascript", "-e", script], capture_output=True, text=True)
        if done.returncode:
            print(f"trash: {done.stderr.strip()}", file=sys.stderr)
    refresh(current())
    deselect()
    if following and Path(following).exists():
        select_path(following)  # the focus goes on to the next item
        scroll_target.value = following
    focus_zone.value = "content"  # the keys go on in the files, even if the action was run from the dock


delete_ask = {"paths": [], "fresh": False}  # what Shift+Delete asked to delete for good, until the answer


def delete_for_good_ask():
    """Shift+Delete: asks, then deletes the selection without the trash"""
    delete_ask["paths"] = [str(p) for p in chosen()]
    delete_ask["fresh"] = True


def delete_for_good():
    paths = delete_ask["paths"]
    delete_ask["paths"] = []
    if not paths:
        return
    try:
        following = next_after(paths)
    except Exception:  # never in the way of the deletion
        following = None
    for path in paths:
        try:
            if os.path.isdir(path) and not os.path.islink(path):
                shutil.rmtree(path)
            else:
                os.remove(path)
        except OSError as error:
            print(f"delete: {path}: {error}", file=sys.stderr)
    refresh(current())
    deselect()
    if following and Path(following).exists():
        select_path(following)  # the selection goes on to the next item
        scroll_target.value = following
    focus_zone.value = "content"


def delete_dialog():
    """the question of Shift+Delete: the button that deletes has the focus, so Enter validates; Escape cancels"""

    def form():
        set_width(360)
        heading("Supprimer définitivement ?")
        label(f"{len(delete_ask['paths'])} élément(s) seront supprimés, sans corbeille.")
        first = delete_ask["fresh"]
        delete_ask["fresh"] = False

        def buttons():
            if button_clicked("Annuler"):
                delete_ask["paths"] = []
            if button_clicked("Supprimer", text_color=app("danger"), request_focus=first):
                delete_for_good()

        horizontal(buttons)

    if modal("delete", form, rounding=app("dialog_rounding"), inner_margin=14, fill=dialog_fill()):
        delete_ask["paths"] = []  # Escape or a click outside


def reveal():
    path = targets()[0]
    if MACOS:
        subprocess.run(["open", "-R", str(path)])
    elif sys.platform == "win32":
        # open_url() hands file:// URIs to the default browser on Windows, not Explorer
        if path.is_dir():
            subprocess.run(["explorer", str(path)])
        else:
            # /select, and the path must be a single command line, not a list of argv:
            # Explorer only understands the quoted path right after the comma
            subprocess.run(f'explorer /select,"{path}"')
    else:
        context[0].open_url((path if path.is_dir() else path.parent).as_uri())


def group():
    """a new folder holding the selected items, ready to be named"""
    paths = chosen()
    folder = unique(paths[0].parent / "New Folder With Items")
    folder.mkdir()
    for path in paths:
        shutil.move(path, folder / path.name)
    refresh(folder.parent)
    select_path(folder)
    start_rename(folder)


def can_group():
    paths = chosen()
    return (
        bool(paths)
        and len({p.parent for p in paths}) == 1
        and paths[0].parent == current()
    )


def show_parent():
    path = Path(selected.value)
    go(path.parent)
    select_path(path)


def action_open():
    items = [entry(p) for p in chosen()]
    items = [item for item in items if item]
    folders = [item for item in items if item["is_dir"]]
    for item in items:
        if not item["is_dir"]:
            open_item(item)
    if folders and len(items) == len(folders):
        open_item(folders[0])  # a folder opens in place, only one at a time


def app_installed(name):
    """a macOS application in /Applications or ~/Applications"""
    return MACOS and any(
        (Path(base) / f"{name}.app").exists()
        for base in ("/Applications", HOME / "Applications")
    )


def zed_command():
    """the command that opens files in Zed, or None when it is not installed"""
    if app_installed("Zed"):
        return ["open", "-a", "Zed"]  # never blocks, the CLI is often not installed
    return next(
        ([found] for found in map(shutil.which, ("zed", "zeditor")) if found), None
    )


def target_directory():
    """the selected folder, the folder of the selected file, or the current folder"""
    path = targets()[0]
    return path if is_dir_fast(path) else path.parent


def open_in_zed():
    command = zed_command()
    if command:
        subprocess.Popen(
            [*command, *map(str, targets())]
        )  # without selection: the current folder


def typora_command():
    """the command that opens files in Typora, or None when it is not installed"""
    if app_installed("Typora"):
        return ["open", "-a", "Typora"]
    candidates = [shutil.which("typora")]
    if sys.platform == "win32":
        for base in ("LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"):
            if os.environ.get(base):
                candidates.append(Path(os.environ[base]) / "Programs" / "Typora" / "Typora.exe")
                candidates.append(Path(os.environ[base]) / "Typora" / "Typora.exe")
    return next(([str(found)] for found in candidates if found and Path(found).exists()), None)


def typora_targets():
    """what Typora opens: the markdown files and folders selected, else the markdown read in the central view,
    else the current folder (Typora shows a folder as a tree of its files)"""
    items = [p for p in chosen() if p.is_dir() or (p.is_file() and is_markdown(p))]
    if not items and reading.value and is_markdown(reading.value):
        items = [Path(reading.value)]
    return items or [current()]


def open_in_typora():
    command = typora_command()
    if command:
        subprocess.Popen([*command, *map(str, typora_targets())])


def open_in_claude(mode):
    """Claude Desktop opens the folder in Code or Cowork mode, and asks to confirm it"""
    context[0].open_url(
        f"claude://{mode}/new?folder={quote(str(target_directory()), safe='')}"
    )


def open_tag_picker():
    tag_query.value = ""
    tag_index.value = 0
    tag_picker_state["just_opened"] = (
        True  # the Enter that chose the action must not tag a row
    )
    tag_picker_open.value = True


def has_selection():
    return bool(chosen())


def one_selected():
    return len(chosen()) == 1


# What the indexation of a folder leaves out: the hidden entries and the folders of a list, kept between runs.
# An entry of the list is a name (matched on the name of a folder, case ignored, `*` stands for any text:
# `*.app`, `cache*`) or a path (everything under it).
INDEX_IGNORE_DEFAULT = [
    "Local Settings", "AppData", "Application Data", "Library", "$RECYCLE.BIN", "System Volume Information",
    "node_modules", "__pycache__", "target", "venv", "site-packages", "*.app", "*.photoslibrary",
]
index_ignore_hidden = Bool(True)
index_ignore_names = list(INDEX_IGNORE_DEFAULT)
index_ignore_open = Bool(False)
index_ignore_typed = Str("")


def make_index_ignore():
    """the function the walk uses to leave entries out, with the rules as they are now (the walk runs in
    a thread: it must not read what the window edits)"""
    hidden = index_ignore_hidden.value
    names = [n.strip() for n in index_ignore_names if n.strip()]
    is_path = lambda n: "/" in n or "\\" in n
    paths = [os.path.normcase(n.rstrip("/\\")) for n in names if is_path(n)]
    patterns = [n.lower() for n in names if not is_path(n)]

    def ignore(path, name, is_dir):
        if hidden and name.startswith("."):
            return True
        if not is_dir:
            return False
        low = os.path.normcase(path)
        if any(low == p or low.startswith(p + os.sep) or low.startswith(p + "/") for p in paths):
            return True
        return any(fnmatch.fnmatchcase(name.lower(), pattern) for pattern in patterns)

    return ignore


def index_ignore_ui():
    set_width(420)
    heading("Dossiers ignorés par l'indexation")
    weak("Un nom (sans la casse, avec * : *.app, cache*) ou un chemin complet (tout ce qu'il contient).")
    checkbox(index_ignore_hidden, "Ignorer les éléments cachés (dont le nom commence par un point)")

    def row(i, name):
        if image_button_clicked(svg("close"), size=12, tint=icon_tint(), tooltip="Retirer"):
            index_ignore_names.pop(i)
        else:
            label(name)

    def rows():
        for i, name in enumerate(list(index_ignore_names)):
            horizontal(lambda i=i, name=name: row(i, name))
        if not index_ignore_names:
            weak("Aucun dossier dans la liste")

    def bounded():
        # set_max_height measures from the top of its own ui, so it needs a fresh one here
        set_max_height(260)
        scroll_area_vertical(rows)

    vertical(bounded)

    def add():
        text_edit_singleline(index_ignore_typed, hint_text="Ajouter un nom ou un chemin")
        typed = index_ignore_typed.value.strip()
        if (button_clicked("Ajouter") or key_pressed("Enter", when_typing=True)) and typed:
            if typed.lower() not in (n.lower() for n in index_ignore_names):
                index_ignore_names.append(typed)
            index_ignore_typed.value = ""

    horizontal(add)

    def end():
        if button_clicked("Valeurs par défaut"):
            index_ignore_hidden.value = True
            index_ignore_names[:] = INDEX_IGNORE_DEFAULT
        if button_clicked("Fermer"):
            index_ignore_open.value = False

    horizontal(end)


def index_ignore_dialog():
    if modal("index-ignore", index_ignore_ui, rounding=app("dialog_rounding"), inner_margin=14, fill=dialog_fill()):
        index_ignore_open.value = False


def index_folder_action():
    """records the folder (the selected one, or the current one) and all it contains in the SQLite
    base, in a thread so the window stays alive; the progress shows in the path bar"""
    folder = target_directory()
    start_index_job(folder, folder.name or str(folder), walk=True)


def read_pdfs_action():
    """reads with pdf_info the PDF already in the index that were never read (indexed before the PDF
    were read, or new), or changed since: no new walk of the disk, for the whole index"""
    start_index_job(None, "l'index", walk=False)


index_queue = []  # the jobs waiting, (folder, name, walk), run one after the other: SQLite has one writer
index_history = []  # what the last jobs gave, newest last: (name, text)


def start_index_job(folder, name, walk):
    """queues an indexation: the walk of a folder (if walk), then the reading of its PDF. It starts
    at once when nothing runs, else it waits for the ones before it"""
    job = (folder, name, walk)
    if indexing["running"]:
        waiting = [(f, w) for f, _, w in index_queue]
        if (folder, walk) not in waiting and not (indexing.get("job") == (folder, walk)):
            index_queue.append(job)
        show_pane("Indexation")
        return
    run_index_job(*job)


def run_index_job(folder, name, walk):
    """the thread of one indexation of the queue; at its end it starts the next one"""
    indexing.update(
        running=True, count=0, folder=name, result=None, pdf=None, pdfs=None, walk=walk,
        current="", pdf_current="", started=time.time(), cancel=False, done_at=None,
        job=(folder, walk),
    )
    show_pane("Indexation")

    def progress(count):
        indexing["count"] = count

    def pdf_progress(done, total):
        indexing["pdf"] = (done, total)

    def on_folder(path):
        indexing["current"] = path

    def on_file(path):
        indexing["pdf_current"] = path

    def cancelled():
        return indexing["cancel"]

    ignore = make_index_ignore()

    def work():
        try:
            indexing["result"] = (
                tags.index_folder(folder, progress, cancelled, on_folder=on_folder, ignore=ignore) if walk else (0, 0)
            )
            if walk and indexing["result"] is not None:
                indexing["apply_rules"] = True  # the window applies the rules of the properties
            if indexing["result"] is not None:  # then what the PDF say of themselves: only the new or changed ones are read
                indexing["pdfs"] = tags.index_pdfs(folder, pdf_progress, cancelled, on_file)  # a cancelled walk stops the whole job
        except Exception as error:  # a base that is locked, a disk that is full...
            indexing["result"] = error
        result = indexing["result"]
        if isinstance(result, Exception):
            text = f"impossible : {result}"
        elif result is None:
            text = "annulée"
        else:
            text = f"{result[0]} éléments" if walk else "PDF lus"
            pdfs = indexing.get("pdfs")
            if isinstance(pdfs, tuple) and pdfs[0]:
                text += f", {pdfs[0]} PDF lus"
        index_history.append((name, text))
        del index_history[:-10]
        indexing["done_at"] = time.time()
        if index_queue:  # the next one, without a moment where nothing runs
            run_index_job(*index_queue.pop(0))
        else:
            indexing["running"] = False

    threading.Thread(target=work, daemon=True).start()


def index_panel():
    """the dock pane of the indexation: the folder being walked, the count, the elapsed time, then
    the reading of the PDF with its progress; Annuler stops the job"""
    state = indexing
    if state["running"]:
        elapsed = time.time() - state["started"]
        pdf = state.get("pdf")
        heading("Indexation en cours" if not pdf else "Lecture des PDF")
        label(f"Dossier : {state['folder']}")
        if pdf:
            progress(pdf[0] / max(pdf[1], 1))
            label(f"{pdf[0]} / {pdf[1]} PDF")
            weak(state.get("pdf_current") or "")
        else:
            horizontal(lambda: (spinner(), label(f"{state['count']:,} éléments".replace(",", " "))))
            weak("En cours : " + (state.get("current") or "…"))
        rate = state["count"] / elapsed if elapsed > 1 else 0
        weak(f"{int(elapsed // 60)} min {int(elapsed % 60):02d} s" + (f" · {rate:,.0f} éléments/s".replace(",", " ") if rate else ""))
        def buttons():
            if state["cancel"]:
                weak("Annulation…")
            elif button_clicked("Annuler"):
                state["cancel"] = True
            if index_queue and button_clicked("Tout annuler"):
                index_queue.clear()
                state["cancel"] = True

        horizontal(buttons)
        index_queue_section()
        index_history_section()
        return
    index_idle_section()
    index_history_section()


def index_queue_section():
    """the jobs waiting behind the one that runs, each with a cross to take it out"""
    if not index_queue:
        return
    add_space(6)
    heading(f"En attente ({len(index_queue)})")
    for job in list(index_queue):
        def row(job=job):
            label(job[1] + ("" if job[2] else " (PDF)"))
            if image_button_clicked(svg("close"), size=12, tint=icon_tint()) and job in index_queue:
                index_queue.remove(job)

        horizontal(row)


def index_history_section():
    """what the last jobs gave, the newest first"""
    if not index_history:
        return
    add_space(6)
    heading("Terminées")
    for name, text in reversed(index_history):
        weak(f"{name} : {text}")


def index_idle_section():
    """the end of the last job, when nothing runs"""
    state = indexing
    if not state.get("done_at"):
        weak("Aucune indexation : action Outils › Indexer le dossier dans SQLite.")
        return
    result = state["result"]
    if isinstance(result, Exception):
        heading("Indexation impossible")
        weak(str(result))
    elif result is None:
        heading("Indexation annulée")
        weak("Rien n'a été enregistré de ce parcours.")
    else:
        heading("Indexation terminée")
        label(f"{state['folder']} : {result[0]} éléments" + (f", {result[1]} retirés" if result[1] else ""))
        pdfs = state.get("pdfs")
        if pdfs and pdfs[0]:
            weak(f"{pdfs[0]} PDF lus" + (f" dont {pdfs[1]} illisibles" if pdfs[1] else ""))
    weak(f"Terminée à {time.strftime('%H:%M:%S', time.localtime(state['done_at']))}")


def index_status():
    """the text of the index job for the path bar, or "" when there is nothing to tell"""
    if indexing["running"]:
        if indexing.get("pdf"):
            return f"Lecture des PDF de {indexing['folder']}… {indexing['pdf'][0]}/{indexing['pdf'][1]}"
        return f"Indexation de {indexing['folder']}… {indexing['count']}"
    result = indexing["result"]
    if time.time() - indexing.get("done_at", 0) > 6:
        return ""  # the message of the end stays a few seconds
    if isinstance(result, Exception):
        return f"Indexation impossible : {result}"
    if result:
        pdfs = indexing.get("pdfs")
        if not indexing.get("walk"):  # only the PDF of the index were read
            read, bad = (pdfs[0], pdfs[1]) if pdfs else (0, 0)
            if not read:
                return "Tous les PDF de l'index sont déjà lus"
            return f"{read} PDF lus" + (f" dont {bad} illisibles" if bad else "")
        text = f"{indexing['folder']} indexé : {result[0]} éléments"
        if pdfs and pdfs[0]:
            text += f", {pdfs[0]} PDF lus" + (f" dont {pdfs[1]} illisibles" if pdfs[1] else "")
        return text
    return ""


pdf_columns = {"key": None, "info": {}}


def pdf_cell_info(path):
    """(pages, protected) of a PDF of the folder shown, from the index; the folder is asked once"""
    folder = Path(path).parent
    key_ = (folder, indexing.get("done_at"), watcher.version)
    if pdf_columns["key"] != key_:
        pdfs = [str(e["path"]) for e in listing(folder) if not e["is_dir"] and e["name"].lower().endswith(".pdf")]
        pdf_columns.update(key=key_, info=tags.pdf_summary(pdfs) if pdfs else {})
    return pdf_columns["info"].get(str(path), (None, False))


def pages_cell(path):
    """the Pages column of the list: the number of pages of a PDF read in the index"""
    pages = pdf_cell_info(path)[0]
    if pages is not None:
        weak(str(pages))


def protected_cell(path):
    """the Prot. column of the list: a lock when the PDF asks a password or forbids a right"""
    if pdf_cell_info(path)[1]:
        label("🔒")


pdf_cache = {"key": None, "info": None}


def pdf_details(path):
    """what pdf_info read of a PDF: from the index, or (not indexed yet) from the document that a thread
    opens for the first page of the Preview pane (one read of the file for both). None while it opens.
    Cached: the preview asks at every frame"""
    try:
        stamp = path.stat().st_mtime_ns
    except OSError:
        stamp = None
    key_ = (str(path), stamp, indexing.get("done_at"))
    if pdf_cache["key"] == key_:
        return pdf_cache["info"]
    info = tags.pdf_info(path)
    if info is None:
        doc = pdf_first_page(path)
        if doc is None:
            info = {"error": "fichier illisible"}
        elif doc.loading:
            context[0].request_repaint(after=0.1)  # the thread cannot wake the window
            return None
        else:
            info = doc.info
    pdf_cache.update(key=key_, info=info)
    return info


def pdf_rows(path):
    """the lines of the preview for a PDF: (name, value), what is known only"""
    info = pdf_details(path)
    if info is None:
        return [("PDF", "lecture…")]
    if info.get("error") and info.get("pages") is None and not info.get("encrypted"):
        return [("PDF", f"illisible : {info['error']}")]
    def day(value):
        return datetime.fromtimestamp(value).strftime("%d %b %Y") if value else None

    if info.get("needs_password"):
        protection = "Mot de passe requis pour ouvrir"
    elif info.get("encrypted"):
        forbidden = restrictions(info)
        protection = "Protégé : " + (", ".join(forbidden) if forbidden else "aucune restriction")
    else:
        protection = "Non protégé"
    rows = [
        ("Pages", info.get("pages")),
        ("Version PDF", info.get("pdf_version")),
        ("Protection", protection),
        ("Titre", info.get("title")),
        ("Auteur", info.get("author")),
        ("Sujet", info.get("subject")),
        ("Mots-clés", info.get("keywords")),
        ("Créé avec", info.get("creator")),
        ("Producteur", info.get("producer")),
        ("Créé le", day(info.get("created"))),
        ("Modifié le", day(info.get("modified"))),
    ]
    return [(name, str(value)) for name, value in rows if value not in (None, "")]


opened_start = {"done": False}


# "Open with Finder" in the context menu of the Windows Explorer. Per-user entries (HKCU, no administrator):
# a file (`*`), a folder, the background of a folder and a drive. The command is the pythonw.exe of this
# environment (no console) on this script; the script sets the AppUserModelID itself, like the shortcut.
INTEGRATION_KEY = "FinderOpen"
INTEGRATION_LABEL = "Ouvrir avec Finder"
INTEGRATION_ENTRIES = [  # (key under Software\Classes, what the Explorer passes: %1 the item, %V the folder)
    ("*", "%1"), ("Directory", "%1"), ("Directory\\Background", "%V"), ("Drive", "%1"),
]


def integration_command(argument):
    python = Path(sys.executable)
    pythonw = python.with_name("pythonw.exe")
    return f'"{pythonw if pythonw.exists() else python}" "{Path(__file__).resolve()}" "{argument}"'


SHELLEXT_SCRIPT = Path(__file__).resolve().parent.parent / "scripts" / "shellext_windows.py"
SHELLEXT_DLL = Path(os.environ.get("LOCALAPPDATA", "")) / "pyegui" / "shellext" / "pyegui_shellext.dll"


def run_shellext(action, done):
    """runs scripts/shellext_windows.py (the entry of the SHORT menu of Windows 11: a sparse package and a DLL) in a
    thread, it can build the DLL; `done(error)` gets the last line of its output when it failed, else ""
    """

    def work():
        command = [sys.executable, "-I", str(SHELLEXT_SCRIPT), action]
        if action == "install":
            command += ["--python", str(Path(sys.executable).with_name("pythonw.exe")), "--script", str(Path(__file__).resolve())]
        try:
            result = subprocess.run(command, capture_output=True, text=True, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            lines = (result.stdout + result.stderr).strip().splitlines()
            done("" if result.returncode == 0 else (lines[-1] if lines else "error"))
        except OSError as error:
            done(str(error))
        integration_cache["at"] = 0.0

    threading.Thread(target=work, daemon=True).start()


def integration_icon():
    return str(Path(__file__).resolve().parent / "app_icon" / "finder.ico")


integration_cache = {"at": 0.0, "state": "none"}


def integration_state():
    """"none", "current" (all the entries, pointing at this script) or "stale" (some missing or pointing elsewhere);
    read from the registry at most once a second, the actions ask it at every frame"""
    if sys.platform != "win32":
        return "none"
    if time.monotonic() - integration_cache["at"] < 1.0:
        return integration_cache["state"]
    integration_cache.update(at=time.monotonic(), state=read_integration_state())
    return integration_cache["state"]


def read_integration_state():
    import winreg

    found = good = 0
    for base, argument in INTEGRATION_ENTRIES:
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, f"Software\\Classes\\{base}\\shell\\{INTEGRATION_KEY}\\command") as key:
                found += 1
                good += winreg.QueryValueEx(key, "")[0] == integration_command(argument)
        except OSError:
            pass
    if not found:
        return "stale" if SHELLEXT_DLL.exists() else "none"  # only the short menu is left: it can be removed
    if good == len(INTEGRATION_ENTRIES) and SHELLEXT_SCRIPT.exists() and not SHELLEXT_DLL.exists():
        return "stale"  # the short menu of Windows 11 is not installed yet
    return "current" if good == len(INTEGRATION_ENTRIES) else "stale"


def install_integrations():
    """adds (or updates) the entries of the Explorer menu: the same result when run twice"""
    if sys.platform != "win32":  # macOS: a Quick Action of Automator running `python3 finder.py "$@"` does the same
        return
    import winreg

    try:
        for base, argument in INTEGRATION_ENTRIES:
            root = f"Software\\Classes\\{base}\\shell\\{INTEGRATION_KEY}"
            with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, root, 0, winreg.KEY_WRITE) as key:
                winreg.SetValueEx(key, "MUIVerb", 0, winreg.REG_SZ, INTEGRATION_LABEL)
                winreg.SetValueEx(key, "Icon", 0, winreg.REG_SZ, integration_icon())
                winreg.SetValueEx(key, "MultiSelectModel", 0, winreg.REG_SZ, "Single")  # one window, not one per item
            with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, root + "\\command", 0, winreg.KEY_WRITE) as key:
                winreg.SetValueEx(key, "", 0, winreg.REG_SZ, integration_command(argument))
    except OSError as error:
        integration_note.value = f"Installation impossible : {error}"
        return
    integration_cache["at"] = 0.0
    base = (
        f"« {INTEGRATION_LABEL} » est installé (clic droit sur un fichier, un dossier, le fond d'un dossier ou un disque), "
        "dans « Afficher plus d'options » (Maj+F10) sous Windows 11."
    )
    if not SHELLEXT_SCRIPT.exists():
        integration_note.value = base
        return
    integration_note.value = base + " Installation du menu court en cours…"
    run_shellext("install", lambda error: setattr(integration_note, "value", base + (
        f" Menu court impossible : {error}" if error else " Il est aussi dans le menu court (relancer l'Explorateur s'il n'apparaît pas).")))


def remove_key(winreg, path):
    """deletes a key and its sub keys; a missing key is not an error"""
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path, 0, winreg.KEY_READ | winreg.KEY_WRITE) as key:
            while True:
                try:
                    child = winreg.EnumKey(key, 0)
                except OSError:
                    break
                remove_key(winreg, f"{path}\\{child}")
        winreg.DeleteKey(winreg.HKEY_CURRENT_USER, path)
    except FileNotFoundError:
        pass


def uninstall_integrations():
    if sys.platform != "win32":
        return
    import winreg

    try:
        for base, _ in INTEGRATION_ENTRIES:
            remove_key(winreg, f"Software\\Classes\\{base}\\shell\\{INTEGRATION_KEY}")
    except OSError as error:
        integration_note.value = f"Désinstallation impossible : {error}"
        return
    integration_cache["at"] = 0.0
    base = f"« {INTEGRATION_LABEL} » est retiré du menu de l'Explorateur."
    if not SHELLEXT_SCRIPT.exists():
        integration_note.value = base
        return
    integration_note.value = base + " Retrait du menu court en cours…"
    run_shellext("uninstall", lambda error: setattr(integration_note, "value", base + (f" Menu court : {error}" if error else "")))


def integration_dialog():
    def form():
        set_width(360)
        label(integration_note.value)
        if button_clicked("OK") or key_pressed("Enter"):
            integration_note.value = ""

    if modal("integration", form, rounding=app("dialog_rounding"), inner_margin=14, fill=dialog_fill()):
        integration_note.value = ""


def reload_app():
    """restarts the whole process in place, so edits made to this script take effect"""
    os.execv(sys.executable, [sys.executable, *sys.argv])


def markdown_target():
    """the markdown file to export: the one selected, else the one open in the central view"""
    if one_selected() and is_markdown(selected.value):
        return Path(selected.value)
    if reading.value and is_markdown(reading.value):
        return Path(reading.value)
    return None


def export_markdown_pdf():
    """writes the PDF of the markdown file next to it (a thread: the window never waits). The watcher of the
    folder shows the new file; an existing file is never overwritten, the new one is named "... copy.pdf"
    """
    source = markdown_target()
    if source is None:
        return
    out = unique(source.with_suffix(".pdf"))

    def run():
        try:
            text = source.read_text(encoding="utf-8", errors="replace")
            markdown_to_pdf(text, str(out), cover=True, toc=True, base_dir=str(source.parent))
        except Exception as error:
            print(f"markdown_to_pdf: {source}: {error}", file=sys.stderr)

    threading.Thread(target=run, daemon=True).start()


# category, label, icon, shortcut, enabled, run. "Cmd" is the command key on macOS and ctrl elsewhere
ACTIONS = [
    ("Navigation", "Précédent", "chevron-left", "Cmd+ArrowLeft", lambda: bool(reading.value) or position.value > 0, lambda: back()),
    ("Navigation", "Suivant", "chevron-right", "Cmd+ArrowRight", can_forward, lambda: forward()),
    ("Ouvrir", "Nouvelle fenêtre", "dock", "Cmd+N", lambda: True, lambda: new_window(new_target())),
    ("Ouvrir", "Nouvel onglet", "dock", "Cmd+Shift+T", lambda: True, lambda: new_tab()),
    ("Ouvrir", "Ouvrir", "open", "Cmd+ArrowDown", has_selection, action_open),
    ("Ouvrir", "Ouvrir dans une nouvelle fenêtre", "dock", "Cmd+Alt+ArrowDown", lambda: bool(selected_folders()), open_in_new_window),
    ("Ouvrir", "Ouvrir dans un nouvel onglet", "dock", "Cmd+Shift+ArrowDown", lambda: bool(selected_folders()), lambda: open_in_new_tab()),
    (
        "Ouvrir",
        "Afficher le dossier parent",
        "folder-up",
        None,
        lambda: one_selected() and Path(selected.value).parent != current(),
        show_parent,
    ),
    *(
        [("Ouvrir", "Ouvrir avec Zed", "zed", "Cmd+Shift+Z", lambda: True, open_in_zed)]
        if zed_command()
        else []
    ),
    *(
        [("Ouvrir", "Ouvrir avec Typora", "note", None, lambda: True, open_in_typora)]
        if typora_command()
        else []
    ),
    *(
        [
            (
                "Ouvrir",
                f"Ouvrir avec Claude ({label})",
                "claude",
                None,
                lambda: True,
                lambda mode=mode: open_in_claude(mode),
            )
            for mode, label in (("code", "Code"), ("cowork", "Cowork"))
        ]
        if app_installed("Claude") or sys.platform == "win32"
        else []
    ),
    (
        "Édition",
        "Renommer",
        "rename",
        "F2",
        one_selected,
        lambda: start_rename(Path(selected.value)),
    ),
    ("Édition", "Taguer…", "tag", "Cmd+T", has_selection, open_tag_picker),
    ("Édition", "Ajouter aux favoris", "bookmark", None, lambda: True, add_favorites),
    (
        "Édition",
        "Copier",
        "copy",
        "Cmd+C",
        has_selection,
        lambda: copy_to_clipboard(False),
    ),
    (
        "Édition",
        "Couper",
        "cut",
        "Cmd+X",
        has_selection,
        lambda: copy_to_clipboard(True),
    ),
    (
        "Édition",
        "Coller",
        "paste",
        "Cmd+V",
        lambda: bool(file_clipboard["paths"]),
        paste,
    ),
    ("Édition", "Dupliquer", "duplicate", "Cmd+D", has_selection, duplicate),
    (
        "Édition",
        "Regrouper dans un dossier",
        "group",
        "Ctrl+Cmd+N" if MACOS else "Cmd+Alt+N",
        can_group,
        group,
    ),
    (
        "Édition",
        "Nouveau dossier",
        "folder-plus",
        "Cmd+Shift+N",
        lambda: True,
        new_folder,
    ),
    ("Édition", "Nouvelle note", "document", None, lambda: True, new_note),
    (
        "Édition",
        "Supprimer définitivement",
        "trash",
        "Cmd+Alt+Backspace|Shift+Delete" if MACOS else "Shift+Delete",  # before the trash: Delete also matches when Shift is held
        has_selection,
        delete_for_good_ask,
    ),
    (
        "Édition",
        "Mettre à la corbeille",
        "trash",
        # Delete: the key of the extended keyboards (Fn+Backspace), Clear: the one of the numeric keypad
        "Cmd+Backspace|Delete|Clear" if MACOS else "Delete",
        lambda: (MACOS or sys.platform == "win32") and has_selection(),
        trash,
    ),
    (
        "Outils",
        "Exporter en PDF",
        "open",
        None,
        lambda: markdown_target() is not None,
        export_markdown_pdf,
    ),
    (
        "Outils",
        "Copier le chemin",
        "copy",
        "Cmd+Alt+C",
        lambda: True,
        lambda: context[0].copy_text("\n".join(map(str, targets()))),
    ),
    (
        "Outils",
        "Indexer le dossier dans SQLite",
        "folder-plus",
        None,
        lambda: True,  # while one runs, the new one waits in the queue
        index_folder_action,
    ),
    (
        "Outils",
        "Créer un coffre Obsidian",
        "folder-plus",
        None,
        can_make_vault,
        make_vault,
    ),
    ("Outils", "Créer une vue (.vues)", "folder-plus", None, lambda: True, make_vues),
    (
        "Outils",
        "Dossiers ignorés par l'indexation…",
        "gear",
        None,
        lambda: True,
        lambda: setattr(index_ignore_open, "value", True),
    ),
    (
        "Outils",
        "Propriétés…",
        "tag",
        None,
        lambda: True,
        lambda: meta_open.update(manager=True),
    ),
    (
        "Outils",
        "Règles d'indexation…",
        "gear",
        None,
        lambda: True,
        lambda: open_meta_rules(),
    ),
    (
        "Outils",
        "Lire les PDF de l'index",
        "refresh",
        None,
        lambda: True,
        read_pdfs_action,
    ),
    (
        "Outils",
        "Surveiller le dossier",
        "refresh",
        None,
        lambda: target_directory() not in watched,
        watch_folder,
    ),
    (
        "Outils",
        "Ne plus surveiller le dossier",
        "close",
        None,
        lambda: target_directory() in watched,
        unwatch_folder,
    ),
    (
        "Outils",
        "Afficher dans le Finder" if MACOS else "Afficher dans l'explorateur",
        "reveal",
        None,
        lambda: True,
        reveal,
    ),
    (
        "Affichage",
        "Afficher les fichiers cachés",
        "eye",
        "Cmd+Shift+Period",
        lambda: not show_hidden.value,
        lambda: set_hidden(True),
    ),
    (
        "Affichage",
        "Masquer les fichiers cachés",
        "eye-off",
        "Cmd+Shift+Period",
        lambda: show_hidden.value,
        lambda: set_hidden(False),
    ),
    ("Affichage", "Modifier le chemin", "open", "Cmd+L", lambda: True, edit_path),
    (
        "Affichage",
        "Dossiers bleus",
        "folder",
        None,
        lambda: not MACOS,
        lambda: set_blue(not blue_folders.value),
    ),
    ("Affichage", "Thème clair", "gear", None, lambda: True, lambda: set_theme(LIGHT)),
    ("Affichage", "Thème sombre", "gear", None, lambda: True, lambda: set_theme(DARK)),
    (
        "Affichage",
        "Thème système",
        "gear",
        None,
        lambda: True,
        lambda: set_theme(SYSTEM),
    ),
    (
        "Affichage",
        "Vitre partielle",
        "gear",
        None,
        lambda: True,
        lambda: set_glass(PARTIAL),
    ),
    (
        "Affichage",
        "Vitre complète",
        "gear",
        None,
        lambda: True,
        lambda: set_glass(FULL),
    ),
    (
        "Affichage",
        "Mode plat (sans vitre)",
        "gear",
        None,
        lambda: True,
        lambda: set_glass(NO_GLASS),
    ),
    (
        "Affichage",
        "Onglets classiques",
        "gear",
        None,
        lambda: True,
        lambda: set_tab_style(False),
    ),
    (
        "Affichage",
        "Onglets en pilule",
        "gear",
        None,
        lambda: True,
        lambda: set_tab_style(True),
    ),
    (
        "Affichage",
        "Vue arborescence",
        "tree",
        None,
        lambda: True,
        lambda: set_view(TREE),
    ),
    ("Affichage", "Vue liste", "list", None, lambda: True, lambda: set_view(LIST)),
    ("Affichage", "Vue icônes", "grid", None, lambda: True, lambda: set_view(ICONS)),
    *[
        (
            "Affichage",
            f"Accent {label}",
            "gear",
            None,
            lambda: True,
            lambda name=name: set_accent_name(name),
        )
        for name, label in {
            "Blue": "bleu",
            "Violet": "violet",
            "Green": "vert",
            "Orange": "orange",
        }.items()
    ],
    *[
        (
            "Affichage",
            f"Afficher le panneau {title}",
            "gear",
            None,
            lambda title=title: title not in dock.titles,
            lambda title=title: show_pane(title),
        )
        for title in (
            "Actions",
            "Preview",
            "Tags",
            "Recherche",
            *WATCH_PANES,
            *JOB_PANES,
            "Terminal",
            "Python",
        )  # ALL_PANES is defined further down
    ],
    *(
        [
            (
                "Système", "Installer les intégrations", "open", None,
                lambda: integration_state() != "current", install_integrations,
            ),
            (
                "Système", "Désinstaller les intégrations", "close", None,
                lambda: integration_state() != "none", uninstall_integrations,
            ),
        ]
        if sys.platform == "win32"
        else []
    ),
    (
        "Système",
        "Recharger l'application",
        "refresh",
        "Cmd+R",
        lambda: True,
        reload_app,
    ),
]


def action_keys():
    if delete_ask["paths"] or create_ask["file"]:
        return  # the question has its own keys
    # the side buttons of a mouse go back and forward, like in a browser
    if mouse_button_pressed("back") and (reading.value or position.value > 0):
        back()
        return
    if mouse_button_pressed("forward") and can_forward():
        forward()
        return
    for _, _, _, shortcut, enabled, run in ACTIONS:
        if shortcut and enabled() and any(key_pressed(k) for k in shortcut.split("|")):  # "A|B": two keys
            run()
            return


# action palette: a searchable popup of the actions above, opened with right click, Space or Cmd+P


palette_pointer = {
    "pos": None
}  # the pointer position of the previous frame of the palette


def open_palette_tags():
    """the page of the tags of the palette: the search of the tags is emptied, the first row highlighted"""
    palette_pointer["tags"] = True
    tag_query.value = ""
    tag_index.value = 0


# the entry of the palette that opens the page of the tags (it runs nothing, the palette stays open)
TAGS_ENTRY = ("", "Étiquettes", "tag", "›", lambda: True, open_palette_tags)


def palette_actions():
    query = palette_query.value.lower()
    found = [a for a in ACTIONS if a[4]() and query in a[1].lower()]
    # the entry of the tags first, for "étiquettes" and "tags" (accents and case ignored)
    if any(word.startswith(query.strip()) for word in ("etiquettes", "étiquettes", "tags")):
        found.insert(0, TAGS_ENTRY)
    return found


def run_palette_action(action):
    if action is TAGS_ENTRY:
        action[5]()
        return
    palette_open.value = False
    action[5]()


def palette_tags_ui():
    """the page of the tags of the palette: a field to search or create a tag, the tags of the base with
    their state for the selection (all of the items have it, none, some), and the keyboard: the arrows
    move, Enter or Space ticks, Left goes back to the actions"""
    paths = chosen()
    accent = ACCENTS[accent_name.value]
    tint = icon_tint()
    parts = split_tag_path(tag_query.value)
    typing = bool(tag_query.value)
    rows = [("tag", t) for t in (matching_tags(parts) if parts else tag_data()["all"])]
    if can_create_tag(parts):
        rows.append(("create", parts))
    if tag_query.value != tag_picker_state["query"]:  # a new search starts at its first row
        tag_picker_state["query"] = tag_query.value
        tag_index.value = 0
    tag_index.value = min(tag_index.value, max(len(rows) - 1, 0))

    def back():
        palette_pointer["tags"] = False
        palette_query.value = ""
        palette_index.value = 0

    def activate(row):
        kind, value = row
        if kind == "create":
            leaf = create_tag_path(value)
            for p in paths:
                tags.tag(p, leaf)
            tag_query.value = ""
        elif paths:
            toggle_tags(paths, value["id"])

    def header():
        if image_button_clicked(svg("chevron-left"), size=14, tint=tint, tooltip="Retour (←)", frame=False):
            back()
        strong("Étiquettes")
        add_space(max(available_width() - 220, 0))
        weak("↑↓  Espace : cocher  ←  Échap")

    horizontal(header)
    text_edit_singleline(tag_query, hint_text="Chercher ou créer une étiquette (a/b/c)", request_focus=True)
    if not paths:
        weak("Aucun élément sélectionné : les cases sont inactives")

    moved_by_key = False
    if key_pressed("ArrowDown", when_typing=True):
        tag_index.value = min(tag_index.value + 1, max(len(rows) - 1, 0))
        moved_by_key = True
    if key_pressed("ArrowUp", when_typing=True):
        tag_index.value = max(tag_index.value - 1, 0)
        moved_by_key = True
    if not typing and (key_pressed("ArrowLeft", when_typing=True) or key_pressed("Backspace", when_typing=True)):
        back()
        return
    if rows and key_pressed("Enter", when_typing=True):
        activate(rows[tag_index.value])
    elif rows and not typing and key_pressed("Space", when_typing=True):
        activate(rows[tag_index.value])
        tag_query.value = ""  # the space went into the field too

    add_space(4)
    owned = [tags.own(p) for p in paths]
    row_width = available_width() - 14  # measured here, inside the scroll area it is unreliable

    def list_ui():
        for i, (kind, value) in enumerate(rows):

            def row(kind=kind, value=value):
                def line():
                    set_width(row_width)  # the highlight covers the whole row, not just the text
                    if kind == "create":
                        label(f"Créer « {' / '.join(value)} »  ↵", selectable=False)
                        return
                    on = sum(value["id"] in o for o in owned)
                    state = "off" if not paths or on == 0 else "on" if on == len(paths) else "mixed"
                    if not parts:
                        add_space(14 * value["depth"])
                    image(svg(f"checkbox-{state}"), size=16, tint=tint if state == "off" else accent)
                    dot(hex_color(value["color"]) + (255,))
                    label(" / ".join(tag_path(value["id"])) if parts else value["name"], selectable=False)

                horizontal(line)

            response = interactive(row)
            if i == tag_index.value:
                draw_rect(response.rect, fill=select_fill(accent), rounding=app("item_rounding"))
                if moved_by_key:
                    scroll_to_rect(response.rect)
            elif response.hovered:
                draw_rect(response.rect, fill=app("hover_fill"), rounding=app("item_rounding"))
            if response.hovered and pointer_pos() != tag_picker_state["pointer"]:
                tag_index.value = i  # the mouse takes over the highlight when it moves
            if response.clicked:
                tag_index.value = i
                activate((kind, value))
        tag_picker_state["pointer"] = pointer_pos()

    if not rows:
        weak("Aucune étiquette")

    def bounded():
        set_max_height(300)
        scroll_area_vertical(list_ui)

    vertical(bounded)


def palette_ui():
    tint = icon_tint()
    accent = ACCENTS[accent_name.value]

    set_width(
        460
    )  # a fixed width, so available_width() stays bounded inside this auto-sized modal
    if palette_pointer.get("tags"):
        palette_tags_ui()
        return
    row_width = (
        available_width()
    )  # measured once here: inside the scroll area below it is unreliable
    text_edit_singleline(
        palette_query, hint_text="Search an action…", request_focus=True
    )
    actions = palette_actions()
    if not actions:
        add_space(4)
        weak("No matching action")
        return
    palette_index.value = min(palette_index.value, len(actions) - 1)

    moved_by_key = False
    pointer = pointer_pos()
    pointer_moved = (
        pointer != palette_pointer["pos"]
    )  # a still mouse must not fight the keyboard
    palette_pointer["pos"] = pointer
    if key_pressed("ArrowDown", when_typing=True):
        palette_index.value = min(palette_index.value + 1, len(actions) - 1)
        moved_by_key = True
    if key_pressed("ArrowUp", when_typing=True):
        palette_index.value = max(palette_index.value - 1, 0)
        moved_by_key = True
    if key_pressed("Enter", when_typing=True):
        run_palette_action(actions[palette_index.value])
    elif not palette_query.value and key_pressed("ArrowRight", when_typing=True) and actions[palette_index.value] is TAGS_ENTRY:
        open_palette_tags()

    add_space(4)

    def rows():
        for i, action in enumerate(actions):
            _, text, icon_name, shortcut, _, _ = action

            def row(icon_name=icon_name, text=text, shortcut=shortcut):
                def line():
                    # a hard cap, not just a floor: the row must not grow past it, otherwise
                    # available_width() below keeps changing and the shortcut lands off-screen
                    set_width(row_width)
                    image(svg(icon_name), size=16, tint=tint)
                    label(text, selectable=False)
                    add_space(max(available_width() - (124 if shortcut else 8), 8))
                    if shortcut:
                        weak(shortcut.split("|")[0])

                horizontal(line)

            response = interactive(row)
            if i == palette_index.value:
                draw_rect(response.rect, fill=select_fill(accent), rounding=app("item_rounding"))
                if moved_by_key:
                    scroll_to_rect(response.rect)
            elif response.hovered:
                draw_rect(response.rect, fill=app("hover_fill"), rounding=app("item_rounding"))
            if response.hovered and pointer_moved:
                palette_index.value = (
                    i  # the mouse takes over the highlight from the keyboard
                )
            if response.clicked:
                run_palette_action(action)

    def bounded():
        # set_max_height measures from the top of its own ui, so it needs a fresh one here,
        # not the ui the search field already advanced the cursor in
        set_max_height(320)
        scroll_area_vertical(rows)

    vertical(bounded)


def action_palette():
    if modal("palette", palette_ui, rounding=app("dialog_rounding")):
        palette_open.value = False


ACTION_BUTTON_MAX_WIDTH = 230  # the widest a button of the Actions panel gets


def actions_panel():
    """the Actions pane, like the one of finder-rs: a small title per category, a button per action
    (its icon and its label, grayed out when it does not apply to the selection) and its shortcut
    at the right"""
    tint = icon_tint()
    for category in dict.fromkeys(a[0] for a in ACTIONS):
        add_space(4)
        small(category)
        for cat, text, icon_name, shortcut, enabled, run in ACTIONS:
            if cat != category:
                continue

            def row(text=text, icon_name=icon_name, shortcut=shortcut, enabled=enabled, run=run):
                width = min(available_width() - 90, ACTION_BUTTON_MAX_WIDTH)

                def button():
                    if image_button_clicked(svg(icon_name), text, size=16, tint=tint, min_width=width):
                        run()

                add_enabled(enabled(), button)
                if shortcut:
                    weak(shortcut.split("|")[0])

            horizontal(row)


def rename_dialog():
    """a small window asking the new name of the item"""
    path = Path(renaming.value)

    def form():
        weak(f"Rename “{path.name}”")
        text_edit_singleline(new_name)
        valid = bool(new_name.value) and "/" not in new_name.value
        if (
            key_pressed("Enter", when_typing=True)
            and valid
            or button_clicked("Rename")
            and valid
        ):
            if new_name.value != path.name:
                try:
                    path.rename(path.with_name(new_name.value))
                    tags.moved(path, path.with_name(new_name.value))
                    select_path(path.with_name(new_name.value))
                    refresh(path.parent)
                except OSError:
                    pass
            renaming.value = ""

    if modal("rename", form):
        renaming.value = ""


# path bar


def go_or_select(path):
    """a folder of the path bar is entered, the selected item shown in its folder"""
    path = Path(path)
    if path.is_dir() and path != Path(selected.value):
        go(path)
    else:
        go(path.parent)
        select_path(path)
        scroll_target.value = str(path)


def path_bar_go(path):
    """what a click on a folder of the path bar or a path typed in it does: a folder is entered (the viewer is closed),
    a file is shown in its folder, selected and opened in the viewer when it can be (with the trail and the guarded
    writes of open_target)"""
    path = Path(path)
    if path.is_dir():
        go(path)
    elif path.exists():
        open_target(path)


def path_bar_path():
    """what the path bar shows: the file open in the viewer, else the selected item or the folder"""
    if reading.value and os.path.exists(reading.value):  # a file renamed or deleted elsewhere: the folder
        return reading.value
    return selected.value if len(picked) == 1 else str(current())


def path_menu(path):
    """the menu of a folder of the path bar or of the title"""
    strong(place_name(Path(path)))
    separator()
    if button_clicked("Ouvrir"):
        path_bar_go(path)
        close_menu()
    if button_clicked("Copier le chemin"):
        context[0].copy_text(path)
        close_menu()


def path_bar():
    """the bottom band: the sidebar toggle at the left, the path in the middle, and at the right the
    count, the theme and the dock toggle. `bar` lays the three parts out in one pass: the right part
    sticks to the edge, the path takes what is left, nothing moves from a frame to the next"""
    count = len(visible_entries())
    text = index_status() or f"{count} item{'s' if count != 1 else ''}"
    with_text = available_width() >= COUNT_MIN_ROW  # the count goes first when narrow

    def center():
        # the folders down to the selected item, the parents shortened when the room is missing;
        # available_width() is what is left between the two sides
        here = path_bar_path()
        if path_edit_asked[0]:
            path_edit_asked[0] = False
            path_breadcrumb_edit(here, id="path")
        # a click on the last element opens the field of the breadcrumb itself (Enter goes to a path that exists)
        clicked = path_breadcrumb(here, max_width=available_width(), id="path", context_menu=path_menu)
        if clicked:
            path_bar_go(clicked)

    def right():
        # in reading order, placed against the right edge: the count, the theme, the dock toggle
        if with_text:
            if font_overrides["info"].value:
                def status_text():
                    set_text_scale(font_sizes["info"].value / effective_body_size())
                    weak(text)
                scope(status_text)
            else:
                weak(text)
            add_space(4)
        # light, dark or the theme of the system
        theme_control()

    bar(center=center, right=right, center_align="left", height=available_height())


def in_zone(zone, ui):
    """a click anywhere in the part of the window moves the keyboard focus there"""

    def run():
        ui()
        # after the drawing: before it, the ui has no size yet and never contains the pointer
        if pointer_pressed() and ui_contains_pointer():
            focus_zone.value = zone

    return run


FOCUS_HOLD, FOCUS_FADE = 0.6, 0.4  # seconds the outline stays, then takes to fade out
focus_outline = {"zone": None, "since": 0.0}


def zone_stroke(zone, otherwise):
    """the outline of the focused zone in the accent color: it shows where the keyboard acts when
    the focus moves, then fades out"""
    if focus_zone.value != focus_outline["zone"]:  # the focus just moved
        focus_outline.update(zone=focus_zone.value, since=time.monotonic())
    if focus_zone.value != zone:
        return otherwise
    age = time.monotonic() - focus_outline["since"]
    alpha = min(max(1 - (age - FOCUS_HOLD) / FOCUS_FADE, 0.0), 1.0)
    if alpha == 0:
        return otherwise
    context[0].request_repaint()  # the fade runs without any other event
    color = ACCENTS[accent_name.value]
    r, g, b = (int(color[i : i + 2], 16) for i in (1, 3, 5))
    return (app("edge")[0], (r, g, b, round(255 * alpha)))


# the dock fills the middle of the window: the files are one of its panes (that cannot be closed), the
# others can be closed, moved by their tab and dropped on any side of the files or of each other
CENTRAL = "Fichiers"


def zone_pane(zone, ui, margin=0):
    """a pane of the dock that is a zone of the keyboard focus: a click in it gives it the focus, and
    its outline shows it when the focus moves"""
    return lambda: frame(
        in_zone(zone, ui),
        inner_margin=margin,
        rounding=app("pane_rounding"),
        stroke=zone_stroke(zone, (app("edge")[0], (0, 0, 0, 0))),
    )


# ==================================================================================================
# meta properties on screen
# ==================================================================================================

# The pane "Propriétés" (see and edit the values of the selected item), the window that manages the
# definitions, the window of the rules of the indexation, and the columns of the views. What a value
# means is in the functions after TagStore, the data is in TagStore (meta_defs, meta_values, meta_rules).

meta_columns = []  # ids of the properties that were shown as columns (before the settings of the header)
meta_seen = []  # ids of the properties already seen: a new one is hidden in the views until the settings show it
meta_open = {"manager": False, "rules": False}  # the windows
meta_cache = {"version": -1, "defs": [], "values": {}, "resolved": {}, "computed": {}, "rules": []}
meta_holders = {}  # what is being typed in the pane, by kind and property id


def meta_refresh():
    """the properties, the own values of those that are shown and what each row resolves to: read once per
    version of the base, then looked up while the rows are drawn"""
    if meta_cache["version"] != tags.version:
        meta_cache.update(version=tags.version, defs=tags.meta_defs(), values={}, resolved={}, computed={}, rules=rules_by_precision(tags.meta_rules()))
    return meta_cache


def meta_resolved(d, path):
    """what a property is for a path: its own value, the one of a folder around it, or the summary of a folder"""
    cache = meta_refresh()
    key = (d["id"], str(path))
    if key not in cache["resolved"]:
        if d["id"] not in cache["values"]:
            values = tags.meta_all(d["id"])
            cache["values"][d["id"]] = (values, sorted(values))
        values, keys = cache["values"][d["id"]]
        rules = cache["rules"]

        def virt(folder, is_self):  # a file gets nothing from the name of a level: only folders do
            return None if is_self and not Path(path).is_dir() else rule_value(rules, d, folder)

        cache["resolved"][key] = meta_resolve(values, keys, tag_key(path), lambda: Path(path).is_dir(), virt)
    return cache["resolved"][key]


def meta_formula(d, path, depth=0):
    """the text of a formula property for a path: the template with the variables of the item and the values of
    the other properties (a formula may use another one, down to a few levels)"""
    if depth > 4:
        return ""
    cache = meta_refresh()
    key = (d["id"], str(path))
    if depth == 0 and key in cache["computed"]:
        return cache["computed"][key]

    def var(name):
        found = file_var(path, name)
        if found is not None:
            return found
        other = next((o for o in cache["defs"] if o["id"] != d["id"] and o["name"].lower() == name.lower()), None)
        if other is None:
            return None
        if other["type"] == "formula":
            return meta_formula(other, path, depth + 1)
        return meta_resolved_text(other, meta_resolved(other, path))

    text = eval_formula(d["config"]["formula"], var)
    if depth == 0:
        cache["computed"][key] = text
    return text


def meta_cell(d, path):
    """the cell of a row: the own value as it is, an inherited one or a summary in weak text"""
    resolved = meta_resolved(d, path)
    text = meta_resolved_text(d, resolved)
    if not text:
        return
    if resolved[0] == "own":
        label(text)
    elif resolved[0] == "inherited":
        weak(text)
    else:
        weak(f"≈ {text}")


meta_cell_text = {}  # what is typed in the cell of a property column, by property and path
meta_cell_calendar = {}  # the cells of a date whose calendar is open, with the frames it was drawn
meta_cell_editing = set()  # the cells whose field has the focus: their text is not read again from the base


def meta_edit_cell(d, path):
    """the cell of a row with the editor of the type: a list as chips in the colors of its options, a checkbox, a field
    for a text, a number or a date. A formula and a long text are only shown."""
    kind = d["type"]
    if kind in ("longtext", "formula"):
        return meta_cell(d, path)
    resolved = meta_resolved(d, path)
    own = resolved[1] if resolved and resolved[0] == "own" else None
    if kind == "choice":
        return meta_choice_cell(d, path, resolved)
    if kind == "bool":
        shown = resolved is not None and resolved[0] != "summary" and resolved[1].strip() == "1"
        box = Bool(shown)
        checkbox(box, "")
        if box.value != shown:
            tags.set_meta_value(path, d["id"], "1" if box.value else "0")
        return
    stored = meta_editable(d, own) if own is not None else ""
    key = (d["id"], str(path))
    holder = meta_cell_text.get(key)
    if holder is None:
        holder = meta_cell_text[key] = Str(stored)
    if key not in meta_cell_editing:
        holder.value = stored
    hint = ""
    if resolved and resolved[0] != "own":
        hint = meta_resolved_text(d, resolved)
        hint = f"≈ {hint}" if resolved[0] == "summary" else hint
    answer = text_edit_singleline(holder, hint_text=hint, frame=False, desired_width=float("inf"))
    gained = answer.has_focus and key not in meta_cell_editing
    if answer.lost_focus:
        meta_cell_editing.discard(key)
        if holder.value != stored:
            typed = meta_typed(d, holder.value, own)
            if typed != own:
                tags.set_meta_value(path, d["id"], typed)
    elif answer.has_focus:
        meta_cell_editing.add(key)
    if kind == "date":
        # the calendar of the type under the cell: opened by a click in it, a day chosen is written at once
        if (gained or answer.clicked) and key not in meta_cell_calendar:
            meta_cell_calendar[key] = 0
        if key in meta_cell_calendar:
            config = d["config"]
            chosen, closed = date_picker_at(
                f"meta-cell {key}", answer.rect, holder.value, time=bool(config.get("time")), range=bool(config.get("range"))
            )
            if chosen is not None:
                holder.value = chosen
                typed = meta_typed(d, chosen, own)
                if typed != own:
                    tags.set_meta_value(path, d["id"], typed)
            # the press that gave the cell the focus is outside the calendar: it does not close it
            if closed and meta_cell_calendar[key] > 0:
                del meta_cell_calendar[key]
            elif key in meta_cell_calendar:
                meta_cell_calendar[key] += 1


def meta_choice_cell(d, path, resolved):
    """a list property in a cell: the editor of the properties pane, flat (a check box per option, a round for one
    choice: a click on the chosen one clears it)"""
    config = d["config"]
    options = config["options"]
    order = {o["id"]: i for i, o in enumerate(options)}
    if resolved is None:
        shown = []
    elif resolved[0] == "summary":
        shown = sorted({i for value in resolved[1] for i in decode_ids(value)}, key=lambda i: order.get(i, 0))
    else:
        shown = decode_ids(resolved[1])
    change = choice_edit(
        [dict(id=str(o["id"]), label=o["label"], color=o["color"] or None) for o in options],
        [str(i) for i in shown],
        multiple=config["multiple"],
        open=config["mode"] == "open",
        id=f"meta multi {d['id']} {path}",
        add_hint="Nouvelle valeur",
        flat=True,
        muted=not (resolved and resolved[0] == "own"),
    )
    if change is None:
        return
    if change[0] == "choose":
        ids = [int(i) for i in change[1]]
    elif change[0] == "add_option":
        ids = list(shown) if config["multiple"] else []
        option = tags.add_choice_option(d["id"], change[1])
        if option is not None:
            ids.append(option)
    else:
        ids = []
    ids.sort(key=lambda i: order.get(i, len(order)))
    tags.set_meta_value(path, d["id"], encode_ids(ids, config["multiple"]) or None)


def meta_column_title(d, reserved):
    return f"{d['name']} (propriété)" if d["name"] in reserved else d["name"]


def hide_new_properties():
    """a property never seen is hidden in the views (the ones that were shown stay): the settings icon of the
    header shows it"""
    new = [d for d in meta_refresh()["defs"] if d["id"] not in meta_seen]
    for d in new:
        if d["id"] not in meta_columns:
            for v, reserved in ((tree, TREE_COLUMNS), (files_list, LIST_COLUMNS)):
                title = meta_column_title(d, reserved)
                if title not in v.hidden_columns:
                    v.hidden_columns = v.hidden_columns + [title]
        meta_seen.append(d["id"])


def meta_extra_columns(reserved):
    """the columns of the properties, to add to extra_columns of a view"""
    hide_new_properties()
    columns = []
    for d in meta_refresh()["defs"]:
        title = f"{d['name']} (propriété)" if d["name"] in reserved else d["name"]
        if d["type"] == "formula":
            columns.append((title, 160, lambda p, d=d: label(meta_formula(d, p)), {"type": "text", "value": lambda p, d=d: meta_formula(d, p) or None, "icon": str(ICONS_DIR / "property.svg")}))
        else:
            columns.append(
                (
                    title,
                    130,
                    lambda p, d=d: meta_edit_cell(d, p),
                    {"type": META_COLUMN_TYPE[d["type"]], "value": lambda p, d=d: meta_resolved_value(d, meta_resolved(d, p)), "icon": str(ICONS_DIR / "property.svg")},
                )
            )
    return columns


def vues_selection():
    """the items selected in the .vues shown in the central view (none when another file or the folder is shown,
    and the ones that are gone)"""
    if not reading.value or vues_picked["owner"] != reading.value:
        return []
    return [p for p in vues_picked["paths"] if os.path.exists(p)]


def meta_target():
    """the item the pane is about: the one selected in the .vues shown or in the files, or the file shown, or the
    folder shown"""
    chosen = vues_selection()
    if len(chosen) == 1:
        return Path(chosen[0]), True
    if not chosen and len(picked) == 1:
        return Path(next(iter(picked))), True
    return (Path(reading.value) if reading.value else current()), False


def meta_editable(d, stored):
    """the text a value is edited as"""
    if stored is None:
        return ""
    return date_label(d, stored) if d["type"] == "date" else stored


def meta_typed(d, text, stored):
    """the stored value of what was typed: None when it is empty, `stored` when it is not (yet) a value of the type"""
    if not text.strip():
        return None
    if d["type"] == "number":
        try:
            n = float(text.strip().replace(",", "."))
        except ValueError:
            return stored
        return number_text(n) if n == n and abs(n) != float("inf") else stored
    if d["type"] == "date":
        return date_typed(d, text) or stored
    return text


META_SET_TYPES = {"text": "text", "longtext": "longtext", "number": "number", "date": "date", "bool": "bool", "choice": "choice", "formula": "readonly"}
meta_set = PropertySet()  # the look of the pane: by group or by name, the groups folded, the filter


def meta_property(d, path, stored):
    """the row of the property set for a property: its editor, its value, and what the item has without a value
    of its own (inherited from a folder, summary of a folder)"""
    kind = d["type"]
    config = d["config"]
    row = dict(id=str(d["id"]), name=d["name"], group=config["group"], description=d["description"], type=META_SET_TYPES[kind])
    if kind == "formula":
        row["value"] = meta_formula(d, path)
        return row
    if kind == "choice":
        row.update(
            options=[dict(id=str(o["id"]), label=o["label"], color=o["color"]) for o in config["options"]],
            multiple=config["multiple"],
            open=config["mode"] == "open",
            value=[str(i) for i in decode_ids(stored)] if stored else [],
        )
    elif kind == "bool":
        row["value"] = (stored == "1") if stored is not None else None
    else:
        row["value"] = meta_editable(d, stored) if stored is not None else None
        row["hint"] = {"date": "jj/mm/aaaa, demain, 12 mars…", "number": "nombre"}.get(kind, "")
        if kind == "number":
            row["unit"] = config["unit"]
        if kind == "date":
            row["time"] = bool(config.get("time"))
            row["range"] = bool(config.get("range"))
    if stored is None:
        resolved = meta_resolved(d, path)
        if resolved and resolved[0] == "inherited":
            row["note"] = f"↳ {meta_resolved_text(d, resolved)} · hérité de {Path(resolved[2]).name or resolved[2]}"
        elif resolved and resolved[0] == "summary":
            row["note"] = f"≈ {meta_resolved_text(d, resolved)} · résumé de {resolved[2]} élément(s)"
    return row


def meta_apply(change, defs, path, values):
    """what the person did in the property set goes to the base at once"""
    d = next((d for d in defs if str(d["id"]) == change[1]), None)
    if d is None:
        return
    action = change[0]
    if action == "clear":
        tags.set_meta_value(path, d["id"], None)
    elif action == "set":
        if d["type"] == "bool":
            tags.set_meta_value(path, d["id"], change[2])
        else:
            typed = meta_typed(d, change[2], values.get(d["id"]))
            if typed != values.get(d["id"]):
                tags.set_meta_value(path, d["id"], typed)
    elif action == "choose":
        ids = [int(i) for i in change[2]]
        tags.set_meta_value(path, d["id"], encode_ids(ids, d["config"]["multiple"]) or None)
    elif action == "add_option":
        option = tags.add_choice_option(d["id"], change[2])
        if option is not None:
            picked_ids = decode_ids(values[d["id"]]) if d["config"]["multiple"] and values.get(d["id"]) else []
            if option not in picked_ids:
                picked_ids = picked_ids + [option]
            tags.set_meta_value(path, d["id"], encode_ids(picked_ids, d["config"]["multiple"]))


def meta_panel():
    """the dock pane of the properties: for the selected item (or the folder shown), one editor per property"""
    path, is_selected = meta_target()
    defs = meta_refresh()["defs"]

    def head():
        strong(path.name or str(path))
        if not is_selected:
            weak("(dossier affiché)")

    horizontal(head)

    def buttons():
        if button_clicked("Gérer les propriétés…"):
            meta_open["manager"] = True
        if button_clicked("Règles d'indexation…"):
            open_meta_rules()

    horizontal(buttons)
    separator()
    if len(vues_selection()) > 1 or (not vues_selection() and len(picked) > 1):
        weak("Plusieurs éléments sélectionnés : choisis-en un seul pour éditer ses propriétés.")
        return
    if not defs:
        weak("Aucune propriété : crée-en une avec « Gérer les propriétés… ».")
        return
    values = tags.meta_values_of(path)
    changes = property_set(
        meta_set,
        [meta_property(d, path, values.get(d["id"])) for d in defs],
        key=str(path),
        default_group="Divers",
        grouped_label="Par groupe",
        alphabetical_label="A–Z",
        filter_hint="Filtrer",
        clear_tip="Effacer la valeur",
        add_hint="Ajouter une option",
        empty_text="Aucune propriété",
    )
    for change in changes:
        meta_apply(change, defs, path, values)


# the window that manages the definitions

mm = {"selected": 0, "loaded": 0, "options": {}, "confirm_option": 0, "confirm_frame": False, "grips": {}, "drag": 0, "confirm_property": False, "adding": False, "fresh": False}
mm_name, mm_desc, mm_unit, mm_formula, mm_group = Str(""), Str(""), Str(""), Str(""), Str("")
mm_new_name, mm_new_option = Str(""), Str("")
mm_new_type = Int(0)
mm_mode = Int(0)  # 0: closed list, 1: open list
mm_multiple = Bool(False)
mm_time, mm_range = Bool(False), Bool(False)  # a date: with a time of day, as a range
OPTION_GRAY = "#969696"


def meta_manager_load(d):
    """the fields take the values of the property chosen"""
    mm.update(loaded=d["id"], confirm_option=0, confirm_property=False, options={})
    mm_name.value, mm_desc.value = d["name"], d["description"]
    mm_unit.value, mm_formula.value = d["config"]["unit"], d["config"]["formula"]
    mm_group.value = d["config"]["group"]
    mm_mode.value = 1 if d["config"]["mode"] == "open" else 0
    mm_multiple.value = d["config"]["multiple"]
    mm_time.value, mm_range.value = d["config"]["time"], d["config"]["range"]
    mm_new_option.value = ""


def option_holders(option):
    """the text and the color pickers of an option, made when it first shows"""
    if option["id"] not in mm["options"]:
        color = RGB(*(c / 255 for c in hex_color(option["color"] or OPTION_GRAY)))
        mm["options"][option["id"]] = (Str(option["label"]), color, option["color"] or OPTION_GRAY)
    return mm["options"][option["id"]]


def meta_manager_options(d, draft):
    """the options of a list: color, name, number of items that hold it, order, delete, merge"""
    strong("Options")
    usage = {}
    for value in tags.meta_all(d["id"]).values():
        for i in decode_ids(value):
            usage[i] = usage.get(i, 0) + 1
    action = {"remove": 0, "merge": None}
    labels = [(o["id"], o["label"]) for o in draft["config"]["options"]]

    def rows():
        for option in list(draft["config"]["options"]):
            text, color, loaded_hex = option_holders(option)

            def row(option=option, text=text, color=color, loaded_hex=loaded_hex):
                used = usage.get(option["id"], 0)
                # the grip: the option follows the mouse to another place
                grip = interactive(lambda: weak("⋮⋮"), drag=True)
                mm["grips"][option["id"]] = grip.rect
                if grip.drag_started:
                    mm["drag"] = option["id"]
                if grip.dragged and mm["drag"] == option["id"]:
                    y = pointer_pos()[1]
                    ids = [o["id"] for o in draft["config"]["options"]]
                    near = min((i for i in ids if i in mm["grips"]), key=lambda i: abs((mm["grips"][i][1] + mm["grips"][i][3]) / 2 - y), default=option["id"])
                    cfg_move(draft["config"], option["id"], ids.index(near) - ids.index(option["id"]))
                if grip.drag_stopped:
                    mm["drag"] = 0
                color_edit_button_rgb(color)
                if to_hex(color) != loaded_hex:
                    option["color"] = to_hex(color)
                text_edit_singleline(text)
                if text.value.strip() and text.value.strip() != option["label"]:
                    cfg_rename(draft["config"], option["id"], text.value)  # refused when empty or taken
                weak(str(used))
                # the trash: a first click asks, a second one deletes
                armed = mm["confirm_option"] == option["id"]
                # no text: it would move the icon, the tip says what a second click does
                if image_button_clicked(
                    svg("trash"),
                    size=13,
                    tint=(230, 80, 80) if armed else icon_tint(),
                    frame=False,
                    tooltip=(f"Cliquer encore pour retirer de {used} élément(s) et supprimer" if used else "Cliquer encore pour supprimer")
                    if armed
                    else "Supprimer l'option",
                ):
                    if armed:
                        action["remove"] = option["id"]
                    else:
                        mm["confirm_option"] = option["id"]
                        mm["confirm_frame"] = True
                if not armed:
                    if len(labels) > 1:

                        def targets():
                            for other, name in labels:
                                if other != option["id"] and button_clicked(name):
                                    action["merge"] = (option["id"], other)

                        menu_button("Fusionner dans…", targets)

            horizontal(row)
        if not draft["config"]["options"]:
            weak("Aucune option")

    vertical(rows)

    def add():
        text_edit_singleline(mm_new_option, hint_text="Ajouter une option")
        if (button_clicked("Ajouter") or key_pressed("Enter", when_typing=True)) and mm_new_option.value.strip():
            if cfg_add(draft["config"], mm_new_option.value) is not None:
                mm_new_option.value = ""

    horizontal(add)
    # Escape takes the question of the trash back
    if mm["confirm_option"]:
        if mm["confirm_frame"]:
            mm["confirm_frame"] = False
        elif key_pressed("Escape", when_typing=True):
            mm["confirm_option"] = 0
    # what changes the values goes to the base at once, then the fields are read again
    if action["remove"]:
        tags.update_meta(draft)
        tags.remove_choice_option(d["id"], action["remove"])
        mm["loaded"] = 0
    elif action["merge"]:
        tags.update_meta(draft)
        tags.merge_choice_option(d["id"], *action["merge"])
        mm["loaded"] = 0


def meta_manager_fields(d, draft):
    def form():
        label("Nom")
        text_edit_singleline(mm_name)
        end_row()
        label("Type")
        label(META_LABELS[d["type"]])
        end_row()
        label("Groupe")
        text_edit_singleline(mm_group, hint_text="Divers")
        end_row()
        label("Description")
        text_edit_multiline(mm_desc)
        end_row()
        if d["type"] == "number":
            label("Unité")
            text_edit_singleline(mm_unit)
            end_row()
        if d["type"] == "formula":
            label("Formule")

            def formula():
                set_width(300)
                text_edit_multiline(mm_formula, hint_text="{filename} {Statut}")
                weak("{nom} : filename, stem, ext, parent, path, size, modified, ou une autre propriété. {nom:upper}, :lower, :title, :.2f, :03d.")

            vertical(formula)
            end_row()
        if d["type"] == "choice":
            label("Liste")

            def modes():
                set_width(300)
                radio_value(mm_mode, 0, "Fermée : seules les options ci-dessous")
                radio_value(mm_mode, 1, "Ouverte : une nouvelle valeur s'ajoute à la liste")
                checkbox(mm_multiple, "Plusieurs valeurs à la fois")

            vertical(modes)
            end_row()
        if d["type"] == "date":
            label("Date")

            def date_options():
                checkbox(mm_time, "Avec l'heure")
                checkbox(mm_range, "Plage : un début et une fin")

            vertical(date_options)
            end_row()

    grid("meta-fields", form, num_columns=2)
    draft["name"], draft["description"] = mm_name.value.strip(), mm_desc.value
    config = draft["config"]
    config["unit"], config["formula"] = mm_unit.value, mm_formula.value
    config["group"] = mm_group.value.strip()
    config["mode"], config["multiple"] = ("open" if mm_mode.value else "closed"), mm_multiple.value
    config["time"], config["range"] = mm_time.value, mm_range.value


def meta_manager_right(d):
    if d is None:
        weak("Choisis une propriété ou crées-en une.")
        return
    draft = json.loads(json.dumps(d))
    meta_manager_fields(d, draft)
    if d["type"] == "choice":
        add_space(6)
        meta_manager_options(d, draft)
    if mm["loaded"] != d["id"]:
        return  # an option was removed or merged: the fields are read again
    taken = any(o["id"] != d["id"] and o["name"].lower() == draft["name"].lower() for o in tags.meta_defs())
    if not draft["name"] or taken:
        colored_label((220, 90, 90), "Le nom est vide ou déjà pris : l'ancien est gardé.")
    elif draft != d:
        tags.update_meta(draft)
    add_space(8)

    def delete():
        if mm["confirm_property"]:
            label(f"Supprimer « {d['name']} » et ses {tags.meta_usage(d['id'])} valeur(s) ?")
            if button_clicked("Supprimer"):
                tags.delete_meta(d["id"])
                mm.update(selected=0, loaded=0, confirm_property=False)
            if button_clicked("Annuler"):
                mm["confirm_property"] = False
        elif button_clicked("Supprimer la propriété"):
            mm["confirm_property"] = True

    horizontal(delete)


mm_new_group, mm_new_desc = Str(""), Str("")
mm_win = SettingsWindow()


def meta_manager_new():
    """the panel of a new property: its name, type, group and description, then Créer"""
    strong("Nouvelle propriété")
    add_space(6)
    field_w = max(180, available_width() - 110)

    def form():
        label("Nom")
        text_edit_singleline(mm_new_name, request_focus=mm["fresh"], desired_width=field_w)
        end_row()
        label("Type")
        combo_box(mm_new_type, list(range(len(META_TYPES))), [name for _, name in META_TYPES], "Type")
        end_row()
        label("Groupe")
        text_edit_singleline(mm_new_group, hint_text="Divers", desired_width=field_w)
        end_row()
        label("Description")
        text_edit_multiline(mm_new_desc)
        end_row()

    grid("meta-new-fields", form, num_columns=2)
    mm["fresh"] = False
    name = mm_new_name.value.strip()
    taken = any(x["name"].lower() == name.lower() for x in tags.meta_defs())
    if name and taken:
        colored_label((220, 90, 90), "Une propriété porte déjà ce nom")
    add_space(8)

    def buttons():
        clicked = []
        add_enabled(bool(name) and not taken, lambda: clicked.append(button_clicked("Créer") or key_pressed("Enter", when_typing=True)))
        if clicked and clicked[0]:
            made = tags.create_meta(name, META_TYPES[mm_new_type.value][0])
            if made:
                d = tags.meta_def(made)
                d["config"]["group"] = mm_new_group.value.strip()
                d["description"] = mm_new_desc.value.strip()
                tags.update_meta(d)
                mm.update(selected=made, adding=False)
                mm_new_name.value = mm_new_group.value = mm_new_desc.value = ""
        if button_clicked("Annuler"):
            mm["adding"] = False

    horizontal(buttons)


def meta_manager():
    """the window of the properties: the list at the left (drag to reorder), the panel of the one chosen at the right"""
    defs = tags.meta_defs()
    ids = [x["id"] for x in defs]
    if mm["selected"] not in ids:
        mm["selected"] = ids[0] if ids else 0
    d = next((x for x in defs if x["id"] == mm["selected"]), None)
    if d is None:
        mm["loaded"] = 0
    elif mm["loaded"] != d["id"]:
        meta_manager_load(d)
    items = [dict(id=str(x["id"]), label=x["name"], hint=META_LABELS[x["type"]]) for x in defs]
    events = settings_window(
        mm_win,
        items,
        (lambda: meta_manager_new()) if mm["adding"] else (lambda: meta_manager_right(d)),
        selected=str(mm["selected"]),
        footer=lambda: weak(f"{len(defs)} propriété(s)"),
        title="Propriétés",
        subtitle="Un nom, un type et une description. Les valeurs se mettent sur les fichiers et dossiers depuis le panneau Propriétés.",
        list_title="Propriétés",
        add_label="Nouvelle propriété",
        empty_text="Aucune propriété",
        width=780,
        height=430,
        adding=mm["adding"],
        id="meta-manager",
        fill=dialog_fill(),
        rounding=app("dialog_rounding"),
        inner_margin=14,
    )
    for event in events:
        if event[0] == "select":
            mm.update(selected=int(event[1]), adding=False)
        elif event[0] == "move":
            tags.move_meta(ids[event[1]], event[2] - event[1])
        elif event[0] == "add":
            mm.update(adding=True, fresh=True)
        elif event[0] == "close":
            meta_open["manager"] = False


# the window of the rules of the indexation: a folder, and the pattern its sub-folders are read with

mr_root, mr_pattern, mr_name = Str(""), Str(""), Str("")
mr_rows = {}
mr = {"selected": 0, "adding": False, "confirm": False}
mr_win = SettingsWindow()
RULES_HELP = (
    "Sous un dossier, chaque niveau de sous-dossiers remplit une propriété : {project}/{entreprise}/{chapter}. "
    "Les valeurs se mettent sur les dossiers (leur contenu en hérite) à la fin d'une indexation ou avec « Appliquer ». "
    "Une valeur tapée à la main n'est jamais remplacée. * ignore un niveau ; un nom de dossier fixe (00 - DOE Livrés) ne s'applique qu'à ce dossier ; "
    "{nom!a|b} refuse les dossiers a et b ; [Statut=Terminé] après un niveau donne cette valeur à son dossier."
)


def open_meta_rules():
    mr_root.value = str(current())
    meta_open["rules"] = True


def rule_title(rule):
    return rule["name"].strip() or rule["pattern"]


def rule_check(pattern, names):
    levels = parse_pattern(pattern)
    if levels is None:
        colored_label((220, 90, 90), "Aucun {nom} dans le motif")
    else:
        missing = [n for n in pattern_names(levels) if n.lower() not in names]
        if missing:
            colored_label((220, 90, 90), f"Propriété inconnue : {', '.join(missing)}")


def meta_rules_detail(rules, names):
    if mr["adding"]:
        strong("Nouvelle règle")
        add_space(6)
        field_w = max(180, available_width() - 110)

        def form():
            label("Nom")
            text_edit_singleline(mr_name, hint_text="Facultatif", desired_width=field_w)
            end_row()
            label("Dossier")
            text_edit_singleline(mr_root, desired_width=field_w)
            end_row()
            label("Motif")
            text_edit_singleline(mr_pattern, hint_text="{project}/{entreprise}", desired_width=field_w)
            end_row()

        grid("rule-new", form, num_columns=2)
        if button_clicked("Dossier affiché"):
            mr_root.value = str(current())
        if mr_pattern.value.strip():
            rule_check(mr_pattern.value, names)
        add_space(8)

        def buttons():
            ok = bool(mr_root.value.strip()) and parse_pattern(mr_pattern.value) is not None
            clicked = []
            add_enabled(ok, lambda: clicked.append(button_clicked("Ajouter")))
            if clicked and clicked[0]:
                made = tags.add_meta_rule(Path(mr_root.value.strip()), mr_pattern.value)
                if made:
                    if mr_name.value.strip():
                        rule = next(r for r in tags.meta_rules() if r["id"] == made)
                        tags.update_meta_rule({**rule, "name": mr_name.value.strip()})
                    mr_name.value = mr_pattern.value = ""
                    mr.update(selected=made, adding=False)
            if button_clicked("Annuler"):
                mr["adding"] = False

        horizontal(buttons)
    else:
        rule = next((r for r in rules if r["id"] == mr["selected"]), None)
        if rule is None:
            weak("Choisis une règle ou crées-en une.")
        else:
            fields = mr_rows.setdefault(
                rule["id"],
                {"enabled": Bool(rule["enabled"]), "name": Str(rule["name"]), "root": Str(rule["root"]), "pattern": Str(rule["pattern"])},
            )
            checkbox(fields["enabled"], "Règle active")

            field_w = max(180, available_width() - 110)

            def form():
                label("Nom")
                text_edit_singleline(fields["name"], hint_text=rule["pattern"], desired_width=field_w)
                end_row()
                label("Dossier")
                text_edit_singleline(fields["root"], desired_width=field_w)
                end_row()
                label("Motif")
                text_edit_singleline(fields["pattern"], desired_width=field_w)
                end_row()

            grid("rule-edit", form, num_columns=2)
            rule_check(fields["pattern"].value, names)
            changed = {
                "id": rule["id"],
                "enabled": fields["enabled"].value,
                "name": fields["name"].value,
                "root": fields["root"].value,
                "pattern": fields["pattern"].value,
            }
            if changed != {**rule, "name": rule["name"]}:
                tags.update_meta_rule(changed)
            add_space(8)

            def delete():
                if mr["confirm"]:
                    label("Supprimer la règle et les valeurs qu'elle a mises ?")
                    if button_clicked("Supprimer"):
                        tags.delete_meta_rule(rule["id"])
                        mr_rows.pop(rule["id"], None)
                        mr.update(selected=0, confirm=False)
                    if button_clicked("Annuler"):
                        mr["confirm"] = False
                elif button_clicked("Supprimer la règle"):
                    mr["confirm"] = True

            horizontal(delete)
    add_space(10)
    collapsing("Syntaxe des motifs", lambda: weak(RULES_HELP))


def meta_rules_dialog():
    rules = tags.meta_rules()
    names = [d["name"].lower() for d in tags.meta_defs()]
    ids = [r["id"] for r in rules]
    if mr["selected"] not in ids and not mr["adding"]:
        mr["selected"] = ids[0] if ids else 0
    items = [dict(id=str(r["id"]), label=rule_title(r), hint="" if r["enabled"] else "désactivée") for r in rules]

    def apply_button():
        if button_clicked("Appliquer"):  # reads the folders already indexed again
            apply_meta_rules_notice()

    events = settings_window(
        mr_win,
        items,
        lambda: meta_rules_detail(rules, names),
        selected=str(mr["selected"]),
        footer=apply_button,
        title="Règles d'indexation",
        subtitle="Les dossiers d'une arborescence remplissent des propriétés.",
        list_title="Règles",
        add_label="Nouvelle règle",
        empty_text="Aucune règle",
        width=780,
        height=430,
        reorderable=False,
        adding=mr["adding"],
        id="meta-rules",
        fill=dialog_fill(),
        rounding=app("dialog_rounding"),
        inner_margin=14,
    )
    for event in events:
        if event[0] == "select":
            mr.update(selected=int(event[1]), adding=False, confirm=False)
        elif event[0] == "add":
            mr["adding"] = True
        elif event[0] == "close":
            meta_open["rules"] = False


def apply_meta_rules_notice():
    """applies the rules of the properties and says in the indexation history what they wrote"""
    if not tags.meta_rules():
        return
    written, unknown = tags.apply_meta_rules()
    text = f"{written} valeur(s) écrite(s)"
    if unknown:
        text += f" · propriété inconnue : {', '.join(unknown)}"
    index_history.append(("Règles des propriétés", text))
    del index_history[:-10]


PANES = {
    "Actions": zone_pane("dock", lambda: scroll_area_vertical(actions_panel)),
    "Preview": zone_pane("dock", lambda: scroll_area_vertical(preview)),
    "Tags": zone_pane("dock", lambda: scroll_area_vertical(tags_panel)),
    "Propriétés": zone_pane("dock", meta_panel),
    "Sommaire": zone_pane("dock", lambda: scroll_area_vertical(outline_panel)),
    "Recent": zone_pane("dock", lambda: scroll_area_vertical(recent_panel)),
    "Recherche": zone_pane("dock", lambda: scroll_area_vertical(find_panel)),
    "Dossiers surveillés": zone_pane("dock", lambda: scroll_area_vertical(watched_panel)),
    "Activités": zone_pane("dock", lambda: scroll_area_vertical(activity_panel)),
    "Indexation": zone_pane("dock", lambda: scroll_area_vertical(index_panel)),
    "Base SQL": zone_pane("dock", lambda: scroll_area_both(debug_panel)),
}
# the dock at the bottom, under the files
BOTTOM_PANES = {
    "Terminal": zone_pane("dock", shell_pane),
    "Python": zone_pane("dock", python_pane),
}
ALL_PANES = {**PANES, **BOTTOM_PANES}
central_ui = zone_pane("content", content, margin=8)

PANE_ICONS = {  # the icons of the tabs, the ones of finder-rs (dock.rs)
    "Actions": "panes", "Preview": "eye", "Tags": "tag", "Propriétés": "list", "Sommaire": "list", "Recent": "history", "Recherche": "search",
    "Dossiers surveillés": "eye", "Activités": "refresh", "Indexation": "search", "Base SQL": "list",
    "Terminal": "terminal", "Python": "terminal",
}


def dock_pane(title, ui=None):
    """a pane of the dock, closable, with the icon of its tab"""
    icon = PANE_ICONS.get(title)
    return DockPane(title, ui or ALL_PANES[title], closable=True, **({"icon": svg(icon)} if icon else {}))


def make_dock():
    """the dock of a window: its panes, in the first layout"""
    new = Dock(
        DockContainer(
            "horizontal",
            [
                DockContainer(
                    "vertical",
                    [
                        DockPane(CENTRAL, lambda: draw_tab(CENTRAL), hide_tab=True, central=True, label=lambda: tab_name(CENTRAL)),  # no tab while the files are alone
                        DockContainer(
                            "tabs",
                            [dock_pane(title, ui) for title, ui in BOTTOM_PANES.items()],
                        ),
                    ],
                ),
                DockContainer(
                    "vertical",
                    [dock_pane(title, ui) for title, ui in PANES.items() if title not in WATCH_PANES + JOB_PANES],
                ),
            ],
        ),
        id="inspector",
        **dock_options(),
    )
    if default_layout:
        new.load(default_layout)
    return new


def dock_options():
    return dict(
        tab_menu=tab_menu,
        tab_bar_height=TOP_H,
        tab_title_spacing=10,
        pane_stroke=app("edge"),
        active_tab_stroke=app("edge"),
        inactive_tab_stroke=app("edge"),
        resize_stroke=(
            1,
            (0, 0, 0, 0),
        ),  # the gap stays empty: no grey band, the panes still resize
    )


def make_files_dock():
    """the files alone, when the dock is hidden: a dock of one pane, so that it is painted like a pane of the dock"""
    return Dock(DockPane(CENTRAL, central_ui, hide_tab=True, central=True), id="files", **dock_options())


files_dock = None


default_layout = None
dock = make_dock()
default_layout = dock.save()
default_layout["shares"] = [4.0, 1.0]  # the files take most of the width
default_layout["children"][0]["shares"] = [3.0, 1.0]  # and most of the height, over the terminals
dock.load(default_layout)


# several windows. The state of a window is a set of variables of this module (PER_WINDOW): the window
# being drawn has its own in the module, the others wait in a dict. The windows of pyegui (Viewport) are
# drawn one after the other, so a secondary window puts its variables in the module for the time of its
# frame and gives the ones of the main window back. What the windows share: the tags, the theme, the look,
# the clipboard, the watcher of the disk and its activity.
PER_WINDOW = [
    "tag_filter", "tag_title", "tag_title_text", "tag_picker_open", "tag_edit", "tag_name", "tag_color", "tag_parent",
    "tags_query", "tag_query", "tag_index", "tag_picker_state",
    "find_name", "find_ext", "find_scope", "find_folders", "find_pages_min", "find_pages_max", "find_protect",
    "find_pdf_text", "find_auto", "find_state", *FIND_EXTRA,
    "history", "position", "selected", "picked", "anchor", "scroll_target", "view", "search", "show_sidebar",
    "bg_open", "focus_zone", "show_dock", "renaming",
    "integration_note", "new_name", "palette_open", "palette_query", "palette_index", "palette_pointer", "focus_outline",
    "reading", "reading_cache", "zoom_pick", "image_state", "pdf_reader", "pdf_query", "pdf_searched",
    "pdf_password", "pdf_dark", "pdf_continuous", "pdf_grid", "pdf_tool", "pdf_thumb_size", "pdf_preview",
    "tree", "files_list", "files_icons", "tree_menu", "shell", "python", "follow_folder", "shell_folder",
    "tag_tree", "pane_requests", "layout_requests", "transfer", "dock", "tab_state",
]

# What a tab of folder has of its own, inside a window: the folder and its history, the selection, the view, the
# search, the tag shown, the file read and the views of the files. The tab shown has its variables in the module,
# the others wait in tab_state["parked"] (the same way as the windows, see select_tab)
TAB_VARIABLES = [
    "history", "position", "selected", "picked", "anchor", "scroll_target", "view", "search", "tag_filter",
    "reading", "reading_cache", "zoom_pick", "image_state", "pdf_reader", "pdf_query", "pdf_searched",
    "pdf_password", "pdf_dark", "pdf_continuous", "pdf_grid", "pdf_tool", "pdf_thumb_size", "pdf_preview",
    "tree", "files_list", "files_icons", "tree_menu",
]


def make_window(folder):
    """the state of a new window, on a folder: the same definitions as the first one, above"""
    state = {
        "tag_filter": Int(0), "tag_title": {"id": 0, "fresh": False}, "tag_title_text": Str(""), "tag_picker_open": Bool(False),
        "tag_edit": {"id": 0, "loaded": 0}, "tag_name": Str(""), "tag_color": RGB(0.0, 0.0, 0.0),
        "tag_parent": Int(0), "tags_query": Str(""), "tag_query": Str(""), "tag_index": Int(0),
        "tag_picker_state": {"query": "", "pointer": None, "just_opened": False},
        "find_name": Str(""), "find_ext": Str(""), "find_scope": Int(0), "find_folders": Bool(True),
        "find_pages_min": Str(""), "find_pages_max": Str(""), "find_protect": Int(0), "find_pdf_text": Str(""),
        "find_auto": Bool(True),
        "find_kind": Int(0), "find_size_min": Str(""), "find_size_max": Str(""), "find_days": Str(""),
        "find_sort": Int(0), "find_desc": Bool(False), "find_needs_pw": Int(0), "find_error": Int(0),
        "find_no_copy": Bool(False), "find_no_print": Bool(False), "find_no_modify": Bool(False),
        "find_title": Str(""), "find_author": Str(""), "find_keywords": Str(""), "find_producer": Str(""),
        "find_version": Str(""), "find_created_days": Str(""),
        "find_state": {
            "applied": None, "typed": None, "changed_at": 0.0, "rows": [], "more": False,
            "index": None, "pin": None, "job": 0, "running": False,
        },
        "history": [folder], "position": Int(0), "selected": Str(""), "picked": set(), "anchor": Str(""),
        "scroll_target": Str(""), "view": Int(view.value), "search": Str(""),
        "show_sidebar": Bool(show_sidebar.value), "bg_open": Bool(False),
        "focus_zone": Str("content"), "show_dock": Bool(show_dock.value),
        "renaming": Str(""), "integration_note": Str(""), "new_name": Str(""),
        "palette_open": Bool(False), "palette_query": Str(""), "palette_index": Int(0),
        "palette_pointer": {"pos": None}, "focus_outline": {"zone": None, "since": 0.0},
        "reading": Str(""), "reading_cache": {"path": None, "text": ""}, "zoom_pick": Int(-1),
        "image_state": ImageView(), "pdf_reader": {"path": None, "doc": None, "view": None},
        "pdf_query": Str(""), "pdf_searched": [""], "pdf_password": Str(""), "pdf_dark": Bool(False),
        "pdf_continuous": Bool(True), "pdf_grid": Bool(False), "pdf_tool": Int(0), "pdf_thumb_size": Int(150),
        "pdf_preview": {"key": None, "doc": None},
        "tree": FileTreeView("tree", folder, watcher=watcher, activatable_dirs=True),
        "files_list": FileListView("list", folder, watcher=watcher, navigate=False),
        "files_icons": FileIconView("icons", folder, watcher=watcher, navigate=False),
        "tree_menu": {"paths": None},
        "shell": Terminal(cwd=str(folder), font=nerd_font(), light=terminal_colors()[0], dark=terminal_colors()[1]),
        "python": Terminal(
            cwd=str(folder), shell=newest_python(), args=["-q"], font=nerd_font(),
            light=terminal_colors()[0], dark=terminal_colors()[1],
        ),
        "follow_folder": Bool(True), "shell_folder": {"path": folder},
        "tag_tree": TagTreeView(),
        "pane_requests": [], "layout_requests": [], "transfer": FileTransfer(), "dock": make_dock(),
        "tab_state": {"current": CENTRAL, "parked": {}},
    }
    state["files_icons"].icon_size = files_icons.icon_size
    return state


def window_variables():
    return {name: globals()[name] for name in PER_WINDOW}


class FinderWindow:
    """a secondary window of the Finder: a Viewport of pyegui with the state of its own"""

    def __init__(self, folder):
        self.state = make_window(folder)
        self.viewport = Viewport(
            "Finder",
            self.draw,
            inner_width=1180,
            inner_height=720,
            fullsize_content=MACOS or CUSTOM_TITLEBAR,
            decorations=not CUSTOM_TITLEBAR,
        )

    def draw(self, ctx):
        main = window_variables()
        globals().update(self.state)
        try:
            window_frame(ctx)
        finally:
            self.state = window_variables()
            globals().update(main)


finder_windows = []

tab_state = {"current": CENTRAL, "parked": {}}  # the title of the tab whose variables are in the module; the others


def tab_variables():
    return {name: globals()[name] for name in TAB_VARIABLES}


def select_tab(title):
    """puts the variables of the tab `title` in the module; the ones that were there are parked"""
    current = tab_state["current"]
    parked = tab_state["parked"]
    if title == current or title not in parked:
        return
    parked[current] = tab_variables()
    globals().update(parked.pop(title))
    tab_state["current"] = title


def draw_tab(title):
    """the content of a tab of folder: it takes the variables of its folder, and draws the files"""
    select_tab(title)
    central_ui()


def sync_tabs():
    """forgets the tabs that were closed; the one shown is replaced by another if it was closed"""
    titles = dock.titles
    parked = tab_state["parked"]
    for title in [t for t in parked if t not in titles]:
        del parked[title]
    if tab_state["current"] not in titles and parked:
        select_tab(next((t for t in parked if t in titles), next(iter(parked))))


def new_target():
    """what a new tab or window opens: the selected folder (or the folder of the selected file), else the folder shown"""
    for path in chosen():
        return path if path.is_dir() else path.parent
    return current()


def tab_name(title):
    """what the tab shows: its folder, or its file in the viewer, as it is now"""
    if title == tab_state["current"]:
        path = Path(reading.value) if reading.value else current()
    else:
        tab = tab_state["parked"].get(title)
        if tab is None:
            return title
        path = Path(tab["reading"].value) if tab["reading"].value else tab["history"][tab["position"].value]
    return path.name or str(path)


def tab_folders():
    """the folder of each tab but the first one, by the title of the tab (what snapshot() keeps)"""
    folders = {t: tab["history"][tab["position"].value] for t, tab in tab_state["parked"].items() if t != CENTRAL}
    if tab_state["current"] != CENTRAL:
        folders[tab_state["current"]] = current()
    return {title: str(folder) for title, folder in folders.items() if title in dock.titles}


def make_tab(folder, title=None):
    """a tab of folder, parked: its pane, to give to the dock. The title is its identity (the dock keeps it in
    its layout), the name shown is read from the folder at each frame"""
    state = make_window(folder)
    count = tab_state.get("count", 0)
    if title is None:
        count += 1
        while f"tab {count}" in dock.titles or f"tab {count}" in tab_state["parked"]:
            count += 1
        title = f"tab {count}"
    elif title.removeprefix("tab ").isdigit():
        count = max(count, int(title.removeprefix("tab ")))
    tab_state["count"] = count
    tab_state["parked"][title] = {name: state[name] for name in TAB_VARIABLES}
    return DockPane(title, lambda title=title: draw_tab(title), closable=True, central=True, label=lambda title=title: tab_name(title))


def new_tab(folder=None):
    """a tab of folder in the tabs of the files, on the folder given, else the selected folder, else the one shown"""
    pane = make_tab(folder or new_target())
    show_dock.value = True  # the tabs are the ones of the dock
    dock.add_pane(pane)
    dock.set_active(pane.title)


def open_path_in_new_tab(path):
    """a folder opens in a new tab; a file the viewer shows opens in the viewer of a new tab, on the folder that
    holds it; any other file opens with its app, like the Open button"""
    if path.is_dir():
        new_tab(path)
        return
    if not path.exists():
        return
    if not viewable(path):
        open_file(str(path))
        tags.opened(path)
        return
    pane = make_tab(path.parent)
    tab_state["parked"][pane.title]["reading"].value = str(path)  # read by the viewer of the tab when it is shown
    watcher.watch(str(path))
    tags.opened(path)
    show_dock.value = True
    dock.add_pane(pane)
    dock.set_active(pane.title)


def open_in_new_tab():
    """a tab for each selected folder"""
    for folder in selected_folders():
        new_tab(folder)


def update_func(ctx):
    note_tick()
    if not started.value:
        context.append(ctx)
        restore(ctx.load_state())
        apply_style()
        started.value = True
    finder_windows[:] = [w for w in finder_windows if w.viewport.is_open]  # the ones the user closed
    if os.environ.get("FINDER_TAB2") and not tab_state.get("tested") and len(dock.titles) > 1 and started.value:
        tab_state["tested"] = True
        new_tab(Path(os.environ["FINDER_TAB2"]))  # for the checks with two tabs of folder
    if os.environ.get("FINDER_CHECK") and not tab_state.get("checked"):  # for the checks: FINDER_CHECK=pane|manager|rules|appearance|look
        tab_state["checked"] = True
        what = os.environ["FINDER_CHECK"]
        if what == "pane":
            show_pane("Propriétés")
        meta_open.update(manager=what == "manager", rules=what == "rules")
        bg_open.value = what in ("appearance", "look")
        if what == "look":  # a look that shows in every part, to check that the choices reach the window
            for look in looks:
                look.shell.update(background="none", tint="#5a1e3cff")
                look.regions["sidebar"]["sheet"] = "#c82828ff"
                look.regions["topbar"]["sheet"] = "#28a03cc8"
                look.regions["dock"]["sheet"] = "#3246c8ff"
                look.outline[0].r, look.outline[0].g, look.outline[0].b, look.outline[0].a = 1.0, 0.8, 0.0, 1.0
                look.outline_set[0] = True
                look.outline_width[0].value = 3.0
                look.text.r, look.text.g, look.text.b = unit((120, 255, 120))
                look.text_set = True
            font_sizes["ui"].value = 17.0
    collect_activity()
    apply_look()
    window_frame(ctx)
    ctx.save_state(snapshot())  # written to disk by pyegui, see persist_id below


def window_frame(ctx):
    """one frame of a window, the main one or another: the keys, the layout and the windows over it"""
    keyboard()
    action_keys()
    receive_drops()
    sync_tabs()
    open_requested_panes()  # before the dock is drawn
    follow_in_shell()
    layout()
    # the panel of the look, over the gear at the bottom right (the sidebar of the files has no part in it)
    window(
        "Apparence",
        background_window,
        open=bg_open,
        anchor="right_bottom",
        anchor_offset=(-12, -46),
        default_width=460,
        resizable=False,
        collapsible=False,
    )
    if renaming.value:
        rename_dialog()
    if delete_ask["paths"]:
        delete_dialog()
    if create_ask["file"]:
        create_dialog()
    if integration_note.value:
        integration_dialog()
    if index_ignore_open.value:
        index_ignore_dialog()
    if meta_open["manager"]:
        meta_manager()
    if meta_open["rules"]:
        meta_rules_dialog()
    if indexing.pop("apply_rules", False):  # the folders are known now: the rules read their names
        apply_meta_rules_notice()
    if palette_open.value:
        action_palette()
    if tag_picker_open.value:
        tag_picker()


def layout():
    """a sidebar along the whole height with its bars, then the body: a top bar, the dock (or the files alone) and a
    bottom bar, all drawn by macshell with the layout rules and the tokens of the style sheet (the gap, the margin,
    the outline and the rounding of each box, the sheets, the place of the window buttons)"""
    macshell(
        sidetopbar=sidebar_top,
        sidebody=in_zone("sidebar", lambda: scroll_area_vertical(sidebar_content)),
        sidebottombar=sidebar_bottom,
        bodytopbar=toolbar,
        bodybottombar=path_bar,
        dock=dock_or_files(),
        sidebar_shown=show_sidebar,
        sidebar_width=240,
        sidebar_min=200,
    )


def dock_or_files():
    """the dock of the panes, or the dock of the files alone when the dock is hidden"""
    global files_dock
    if not show_dock.value and files_dock is None:
        files_dock = make_files_dock()
    return dock if show_dock.value else files_dock


if __name__ == "__main__":
    if sys.platform == "win32":
        import ctypes

        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID(APP_USER_MODEL_ID)
    set_blue_folders(blue_folders.value)  # restore() changes it again when the user chose otherwise
    set_file_icon("vues", str(Path(__file__).parent / "app_icon" / "vues.svg"))  # the icon of the .vues files, instead of the generic one
    pyegui.preload_markdown_fonts()  # the fonts of the mermaid diagrams, loaded while the window opens
    run_native(
        "Finder",
        update_func,
        inner_width=1180,
        inner_height=720,
        backdrop=BACKDROP,
        chrome="custom",  # the window is drawn by macshell: its buttons, its bars
        fullsize_content=MACOS,
        icon_path=str(APP_ICON),
        persist_id=APP_USER_MODEL_ID,  # the window and the choices come back at the next run
    )
