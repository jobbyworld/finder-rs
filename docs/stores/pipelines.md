# Extraction: from a file to records

**Status: specification.** The stores ([interface.md](interface.md)) keep records; the **pipelines** make
them. A store never opens a file.

## 1. Three kinds of work

| Kind | Reads | Emits | Capability that keeps it |
|---|---|---|---|
| **Metadata extractor** | a file | typed fields (`pdf.pages`, `pdf.author`, `front.title`, `front.tags`...) | `FileMetadata` |
| **Content extractor** | a file | units: pages, sections, a body, symbols, tasks | `Content`, `Tasks` |
| **Business pipeline** | the output of the extractors | a document type and business fields (`invoice.total`, `invoice.due`) | `Documents`, `FileMetadata` |

An extractor declares what it can read and what it produces; the driver chooses and runs them.

```rust
pub trait Extractor: Send + Sync {
    fn id(&self) -> &str;                    // "pdf-info", "markdown", "python"
    fn version(&self) -> u32;                // bumped when the output changes: everything it made becomes stale
    fn accepts(&self, file: &FileFacts) -> bool;           // by extension, then by a look at the first bytes
    fn cost(&self) -> Cost;                  // Cheap (a header) | Reads (the file) | Heavy (OCR, a model)
    fn extract(&self, file: &FileFacts, out: &mut Emit) -> Result<(), ExtractError>;
}
pub struct Emit { /* fields(...), units(...), tasks(...), document_type(...) */ }
```

## 2. The extractors of the first version

| Id | Reads | Fields | Units | Tasks |
|---|---|---|---|---|
| `pdf-info` | PDF (`finder_notes::pdf::info_of_path`, feature `pdf`) | `pdf.pages`, `pdf.title`, `pdf.author`, `pdf.subject`, `pdf.keywords`, `pdf.creator`, `pdf.producer`, `pdf.created`, `pdf.modified`, `pdf.version`, `pdf.encrypted`, the rights | none | none |
| `pdf-text` | PDF (`PdfDocument.text`) | none | one `Page` unit per page | none |
| `markdown` | `.md` | the front matter keys (`front.<key>`, typed by `.obsidian/types.json` like `frontmatter::PropType`), `md.words`, `md.headings`, `md.links` | `Section` per heading (`Locator::Heading`), `Body` for the whole | the tasks `- [ ]` with `📅`, `⏳`, `due::`, `@due()` |
| `python` | `.py` | `py.imports`, `py.lines` | `Symbol` per class and function (docstring and signature), `Comment` blocks | `# TODO`, `# FIXME` with an optional date |
| `plain` | `.txt`, `.log`, source files | `text.lines` | `Body` | none |

Rules for all of them: **bounded** (a size cap per file, a time cap per page, a unit cap, all in the
config); **deterministic** (the same bytes give the same records, so a re-read changes nothing); **no
network**; a failure is recorded as a field `<id>.error` with the message, with the stamp, so the file is
not read again every time (as `pdf_info.error` is today).

## 3. Business pipelines

A pipeline types a document and extracts the fields of its type. It is declared as data, not code, so
that a business can add its own:

```yaml
# pipelines/invoice.yml  (in the user data folder, or next to the .vues of a vault)
id: invoice
version: 3
needs: [pdf-text, pdf-info]          # the extractors it reads the output of
when:                                  # cheap gate, evaluated first
  ext: [pdf]
detect:                                # scores, summed; the type is given above `threshold`
  threshold: 0.6
  signals:
    - { text: "facture", weight: 0.35, where: page-1 }
    - { text: "n° de facture|invoice no", regex: true, weight: 0.3 }
    - { text: "tva|vat", weight: 0.15 }
    - { field: pdf.pages, max: 6, weight: 0.1 }
type: facture
fields:                                # each: how to find the value, its type, whether it is required
  invoice.number: { regex: "(?i)facture\\s*n[°o]\\s*[:#]?\\s*(\\S+)", type: text, required: true }
  invoice.date:   { after: "date( de facturation)?", type: date }
  invoice.total:  { regex: "(?i)total\\s*ttc\\s*:?\\s*([0-9 .,]+)\\s*€", type: number, normalize: decimal-fr }
  invoice.due:    { regex: "(?i)échéance\\s*:?\\s*(\\d{2}/\\d{2}/\\d{4})", type: date }
tasks:
  - { from: invoice.due, text: "Payer {invoice.number}", due: invoice.due }
```

Its output: a `DocumentType { name: "facture", confidence, pipeline: invoice@3, reasons }` for the
`Documents` capability, the `invoice.*` fields for `FileMetadata`, and the tasks it declares for `Tasks`
(an invoice with a due date becomes a task the "Tâches" pane lists).

A second example, a technical document, differs only in its signals and fields: `type: document-technique`,
signals on "spécification", "version", a table of revisions; fields `doc.reference`, `doc.version`,
`doc.status`, `doc.owner`.

**Kinds of rule** (the vocabulary stays small on purpose): `text` / `regex` on the text of a page or of the
whole, `after` (the value that follows a label), `field` (a field of another extractor), `where` (a page or
a unit kind), `normalize` (`decimal-fr`, `date-fr`, `trim`, `lower`), and a `script` rule reserved for later
(Python or Rust plugin) if the declarative form is not enough. A pipeline that does not parse is reported in
the Activités pane and ignored; it never stops the others.

## 4. The driver

```rust
pub struct Driver { /* the extractors, the pipelines, the StoreSet, a pool of workers */ }
impl Driver {
    pub fn plan(&self, root: &FileKey, what: Scope) -> Vec<Job>;   // the files whose records are not current
    pub fn run(&self, jobs: Vec<Job>, progress: &Progress);        // in order of cost: Cheap first
    pub fn on_change(&self, key: &FileKey);                        // from the FileWatcher: one file
}
```

- **What is stale**: `FileMetadata::stale` / `Content::is_current` against `(size, mtime)` and the
  extractor `version`. The catalog tells which files exist; the driver asks the stores which records are
  current. No separate "queue" table.
- **Order**: all the `Cheap` extractors over the whole folder first (the catalog and the page counts are
  there in seconds), then `Reads`, then `Heavy` only for what the user asked for (a folder marked "index
  the contents", or a pipeline's `when`).
- **Where it runs**: a thread pool of the application, low priority, cancellable, with the same
  `IndexProgress` the walk of the index has today. Never on the UI thread.
- **What is indexed** is a choice by folder, written in the same rules as the ignore file
  (`indexignore.rs`): `index: catalog | metadata | content | pipelines`, per folder, inherited. The
  default is `catalog` plus `metadata`, as today; `content` is opt-in because it is the expensive one.
- **Order of writing for one file**: content and fields first, document type and tasks last, so a reader
  never sees a type whose fields are missing. A file that changes is rewritten as a whole.
- **Removal**: a file that disappears has its records removed from every store at the next scan
  (`forget` on the catalog, `remove` on the content store...), by the same pass.

## 5. What a user sees

- the Index pane gains criteria that depend on the capabilities present: *contenu contient*, *type de
  document*, any field of `FileMetadata` (listed by `fields()`), *tâche à échéance avant*;
- the fields of the extractors are **columns and filters** of the `.vues` (`note.front.title`,
  `pdf.pages`, `invoice.total`), typed, like the meta properties; a field the user edits by hand becomes a
  meta property with `Provenance::User` (the extractor's value stays, the user's wins);
- a result of the content search opens the file at its locator (page, heading, line).

## 6. Open points

- how the user corrects a wrong type (a button "ce n'est pas une facture" writes a `User` document type
  that the pipeline will not overwrite);
- OCR for scanned PDFs (a `Heavy` extractor, not in the first version);
- the languages for the folding and the stemming of the content (French first, `lang` on a unit).
