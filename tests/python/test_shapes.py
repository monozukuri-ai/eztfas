"""Drawing primitives at every nesting level, sheet state and layout, paper and scale."""

import struct
import zlib

import pytest
from test_document import drawing, label, line, record, sheet
from test_formats import native_file, outer, sheet_block

import eztfas


def numbers(*values):
    return struct.pack(f"<{len(values)}d", *values)


def blob(data):
    return b"\x0f" + struct.pack("<I", len(data)) + data


def shape(kind, payload, *, flags=0, words=(0, 0, 0), definitions=b""):
    data = struct.pack("<HH3I", kind, flags, *words) + payload
    after = b"\x1e" + struct.pack("<I", len(definitions))
    if definitions:
        after += blob(definitions)
    return record(3, b"\x1e" + struct.pack("<I", len(data)) + blob(data) + after)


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


def layer_definition(name, *, flags=0xD0, group_number=4):
    encoded = name.encode("cp932")
    return (
        b"\x05"
        + blob(bytes([0x11, flags, 0, 0]))
        + bytes([0x14, group_number])
        + b"\x1e"
        + struct.pack("<I", len(encoded))
        + blob(encoded)
        + b"\x0a"
    )


def color_definition(kind, value):
    return blob(b"\x12\x80\0\0") + blob(bytes([0, 0, 0, kind]) + bytes(value))


def line_type_definition(code, *, extended=False, kind=1):
    head = bytes([0 if extended else code, 0, 0x20 if extended else 0, kind])
    return blob(b"\x13\x80\x01\0") + blob(
        head + struct.pack("<3I", 0, code, 0) + numbers(1.0)
    )


def custom_line_type_definition(name, *, count=12):
    return (
        blob(bytes([0x13, 0, count, 0]))
        + blob(bytes([0, 0, 0, 2]) + bytes(16 * count - 4))
        + b"\x1e"
        + struct.pack("<I", len(name))
        + blob(name)
    )


def width_definition(millimetres, *, kind=1):
    return blob(b"\x14\0\x01\0") + blob(
        bytes([0, 0, 0, kind]) + bytes(4) + numbers(millimetres)
    )


def styled(words, *definitions, kind=0x10, coords=(0.0, 0.0, 1.0, 1.0), **options):
    return shape(
        kind,
        numbers(*coords),
        words=words,
        definitions=b"".join(definitions),
        **options,
    )


LAYER, FIRST = 0x0400_0003, 0x8000_0000


def resolved(item):
    return (
        item.layer_name,
        item.color_index,
        item.color_rgb,
        item.line_type_kind,
        item.line_type_code,
        item.line_type_name,
        item.line_width_mm,
    )


def test_layer_colour_line_type_and_width_come_from_the_first_use():
    figures = group(
        1,
        0x170,
        # Every word used for the first time: layer, colour, line type, width.
        styled(
            (FIRST | LAYER, FIRST | 5, FIRST | 0x0007_8004),
            layer_definition("給水"),
            color_definition(1, [5, 0, 0, 0]),
            line_type_definition(3),
            width_definition(0.2),
        ),
        styled((LAYER, 5, 0x0007_0004)),
        # A colour given as red, green and blue, an extended line type, and a
        # width which follows the layer.
        styled(
            (LAYER, FIRST | 274, FIRST | 0x0001_8026),
            color_definition(2, [0x80, 0x00, 0x7F, 0]),
            line_type_definition(97, extended=True),
            width_definition(0.0, kind=0x7F),
        ),
        # A shape which is not returned can be the first to use a number.
        shape(
            0x68,
            struct.pack("<II", 1, 1) + numbers(0, 0, 0),
            flags=0x4000,
            words=(LAYER, FIRST | 3, 0x0007_0004),
            definitions=color_definition(1, [1, 0, 0, 0]),
        ),
        styled((LAYER, 3, 0x0007_0004)),
        # A line type with a pattern of its own is known by its name.
        styled(
            (LAYER, 5, 0x0007_800D),
            custom_line_type_definition(b"CENTER"),
        ),
        # A colour and a line type which follow the layer, and numbers which
        # nothing defines.
        styled(
            (LAYER, FIRST | 17, 0x0007_8006),
            color_definition(0x7F, [0, 0, 0, 0]),
            line_type_definition(0, kind=0x7F),
        ),
        styled((0x0100_0009, 40, 0x0009_0009)),
    )
    first, again, mixed, after_hidden, named, follows, unknown = only_sheet(
        figures
    ).shapes()
    assert resolved(first) == ("給水", 5, None, "basic", 3, None, 0.2)
    assert resolved(again) == resolved(first)
    assert resolved(mixed) == (
        "給水",
        None,
        (0x80, 0x00, 0x7F),
        "extended",
        97,
        None,
        None,
    )
    assert resolved(after_hidden) == ("給水", 1, None, "basic", 3, None, 0.2)
    assert resolved(named) == ("給水", 5, None, "custom", None, "CENTER", 0.2)
    assert resolved(follows) == ("給水", None, None, None, None, None, 0.2)
    assert resolved(unknown) == (None,) * 7
    # The numbers themselves are unchanged.
    assert (first.layer, first.color, first.line_type, first.line_width) == (
        (4, 3),
        5,
        4,
        7,
    )


def test_a_sheet_takes_the_definitions_it_lacks_from_the_other_sheets():
    defining = group(
        1,
        0x170,
        styled(
            (FIRST | LAYER, FIRST | 5, FIRST | 0x0007_8004),
            layer_definition("排水"),
            color_definition(1, [5, 0, 0, 0]),
            line_type_definition(3),
            width_definition(0.3),
        ),
        styled((LAYER, FIRST | 9, 0x0007_0004), color_definition(1, [2, 0, 0, 0])),
    )
    using = group(2, 0x170, styled((LAYER, 5, 0x0007_0004)), styled((LAYER, 9, 0)))
    other = group(
        3,
        0x170,
        styled((LAYER, FIRST | 9, 0x0007_0004), color_definition(1, [3, 0, 0, 0])),
    )
    doc = eztfas.read(
        drawing(sheet("甲", 1, defining), sheet("乙", 2, using), sheet("丙", 3, other))
    )
    a, b, c = (s.shapes() for s in doc.sheets)
    assert resolved(b[0]) == resolved(a[0]) == ("排水", 5, None, "basic", 3, None, 0.3)
    # Two sheets give colour 9 different meanings: neither is taken over.
    assert (a[1].color_index, b[1].color_index, c[0].color_index) == (2, None, 3)
    assert b[1].layer_name == "排水" and resolved(b[1])[3:] == (None,) * 4


def test_definitions_of_another_form_leave_the_numbers_unresolved():
    cut_short = color_definition(1, [5, 0, 0, 0])[:-1]
    figures = group(
        1,
        0x170,
        styled((FIRST | LAYER, FIRST | 5, 0), b"\x05" + blob(b"\x99\0\0\0")),
        styled((LAYER, FIRST | 6, 0), cut_short),
        styled((LAYER, FIRST | 7, 0), blob(b"\x12\x80\0\0") + blob(bytes(3))),
        styled(
            (LAYER, FIRST | 8, FIRST | 0x0003_0000),
            color_definition(1, [4, 0, 0, 0]),
            width_definition(-1.0),
        ),
    )
    shapes = only_sheet(figures).shapes()
    assert [resolved(s) for s in shapes[:3]] == [(None,) * 7] * 3
    assert resolved(shapes[3]) == (None, 4, None, None, None, None, None)


def table_layer(word, state, *definitions, attributes=(1, 1, 1)):
    """One entry of the layer table. ``definitions`` follow the word they define:
    layer, colour, line type, line width."""
    following = {0x11: b"", 0x12: b"", 0x13: b"", 0x14: b""}
    for definition in definitions:
        # A layer definition is a group; the others open with their class.
        following[definition[6] if definition[0] == 5 else definition[5]] = definition
    color, line_type, line_width = attributes
    return (
        b"\x05"
        + blob(struct.pack("<I", word))
        + following[0x11]
        + b"\x05"
        + bytes([0x14, state])
        + blob(struct.pack("<I", color))
        + following[0x12]
        + blob(struct.pack("<H", line_type))
        + following[0x13]
        + blob(struct.pack("<H", line_width))
        + following[0x14]
        + b"\x1e\0\0\0\0"
        + blob(b"")
        + b"\x0a"
        + b"\x05\x1e\x01\0\0\0\x0a"
        + b"\x1e\0\0\0\0"
        + b"\x0a"
    )


def layer_table(*groups, tail=b"", keep=None):
    """The settings stream with the layer table: groups of (number, entries).
    ``keep`` cuts the table after that many bytes."""
    body = struct.pack("<II", 1, 0) + b"\x05\x1e\0\0\0\0\x05\x1e\0\0\0\0\x0a"
    for number, entries in groups:
        body += (
            b"\x05\x19"
            + struct.pack("<H", number)
            + b"\x1e"
            + struct.pack("<I", len(entries))
            + b"".join(entries)
            + b"\x05\x1e\0\0\0\0\x0a"
            + b"\x0a"
        )
    body = (body + tail + b"\x0a")[:keep]
    records = struct.pack("<IHH", 8, 0x17, 2)
    records += struct.pack("<IHH", 8 + len(body), 0x1001, 2) + body
    return outer(2, 0x2001, zlib.compress(records))


def with_layers(table, *figures):
    block = sheet_block("検証", 2, bytes(160), *figures)
    return eztfas.read(bytes(native_file({2: table, 5: block}))).sheets[0].shapes()


SHOWN, OFF = 0x0400_0003, 0x0400_0005


def test_layer_table_gives_the_state_of_each_layer():
    table = layer_table(
        (
            4,
            [
                table_layer(FIRST | SHOWN, 3, layer_definition("給水")),
                table_layer(FIRST | OFF, 0, layer_definition("補助")),
                table_layer(0x0400_0006, 1),
            ],
        ),
        (5, [table_layer(FIRST | 0x0500_0001, 2, layer_definition("電気"))]),
    )
    figures = group(
        1,
        0x170,
        styled((SHOWN, 0, 0)),
        styled((OFF, 0, 0)),
        styled((0x0400_0006, 0, 0)),
        styled((0x0500_0001, 0, 0)),
        styled((0x0400_0009, 0, 0)),
    )
    shown, off, locked, other_group, unlisted = with_layers(table, figures)
    assert [s.layer_displayed for s in (shown, off, locked, other_group)] == [
        True,
        False,
        True,
        False,
    ]
    assert unlisted.layer_displayed is None
    # The table also names the layers no shape record defines.
    assert (shown.layer_name, off.layer_name, other_group.layer_name) == (
        "給水",
        "補助",
        "電気",
    )
    # Without a table nothing is known about the layers.
    assert [s.layer_displayed for s in only_sheet(figures).shapes()] == [None] * 5


def test_layer_table_defines_numbers_the_sheets_only_use():
    table = layer_table(
        (
            4,
            [
                table_layer(
                    FIRST | SHOWN,
                    3,
                    layer_definition("排水"),
                    color_definition(1, [3, 0, 0, 0]),
                    line_type_definition(1),
                    width_definition(0.5),
                    attributes=(FIRST | 9, 0x8004, 0x8007),
                ),
                table_layer(
                    FIRST | OFF,
                    3,
                    layer_definition("通気"),
                    custom_line_type_definition(b"CENTER"),
                    attributes=(9, 0x800D, 7),
                ),
            ],
        )
    )
    figures = group(
        1, 0x170, styled((SHOWN, 9, 0x0007_0004)), styled((OFF, 9, 0x0007_000D))
    )
    first, second = with_layers(table, figures)
    assert resolved(first) == ("排水", 3, None, "basic", 1, None, 0.5)
    assert resolved(second) == ("通気", 3, None, "custom", None, "CENTER", 0.5)
    assert (first.layer_displayed, second.layer_displayed) == (True, True)


def test_layer_table_of_another_form_keeps_what_was_read_before():
    good = table_layer(FIRST | SHOWN, 0, layer_definition("給水"))
    figures = group(1, 0x170, styled((SHOWN, 0, 0)), styled((OFF, 0, 0)))
    for broken in (
        # An entry cut short, an unknown tag, and groups nested without end.
        table_layer(FIRST | OFF, 0, layer_definition("補助"))[:-9],
        b"\x05" + blob(struct.pack("<I", OFF)) + b"\x05\x77",
        b"\x05" + blob(struct.pack("<I", OFF)) + b"\x05\x14\0" + b"\x05" * 64,
    ):
        first, second = with_layers(layer_table((4, [good, broken])), figures)
        assert (first.layer_displayed, second.layer_displayed) == (False, None)
    # A table cut inside its first entry, and one too short to hold anything.
    for table in (layer_table((4, [good]), keep=40), layer_table(keep=4)):
        first, second = with_layers(table, figures)
        assert (first.layer_displayed, second.layer_displayed) == (None, None)


def by_layer(tag, size):
    """A definition which names no value: the shape takes the value of its layer."""
    return blob(tag) + blob(bytes([2, 0, 0, 0x7F]) + bytes(size - 4))


COLOR_BY_LAYER = by_layer(b"\x12\x80\0\0", 8)
LINE_TYPE_BY_LAYER = by_layer(b"\x13\x80\x01\0", 24)
WIDTH_BY_LAYER = by_layer(b"\x14\0\x01\0", 16)
# Colour 17, line type 6 and width 2, each used for the first time.
FOLLOWS = (FIRST | 17, FIRST | (2 << 16) | 0x8006)


def test_a_shape_which_follows_its_layer_takes_the_values_of_the_layer():
    table = layer_table(
        (
            4,
            [
                table_layer(
                    FIRST | SHOWN,
                    3,
                    layer_definition("給水"),
                    color_definition(2, [10, 20, 30, 0]),
                    line_type_definition(97, extended=True),
                    width_definition(0.35),
                    attributes=(FIRST | 40, 0x8000 | 41, 0x8000 | 42),
                ),
                # A layer which names no values either.
                table_layer(
                    FIRST | OFF,
                    3,
                    layer_definition("補助"),
                    COLOR_BY_LAYER,
                    LINE_TYPE_BY_LAYER,
                    WIDTH_BY_LAYER,
                    attributes=(FIRST | 50, 0x8000 | 51, 0x8000 | 52),
                ),
            ],
        )
    )
    figures = group(
        1,
        0x170,
        styled((SHOWN, *FOLLOWS), COLOR_BY_LAYER, LINE_TYPE_BY_LAYER, WIDTH_BY_LAYER),
        styled((OFF, 17, (2 << 16) | 6)),
        styled((0x0400_0009, 17, (2 << 16) | 6)),
        # The colour of the layer where the shape has a line type of its own.
        styled((SHOWN, 17, 0x8007), line_type_definition(3)),
    )
    on_layer, on_empty_layer, unlisted, mixed = with_layers(table, figures)
    assert resolved(on_layer) == (
        "給水",
        None,
        (10, 20, 30),
        "extended",
        97,
        None,
        0.35,
    )
    assert resolved(on_empty_layer) == ("補助", None, None, None, None, None, None)
    assert resolved(unlisted) == (None,) * 7
    assert resolved(mixed) == ("給水", None, (10, 20, 30), "basic", 3, None, None)
    # Without a layer table the values of the layer are not known.
    assert resolved(only_sheet(figures).shapes()[0]) == (None,) * 7


def test_the_colour_kept_for_reference_lines_is_the_grey_it_is_drawn_in():
    reference = blob(b"\x12\x80\0\0") + blob(
        bytes([0x14, 0, 0x10, 0x7F, 0x10, 0, 0, 0])
    )
    another = blob(b"\x12\x80\0\0") + blob(bytes([0x14, 0, 0x10, 0x7F, 0x11, 0, 0, 0]))
    figures = group(
        1,
        0x170,
        styled((LAYER, FIRST | 23, 0), reference),
        styled((LAYER, 23, 0)),
        styled((LAYER, FIRST | 24, 0), another),
    )
    first, again, other = only_sheet(figures).shapes()
    assert (first.color_index, first.color_rgb) == (None, (128, 128, 128))
    assert again.color_rgb == (128, 128, 128)
    assert (other.color_index, other.color_rgb) == (None, None)
