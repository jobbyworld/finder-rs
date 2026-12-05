# Store: PostgreSQL

**Status: specification.** (The fifth store of the list was left blank in the request: PostgreSQL is
assumed, as it was named with the others. Change this file if it was something else.) A server engine with
the richest SQL of the three: native full text, `LISTEN/NOTIFY`, extensions for accents and fuzzy search.

## Capabilities

`Catalog`, `Tags`, `Favorites`, `MetaProperties`, `FileMetadata`, `Documents`, `Tasks`, `Query`, `Content`
(`tsvector`, good up to some millions of units; [Tantivy](tantivy.md) beyond or for snippets and ranking
quality), `Changes` (with `wait` through `LISTEN/NOTIFY`).

## Connection

`stores.toml`: `engine = "postgres"`, `url_env = "FINDER_PG_URL"`, optional `schema = "finder"`; password
from the environment or keyring. Driver: `postgres` crate (synchronous, with a small pool). Required
extensions, created if the role may, else reported as a problem at start: `unaccent`, `pg_trgm`
(optional: fuzzy names and indexed `LIKE '%x%'`). Client encoding UTF-8, `TimeZone = 'UTC'`.

## Mapping (differences with SQLite)

| Point | SQLite | PostgreSQL |
|---|---|---|
| Path as key | `TEXT PRIMARY KEY` | `TEXT PRIMARY KEY` (no length limit; a very long path only grows the index) |
| `INTEGER PRIMARY KEY` | rowid | `BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` |
| `REAL` dates | `REAL` | `DOUBLE PRECISION` (never `REAL`, which is 4 bytes) |
| Booleans | `INTEGER` 0/1 | `BOOLEAN`; the compiled SQL compares with `TRUE`/`FALSE`, and the store maps back to 0/1 for the shared `Value` |
| `meta_defs.config` | `TEXT` holding JSON | `JSONB` |
| Foreign keys | with the pragma | always |
| `INSERT OR REPLACE` / `OR IGNORE` | | `INSERT … ON CONFLICT (key) DO UPDATE` / `DO NOTHING` |
| `last_insert_rowid()` | | `INSERT … RETURNING id` |
| Migrations | `PRAGMA table_info` | `information_schema`, `store_meta.schema_version`; DDL is transactional, so a migration is all or nothing |

## Dialect (what changes in the compiled SQL)

| Function of the interface | PostgreSQL |
|---|---|
| placeholder | `$1, $2…` (numbered; the compiler counts) |
| `concat` | `a \|\| b` (a `NULL` makes the result `NULL`: wrapped in `COALESCE` where the SQLite text relied on it) |
| `contains(h, n)` | `strpos(h, n) > 0` |
| `starts_with` / `ends_with` | `starts_with(h, n)` / `right(h, length(n)) = n` |
| `like_ci` | `ILIKE` (a plain `LIKE` is case sensitive here, unlike SQLite: this is the main trap) |
| `fold(x)` | `lower(unaccent(x))`, with an expression index on the columns searched by the Index pane |
| `cast_real(e)` | `CAST(e AS DOUBLE PRECISION)`; a text that is not a number gives an **error**, not `0` like SQLite: the cast is guarded by a regex test (`CASE WHEN e ~ '^-?[0-9.]+$' THEN … END`) |
| `COALESCE`, `EXISTS`, `LIMIT n` | same |
| folder prefix | `path LIKE ? \|\| '%' ESCAPE '\'` with the text escaped by the store |
| `COLLATE NOCASE` index on `name` | `CREATE INDEX … ON files (lower(name))`, and the comparison is written `lower(name) = lower(?)` |

## Content

`units(…, tsv tsvector GENERATED ALWAYS AS (to_tsvector(cfg_of(lang), unaccent(title \|\| ' ' \|\| text))) STORED)`
with a `GIN` index; `search` uses `websearch_to_tsquery` (or `phraseto_tsquery` for a phrase) with
`ts_rank_cd`, `ts_headline` for the snippets. The configuration follows the unit's `lang` (`french`,
`english`, `simple` when unknown). `pg_trgm` GIN index on `files.name` for the substring search of the name
criterion.

## Changes

`version()` reads `store_meta.version` (incremented in the writing transaction); `wait` uses
`LISTEN finder_changes` and a `NOTIFY` sent at commit, so a second machine's view refreshes at once without
polling.

## Cost

+0.7 MiB in a test binary (`postgres` 0.19 with `NoTls`), the lightest of the stores. A connection over TLS
adds about 1 MiB. Behind the feature `store-postgres`.

## Specific points

- Same question as MariaDB for a **shared** catalog: `root` per machine, `FileKey = (root, path)`. Postgres
  is the first candidate for it (schemas, roles, row level security by `root` or by team).
- A role with a few rights is enough for the app: `CONNECT`, `USAGE` on the schema, `SELECT/INSERT/UPDATE/DELETE`
  on its tables; the extensions and the schema are created by an administrator once (`finder-store init
  postgres` prints the SQL).
- Read only access for the "Base SQL" pane: a second role, or `SET TRANSACTION READ ONLY` on its connection.
- Large imports (a first walk of a disk) use `COPY` instead of per row inserts; `record_batch` hides it.
