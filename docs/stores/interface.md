# The store interface

**Status: specification.** Signatures are written in Rust (the core is Rust); the Python side gets the same
operations through `pyegui` wrappers (`finder.py` has no store of its own any more once this exists).

## 1. Shared types

```rust
/// the stored form of a path: absolute, lower case on Windows (today `key` / `tag_key`). The key of everything.
pub struct FileKey(String);

pub enum Value {              // what a field holds; the same set as the meta properties
    Text(String), Number(f64), Bool(bool), Date(f64 /* unix seconds */),
    Choice(Vec<String>), List(Vec<String>), Json(String),
}

pub enum Provenance {         // who wrote a value
    User,
    Rule(i64),                          // a rule of meta_rules
    Extractor { id: String, version: u32 },
}

pub struct Stamp { pub size: i64, pub mtime: f64 }   // of the file a record was read from

pub type StoreResult<T> = Result<T, StoreError>;
pub enum StoreError { Unavailable(String), Busy, Conflict, Unsupported(Capability), Corrupt(String), Other(String) }
```

`Unavailable` (server down, folder not mounted) is a normal state: the app keeps working with the
capabilities that answer, and shows what is missing, like a disconnected network drive today.

## 2. Capabilities

```rust
pub enum Capability {
    Catalog,         // the files known, with name, parent, kind, size, dates; recents (last opened, count)
    Tags,            // the tree of tags and the tags put on files
    Favorites,       // the sidebar
    MetaProperties,  // definitions, values, rules (the properties of Obsidian)
    FileMetadata,    // typed fields read from a file: pages, author, front matter, business fields
    Documents,       // the type of a document (invoice, technical document) given by a pipeline
    Content,         // text units: pages, sections, bodies, symbols
    Tasks,           // actions with a date found in the content
    Query,           // answers a `.vues` or a search itself (see 4)
    Changes,         // tells the other processes what changed (see 5)
}

pub trait Store: Send + Sync {
    fn id(&self) -> &str;                       // the name in stores.toml
    fn capabilities(&self) -> &[Capability];
    fn health(&self) -> StoreResult<Health>;    // reachable, version, size, rows
    fn catalog(&self) -> Option<&dyn CatalogStore> { None }
    fn tags(&self) -> Option<&dyn TagStore> { None }
    fn favorites(&self) -> Option<&dyn FavoriteStore> { None }
    fn meta(&self) -> Option<&dyn MetaStore> { None }
    fn file_metadata(&self) -> Option<&dyn FileMetadataStore> { None }
    fn documents(&self) -> Option<&dyn DocumentStore> { None }
    fn content(&self) -> Option<&dyn ContentStore> { None }
    fn tasks(&self) -> Option<&dyn TaskStore> { None }
    fn query(&self) -> Option<&dyn QueryStore> { None }
    fn changes(&self) -> Option<&dyn ChangeFeed> { None }
}
```

A store returns `Some` exactly for the capabilities it declares. The application asks the `StoreSet`
(`set.catalog()`), never a store by engine name.

## 3. The contract of each capability

### Catalog

```rust
pub trait CatalogStore {
    /// the direct entries of a folder, recorded as navigation shows it; the ones gone are dropped
    fn record_folder(&self, folder: &FileKey, entries: &[Entry]) -> StoreResult<()>;
    /// a whole walk: entries by batches, with progress; `scan_id` lets the store drop what the walk did not see
    fn record_batch(&self, scan: ScanId, entries: &[Entry]) -> StoreResult<()>;
    fn finish_scan(&self, scan: ScanId, root: &FileKey) -> StoreResult<ScanReport>;
    fn forget(&self, keys: &[FileKey]) -> StoreResult<()>;
    fn get(&self, key: &FileKey) -> StoreResult<Option<Entry>>;
    fn children(&self, folder: &FileKey) -> StoreResult<Vec<Entry>>;
    fn opened(&self, key: &FileKey, at: f64) -> StoreResult<()>;            // last_opened, open_count
    fn recently_opened(&self, limit: usize) -> StoreResult<Vec<(FileKey, f64)>>;
    fn names_like(&self, name: &str, case_insensitive: bool) -> StoreResult<Vec<FileKey>>;  // the links of notes
}
pub struct Entry { pub key: FileKey, pub name: String, pub parent: FileKey, pub is_dir: bool,
                   pub size: Option<i64>, pub modified: Option<f64>, pub last_seen: f64 }
```

*Files alone* is this capability only: a store that has just `Catalog` (and `MetaProperties`) is a valid
store, and the lightest one.

### Tags, Favorites

Exactly the operations of `TagStore` of `finder-rs/src/tagstore.rs` (create, rename, recolor, move, delete,
tag / untag, effective tags with their origin, `tagged_with`, subtree, lineage, path parsing stays in the
core) and of the favorites (add, remove, order). Ids are the store's own (`i64`); a tree is never stored
twice.

### MetaProperties

Definitions (`name`, `type`, `description`, `config` as JSON, `position`), values per `(key, def)` with a
`source` (`Provenance`), and rules (`root`, `pattern`, `enabled`, `name`). A value on a folder holds for
what is under it (the closest folder wins, as `META_VALUE` of `vues_query.rs` does today): this
inheritance is part of the *contract*, a store implements it in its own way (a subquery in SQL, an
explicit path-prefix walk elsewhere).

### FileMetadata

Typed fields read from a file, by an extractor.

```rust
pub trait FileMetadataStore {
    fn put(&self, key: &FileKey, stamp: Stamp, extractor: &ExtractorRef, fields: &[Field]) -> StoreResult<()>;
    fn get(&self, key: &FileKey) -> StoreResult<Vec<Record>>;                  // all the extractors
    fn is_current(&self, key: &FileKey, stamp: Stamp, extractor: &ExtractorRef) -> StoreResult<bool>;
    fn stale(&self, root: &FileKey, extractor: &ExtractorRef, limit: usize) -> StoreResult<Vec<FileKey>>;
    fn drop_extractor(&self, extractor_id: &str) -> StoreResult<()>;           // an extractor removed or changed its fields
    fn fields(&self) -> StoreResult<Vec<FieldDef>>;                            // the fields known: name, type, extractor
}
pub struct Field { pub name: String, pub value: Value }   // names are namespaced: "pdf.pages", "front.title", "invoice.total"
```

`pdf_info` of today is the first extractor of this capability (`pdf.*` fields); the dedicated table is
kept by the SQLite store for compatibility (see [sqlite.md](sqlite.md)).

### Documents

```rust
pub trait DocumentStore {
    fn set_type(&self, key: &FileKey, stamp: Stamp, doc: &DocumentType) -> StoreResult<()>;  // "invoice", 0.93, by which pipeline
    fn type_of(&self, key: &FileKey) -> StoreResult<Option<DocumentType>>;
    fn by_type(&self, ty: &str, root: Option<&FileKey>, limit: usize) -> StoreResult<Vec<FileKey>>;
}
pub struct DocumentType { pub name: String, pub confidence: f32, pub pipeline: ExtractorRef, pub reasons: Vec<String> }
```

### Content

```rust
pub trait ContentStore {
    /// replaces all the units of a file (one call per file, atomic for that file)
    fn put(&self, key: &FileKey, stamp: Stamp, extractor: &ExtractorRef, units: &[Unit]) -> StoreResult<()>;
    fn remove(&self, key: &FileKey) -> StoreResult<()>;
    fn is_current(&self, key: &FileKey, stamp: Stamp, extractor: &ExtractorRef) -> StoreResult<bool>;
    fn search(&self, q: &TextQuery) -> StoreResult<Hits>;
}
pub struct Unit { pub kind: UnitKind, pub locator: Locator, pub title: Option<String>, pub text: String,
                  pub lang: Option<String> }
pub enum UnitKind { Page, Section, Body, Symbol, Comment, Cell }
pub enum Locator { Page(u32), Heading(Vec<String>), Lines(u32, u32), Symbol(String), Whole }
pub struct TextQuery { pub text: String, pub fold: bool /* case and accents */, pub phrase: bool,
                       pub kinds: Vec<UnitKind>, pub under: Option<FileKey>, pub keys: Option<Vec<FileKey>>,
                       pub limit: usize, pub snippets: bool }
pub struct Hits { pub hits: Vec<Hit>, pub more: bool }
pub struct Hit { pub key: FileKey, pub locator: Locator, pub score: f32, pub snippet: Option<String> }
```

A unit is the thing a result *points to*: a PDF page opens at that page, a markdown section scrolls to its
heading, a Python symbol opens at its line. `keys` restricts the search to files another store chose (the
join of the application, see 4).

### Tasks

```rust
pub trait TaskStore {
    fn put(&self, key: &FileKey, stamp: Stamp, extractor: &ExtractorRef, tasks: &[Task]) -> StoreResult<()>;
    fn list(&self, q: &TaskQuery) -> StoreResult<Vec<Task>>;
}
pub struct Task { pub text: String, pub done: bool, pub due: Option<f64>, pub start: Option<f64>,
                  pub locator: Locator, pub tags: Vec<String> }
pub struct TaskQuery { pub done: Option<bool>, pub due_before: Option<f64>, pub due_after: Option<f64>,
                       pub under: Option<FileKey>, pub text: Option<String>, pub limit: usize }
```

An *action / task with a date* is a markdown task (`- [ ] text 📅 2026-12-24`, `due::`, a `@due(...)`),
a Python `# TODO(date)`, or a field a pipeline found in a document ("payer avant le ..."). The pipelines
decide what is a task; the store keeps and answers.

## 4. Query: a `.vues` or a search across stores

A `.vues` target compiles today to SQL for SQLite. The target becomes a **portable query**:

```rust
pub struct Query { pub target: Target, pub filter: Expr /* base_expr */, pub sort: Vec<Sort>, pub limit: Option<usize> }

pub trait QueryStore {
    /// what part of the query this store can answer itself; the rest is the *residual*
    fn plan(&self, q: &Query) -> StoreResult<Plan>;
    fn run(&self, plan: &Plan) -> StoreResult<Rows>;
}
pub struct Plan { pub pushed: Expr, pub residual: Expr, /* private: the compiled form */ }
```

- A SQL store compiles `pushed` with a [`Dialect`](#dialects) (the same compiler for the three SQL
  engines, differences in a table of functions); the `residual` is what today's `Query::finish` evaluates
  in memory (it already exists in `vues_query.rs`).
- Tantivy compiles what it can (terms, ranges on typed fields, `inFolder`) and returns the rest as residual.
- The application **joins by key**: if the filter has a text part (`file.content.contains("x")`) and a
  catalog part (tags, meta properties), it runs the text part on the content store, gets a set of keys,
  and gives it to the catalog store as an `IN` list (or `keys` of `TextQuery` the other way), starting with
  the more selective side. Above a limit (10 000 keys) it asks the catalog first and sends the keys the
  other way. No store ever talks to another.

### Dialects

```rust
pub struct Dialect { /* an enum: Sqlite, MariaDb, Postgres */ }
impl Dialect {
    fn placeholder(&self, n: usize) -> String;               // ?  |  ?  |  $n
    fn concat(&self, parts: &[String]) -> String;            // a || b  |  CONCAT(a, b)  |  a || b
    fn contains(&self, hay: &str, needle: &str) -> String;   // instr(h, n) > 0  |  LOCATE  |  strpos
    fn starts_with / ends_with / like_ci / fold(&self, ..) -> String;  // see the matrix in each engine's file
    fn cast_real(&self, e: &str) -> String;
    fn limit(&self, n: usize) -> String;
}
```

Every function the compiler uses goes through the dialect; `vues_query.rs` has no raw `instr`, `substr(…,
-n)`, `||` or `LIKE` left. The test suite of `vues_query` runs once per dialect on the same fixtures.

## 5. Changes

```rust
pub trait ChangeFeed {
    /// grows when anything is written, by this or another process (replaces `PRAGMA data_version`)
    fn version(&self) -> StoreResult<u64>;
    /// optional: block up to `timeout` until `version` differs from `since`
    fn wait(&self, since: u64, timeout: Duration) -> StoreResult<u64> { /* default: poll */ }
}
```

The views (`vuesbody`, the tag tree, the lists) keep the last version they drew and redraw when it moves.
`Changes` is optional: a store without it is polled at the `note_refresh` rhythm.

## 6. Transactions and errors

- A call is **atomic** for what it names (a file's units, a folder's entries, a tag move). No cross-call
  transaction in the interface; the store batches internally (`record_batch`).
- `Busy`: retry later (the app never waits more than 2 s on its UI thread, as today).
- `Conflict`: the value moved under the caller (a note body rewritten from another place): the caller
  decides, the store never overwrites silently.

## 7. The StoreSet

```rust
pub struct StoreSet { /* stores by id, capability → store */ }
impl StoreSet {
    pub fn open(config: &StoresConfig) -> (StoreSet, Vec<StoreProblem>);   // never fails whole: a store that does not open is a problem
    pub fn catalog(&self) -> Option<&dyn CatalogStore>;  // and so on for each capability
    pub fn has(&self, c: Capability) -> bool;
}
```

The panes read `has(...)`: no `Content` → the "Contenu" criterion is not offered; no `Tasks` → no "Tâches"
pane; no `Documents` → no "Type de document" column. This is the runtime twin of the Cargo features.

## 8. Tests every store must pass

A shared **conformance suite** (`pyegui-stores/tests/conformance.rs`): the same cases for each store, each
one tagged with the capability it needs and skipped when the store does not declare it. Cases: the
inheritance of meta values under a folder; `record_folder` drops the vanished; `put` then `is_current` then a
changed stamp is stale; `search` with accents and case; `by_type`; `version` moves after a write from another
connection; the paths of Windows in lower case; a 100 000-entry batch. Engines needing a server run when
`FINDER_TEST_MARIADB_URL` / `FINDER_TEST_PG_URL` are set.
