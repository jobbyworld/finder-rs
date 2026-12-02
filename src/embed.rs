//! The sub documents of Obsidian (`![[note]]`, read only) and the view of the body of a note, see
//! `pyegui_core::embed` and `pyegui_core::note_view`: `VaultIndex`, `embeds_parse`, `wikilinks_parse`,
//! `note_extract`, `note_body` and `body_with_front`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pyegui_core::embed::{self, Piece};
use pyegui_core::markdown::MarkdownOptions;
use pyegui_core::note_view::{NoteBodyOptions, NoteBodyState};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

use crate::{current_ui, kwarg, UI};

/// The files of a vault by name, to find what a link or an embed of a note points at, as Obsidian does: the name
/// without folder, extension or case (and without accents), a folder allowed (``dossier/note``), the nearest to the
/// note when two files have one name. Create it once, outside the update function, and give it to `note_body`.
///
/// Args:
///     root (str | None): the folder of the vault, walked at once (the folders that start with a dot are
///         not). Without it the index is empty until `scan`
///
/// Attributes (read only):
///     root (str | None): the folder walked
///
///     is_vault (bool): the root has a ``.obsidian`` folder. A vault is walked down (16 folders, 20000 files); any
///         other folder is not: only its own files are indexed (give the folder of the note)
///
///     truncated (bool): the 20000 files were reached, some files are missing
///
///     generation (int): changes at each scan
///
/// Methods:
///     scan(root): walks a folder and builds the index again
///
///     refresh(min_interval=None): walks the root again (after a file was added, renamed or removed); with
///         ``min_interval`` (seconds) it does nothing if the last walk is more recent. Returns True if it walked
///         (what was resolved is read again only if the list of files changed)
///
///     resolve(name, from_path=None): the path of the file `name` points at, or None
///
///     files(): the paths of all the files
///
/// Example::
///
///     vault = VaultIndex("/Users/me/Vault")
///     vault.resolve("Mon projet", "/Users/me/Vault/Notes/a.md")
#[pyclass]
pub(crate) struct VaultIndex {
    index: embed::VaultIndex,
    states: HashMap<String, NoteBodyState>,
}

impl VaultIndex {
    /// The index of the core, for the functions of the other modules that read the vault
    pub(crate) fn core(&self) -> &embed::VaultIndex {
        &self.index
    }
}

#[pymethods]
impl VaultIndex {
    #[new]
    #[pyo3(signature = (root=None))]
    fn new(root: Option<&str>) -> Self {
        let index = match root {
            Some(r) => embed::VaultIndex::scan(Path::new(r)),
            None => embed::VaultIndex::new(),
        };
        VaultIndex { index, states: HashMap::new() }
    }

    fn scan(&mut self, root: &str) {
        self.index.set_root(Path::new(root));
        self.states.values_mut().for_each(|s| s.invalidate());
    }

    #[pyo3(signature = (min_interval=None))]
    fn refresh(&mut self, min_interval: Option<f64>) -> PyResult<bool> {
        let before = self.index.generation();
        let walked = match min_interval {
            Some(s) if s.is_finite() && s >= 0.0 => self.index.refresh_throttled(Duration::from_secs_f64(s)),
            Some(_) => return Err(PyValueError::new_err("min_interval must be a number of seconds, 0 or more")),
            None => {
                self.index.refresh();
                true
            }
        };
        if self.index.generation() != before {
            self.states.values_mut().for_each(|s| s.invalidate());
        }
        Ok(walked)
    }

    #[getter]
    fn truncated(&self) -> bool {
        self.index.truncated()
    }

    #[getter]
    fn is_vault(&self) -> bool {
        self.index.is_vault()
    }

    #[pyo3(signature = (name, from_path=None))]
    fn resolve(&self, name: &str, from_path: Option<&str>) -> Option<String> {
        self.index.resolve(name, from_path.map(Path::new)).map(|p| p.to_string_lossy().into_owned())
    }

    fn files(&self) -> Vec<String> {
        self.index.files().iter().map(|p| p.to_string_lossy().into_owned()).collect()
    }

    #[getter]
    fn root(&self) -> Option<String> {
        self.index.root().map(|p| p.to_string_lossy().into_owned())
    }

    #[getter]
    fn generation(&self) -> u64 {
        self.index.generation()
    }

    fn __len__(&self) -> usize {
        self.index.len()
    }
}

fn target_dict<'py>(py: Python<'py>, t: &embed::Target) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(py);
    d.set_item("name", &t.name)?;
    d.set_item("heading", &t.heading)?;
    d.set_item("block", &t.block)?;
    Ok(d)
}

/// Cuts the body of a note into pieces of markdown and embeds (``![[...]]``), in order. What is in a code block or in
/// inline code is not an embed.
///
/// Args:
///     text (str): the body (without the properties, see `frontmatter_split`)
///
/// Returns:
///     list[dict]: ``{"kind": "text", "text": str}`` for the markdown between the embeds, and ``{"kind": "embed",
///     "name": str, "heading": str | None, "block": str | None, "width": int | None, "height": int | None,
///     "alt": str | None, "start": int, "end": int}`` for an embed (``![[img.png|300]]`` has a width,
///     ``![[note#Title]]`` a heading, ``![[note#^id]]`` a block; ``start`` and ``end`` are byte offsets)
///
/// Example::
///
///     for piece in embeds_parse("Avant ![[Autre note#Intro]] après"):
///         print(piece["kind"], piece.get("name"))
#[pyfunction]
fn embeds_parse<'py>(py: Python<'py>, text: &str) -> PyResult<Bound<'py, PyList>> {
    let out = PyList::empty(py);
    for piece in embed::parse(text) {
        let d = PyDict::new(py);
        match piece {
            Piece::Text(t) => {
                d.set_item("kind", "text")?;
                d.set_item("text", t)?;
            }
            Piece::Embed(e) => {
                d.set_item("kind", "embed")?;
                d.set_item("name", &e.target.name)?;
                d.set_item("heading", &e.target.heading)?;
                d.set_item("block", &e.target.block)?;
                d.set_item("width", e.width)?;
                d.set_item("height", e.height)?;
                d.set_item("alt", &e.alt)?;
                d.set_item("start", e.range.0)?;
                d.set_item("end", e.range.1)?;
            }
        }
        out.append(d)?;
    }
    Ok(out)
}

/// The links ``[[note]]``, ``[[note|alias]]``, ``[[note#Title]]`` of a text, in order (not the embeds, not what is in
/// code).
///
/// Args:
///     text (str): the text of the note
///
/// Returns:
///     list[dict]: ``{"name": str, "heading": str | None, "block": str | None, "alias": str | None, "start": int,
///     "end": int}``
///
/// Example::
///
///     [l["name"] for l in wikilinks_parse(body)]
#[pyfunction]
fn wikilinks_parse<'py>(py: Python<'py>, text: &str) -> PyResult<Bound<'py, PyList>> {
    let out = PyList::empty(py);
    for l in embed::links(text) {
        let d = target_dict(py, &l.target)?;
        d.set_item("alias", &l.alias)?;
        d.set_item("start", l.range.0)?;
        d.set_item("end", l.range.1)?;
        out.append(d)?;
    }
    Ok(out)
}

/// A part of a note: a section (from a title to the next title of the same level or above, the title included) or a
/// block (the paragraph or the list item that ends with ``^id``). A title in a code block is not one.
///
/// Args:
///     text (str): the note (its properties are skipped)
///
/// Keyword args:
///     heading (str): the title looked for (case and accents do not count)
///
///     block (str): the id of the block, with or without the ``^``
///
/// Returns:
///     str | None: the text, the whole body when neither is given, None if it is not found
///
/// Example::
///
///     intro = note_extract(text, heading="Introduction")
#[pyfunction]
#[pyo3(signature = (text, **kwargs))]
fn note_extract(text: &str, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Option<String>> {
    let body = pyegui_core::frontmatter::split(text).body;
    if let Some(h) = kwarg::<String>(kwargs, "heading")? {
        return Ok(embed::section(body, &h));
    }
    if let Some(b) = kwarg::<String>(kwargs, "block")? {
        return Ok(embed::block(body, &b));
    }
    Ok(Some(body.to_owned()))
}

/// The name of a note to create from the target of a link (``Note``, ``dossier/Note``, ``Note.md``).
///
/// The characters a file name cannot have (``\\ : * ? " < > | # ^ [ ]``, control characters) are dropped, a space or a
/// dot at the end of a part too. A name that is empty or ``.md`` alone, with a part ``.`` or ``..``, or that Windows
/// reserves (CON, PRN, AUX, NUL, COM1-9, LPT1-9) is refused. The caller puts the folder under the vault, checks that
/// the file stays under it and never writes over a file.
///
/// Args:
///     name (str): the target of the link
///
/// Returns:
///     tuple[str | None, str] | None: ``(folder, file)``, the folder with ``/`` (None when there is none), the file
///     with its ``.md``; None when the name is refused
///
/// Example::
///
///     sanitize_note_name("Projets/Idée: 1")   # ("Projets", "Idée 1.md")
#[pyfunction]
fn sanitize_note_name(name: &str) -> Option<(Option<String>, String)> {
    embed::sanitize_note_name(name)
}

/// The text of a note with its body replaced: the properties of the original as they are (the line endings too)
/// followed by the new body. A note in CRLF stays in CRLF.
///
/// It writes nothing. The app that saves must keep the guards of the properties (read the file twice and write
/// nothing if the two reads differ, nothing if it reads empty, write through a temporary file next to the note, bind
/// the pending change to the path of its note), and do not write a body the person did not change.
///
/// Args:
///     original (str): the text of the note as it was read
///
///     new_body (str): the body as edited (what ``frontmatter_split(original)`` gave, edited)
///
/// Returns:
///     str: the text to save
///
/// Example::
///
///     props, body = frontmatter_split(text)
///     body_edit = Str(body)
///     # ... text_edit_multiline(body_edit) ...
///     text = body_with_front(text, body_edit.value)
#[pyfunction]
fn body_with_front(original: &str, new_body: &str) -> String {
    embed::body_with_front(original, new_body)
}

/// Draws the body of a note as Obsidian shows it, in read only: the markdown, the links ``[[...]]`` as links, and
/// each embed ``![[...]]`` in a box with a title that opens its source: a note (or a section ``![[note#Title]]``, or
/// a block ``![[note#^id]]``) drawn as markdown, with its own embeds up to a depth of 5 (a cycle gives a box
/// "Circular embed", a missing target a box "Not found"), an image (``![[img.png|300]]`` sets its width), a PDF as a
/// link to the file (it is not drawn), a ``.base`` as a box "Base: name" that holds its table (`base_view`, read only: no cell is edited in an embed; ``this`` in its formulas is the note).
///
/// It edits and writes nothing. Edit the body with a multiline field and write it with `body_with_front`.
///
/// Args:
///     index (VaultIndex): the files of the vault (keeps what was resolved between frames, per ``id``)
///
///     text (str): the text of the note (the whole file: the properties are not drawn)
///
///     path (str): the path of the note (the embeds are found from it, and its cycles)
///
/// Keyword args:
///     id (str): tells two bodies drawn with one index apart (default "body")
///
///     max_depth (int): how many notes can be embedded in one another (default 5)
///
///     refresh (float): seconds between two reads of the embedded files (default 1.0)
///
///     open_links (bool): default True: a link ``https://`` (a bare url too) is opened in the browser by the core and is NOT returned; False: it is returned once as ``("url", url, None)`` and the app opens it
///
///     max_image_width (int), max_width (float), mermaid_theme (str): as for `markdown`
///
///     number_headings (bool | dict), toc (bool | int), scroll_to (str): as for `markdown`. The headings are numbered and the
///         ``[TOC]`` made for the whole note, not for each piece between two embeds
///
///     base_label (str), missing_text (str), circular_text (str), too_deep_text (str): the texts, to translate
///
/// Returns:
///     list[tuple]: what was clicked in this frame: ``("open", path, anchor)`` (a note or a file to open: the title
///     of a box, a double click on a box, an image, a link ``[[...]]``; ``anchor`` is the title to go to, ``"^id"`` for
///     a block, None for none), ``("missing", name, anchor)`` (a link to a note that does not exist: ``name`` is
///     what to create) and ``("url", url, None)`` (a link ``https://``)
///
/// Example::
///
///     vault = VaultIndex(vault_dir)
///
///     def update_func(ctx):
///         for kind, target, anchor in note_body(vault, text, path):
///             if kind == "open":
///                 open_note(target, anchor)
#[pyfunction]
#[pyo3(signature = (index, text, path, **kwargs))]
unsafe fn note_body(py: Python<'_>, index: &Bound<'_, VaultIndex>, text: &str, path: &str, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyList>> {
    let ui = current_ui(&UI)?;
    let id = kwarg::<String>(kwargs, "id")?.unwrap_or_else(|| "body".to_owned());
    let mut o = NoteBodyOptions::new(id.clone());
    if let Some(d) = kwarg::<usize>(kwargs, "max_depth")? {
        o.max_depth = d;
    }
    if let Some(s) = kwarg::<f64>(kwargs, "refresh")? {
        if !s.is_finite() || s < 0.0 {
            return Err(PyValueError::new_err("refresh must be a number of seconds, 0 or more"));
        }
        o.refresh = Duration::from_secs_f64(s);
    }
    let (number_headings, toc, toc_depth) = crate::markdown::outline_kwargs(kwargs)?;
    o.markdown = MarkdownOptions {
        number_headings,
        toc,
        toc_depth,
        scroll_to: kwarg::<String>(kwargs, "scroll_to")?,
        max_image_width: kwarg::<usize>(kwargs, "max_image_width")?,
        max_width: kwarg::<f32>(kwargs, "max_width")?.filter(|w| *w > 0.0),
        mermaid_theme: kwarg::<String>(kwargs, "mermaid_theme")?,
        open_links: kwarg::<bool>(kwargs, "open_links")?.unwrap_or(true),
        id: format!("body-{id}"),
        ..MarkdownOptions::default()
    };
    macro_rules! label {
        ($field:ident) => {
            if let Some(t) = kwarg::<String>(kwargs, stringify!($field))? {
                o.$field = t;
            }
        };
    }
    label!(base_label);
    label!(missing_text);
    label!(circular_text);
    label!(too_deep_text);
    let output = {
        let mut guard = index.borrow_mut();
        let v = &mut *guard;
        let state = v.states.entry(id).or_default();
        pyegui_core::note_view::note_body(ui, state, text, &PathBuf::from(path), &v.index, &o)
    };
    let out = PyList::empty(py);
    for open in output.opens {
        let anchor = open.anchor();
        match open.path {
            Some(p) => out.append(("open", p.to_string_lossy().into_owned(), anchor))?,
            None => out.append(("missing", open.name, anchor))?,
        }
    }
    for url in output.urls {
        out.append(("url", url, py.None()))?;
    }
    Ok(out.unbind())
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<VaultIndex>()?;
    m.add_function(wrap_pyfunction!(embeds_parse, m)?)?;
    m.add_function(wrap_pyfunction!(wikilinks_parse, m)?)?;
    m.add_function(wrap_pyfunction!(note_extract, m)?)?;
    m.add_function(wrap_pyfunction!(body_with_front, m)?)?;
    m.add_function(wrap_pyfunction!(sanitize_note_name, m)?)?;
    m.add_function(wrap_pyfunction!(note_body, m)?)?;
    Ok(())
}
