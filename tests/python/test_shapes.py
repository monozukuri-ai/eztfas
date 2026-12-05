"""Drawing primitives at every nesting level, sheet state and layout, paper and scale."""

import struct

import pytest
from test_document import drawing, label, line, record, sheet
from test_formats import native_file, outer, sheet_block

import eztfas


def numbers(*values):
    return struct.pack(f"<{len(values)}d", *values)


def shape(kind, payload, *, flags=0, words=(0, 0, 0)):
    data = struct.pack("<HH3I", kind, flags, *words) + payload
    size = struct.pack("<I", len(data))
    return record(3, b"\x1e" + size + b"\x0f" + size + data + b"\x1e\0\0\0\0")


def group(figure, kind, *members):
    return record(2, struct.pack("<II", figure, kind)) + b"".join(members) + record(5)


def polygon(points, *, kind=0x38, closed=True, **options):
    payload = struct.pack("<II", len(points), 0 if closed else 1)
    payload += b"".join(numbers(*point) for point in points)
    return shape(kind, payload, **options)


def lettering(value, placement, *, size=(0.0, 0.0), style=bytes(7), font=b"Font"):
    fixed = numbers(*placement, *size, 0.0, 0.0) + style
    return shape(0x70, fixed + font + b"\0" + value + b"\n\0" + bytes(16))


def attribute(code, payload):
    return record(4, struct.pack("<I", code) + payload)


def only_sheet(*figures):
    (result,) = eztfas.read(drawing(sheet("検証", 1, *figures))).sheets
    return result


def test_nested_shapes_keep_their_place_in_the_figure():
    pipe = group(
        7,
        0x600,
        group(8, 0x502, shape(0x18, numbers(40.0, 0.0, 900.0))),
        group(
            9,
            0x5F0,
            shape(0x20, numbers(0.0, 40.0, -40.0), flags=0x0001),
            shape(0x20, numbers(900.0, 40.0, -40.0), flags=0x8001),
        ),
        group(
            10,
            0x40000508,
            polygon([(0, 40), (900, 40), (900, -40), (0, -40)], flags=0x4000),
        ),
    )
    doc = eztfas.read(drawing(sheet("検証", 1, pipe, line())))
    (result,) = doc.sheets
    wall, free_end, joined_end, region, loose = result.shapes()
    assert [type(s) for s in (wall, free_end, joined_end, region, loose)] == [
        eztfas.Line,
        eztfas.Line,
        eztfas.Line,
        eztfas.Polyline,
        eztfas.Line,
    ]
    assert all(isinstance(s, eztfas.Shape) for s in result.shapes())
    assert (wall.start, wall.end) == ((0.0, 40.0), (900.0, 40.0))
    assert (free_end.start, free_end.end) == ((0.0, 40.0), (0.0, -40.0))
    assert [
        (s.figure, s.figure_type, s.owner_type, s.depth) for s in result.shapes()
    ] == [
        (7, 0x600, 0x502, 2),
        (7, 0x600, 0x5F0, 2),
        (7, 0x600, 0x5F0, 2),
        (7, 0x600, 0x40000508, 2),
        (123, 0x10, 0x10, 1),
    ]
    assert [s.flags for s in result.shapes()] == [0, 0x0001, 0x8001, 0x4000, 0]
    assert [s.hidden for s in result.shapes()] == [False, False, True, True, False]
    assert region.closed and region.points[2] == (900.0, -40.0)
    # The sheet-level query keeps returning only figures which are a line themselves.
    (direct,) = result.query("LINE TEXT")
    assert (direct.source, direct.depth) == (loose.source, 1)
    assert result.skipped_objects == 1
    assert {doc.raw.record(*s.source).subtype for s in result.shapes()} == {3}


def test_every_kind_of_shape():
    sheet_level = group(
        5,
        0x170,
        shape(0x08, numbers(1.5, -2.5)),
        shape(0x10, numbers(1.0, 2.0, 3.0, 4.0)),
        shape(0x48, numbers(10.0, 20.0, 5.0, 15.0, 20.0, 10.0, 25.0)),
        shape(0x40, numbers(-10.0, -20.0, 7.5)),
        polygon([(0, 0), (4, 0), (4, 3)], closed=False),
        polygon([(0, 0), (128, 0), (0, 128)], kind=0x39, closed=False, flags=0x4000),
        shape(0x50, numbers(100.0, 200.0, 30.0, 20.0, 90.0)),
        shape(0x58, numbers(100.0, 200.0, 30.0, 20.0, 90.0, 80.0, 200.0, 120.0, 200.0)),
        lettering(
            "給水\n100A".encode("cp932"),
            (5.0, 6.0, 45.0),
            size=(3.0, 2.5),
            style=bytes([0x80, 0, 0x10, 0, 0x64, 0x43, 0x02]),
            font="ＭＳ ゴシック".encode("cp932"),
        ),
        lettering(
            b"A",
            (0.0, 0.0, 0.0),
            size=(150.0, 125.0),
            style=bytes([0, 0, 0x30, 0, 0, 0, 5]),
        ),
    )
    result = only_sheet(sheet_level)
    point, segment, arc, circle, path, frame, ellipse, partial, note, tag = (
        result.shapes()
    )
    assert isinstance(point, eztfas.Point) and point.position == (1.5, -2.5)
    assert (segment.start, segment.end) == ((1.0, 2.0), (3.0, 4.0))
    assert isinstance(arc, eztfas.Arc)
    assert (arc.center, arc.radius, arc.start, arc.end) == (
        (10.0, 20.0),
        5.0,
        (15.0, 20.0),
        (10.0, 25.0),
    )
    assert isinstance(circle, eztfas.Circle)
    assert (circle.center, circle.radius) == ((-10.0, -20.0), 7.5)
    assert isinstance(path, eztfas.Polyline)
    assert (path.points, path.closed, path.fill) == (
        [(0, 0), (4, 0), (4, 3)],
        False,
        None,
    )
    assert frame.hidden and len(frame.points) == 3
    assert isinstance(ellipse, eztfas.Ellipse)
    assert (ellipse.center, ellipse.radii, ellipse.rotation_degrees) == (
        (100.0, 200.0),
        (30.0, 20.0),
        90.0,
    )
    assert (ellipse.start, ellipse.end) == (None, None)
    assert (partial.start, partial.end) == ((80.0, 200.0), (120.0, 200.0))
    assert isinstance(note, eztfas.Text)
    assert (note.text, note.insert, note.rotation_degrees) == (
        "給水\n100A",
        (5.0, 6.0),
        45.0,
    )
    assert (note.height, note.width, note.paper_sized, note.anchor, note.font) == (
        3.0,
        2.5,
        True,
        2,
        "ＭＳ ゴシック",
    )
    assert (tag.height, tag.paper_sized, tag.anchor, tag.font) == (
        150.0,
        False,
        5,
        "Font",
    )
    assert [type(s) for s in result.shapes("ARC CIRCLE  ARC")] == [
        eztfas.Arc,
        eztfas.Circle,
    ]
    assert len(result.shapes("POLYLINE")) == 2 and len(result.shapes("ELLIPSE")) == 2
    assert len(result.shapes("POINT LINE TEXT")) == 4 and result.shapes("") == []
    for unknown in ("LINE SPLINE", "line"):
        with pytest.raises(ValueError, match="Unknown entity type"):
            result.shapes(unknown)
    with pytest.raises(ValueError, match="Unknown entity type: ARC"):
        result.query("LINE ARC")
    assert (result.unread_shapes, result.spatial_shapes) == (0, 0)


def test_layer_colour_and_line_numbers():
    words = (0x8300_0015, 0x8000_0102, 0x8005_8009)
    plain = (0x0200_000C, 0x0000_0003, 0x0001_0004)
    first, second = only_sheet(
        group(
            1,
            0x170,
            shape(0x10, numbers(0, 0, 1, 1), words=words),
            shape(0x10, numbers(0, 0, 2, 2), words=plain),
        )
    ).shapes("LINE")
    assert (first.layer, first.color, first.line_type, first.line_width) == (
        (3, 21),
        258,
        9,
        5,
    )
    assert first.attributes == words
    assert (second.layer, second.color, second.line_type, second.line_width) == (
        (2, 12),
        3,
        4,
        1,
    )


def test_solid_fill_of_polygons_directly_in_a_painted_group():
    square = [(0, 0), (10, 0), (10, 10), (0, 10)]
    paint = attribute(0x116, bytes([0x80, 0xFF, 0x00, 0]) + struct.pack("<3I", 1, 0, 0))
    other_form = attribute(
        0x116, bytes([0x80, 0xFF, 0x00, 0]) + struct.pack("<3I", 1, 1, 0)
    )
    figure = group(
        3,
        0x500,
        group(
            4,
            0x508,
            polygon(square, flags=0x4000),
            paint,
            polygon(square[:3], closed=False),
            group(5, 0x170, polygon(square)),
        ),
        group(6, 0x508, other_form, polygon(square)),
        group(7, 0x40000508, polygon(square, flags=0x4000)),
    )
    shapes = only_sheet(figure).shapes("POLYLINE")
    assert [s.fill for s in shapes] == [(0x80, 0xFF, 0x00), None, None, None, None]
    assert shapes[0].hidden and shapes[0].closed


def test_counts_shape_records_which_are_not_returned():
    vertices = struct.pack("<II", 2, 1) + numbers(0, 0, 100, 50, 0, 100)
    figure = group(
        2,
        0x600,
        shape(0x68, vertices, flags=0x4000),
        shape(0x99, numbers(1.0, 2.0)),
        shape(0x10, numbers(1.0, 2.0, 3.0)),
        shape(0x40, numbers(0.0, 0.0, float("inf"))),
        polygon([(0, 0)]),
        record(3, b"\x1e\x08\0\0\0\x0f\x09\0\0\0" + bytes(8)),
        shape(0x20, numbers(1.0, 2.0, 3.0)),
    )
    result = only_sheet(figure)
    (kept,) = result.shapes()
    assert (kept.start, kept.end) == ((1.0, 2.0), (1.0, 3.0))
    assert (result.spatial_shapes, result.unread_shapes) == (1, 5)
    assert result.query("LINE") == [] and result.skipped_objects == 1


def page_key(key, *, flags, layout=(0, 0), window=(0.0,) * 12, other=((0, 0), (0, 0))):
    body = struct.pack("<3BIBIB", 5, 5, 30, key, 30, 777, 10)
    body += b"\x1e" + struct.pack("<I", flags)
    for pair in (layout, *other):
        body += struct.pack("<2BIBIB", 5, 30, pair[0], 30, pair[1], 10)
    return body + b"".join(b"\x2d" + numbers(value) for value in window)


def with_header(name, key, state, link, *figures):
    raw = sheet(name, key, *figures)
    old_state = record(0x1004, bytes(160))
    old_link = record(0x1006, struct.pack("<3BIBIB", 5, 5, 30, key, 30, 777, 10))
    assert raw.count(old_state) == 1 and raw.count(old_link) == 1
    raw = raw.replace(old_state, record(0x1004, bytes(8) + bytes(state) + bytes(148)))
    return raw.replace(old_link, record(0x1006, link))


def test_sheet_state_and_layout():
    window = (1000.0, 2000.0, 0.0, 600.0, 0.0, 0.0, 0.0, 400.0, 0.0, 150.5, 80.25, 0.0)
    streams = (
        with_header("編集", 1, (1, 0, 1, 0), page_key(1, flags=0x1000)),
        with_header("表示", 2, (1, 0, 0, 0), page_key(2, flags=0x1000)),
        with_header("非表示", 3, (0, 0, 0, 0), page_key(3, flags=0x1010)),
        with_header("現在", 4, (0, 0, 0, 1), page_key(4, flags=0x1010)),
        with_header(
            "窓",
            5,
            (1, 0, 1, 0),
            page_key(
                5,
                flags=0x11300,
                layout=(0x51, 9),
                window=window,
                other=((7, 8), (0, 0)),
            ),
        ),
        with_header("不明", 6, (1, 1, 1, 0), page_key(6, flags=0x11300)),
        with_header("不明", 7, (2, 0, 1, 0), page_key(7, flags=0x1000, layout=(1, 2))),
        with_header("不明", 8, (1, 0, 1, 0), page_key(8, flags=0x1000)[:-1]),
        sheet("旧", 9),
    )
    doc = eztfas.read(drawing(*streams))
    assert not doc.unread_sheet_blocks
    assert [s.native_key for s in doc.sheets] == [(n, 777) for n in range(1, 10)]
    assert [(s.displayed, s.editable, s.current) for s in doc.sheets] == [
        (True, True, False),
        (True, False, False),
        (False, False, False),
        (True, True, True),
        (True, True, False),
        (None, None, None),
        (None, None, None),
        (True, True, False),
        (False, False, False),
    ]
    assert [s.in_model for s in doc.sheets] == [
        True,
        True,
        True,
        True,
        False,
        None,
        None,
        None,
        None,
    ]
    assert [s.layout_key for s in doc.sheets] == [None] * 4 + [(0x51, 9)] + [None] * 4
    view = doc.sheets[4].viewport
    assert isinstance(view, eztfas.Viewport)
    assert (view.origin, view.width, view.height, view.placement) == (
        (1000.0, 2000.0, 0.0),
        (600.0, 0.0, 0.0),
        (0.0, 400.0, 0.0),
        (150.5, 80.25, 0.0),
    )
    assert all(s.viewport is None for s in doc.sheets[:4] + doc.sheets[5:])


def test_paper_and_drawing_scale():
    scale = outer(2, 1, numbers(0.0, 0.0, 1 / 50, 50.0))
    paper = outer(
        2, 2, numbers(0.0, 0.0, 42050.0, 29700.0, 0.0, 0.0, 42050.0, 29700.0, 0.0)
    )
    block = sheet_block("検証", 2, bytes(160), line(), label())
    doc = eztfas.read(bytes(native_file({2: scale + paper, 5: block})))
    assert doc.scale_denominator == 50.0
    assert doc.paper == ((0.0, 0.0), (42050.0, 29700.0))
    for entry in (
        b"",
        scale * 2 + paper * 2,
        outer(2, 1, numbers(0.0, 0.0, 1 / 50, 30.0))
        + outer(2, 2, numbers(0.0, 0.0, 0.0, 29700.0)),
        outer(2, 1, numbers(0.0, 0.0, 0.0, 0.0))
        + outer(2, 2, numbers(0.0, 0.0, -1.0, 29700.0, 0.0, 0.0, 0.0, 0.0, 0.0)),
    ):
        doc = eztfas.read(bytes(native_file({2: entry, 5: block})))
        assert (doc.scale_denominator, doc.paper) == (None, None)
        assert len(doc.sheets[0].shapes()) == 2
