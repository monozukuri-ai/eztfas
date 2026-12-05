"""Read sheets, 2D entities, pipe and duct ports, and raw records from Tfas drawings."""

from importlib.metadata import version
from os import PathLike, fsdecode

from . import _core
from ._core import (
    Diagnostic,
    Document,
    Equipment,
    InvalidTfasError,
    Line,
    ParseLimits,
    Port,
    RawScan,
    Record,
    Section,
    Sheet,
    Text,
    TfasError,
    TfasLimitError,
    UnsupportedTfasError,
)

__version__ = version("eztfas")

__all__ = [
    "Diagnostic",
    "Document",
    "Equipment",
    "InvalidTfasError",
    "Line",
    "ParseLimits",
    "Port",
    "RawScan",
    "Record",
    "Section",
    "Sheet",
    "Text",
    "TfasError",
    "TfasLimitError",
    "UnsupportedTfasError",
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
    """Read direct lines, text and supported equipment and settings from Tfas sheets."""
    if isinstance(source, bytes):
        return _core.read_bytes(source, limits)
    return readfile(source, limits=limits)


def readfile(path: str | PathLike, *, limits: ParseLimits | None = None) -> Document:
    """Read a Tfas drawing or template from a filesystem path."""
    return _core.read_file(fsdecode(path), limits)
