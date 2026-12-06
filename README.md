# eztfas

eztfas is a read-only parser for CADWe'll Tfas drawings and templates. The Rust
crate `eztfas-core` and the Python package `eztfas` read the same file formats.
Both run without a Tfas installation.

| Format | What you can read |
| --- | --- |
| TFS drawing | Sheets with their display state and layout, 2D shapes at every nesting level (points, lines, arcs, circles, polylines, ellipses and text), and supported pipe and duct parts in the compact 32-bit directory layout. |
| TFT template | Sheet names, explicit sheet scales and saved discipline in supported Tfas 15 templates. |
| TFX drawing (experimental) | The wide 64-bit directory layout. A derived drawing was checked in Tfas 15 Viewer. Coverage of files saved directly by Tfas is unverified. |

## Python

Install the Python package from PyPI with Python 3.10 or later.

```sh
python -m pip install eztfas
```

```python
import eztfas

doc = eztfas.readfile("drawing.tfs")
for sheet in doc.sheets:
    print(sheet.name, sheet.scale_denominator)
    for entity in sheet.query("LINE TEXT"):
        if isinstance(entity, eztfas.Line):
            print(entity.start, entity.end)
        else:
            print(entity.text, entity.insert, entity.rotation_degrees)
```

To try the example from a checkout, use
`crates/eztfas-core/tests/fixtures/direct-2d.tfs`. Its first sheet has one line
and the Japanese text `検査点`. Use `eztfas.read(data)` to read file contents
supplied as `bytes`.

`sheet.query("LINE TEXT")` returns the lines and single-line text which are
figures of their own on the sheet. Entities follow file order within each sheet.
Line endpoints and text alignment points use drawing-space XY coordinates, in
millimetres in the supported drawings. Text rotation is in degrees. A sheet with
an explicit 1:30 scale returns `scale_denominator == 30`. Drawing-scale sheets
and unknown scale settings return `None`. The document's `saved_discipline` is
available when recorded.

### Shapes inside compound figures, pipes, ducts and placed parts

Most of a drawing sits inside larger figures. `sheet.shapes()` returns every
2D shape of a sheet in file order, whatever its nesting level.

```python
for sheet in doc.sheets:
    for shape in sheet.shapes():
        if shape.hidden:
            continue
        if isinstance(shape, eztfas.Line):
            print(shape.start, shape.end)
        elif isinstance(shape, eztfas.Arc):
            print(shape.center, shape.radius, shape.start, shape.end)
        elif isinstance(shape, eztfas.Text):
            print(shape.text, shape.insert, shape.height)
```

Pass a space-separated list such as `sheet.shapes("LINE ARC")` to select kinds.
The kinds are `POINT`, `LINE`, `ARC`, `CIRCLE`, `POLYLINE`, `ELLIPSE` and `TEXT`.

| Class | Geometry |
| --- | --- |
| `Point` | `position`. |
| `Line` | `start`, `end`. |
| `Arc` | `center`, `radius`, and the points `start` and `end`. The arc runs counter-clockwise from `start` to `end`. |
| `Circle` | `center`, `radius`. |
| `Polyline` | `points`, `closed`, and `fill`. |
| `Ellipse` | `center`, `radii` along the ellipse's own X and Y axes, and `rotation_degrees` of those axes. An elliptical arc also has `start` and `end` points, counter-clockwise. Both are `None` for a full ellipse. |
| `Text` | `text`, `insert`, `rotation_degrees`, `height`, `width`, `paper_sized`, `anchor` and `font`. Lines of a multi-line text are separated by `"\n"`. |

Every shape is a `Shape` and also has these attributes.

- `hidden` is `True` when the outline is stored as not drawn. This marks
  construction geometry, alternative representations of a part, fill regions,
  and the end line of a pipe or duct which continues in the next part. Skip
  hidden shapes to get the lines the drawing shows. `flags` is the stored word.
- `figure` is the native number of the sheet-level figure which contains the
  shape, and `figure_type` its type word. For pipe and duct parts `figure`
  equals `Equipment.id`. `owner_type` is the type word of the group which
  directly holds the shape, and `depth` its nesting level, starting at 1.
- `layer_name` is the name of the shape's layer. `layer_displayed` is `False`
  when that layer was not displayed when the drawing was saved: skip such
  shapes as well to get what the drawing shows. It is `None` for a layer which
  the layer table of the drawing does not list.
- `color_index` is the number of an indexed colour, as in the colour index of
  DXF, where 7 and 0 stand for the colour which contrasts with the background.
  `color_rgb` is the red, green and blue of a colour given that way. At most
  one of the two is set. The colour the application keeps for reference lines
  is reported as the grey it draws them in, `(128, 128, 128)`.
- `line_type_kind` is `"basic"`, `"extended"` or `"custom"`. A basic or extended
  line type has its number in `line_type_code` (see the table below), a custom
  one its name in `line_type_name`.
- `line_width_mm` is the line width on paper in millimetres.
- A shape which follows its layer in colour, line type or width reports the
  value of the layer.
- A colour, line type or width is `None` when neither the shape nor its layer
  names a value: the application then chooses one as it draws, which this
  version does not reproduce. Such a shape can be drawn in the colour which
  contrasts with the background, as a solid line of the default width.
- `layer` (layer group and layer number), `color`, `line_type` and `line_width`
  are the stored numbers behind them, which have a meaning only within one
  file. `attributes` holds the three stored words unchanged.
- `source` locates the shape record, as for entities.

| `line_type_kind` | `line_type_code` | DXF line type of the same pattern |
| --- | --- | --- |
| `basic` | 0 | Continuous (a solid line) |
| `basic` | 1 | DASHED |
| `basic` | 2 | HIDDEN |
| `basic` | 3 | CENTER2 |
| `basic` | 4 | PHANTOM2 |
| `extended` | 20 | DASHED2 |
| `extended` | 72 | CENTER |
| `extended` | 73, 74 | ZIGZAG |
| `extended` | 97 | HIDDEN2 |

Other codes have not been identified.

`Polyline.fill` is the red, green and blue of a solid fill when the polygon
carries one in the layout this version reads, as duct fills do. Draw the fill
even when the polygon is `hidden`. Other fills return `None`.

`Text.height` and `Text.width` give the size of one character cell. When
`paper_sized` is `True` they are millimetres on paper: multiply them by the
document's `scale_denominator` to get drawing units, also on a sheet with a
scale of its own. `anchor` is the stored code of the point of the text which
sits on `insert`: 1 is left bottom, 2 centre bottom, 3 right bottom, 4 the
centre and 5 left top. Other codes have not been identified.

`sheet.spatial_shapes` counts vertex lists with heights, which belong to the 3D
model and are not returned. `sheet.unread_shapes` counts shape records of a kind
or layout the reader does not know. Symbols which Tfas draws from the settings
of a figure rather than storing them, such as the circle and label at the end
of a grid line, are not returned.

### Sheets, layouts and paper

```python
print(doc.paper, doc.scale_denominator)
for sheet in doc.sheets:
    print(sheet.name, sheet.in_model, sheet.displayed, sheet.current)
    if sheet.viewport:
        print(sheet.layout_key, sheet.viewport.origin, sheet.viewport.placement)

drawing = [sheet for sheet in doc.sheets if sheet.in_model and sheet.displayed]
```

Sheets of the model layout are stacked to form the drawing. `sheet.in_model` is
`True` for them. Draw the ones whose `displayed` is `True`; `editable` and
`current` give the rest of the saved sheet state, and the current sheet is
always displayed. A sheet of a print layout has `in_model == False`, the
`layout_key` of its layout, and a `viewport`: the window of the model it shows
(`origin` with the edge vectors `width` and `height`) and its `placement` on the
page. These attributes are `None` when the sheet settings have another form, as
in the fixture above.

`doc.paper` is a pair of opposite corners of the paper in drawing coordinates,
and `doc.scale_denominator` the drawing scale, 50 for 1:50.

### Pipe and duct connections

```python
for sheet in doc.sheets:
    for part in sheet.equipment:
        print(sheet.name, part.id, part.kind, part.catalog_code, part.system_name)
        for port in part.ports:
            print(port.number, port.xyz, port.connection, port.peer)
```

Port centres use XYZ in millimetres. Pipes expose `nominal_diameter` (50 for
50A), round ducts expose `diameter`, and rectangular ducts expose `width` and
`height` in millimetres. For a `connected` port, `peer` identifies a figure
number and a one-based port number on the same sheet. An `open` port has no
stored connection. An `unresolved` port has a reference the reader could not
resolve. Both return `None` for `peer`.

### Inspecting incomplete drawings and raw records

The typed API covers the shapes above, known equipment layouts and the sheet
settings. Everything else is available as raw records. `sheet.skipped_objects`
counts direct objects that produced no line or text for `query`, including
equipment and compound figures whose shapes `sheet.shapes()` returns.
`doc.unread_sheet_blocks` lists unrecognized sheet streams by outer record index.

```python
raw = doc.raw
print(raw.storage_layout, raw.header_build, raw.outer_count, raw.inner_count)
for diagnostic in raw.diagnostics:
    print(diagnostic.group, diagnostic.subtype, diagnostic.count)
```

Use `eztfas.scan(path_or_bytes)` for a structural scan. Section numbers start at
one. Record indices start at zero. `raw.record(*entity.source)` returns the type
and byte ranges of an entity's geometry record. `raw.record_bytes(...)` returns
its header and payload. `raw.preview_png()` returns the first embedded PNG as
bytes, or `None` when the drawing has no preview.

The default budgets are 64 MiB of input, 32 MiB per expanded block, 128 MiB of
total expanded data and 1,000,000 records. Pass a `ParseLimits` instance as the
`limits` keyword to `read`, `readfile` or `scan` to override individual budgets.
The parser reports malformed data with `InvalidTfasError`, unsupported formats
with `UnsupportedTfasError`, and exceeded budgets with `TfasLimitError`.

## Rust

Use `eztfas-core` from `crates/eztfas-core` as a Cargo path dependency in a
checkout. `read` returns a document with its raw scan. `scan` indexes the
records without decoding sheet entities. `sheet.shapes` holds the shapes of
every nesting level, and `Shape::hidden` tells which of them the drawing shows.
`sheet.styles` gives the layer name, colour, line type and line width of a shape,
and whether its layer is displayed.

```rust
use eztfas_core::{read, ParseLimits};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data = std::fs::read("drawing.tfs")?;
    let doc = read(&data, &ParseLimits::default())?;
    for sheet in &doc.sheets {
        let drawn = sheet.shapes.iter().filter(|shape| !shape.hidden()).count();
        println!("{}: {} shapes, {} drawn", sheet.name, sheet.shapes.len(), drawn);
    }
    Ok(())
}
```

## Running the tests

To test a source checkout, install a Rust toolchain and run these commands from
the repository root. Both suites use synthetic fixtures included in the repository.

```sh
python -m pip install . pytest
cargo test -p eztfas-core --locked
python -m pytest
```

## Releasing

Run the **Release** workflow manually to build and test the release bundle.
It includes CPython 3.10+ ABI3 wheels for Linux (manylinux 2.28), macOS and
Windows on x86-64 and ARM64, the Python source distribution, the Rust core
crate and SHA-256 checksums.

To publish, push a tag matching the Cargo workspace version exactly, such as
`v0.1.0-alpha.1`. After the builds and tests pass, the workflow publishes
`eztfas` to PyPI and `eztfas-core` to crates.io, then attaches the verified
files to a GitHub Release. A prerelease version creates a GitHub prerelease.

For the first release, register a PyPI trusted publisher for project
`eztfas`, repository `monozukuri-ai/eztfas`, workflow `release.yml` and
environment `pypi`. Set a crates.io token with permission to publish
`eztfas-core` as the `CARGO_REGISTRY_TOKEN` secret in the GitHub environment
`crates-io`. [PyPI first-time setup](https://docs.pypi.org/trusted-publishers/creating-a-project-through-oidc/)

## License

eztfas is released under the MIT License. Dependencies retain their respective
licenses. [MIT License](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.txt)
