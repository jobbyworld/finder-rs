# Store: Tantivy

**Status: specification.** A full text engine in a folder, no server. It is **not relational**: no foreign
keys, no joins, no transactions across documents. It implements the capabilities that are searches, and
nothing that has an identity or a tree.

## Capabilities

`Content`, `Tasks`, `FileMetadata` (typed fields, for search and sort only), `Documents`, `Query` (text and
typed filters), `Changes`.

**Not** `Catalog`, `Tags`, `Favorites`, `MetaProperties`: they are edited by the user, ordered, in a tree,
or referenced by id; they stay in a relational store ([SQLite](sqlite.md) or a server). A `stores.toml`
that gives them to Tantivy is refused at start.

## Where

A folder (`text-index/`) in the user data folder, `stores.toml` key `path`. Rebuildable from the files at
any time: deleting it loses nothing the user wrote. Several readers, one writer process; a second process
that wants to write waits on the writer lock (`Busy`), so only one application at a time indexes (the
other asks it, or just reads).

## Documents of the index

One Tantivy document per **unit** (a page, a section, a body, a symbol), plus one per **file** for its
fields (so a file with no content still has a document), all with `path`:

| Field | Type | Role |
|---|---|---|
| `path` | `STRING`, stored, fast | the `FileKey`; the term to delete by when the file changes |
| `doc` | `STRING`, fast | `file` or `unit`; `task` for a task |
| `kind` | `STRING`, fast | `Page`, `Section`, `Body`, `Symbol`, `Task`... |
| `locator` | `STRING`, stored | `p:12`, `h:Intro/Goals`, `l:10-42`, `s:Class.method` |
| `title` | `TEXT`, stored | the heading or the symbol name |
| `text` | `TEXT`, stored (for snippets) | the content, tokenizer `fr_fold` (below) |
| `text_exact` | `TEXT` without stemming | phrase and exact search |
| `lang` | `STRING`, fast | |
| `size`, `mtime` | `I64`, `F64` fast | the stamp: staleness is a term query on `path` |
| `extractor`, `version` | `STRING`, `U64` fast | |
| `under` | `STRING`, multi-valued, fast | the folders above `path` (one term each), so `inFolder` is a term |
| `f.<name>` | typed fast field (`TEXT` / `F64` / `I64` / `Bool` / `Date`) | the `FileMetadata` and business fields, **declared when an extractor registers its fields** (schema evolves by adding fields; a changed type is a new index) |
| `type`, `type_confidence` | `STRING` fast, `F64` fast | the `Documents` capability |
| `due`, `start`, `done` | `F64` fast, `Bool` fast | the tasks |

The tokenizer `fr_fold`: lower case, ASCII folding (accents), French stemming for `text`, none for
`text_exact`; other languages by `lang` when the pipeline knows it.

## Operations

- `put(key, stamp, extractor, units)`: `delete_term(path)` for that extractor's documents, then the
  `add_document`s. **Commit by batch** (every 500 files or 2 s, whichever comes first), not per file: until
  the commit the old state is what readers see, which matches "atomic for one file" at the granularity the
  UI needs.
- `is_current`: a term query on `path` + `extractor`, reading `size`, `mtime`, `version` of one stored
  document.
- `search(TextQuery)`: a boolean query (`text` or `text_exact` for `phrase`, `kind` filter, a term on
  `under`, a `keys` filter as a set of `path` terms, ranges on the fast fields); a snippet generator for the
  highlights. BM25 score, `limit` + 1 to tell `more`.
- `Query`: `plan` pushes down the terms, ranges and `inFolder` on typed fields and returns the rest
  (relations: tags, inherited meta properties, `file.links`) as **residual**, to be run on the catalog
  store; the application joins by key (see [interface.md](interface.md) section 4).
- `version()`: the **opstamp** of the last commit, read from the index meta; `wait` reloads the reader.

## Reader policy

`ReloadPolicy::OnCommitWithDelay` (the app reads a snapshot that is at most the delay old); a reader per
thread. A write by another process shows when its commit lands in the index directory.

## Cost

+4.3 MiB in a test binary (0.27 empty, 4.53 with Tantivy 0.22 and a schema, a writer and a query), the
heaviest of the stores; 5.9 MiB with SQLite beside it. Behind the feature `store-tantivy`.

## Limits and care

- The documents are **replaced, never edited**: a change of one field rewrites the file's documents.
- Deletes are logical until a segment merge: the merge policy is the default and a manual `garbage_collect`
  runs at idle.
- Size: the stored `text` is the main cost, about the size of the text itself; a setting `store_text = false`
  keeps the index only for finding files, with no snippet.
- A schema it cannot read (a future version) is not migrated: the folder is **rebuilt** from the files.
