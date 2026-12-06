pyegui
======

.. note::

   This repository is a **personal fork** of
   `gachilord/pyegui <https://github.com/gachilord/pyegui>`__, maintained for
   my own use and experiments. It is not published to PyPI and no support is
   provided. Wheels (Windows and macOS only) are attached to the
   `GitHub Releases <https://github.com/jobbyworld/finder-rs/releases/latest>`__;
   for the official package, use the upstream project.

**pyegui** is a native extenstion for Python that provides bindings for
Rust immediate mode GUI library
`egui <https://github.com/emilk/egui>`__.

Example
-------

.. code:: python

   from pyegui import *

   name = Str("Van")
   age = Int(24)

   def update_func(ctx):
     heading("My egui Application")
     text_edit_singleline(name, hint_text="Your name")
     slider_int(age, 0, 150, "age")

     if button_clicked("Increment"):
       age.value += 1

     heading(f"Hello '{name.value}', age {age.value}")
     image("file://image.png", max_width=350, max_height=250)

   run_native("My pyegui Application", update_func)

|example 1| |example 2|

Features
--------

**pyegui** tries to be as close as possible to the original egui API,
but with the focus on simplicity and usability. Callbacks were removed
where possible to accomplish more smooth expirience in Python.

- Light and Dark themes(defaults to the system's)
- Built-in latin and cyrillic alphabets. You can load any font you want
  with ``ctx.set_font`` function
- Images(png and jpeg)
- Date picker
- RBG color picker
- Text fields, radio buttons, buttons, code, progress bar etc.
- Side, top and bottom panels, windows, modals, menus, tooltips and grids
- Tables, tree views, plots and markdown
- Markdown with mermaid diagrams: flowcharts, sequence, class, state, ER, pie, gantt and more
- Docking tabs that can be resized, rearranged and styled, with widgets in their tab bars
- Custom styles: colors, rounding, shadows, styled buttons and frames
- Glass style with native backdrop effects (Mica and Acrylic on Windows, Liquid Glass on macOS)
- No dependencies which destroy you project when you distribute it. Just
  pure giant Rust binary

Full list of implemented features is available
`here <https://github.com/GachiLord/pyegui/blob/main/TODO.md>`__

Install
-------

This fork only builds wheels for Windows and macOS (not on PyPI).
On other platforms you must build from source. In this case you'll need Rust compiler
and `maturin <https://github.com/PyO3/maturin>`__

Install a wheel: download the one for your system and Python version from the
`latest release <https://github.com/jobbyworld/finder-rs/releases/latest>`__, then

.. code:: bash

   pip install path/to/pyegui-*.whl

``pip`` also takes the URL of a wheel copied from the release page:

.. code:: bash

   pip install https://github.com/jobbyworld/finder-rs/releases/download/v0.6.0/<wheel file name>

Install from source:

.. code:: bash

   git clone git@github.com:jobbyworld/finder-rs.git
   pip install <path to finder-rs>

Build with all or some of the features
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Parts of the framework are Cargo features, so that a smaller executable can leave out what it does not
use. The same five features exist for the Python extension (``pyegui``) and for the Rust Finder (``finder-rs``);
all of them are on by default.

.. list-table::
   :header-rows: 1

   * - Feature
     - What it brings
     - Without it
   * - ``pdf``
     - PDF reader, viewer, thumbnails, ``pdf_info`` and ``markdown_to_pdf`` (the biggest: about 12 MiB)
     - the Python names ``PdfDocument``, ``PdfView``, ``pdf_view``, ``pdf_thumbnail``, ``pdf_info`` and
       ``markdown_to_pdf`` do not exist; ``finder-rs`` opens a PDF with the system
   * - ``mermaid``
     - the ``mermaid`` diagrams of the markdown (about 3 MiB)
     - a ```mermaid`` block stays a code block
   * - ``terminal``
     - ``Terminal`` and ``terminal``: a shell in a pseudo terminal (about 0.3 MiB)
     - no Terminal and Python panes in the Finders
   * - ``wgpu``
     - the GPU renderer (Metal, Vulkan, DirectX 12; about 3 MiB)
     - the window is drawn with OpenGL
   * - ``http-images``
     - images shown from an ``http(s)`` url (about 1 MiB)
     - only local images

The Python extension, all features (what ``pip install`` does):

.. code:: bash

   maturin develop --release                                      # into the current virtual environment
   maturin build --release                                        # a wheel, in target/wheels

Only some of them (``--no-default-features`` drops all, ``--features`` puts back the ones listed, comma separated):

.. code:: bash

   maturin develop --release --no-default-features                # the smallest
   maturin develop --release --no-default-features --features pdf # only the PDF
   maturin develop --release --features terminal                  # the default ones (the whole list is in Cargo.toml)

The Rust Finder (a native binary, no Python), with the profile ``dist`` (fat LTO, one codegen unit, stripped):

.. code:: bash

   cargo build --profile dist -p finder-rs                                   # all the features
   cargo build --profile dist -p finder-rs --no-default-features             # the smallest
   cargo build --profile dist -p finder-rs --no-default-features --features pdf,terminal
   cargo build --profile small -p finder-rs                                  # opt-level "s": smaller, a little slower

The binary is ``target/dist/finder`` (``target/small/finder``). Measured on macOS, stripped:

====================================  =========
Build of ``finder-rs``                Size
====================================  =========
all the features, ``dist``            35.7 MiB
all the features, ``small``           27.3 MiB
``--no-default-features``, ``dist``   20.6 MiB
====================================  =========

``examples/finder.py`` adapts itself to an extension built without ``pdf`` or ``terminal`` (it tests
``HAS_PDF`` and ``HAS_TERMINAL``). Check what a build has with:

.. code:: bash

   python -c "import pyegui; print(hasattr(pyegui, 'PdfView'), hasattr(pyegui, 'Terminal'))"

A build without ``--release`` is much slower to run and is meant for development only. The full
reference of the features is in ``CLAUDE.md`` ("Cargo features").

Usage
-----

This is how you write a "hello world" app.

.. code:: python

   from pyegui import *

   def update_func(ctx):
     # draw UI here
     heading("Hello, World!")

   if __name__ == "__main__":
     run_native("Example app", update_func)

You can find more examples in the `documentation <https://gachilord.github.io/pyegui>`__.

Update functions
~~~~~~~~~~~~~~~~

**pyegui** has a notion of update functions which the library calls to
draw your UI.

.. code:: python

   def update_func():
     # you can place here any widget
     heading("I'm a heading")
     # some widgets are interactive
     if button_clicked("I'm a clickable button"):
       # you can update state from here or show another widget
       print("Clicked")

The top level update function has the Context object that controls
global aspects of your app(e.g fonts and theme).

.. code:: python

   def update_func(ctx):
     ctx.set_light_theme()
     heading("Using light theme even if system's is dark")

Update functions may be nested. Such functions create a new UI scope
that can have different styles and behaviour.

.. code:: python

   def update_func(ctx):
     # define update_func
     def nested():
       label("I'm a label inside nested update function")
       label("New label")
       disable() # this function will disable all further widgets in the scope
       if button_clicked("You can't click me"):
         print("Unreachable")
     # all the widgets inside 'nested' will be centered vertically 
     horizontal_centered(nested)
     # this widget won't be disabled though it goes after 'disable()'
     if button_clicked("You can click me"):
       print("Clicked")

Containers
~~~~~~~~~~~~~~~~

Containers is a syntactic sugar for code that needs update functions.
Function calls are replaced by Python's ``with`` statement.

The code that centers widgets vertically:

.. code:: python

   def update_func(ctx):

     def nested():
       label("I'm a label inside nested update function")
       label("New label")

     horizontal_centered(nested)

Can be written without callbacks:

.. code:: python

   def update_func(ctx):

     with Layout(LayoutType.HorizontalCentered):
       label("I'm a label inside nested update function")
       label("New label")

Variables
~~~~~~~~~

Many widgets require access to a state via a reference, which can't be
done for integers, floats and strings in Python. That's why such helper
classes as Str, Bool, Int and Float exist.

They are essentially the following:

.. code:: python

   # Example for bool type
   class Bool:
     value = False

These classes can be used to draw UI or to store user input. You have to
create them outside of update functions.

.. code:: python

   data = Bool(False)

   def update_func():
     heading(f"Value of the data is {data.value}")
     # button will be shown only if the checkbox is checked 
     if data.value and button_clicked("set to False"):
       # hiding the button
       data.value = False
     checkbox(data, "Check me")

.. |example 1| image:: https://github.com/GachiLord/pyegui/raw/main/example1.jpeg
.. |example 2| image:: https://github.com/GachiLord/pyegui/raw/main/example2.jpeg
