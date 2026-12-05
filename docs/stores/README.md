# Stores: where the Finder keeps what it knows

**Status: specification, nothing of this is implemented yet.** Today everything is in one SQLite file
(`tags.db`, see [../finder-database.md](../finder-database.md)) read and written by `finder-rs` and
`finder.py` with SQLite SQL. These files describe how to open that up: other engines (Tantivy, MariaDB,
PostgreSQL), and more kinds of knowledge (the content of the files, the metadata read from them, the
documents classified by business pipelines).

| File | What it specifies |
|---|---|
| [interface.md](interface.md) | the interface: capabilities, shared types, the contract of each capability |
| [pipelines.md](pipelines.md) | how metadata and content are extracted from files, and how a business pipeline types a document |
| [sqlite.md](sqlite.md) | the SQLite store (the reference one: today's behaviour) |
| [tantivy.md](tantivy.md) | the Tantivy store (full text and typed fields, no relations) |
| [mariadb.md](mariadb.md) | the MariaDB store |
| [postgres.md](postgres.md) | the PostgreSQL store |

## The idea in five lines

1. A **store** is an engine that keeps some of the knowledge about files. It declares the
   **capabilities** it implements; it may implement all of them or only a few.
2. The capabilities are, from the poorest to the richest: **catalog** (the files, tags, favorites,
   meta properties), **file metadata** (page count, author, front matter...), **content** (pages, bodies,
   sections, tasks), **query** (answer a `.vues` or a search).
3. The **key** of everything is the *stored form of the path* (the `tag_key` / `key` of today: absolute,
   lower case on Windows). Stores never join each other; the application joins by key.
4. A **StoreSet** routes each capability to a store: SQLite for the catalog and the tags, Tantivy for the
   content, for instance. A capability nobody implements is simply absent (its panes and columns are not
   shown), like the Cargo features `pdf` and `terminal`.
5. **Extraction** is not in the stores: pipelines read the files and *emit records*; the stores keep
   them. A store never opens a PDF.

## What the five wishes become

| Wish | Capability | Kept by (default) |
|---|---|---|
| Index of the files alone, with meta properties added | `catalog`, `meta-properties` | SQLite |
| Index of the contents (PDF, markdown, Python) | `content` | Tantivy, or the SQL full text of MariaDB / PostgreSQL |
| Index of metadata (pages, author, front matter) | `file-metadata` | SQLite (as today `pdf_info`), or any SQL store |
| Index of content units (a page, the body of a note, an action with a date) | `content`, `tasks` | Tantivy / SQL |
| Metadata extracted by business pipelines (an invoice, a technical document) | `file-metadata` (typed fields) + `documents` (the type) | any store that has `file-metadata` |

## Configuration (target)

One file in the user data folder (next to `tags.db`), `stores.toml`; absent, the Finder behaves as today:

```toml
[store.main]            # the default store: today's tags.db
engine = "sqlite"
path = "~/Library/Application Support/Finder/tags.db"
use = ["catalog", "tags", "favorites", "meta-properties", "file-metadata"]

[store.text]
engine = "tantivy"
path = "~/Library/Application Support/Finder/text-index"
use = ["content", "tasks", "query-text"]

[store.team]            # a shared server, secrets never in this file
engine = "postgres"
url_env = "FINDER_PG_URL"
use = ["catalog", "file-metadata", "documents"]
```

Rules: a capability appears in at most one `use` (two stores for the same capability is an error at
start, not a merge). Passwords come from an environment variable or the system keyring, never from the file.

## Cost of the engines (measured, December 2026)

A small test binary per engine (open a base, run a search), `lto = "fat"`, `codegen-units = 1`, stripped, macOS x86_64.
The empty binary is 0.27 MiB; the cost is the difference. Without TLS (a server reached over TLS adds about 1 MiB,
`rustls` + `ring`, measured on `ureq`).

| Engine (crate) | Binary | Cost | Notes |
|---|---|---|---|
| SQLite (`rusqlite`, `bundled`) | 1.90 MiB | **+1.6 MiB** | the engine itself, FTS5 included; already in `finder-rs` |
| PostgreSQL (`postgres` 0.19) | 0.93 MiB | **+0.7 MiB** | light client |
| MariaDB (`mysql` 25, `minimal`) | 1.99 MiB | **+1.7 MiB** | no TLS, no compression |
| Tantivy 0.22 | 4.53 MiB | **+4.3 MiB** | tokenizers and stemmers; the only heavy one |
| SQLite + Tantivy | 6.15 MiB | **+5.9 MiB** | the likely pair: catalog in SQLite, content in Tantivy |

What it means:

- The catalog, the favorites, the meta properties and the file metadata cost **nothing but the driver**: the
  SQL on top of it is application code, a few hundred KiB at most. The two server drivers together are under
  3 MiB.
- Only Tantivy matters: about 4 MiB, 12 % of a full `finder-rs` (35.7 MiB with the `dist` profile).
- These are minima. The real cost adds the extractors, the pipelines and the driver of the indexing (the
  PDF text goes through `craft-pdf`, already paid by the feature `pdf`).

### Cargo features (target)

Same logic as `pdf`, `terminal`, `mermaid`: a feature is compiled or not, a store is configured or not.

| Feature | Brings | Implies |
|---|---|---|
| `stores` | the interface, the `StoreSet`, `stores.toml`, the conformance suite | |
| `store-sqlite` | the SQLite store (default) | `stores` |
| `store-tantivy` | the Tantivy store | `stores`, `content` |
| `store-postgres` | the PostgreSQL store | `stores` |
| `store-mariadb` | the MariaDB store | `stores` |
| `content` | the content extractors and the driver of the indexing, the capabilities `Content` and `Tasks` | `stores` |
| `pipelines` | the business pipelines (YAML), the capability `Documents` | `content` |

Without `content` there is no "Contenu" pane or criterion, no tasks; without `pipelines` no "Type de
document". `finder-rs --no-default-features` stays the smallest build (20.6 MiB measured, `dist` profile).
The size of each feature is measured before it is decided, as for the others; the numbers above are the first
ones, the extractors and pipelines are still to measure once they exist.

## Principles

- **The files stay the truth.** A store is a cache of what can be read from the files, except for what the
  user *adds* (tags, meta properties set by hand, favorites): those are the only data that cannot be
  rebuilt, so their store is the one to back up.
- **Provenance on every value**: `user`, `rule:<id>`, `extractor:<id>@<version>`. What a pipeline wrote is
  rewritten when the file or the extractor changes; what the user wrote is never touched by a pipeline.
- **Staleness is explicit**: a record of extracted data carries the `(size, mtime)` of the file it was
  read from and the version of the extractor; any other value means "read again".
- **One writer per kind of data at a time**, many readers; the engine's own concurrency does the rest.
- **No store-specific type crosses the interface.** Rows, cursors and connections stay inside the store.
