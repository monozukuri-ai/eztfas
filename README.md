# eztfas

eztfas is a read-only parser for CADWe'll Tfas drawings and templates. The Rust
crate `eztfas-core` and the Python package `eztfas` read the same file formats.
Both run without a Tfas installation.

| Format | What you can read |
| --- | --- |
| TFS drawing | Sheets, direct 2D lines, single-line text, and supported pipe and duct parts in the compact 32-bit directory layout. |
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

Entities follow file order within each sheet. Line endpoints and text alignment
points use drawing-space XY coordinates, in millimetres in the supported drawings.
Text rotation is in degrees. A sheet with an explicit 1:30 scale returns
`scale_denominator == 30`. Drawing-scale sheets and unknown scale settings return
`None`. The document's `saved_discipline` is available when recorded.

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

The typed API covers direct entities and known equipment layouts. Referenced
views and nested geometry are available as raw records. `sheet.skipped_objects`
counts direct objects that produced no line or text, including equipment.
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
records without decoding sheet entities.

```rust
use eztfas_core::{read, ParseLimits};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data = std::fs::read("drawing.tfs")?;
    let doc = read(&data, &ParseLimits::default())?;
    for sheet in &doc.sheets {
        println!("{}: {} direct 2D entities", sheet.name, sheet.entities.len());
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
