import hashlib
from pathlib import Path

import pytest

import eztfas

SAMPLE = (
    Path(__file__).resolve().parents[2]
    / "crates"
    / "eztfas-core"
    / "tests"
    / "fixtures"
    / "structural.tfs"
)


@pytest.mark.parametrize("source", [SAMPLE, str(SAMPLE), SAMPLE.read_bytes()])
def test_structure(source):
    doc = eztfas.scan(source)
    assert (doc.outer_count, doc.stream_count, doc.inner_count, doc.expanded_bytes) == (
        3,
        1,
        2,
        19,
    )
    assert len(doc.sections) == 30
    assert doc.sections[1].file_range == (344, 344)
    assert doc.sections[2].file_range is None
    assert doc.sections[3].record_indices == (1, 2)
    assert doc.record(0).file_range == (328, 337)
    assert doc.record(1).inner_count == 2
    inner = doc.record(1, 1)
    assert (inner.section, inner.group, inner.subtype) == (4, 5, 10)
    assert inner.file_range == (344, 377)
    assert inner.expanded_range == (10, 19)
    assert doc.record_bytes(1, 1) == bytes.fromhex("090000000a00050063")
    assert doc.type_counts(inner=True) == {(4, 9): 1, (5, 10): 1}
    assert doc.type_counts() == {(1, 77): 1, (4, 0x2001): 1, (6, 0x25): 1}
    assert [(d.code, d.file_range, d.expanded_range) for d in doc.diagnostics] == [
        ("OPAQUE_RECORD_TYPE", (328, 337), None),
        ("OPAQUE_RECORD_TYPE", (344, 377), (0, 10)),
        ("OPAQUE_RECORD_TYPE", (344, 377), (10, 19)),
    ]
    assert doc.preview_count == 1
    assert hashlib.sha256(doc.preview_png()).hexdigest() == (
        "003764e3cc836bf8221200b8047fcf7677b1a19f17d845ca17f4afb08fbcdff9"
    )
    assert doc.preview_png(1) is None
    with pytest.raises(IndexError):
        doc.record_bytes(0, 0)


@pytest.mark.parametrize("source", [SAMPLE, SAMPLE.read_bytes()])
def test_configured_limits(source):
    limits = eztfas.ParseLimits(max_records=2)
    with pytest.raises(eztfas.TfasLimitError) as caught:
        eztfas.scan(source, limits=limits)
    assert caught.value.code == "RECORD_LIMIT"
    assert (caught.value.file_offset, caught.value.expanded_offset) == (344, 0)
    with pytest.raises(eztfas.TfasLimitError, match="INPUT_LIMIT"):
        eztfas.scan(source, limits=eztfas.ParseLimits(max_input_bytes=32))


def test_error_categories_and_missing_preview(tmp_path):
    with pytest.raises(eztfas.UnsupportedTfasError, match="UNKNOWN_SIGNATURE"):
        eztfas.scan(b"other")
    with pytest.raises(eztfas.InvalidTfasError, match="SHORT_HEADER"):
        eztfas.scan(b"TFAS")
    with pytest.raises(FileNotFoundError):
        eztfas.scan(tmp_path / "missing.tfs")
    blank = b"TFAS" + bytes(84) + bytes([255]) * 240
    doc = eztfas.scan(blank)
    assert doc.outer_count == 0 and doc.diagnostics == [] and doc.preview_png() is None


def test_bytes_returned_by_pathlike_are_a_path():
    import os

    class InputPath:
        def __fspath__(self):
            return os.fsencode(SAMPLE)

    assert eztfas.scan(InputPath()).outer_count == 3
