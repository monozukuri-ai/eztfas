"""Read sheets, 2D entities, pipe and duct ports, and raw records from Tfas drawings."""

from importlib.metadata import version
from os import PathLike, fsdecode

from . import _core
from ._core import (
    Arc,
    Circle,
    Diagnostic,
    Document,
    Ellipse,
    Equipment,
    InvalidTfasError,
    Line,
    ParseLimits,
    Point,
    Polyline,
    Port,
    RawScan,
    Record,
    Section,
    Shape,
    Sheet,
    Text,
    TfasError,
    TfasLimitError,
    UnsupportedTfasError,
    Viewport,
)

__version__ = version("eztfas")

__all__ = [
    "Arc",
    "Circle",
    "Diagnostic",
    "Document",
    "Ellipse",
    "Equipment",
    "InvalidTfasError",
    "Line",
    "ParseLimits",
    "Point",
    "Polyline",
    "Port",
    "RawScan",
    "Record",
    "Section",
    "Shape",
    "Sheet",
    "Text",
    "TfasError",
    "TfasLimitError",
    "UnsupportedTfasError",
    "Viewport",
    "read",
    "readfile",
    "scan",
]


def scan(
    source: str | PathLike | bytes, *, limits: ParseLimits | None = None
) -> RawScan:
    """Index a Tfas file path or an immutable snapshot supplied as bytes."""
    if isinstance(source, bytes):
        return _core.scan_bytes(source, limits)
    return _core.scan_file(fsdecode(source), limits)


def read(
    source: str | PathLike | bytes, *, limits: ParseLimits | None = None
) -> Document:
    """Read the sheets of a Tfas drawing: shapes, supported equipment and settings."""
    if isinstance(source, bytes):
        return _core.read_bytes(source, limits)
    return readfile(source, limits=limits)


def readfile(path: str | PathLike, *, limits: ParseLimits | None = None) -> Document:
    """Read a Tfas drawing or template from a filesystem path."""
    return _core.read_file(fsdecode(path), limits)
