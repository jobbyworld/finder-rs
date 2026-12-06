# Store: MariaDB

**Status: specification.** A server engine for a shared or large catalog. Same capabilities as
[SQLite](sqlite.md), with a real full text index for `Content`. Target: MariaDB 10.6 or later (also MySQL 8
for the parts that are common).

## Capabilities

`Catalog`, `Tags`, `Favorites`, `MetaProperties`, `FileMetadata`, `Documents`, `Tasks`, `Query`, `Content`
(with `FULLTEXT`; for a heavy use prefer [Tantivy](tantivy.md)), `Changes` (a counter, see below).

## Connection

`stores.toml`: `engine = "mariadb"`, `url_env = "FINDER_MARIADB_URL"` (`mysql://user@host/db`; the
password comes from the environment or the keyring, never from the file). Driver: `mysql` crate. A pool:
one connection for the UI thread (read, short timeout 2 s), a few for the indexing threads. Character set
`utf8mb4`, collation `utf8mb4_unicode_ci` on the tables (case and accents insensitive: it **is** the `fold`
of the other engines for comparisons and `LIKE`, so no function is registered).

Server settings the store sets on each connection: `sql_mode` adds `PIPES_AS_CONCAT` is **not** relied on
(the dialect writes `CONCAT`), `ANSI_QUOTES` off, `time_zone = '+00:00'`, `innodb_lock_wait_timeout = 2` for
the UI connection.

## Mapping (differences with SQLite)

| Point | SQLite | MariaDB |
|---|---|---|
| Path as key | `TEXT PRIMARY KEY` | a key of a `TEXT` is refused: `path TEXT NOT NULL` plus `path_hash BINARY(16)` (the first 16 bytes of the SHA-256 of the `FileKey`) as `PRIMARY KEY` or `UNIQUE`; every lookup is by hash then compared on `path` (a collision is a miss, never a wrong row) |
| `INTEGER PRIMARY KEY` | rowid | `BIGINT AUTO_INCREMENT PRIMARY KEY` |
| `REAL` dates | `REAL` | `DOUBLE` |
| Booleans | `INTEGER` 0/1 | `TINYINT(1)` |
| `meta_values.value` | `TEXT` | `MEDIUMTEXT` |
| Foreign keys, `ON DELETE CASCADE` | with the pragma | InnoDB, always |
| `INSERT OR REPLACE` / `OR IGNORE` | | `REPLACE INTO` / `INSERT IGNORE` (never `REPLACE` on a table with children: it deletes then inserts, so a tag would lose its `items`; tags use `INSERT … ON DUPLICATE KEY UPDATE`) |
| `last_insert_rowid()` | | `LAST_INSERT_ID()` |
| Migrations | `PRAGMA table_info` | `information_schema.columns`, `store_meta.schema_version` |

## Dialect (what changes in the compiled SQL)

| Function of the interface | MariaDB |
|---|---|
| placeholder | `?` |
| `concat` | `CONCAT(a, b)` (`\|\|` is an OR in the default mode: **never** emitted) |
| `contains(h, n)` | `LOCATE(n, h) > 0` |
| `starts_with` / `ends_with` | `LEFT(h, CHAR_LENGTH(n)) = n` / `RIGHT(h, CHAR_LENGTH(n)) = n` (not `substr` with a negative start) |
| `like_ci` | `LIKE` (the collation already ignores the case); `ESCAPE '\\'` written once |
| `fold(x)` | `x` (the collation folds); a comparison between two folded texts stays correct |
| `cast_real(e)` | `CAST(e AS DOUBLE)` (10.4.5+) |
| `COALESCE`, `EXISTS`, `LIMIT n` | same |
| folder prefix | `path LIKE CONCAT(?, '%') ESCAPE '\\'` |
| inheritance of a meta value under a folder | same correlated subquery, with `CHAR_LENGTH` for `length` (a byte length would be wrong for non ASCII paths) |

## Content

`units(…, text MEDIUMTEXT, FULLTEXT KEY units_text (title, text))`, queries in `MATCH … AGAINST (? IN BOOLEAN
MODE)`; a phrase is `"…"`. The default stop words and the minimum word length (`innodb_ft_min_token_size`,
3 by default) are set at the server: the store reads them and warns when a search term would be ignored.
No snippets from the engine: the store makes them from the stored text.

## Changes

A table `store_meta(key='version', value)` incremented by the writer in the same transaction as the write
(`UPDATE … SET value = value + 1`); `version()` reads it. No `wait`: polled at the refresh rhythm.

## Cost

+1.7 MiB in a test binary (`mysql` 25, `default-features = false, features = ["minimal"]`: no TLS, no
compression). A connection over TLS adds about 1 MiB. Behind the feature `store-mariadb`.

## Specific points

- **Several users**: `catalog` is the files *as seen by one machine*. A shared catalog needs a `root`
  column (the machine and its mount point) in `files`; a `FileKey` is then `(root, path)`. Without it a
  MariaDB store is for one machine, like SQLite. **To decide** before implementing.
- Paths and names with case-only differences are one row with the `unicode_ci` collation (two files `A.md`
  and `a.md` on a Linux disk): `path_hash` is computed on the exact path to keep both.
- Timeouts: a server that does not answer is `Unavailable`; the UI shows the capabilities of the other
  stores and a notice, and retries every 10 s.
