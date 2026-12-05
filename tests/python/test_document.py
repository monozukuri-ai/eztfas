"""Direct 2D primitives. The test drawings below are assembled independently of Rust."""

import struct
import zlib
from pathlib import Path

import pytest

import eztfas


def record(tag, data=b""):
    return struct.pack("<IHH", 8 + len(data), tag, 5) + data


def object_records(kind, payload):
    header = struct.pack("<II", 123, kind)
    size = struct.pack("<I", len(payload))
    geometry = b"\x1e" + size + b"\x0f" + size + payload + b"\x1e\0\0\0\0"
    return record(2, header) + record(3, geometry) + record(5)


def line(kind=0x10, coords=(-12.5, 4.25, 8.0, -42.25)):
    payload = struct.pack("<H14x", kind)
    return object_records(kind, payload + struct.pack(f"<{len(coords)}d", *coords))


LABEL = "検査点".encode("cp932")


def label(value=LABEL, placement=(125.5, -375.25, 32.5)):
    payload = struct.pack("<H14x3d39x", 0x70, *placement)
    return object_records(0x70, payload + b"Font\0" + value + b"\n\0" + bytes(16))


def sheet(name, key, *objects):
    encoded = name.encode("cp932") + b"\0"
    name_field = (
        b"\0\0\0\x80"
        + encoded
        + bytes(-len(encoded) % 4)
        + b"\x0f\x04\0\0\0\x12\x80\0\0"
    )
    key_field = struct.pack("<3BIBIB", 5, 5, 30, key, 30, 777, 10)
    return (
        record(0x1002 if key == 1 else 0x1001)
        + record(0x1004, bytes(160))
        + record(0x1005, name_field)
        + record(0x1006, key_field)
        + record(0x1003)
        + b"".join(objects)
    )


def drawing(*streams):
    out = bytearray(b"TFAS" + bytes(84) + b"\xff" * 240)
    for raw in streams:
        out.extend(record(0x2001, zlib.compress(raw)))
        out.extend(bytes(-len(out) % 8))
    struct.pack_into("<II", out, 88 + 4 * 8, 328, len(out))
    return bytes(out)


def test_read_path_bytes_and_source(tmp_path):
    path = tmp_path / "日本語.tfs"
    raw = drawing(sheet("設備甲", 1, line(), label()), sheet("設備乙", 2))
    path.write_bytes(raw)
    for doc in (eztfas.read(raw), eztfas.read(path), eztfas.readfile(str(path))):
        a, b = doc.sheets
        assert (a.name, b.name) == ("設備甲", "設備乙")
        assert (a.native_key, b.native_key) == ((1, 777), (2, 777))
        assert doc.unread_sheet_blocks == [] and b.query("LINE TEXT") == []
        left, right = a.query("TEXT LINE LINE")
        assert isinstance(left, eztfas.Line) and isinstance(right, eztfas.Text)
        assert (left.start, left.end) == ((-12.5, 4.25), (8, -42.25))
        assert (right.text, right.insert, right.rotation_degrees) == (
            "検査点",
            (125.5, -375.25),
            32.5,
        )
        assert doc.raw.record(*a.source).subtype == 0x1005
        assert doc.raw.record(*right.source).subtype == 3
        assert "検査点".encode("cp932") in doc.raw.record_bytes(*right.source)
        with pytest.raises(ValueError):
            a.query("LINE ARC")
    with pytest.raises(eztfas.TfasLimitError):
        eztfas.readfile(path, limits=eztfas.ParseLimits(max_records=2))
    with pytest.raises(eztfas.InvalidTfasError):
        eztfas.read(raw[:-1])


def test_moving_line_between_two_source_blocks():
    element = line(0x18, (3.5, 20.0, -10.0))
    before = drawing(sheet("甲", 1, element), sheet("乙", 2))
    after = drawing(sheet("甲", 1), sheet("乙", 2, element))
    for data, counts in ((before, [1, 0]), (after, [0, 1])):
        sheets = eztfas.read(data).sheets
        assert [len(s.query("LINE")) for s in sheets] == counts
        (moved,) = sheets[counts.index(1)].query("LINE")
        assert (moved.start, moved.end) == ((20.0, 3.5), (-10.0, 3.5))


def test_planned_diagonal_move_leaves_rotated_japanese_text_on_original_sheet():
    diagonal = line(coords=(1200.0, 800.0, 4800.0, 2300.0))
    text = label("給水ポンプ室A-3".encode("cp932"), (2000.0, 3000.0, 30.0))
    before = drawing(sheet("検証A", 1, diagonal, text), sheet("検証B", 2))
    after = drawing(sheet("検証A", 1, text), sheet("検証B", 2, diagonal))
    for data, owner in ((before, "検証A"), (after, "検証B")):
        doc = eztfas.read(data)
        assert not doc.unread_sheet_blocks
        assert [s.name for s in doc.sheets] == ["検証A", "検証B"]
        assert [
            (s.name, e.start, e.end) for s in doc.sheets for e in s.query("LINE")
        ] == [(owner, (1200, 800), (4800, 2300))]
        assert [
            (s.name, e.text, e.insert, e.rotation_degrees)
            for s in doc.sheets
            for e in s.query("TEXT")
        ] == [("検証A", "給水ポンプ室A-3", (2000, 3000), 30)]


def test_skips_compound_geometry_and_bad_values_then_resumes():
    nested = record(2, struct.pack("<II", 42, 0x170)) + line() + record(5)
    broken_size = line().replace(b"\x0f\x30\0\0\0", b"\x0f\x31\0\0\0", 1)
    nonfinite = line(0x10, (1, 2, 3, float("nan")))
    entities = (
        nested,
        broken_size,
        nonfinite,
        label(b"\x81"),
        label(b"a\0b"),
        line(0x20, (-9.0, -30.0, 1.0)),
    )
    doc = eztfas.read(drawing(sheet("同名", 1, *entities), sheet("同名", 2, label())))
    a, b = doc.sheets
    assert a.name == b.name and a.native_key != b.native_key
    assert a.skipped_objects == 5
    (vertical,) = a.query("LINE TEXT")
    assert (vertical.start, vertical.end) == ((-9.0, -30.0), (-9.0, 1.0))
    assert b.query("TEXT")[0].text == "検査点"


def test_unrecognized_block_is_preserved_without_sheet_leakage():
    missing_end = sheet("壊", 1, line())[:-8]
    doc = eztfas.read(drawing(missing_end, sheet("正", 2, label())))
    assert doc.unread_sheet_blocks == [0]
    assert doc.raw.record(0).inner_count == 7
    (ok,) = doc.sheets
    assert ok.name == "正" and len(ok.query("TEXT")) == 1


def test_shared_rust_fixture():
    fixture = (
        Path(__file__).resolve().parents[2]
        / "crates/eztfas-core/tests/fixtures/direct-2d.tfs"
    )
    first, second = eztfas.readfile(fixture).sheets
    assert first.name == "設備甲" and second.name == "設備乙"
    assert [type(e) for e in first.query("LINE TEXT")] == [eztfas.Line, eztfas.Text]
    assert second.query("LINE TEXT") == []
