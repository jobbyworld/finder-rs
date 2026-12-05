# Store: SQLite

**Status: specification of the reference store.** It is today's behaviour put behind
[the interface](interface.md); the first implementation must change nothing for the user. The schema and
the operations are the ones of [../finder-database.md](../finder-database.md).

## Capabilities

`Catalog`, `Tags`, `Favorites`, `MetaProperties`, `FileMetadata`, `Documents`, `Tasks`, `Query`, `Changes`.
`Content`: only a **small** one (a table of units with `LIKE` on folded text), for a few thousand notes;
the real content store is [Tantivy](tantivy.md) or the full text of a server engine.

## Where and how it opens

- File `tags.db` in the user data folder (`PYEGUI_FINDER_TAGS` overrides), `stores.toml` key `path`.
- `PRAGMA journal_mode = WAL`, `PRAGMA foreign_keys = ON`, `busy_timeout` 2 s on the UI side, 30 s for the
  indexing threads. One connection per thread; the UI never shares the writer's connection.
- Read only connections (`mode=ro`) for the "Base SQL" pane and the index search.
- `:memory:` for the tests.
- SQL driver: `rusqlite` (`bundled`, `functions`) in Rust; the Python side goes through the extension.

## Mapping

| Capability | Tables |
|---|---|
| Catalog | `files(path PK, name, parent, is_dir, size, modified, last_seen, last_full_scan, last_opened, open_count)` |
| Tags | `tags(id, name, color, parent_id, position)`, `items(path, tag_id)` |
| Favorites | `favorites` |
| MetaProperties | `meta_defs`, `meta_values(path, def_id, value, source)`, `meta_rules` |
| FileMetadata | `pdf_info` (kept, for the PDF extractor: the pane and `finder.py` read it) **and** the generic `file_fields(path, extractor, version, size, mtime, name, type, value)` with `PRIMARY KEY (path, extractor, name)` for every other extractor |
| Documents | `documents(path PK, type, confidence, pipeline, pipeline_version, size, mtime, reasons)` |
| Content | `units(id, path, kind, locator, title, text, folded, lang, size, mtime, extractor, version)`, index on `path`; no full text engine |
| Tasks | `tasks(id, path, text, done, due, start, locator, size, mtime, extractor, version)`, index on `due` |

Migration: `CREATE TABLE IF NOT EXISTS` for the new tables, and the existing `PRAGMA table_info` +
`ALTER TABLE ADD COLUMN` for the old ones. A `schema_version` row in a new `store_meta(key, value)` table
replaces the column sniffing from the first release of the interface on. **The two declarations of the
schema (Rust and Python) disappear**: only the Rust store declares it.

## Query

The reference **dialect**: the compiler of `vues_query.rs` as it is, moved behind `Dialect::Sqlite`.
`fold()` is a scalar function registered on the connection (`create_scalar_function`, deterministic) and the
`COLLATE NOCASE` index on `files(name)` stays. Everything is pushed down: the residual is empty except for
what the formula language cannot express in SQL.

## Changes

`version()` is `PRAGMA data_version` combined with the store's own counter (it does not move for the
connection that wrote, hence the counter, as `vuesbody.rs` does today).

## Specific points

- A path is a `TEXT` key: no limit, case-sensitive; Windows paths are lower-cased by `FileKey`.
- `INSERT OR REPLACE` / `OR IGNORE` and `last_insert_rowid()` are used inside the store only.
- The store is **single file, several processes**: the two Finders at once is the normal case.
- Backup: the file is copied while no writer is active (`VACUUM INTO` writes a consistent copy).

## Cost

+1.6 MiB with `bundled` (FTS5 included), measured in a test binary; already paid by `finder-rs`. The
`Content` capability could use an FTS5 table (`units_fts`) instead of `LIKE` at no extra size: to decide
when it is implemented (FTS5 has no French stemming by default; its `unicode61 remove_diacritics` tokenizer
does the folding).

## Limits (when to go elsewhere)

Past about a million `files` rows or a few hundred thousand content units, `LIKE` scans slow the panes
down; this is when `Content` goes to Tantivy and the catalog may go to a server. A network volume is not a
home for the file (WAL needs shared memory).
