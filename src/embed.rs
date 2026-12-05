//! The sub documents of Obsidian (`![[note]]`, read only) and the view of the body of a note, see
//! `pyegui_core::embed` and `pyegui_core::note_view`: `LinkIndex`, `link_pick`, `embeds_parse`, `wikilinks_parse`,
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

use crate::{current_ui, kwarg, run_nested_call, UI};

/// Where the links and the embeds of a note are resolved: it asks a function of the app, which answers from its own
/// database (the Finder reads the table ``files`` of its SQLite file; nothing walks the disk). Create it once, outside
/// the update function, and give it to `note_body`.
///
/// Args:
///     resolve (Callable[[str, str | None], str | None]): ``resolve(name, from_path)`` gives the path of the file a
///         link `name` of the note `from_path` points at, or None. The name is as written (``Note``, ``dossier/Note``,
///         ``photo.png``); `link_pick` ranks the candidates the way Obsidian does
///
/// Attributes (read only):
///     generation (int): changes at each `invalidate`
///
/// Methods:
///     resolve(name, from_path=None): the path of the file `name` points at, or None
///
///     invalidate(): the files changed: what was resolved is read again at the next frame
///
/// Example::
///
///     index = LinkIndex(lambda name, source: store.link(name, source))
///     index.resolve("Mon projet", "/Users/me/Notes/a.md")
#[pyclass]
pub(crate) struct LinkIndex {
    resolve: Py<PyAny>,
    generation: u64,
    states: HashMap<String, NoteBodyState>,
}

/// The index of the core that asks the function of the app
struct PyIndex<'a, 'py> {
    py: Python<'py>,
    resolve: &'a Py<PyAny>,
    generation: u64,
}

impl embed::LinkIndex for PyIndex<'_, '_> {
    fn resolve(&self, name: &str, from: Option<&Path>) -> Option<PathBuf> {
        let from = from.map(|p| p.to_string_lossy().into_owned());
        match self.resolve.call1(self.py, (name, from)) {
            Ok(found) => found.extract::<Option<String>>(self.py).ok().flatten().map(PathBuf::from),
            Err(error) => {
                error.print(self.py);
                None
            }
        }
    }

    fn generation(&self) -> u64 {
        self.generation
    }
}

#[pymethods]
impl LinkIndex {
    #[new]
    fn new(resolve: Py<PyAny>) -> Self {
        LinkIndex { resolve, generation: 1, states: HashMap::new() }
    }

    #[pyo3(signature = (name, from_path=None))]
    fn resolve(&self, py: Python<'_>, name: &str, from_path: Option<&str>) -> PyResult<Option<String>> {
        self.resolve.call1(py, (name, from_path))?.extract(py)
    }

    fn invalidate(&mut self) {
        self.generation += 1;
        self.states.values_mut().for_each(|s| s.invalidate());
    }

    #[getter]
    fn generation(&self) -> u64 {
        self.generation
    }
}

/// Of the candidates found for a link, the file it points at: the files whose name is `name` (a note also without its
/// ``.md``, case and accents do not count), or whose path ends with ``dossier/name``; of several, the nearest to the
/// note `from_path` (the most folders in common, then the shortest path). For the ``resolve`` function of a
/// `LinkIndex` that asks a database for the files of that name.
///
/// Args:
///     candidates (list[str]): the paths found
///
///     name (str): the target of the link
///
///     from_path (str | None): the note that holds the link
///
/// Returns:
///     str | None: the path, None if no candidate is that name
///
/// Example::
///
///     rows = db.execute("SELECT path FROM files WHERE name = ? COLLATE NOCASE", (name,))
///     link_pick([r[0] for r in rows], name, source)
#[pyfunction]
#[pyo3(signature = (candidates, name, from_path=None))]
fn link_pick(candidates: Vec<String>, name: &str, from_path: Option<&str>) -> Option<String> {
    let all: Vec<PathBuf> = candidates.into_iter().map(PathBuf::from).collect();
    embed::nearest(embed::candidates(all.iter(), name), from_path.map(Path::new)).map(|p| p.to_string_lossy().into_owned())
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
/// link to the file (it is not drawn), a ``.vues`` as a box "Vues: name" with a link to the file.
///
/// It edits and writes nothing. Edit the body with a multiline field and write it with `body_with_front`.
///
/// Args:
///     index (LinkIndex): finds the targets of the links and of the embeds (keeps what was resolved between frames, per ``id``)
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
///     max_image_width (int), max_width (float), align (str), mermaid_theme (str): as for `markdown`
///
///     heading_numbers (bool), fold_sections (bool): the headings numbered in the margin, their sections folded by a chevron; the
///     folded ones are kept under ``fold_key`` (default: ``path``). Default is False
///
///     vues_func (callable): draws a ``![[x.vues]]`` in its box: called as ``vues_func(path, section, height)`` (``section`` is the
///     view named after ``#``, or None; ``height`` is the one of the link, ``![[x.vues|400]]`` gives 400 points and
///     ``![[x.vues|auto]]`` gives 0, as tall as the content, None when the link says nothing) inside the box, like any
///     nested function; without it the box is empty
///
///     vues_label (str), missing_text (str), circular_text (str), too_deep_text (str): the texts, to translate
///
/// Returns:
///     list[tuple]: what was clicked in this frame: ``("open", path, anchor)`` (a note or a file to open: the title
///     of a box, a double click on a box, an image, a link ``[[...]]``; ``anchor`` is the title to go to, ``"^id"`` for
///     a block, None for none), ``("missing", name, anchor)`` (a link to a note that does not exist: ``name`` is
///     what to create) and ``("url", url, None)`` (a link ``https://``)
///
/// Example::
///
///     index = LinkIndex(lambda name, source: store.link(name, source))
///
///     def update_func(ctx):
///         for kind, target, anchor in note_body(index, text, path):
///             if kind == "open":
///                 open_note(target, anchor)
#[pyfunction]
#[pyo3(signature = (index, text, path, **kwargs))]
unsafe fn note_body(py: Python<'_>, index: &Bound<'_, LinkIndex>, text: &str, path: &str, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyList>> {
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
    o.markdown = MarkdownOptions {
        max_image_width: kwarg::<usize>(kwargs, "max_image_width")?,
        max_width: kwarg::<f32>(kwargs, "max_width")?.filter(|w| *w > 0.0),
        align: match kwarg::<String>(kwargs, "align")?.as_deref() {
            None | Some("left") => 0.0,
            Some("center") => 0.5,
            Some("right") => 1.0,
            Some(other) => return Err(PyValueError::new_err(format!("Unknown align '{other}', expected left, center or right"))),
        },
        heading_numbers: kwarg::<bool>(kwargs, "heading_numbers")?.unwrap_or(false),
        fold_sections: kwarg::<bool>(kwargs, "fold_sections")?.unwrap_or(false),
        fold_key: Some(kwarg::<String>(kwargs, "fold_key")?.unwrap_or_else(|| path.to_owned())),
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
    if let Some(func) = kwarg::<Py<PyAny>>(kwargs, "vues_func")? {
        let func = func.clone_ref(py);
        o.vues_renderer = Some(Box::new(move |ui, path, section, height| {
            Python::attach(|py| {
                let section: Option<String> = section.map(str::to_owned);
                // SAFETY: called while the ui is drawn by the GUI thread, like every nested function
                let _ = unsafe { run_nested_call(ui, func.bind(py), (path.to_string_lossy().into_owned(), section, height)) };
            });
        }));
    }
    label!(vues_label);
    label!(missing_text);
    label!(circular_text);
    label!(too_deep_text);
    let output = {
        let mut guard = index.borrow_mut();
        let LinkIndex { resolve, generation, states } = &mut *guard;
        let state = states.entry(id).or_default();
        let links = PyIndex { py, resolve, generation: *generation };
        pyegui_core::note_view::note_body(ui, state, text, &PathBuf::from(path), &links, &o)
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
    m.add_class::<LinkIndex>()?;
    m.add_function(wrap_pyfunction!(link_pick, m)?)?;
    m.add_function(wrap_pyfunction!(embeds_parse, m)?)?;
    m.add_function(wrap_pyfunction!(wikilinks_parse, m)?)?;
    m.add_function(wrap_pyfunction!(note_extract, m)?)?;
    m.add_function(wrap_pyfunction!(body_with_front, m)?)?;
    m.add_function(wrap_pyfunction!(sanitize_note_name, m)?)?;
    m.add_function(wrap_pyfunction!(note_body, m)?)?;
    Ok(())
}
