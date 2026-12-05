"""Byte-level fixtures for the compact and wide drawing directories."""

import struct
import zlib

import pytest
from test_document import label, line, record, sheet

import eztfas


def native_file(sections, *, wide=False, discipline=5, build=3001):
    start = 1112 if wide else 328
    header = bytearray(88) + b"\xff" * (start - 88)
    header[:4] = b"TFAS"
    struct.pack_into("<H", header, 8, 0x8003 if wide else 3)
    header[11] = discipline
    struct.pack_into("<I", header, 28, build)
    contents = bytearray()
    for slot, payload in sorted(sections.items()):
        end = start + len(payload)
        struct.pack_into(
            "<QQ" if wide else "<II",
            header,
            88 + (16 if wide else 8) * (slot - 1),
            start,
            end,
        )
        contents.extend(payload)
        start = end
    return header + contents


def outer(slot, subtype, payload):
    length = 8 + len(payload)
    return struct.pack("<IHH", length, subtype, slot) + payload + bytes(-length % 8)


def discipline_table():
    names = (
        ",".join(["基本", "建築", "", "電気", "空調", "衛生"] + [""] * 10) + ","
    ).encode("cp932") + b"\0"
    return outer(2, 7, struct.pack("<H", len(names)) + names)


def sheet_block(name, key, scale_body, *entities):
    raw = sheet(name, key, *entities).replace(
        record(0x1004, bytes(160)), record(0x1004, scale_body), 1
    )
    return outer(5, 0x2001, zlib.compress(raw))


@pytest.mark.parametrize(
    ("wide", "layout", "slots"), [(False, "compact32", 30), (True, "wide64", 64)]
)
def test_same_drawing_from_path_and_bytes_uses_header(tmp_path, wide, layout, slots):
    sections = {
        2: discipline_table(),
        5: sheet_block("検証", 2, struct.pack("<II152x", 1, 25), line(), label()),
    }
    data = bytes(native_file(sections, wide=wide))
    path = tmp_path / ("drawing.tfs" if wide else "drawing.tfx")
    path.write_bytes(data)
    for doc in (eztfas.read(data), eztfas.readfile(path)):
        assert (
            doc.raw.storage_layout,
            len(doc.raw.sections),
            doc.raw.header_build,
        ) == (layout, slots, 3001)
        assert doc.saved_discipline == "空調" and not doc.unread_sheet_blocks
        (s,) = doc.sheets
        assert (s.name, s.scale_denominator) == ("検証", 25)
        segment, text = s.query("LINE TEXT")
        assert (segment.start, segment.end) == ((-12.5, 4.25), (8, -42.25))
        assert (text.text, text.insert, text.rotation_degrees) == (
            "検査点",
            (125.5, -375.25),
            32.5,
        )
        assert doc.raw.record(*text.source).subtype == 3


def test_empty_templates_with_one_changed_setting():
    for denominator in (20, 40):
        sections = {
            2: discipline_table(),
            5: sheet_block("同じシート名", 2, struct.pack("<II152x", 1, denominator)),
        }
        doc = eztfas.read(bytes(native_file(sections, discipline=6)))
        (s,) = doc.sheets
        assert doc.saved_discipline == "衛生"
        assert (s.name, s.scale_denominator, s.query("LINE TEXT")) == (
            "同じシート名",
            denominator,
            [],
        )


def test_unknown_metadata_keeps_sheet_and_raw_records():
    for entry in (
        discipline_table() * 2,
        outer(2, 7, b"\xff\xffabcd"),
        outer(2, 7, b"\x02\0,\0"),
    ):
        for shape in (
            b"short",
            bytes(160),
            struct.pack("<II152x", 2, 30),
            struct.pack("<II152x", 1, 1_000_001),
        ):
            doc = eztfas.read(
                bytes(native_file({2: entry, 5: sheet_block("1/20", 2, shape, line())}))
            )
            assert doc.saved_discipline is None
            assert doc.sheets[0].scale_denominator is None
            assert len(doc.sheets[0].query("LINE")) == 1


def test_wide_identifier_never_falls_back_to_compact_table():
    data = native_file({})
    struct.pack_into("<H", data, 8, 0x8003)
    with pytest.raises(eztfas.InvalidTfasError, match="SHORT_HEADER"):
        eztfas.scan(bytes(data))
