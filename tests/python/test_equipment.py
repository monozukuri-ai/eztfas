"""Independent, in-memory drawing changes for equipment ports and link resolution."""

import struct

from test_document import drawing, line, record, sheet

import eztfas


def attribute(code, payload):
    return record(4, struct.pack("<I", code) + payload)


def equipment_record(fig, catalog, xyz, attributes, object_type):
    geometry = struct.pack("<I12xI4x", 0x40000068, len(xyz))
    geometry += b"".join(struct.pack("<3d", *point) for point in xyz)
    envelope = (
        b"\x1e"
        + struct.pack("<I", len(geometry))
        + b"\x0f"
        + struct.pack("<I", len(geometry))
    )
    return (
        record(2, struct.pack("<II", fig, object_type))
        + attribute(0x503, catalog.ljust(40, b"\0"))
        + attributes
        + record(3, envelope + geometry)
        + record(5)
    )


def pipe(
    fig, xyz, *, nominal=50, links=(), catalog=b"PIPEGPVA", indices=(0, 1), children=b""
):
    rows = b"".join(struct.pack("<H4xH16x", index, nominal) for index in indices)
    refs = b"".join(
        struct.pack("<IHHHHI", peer, vertex, 0, local, flag, 0)
        for local, peer, vertex, flag in links
    )
    attrs = attribute(0x50B, rows) + (attribute(0x501, refs) if refs else b"")
    return equipment_record(fig, catalog, xyz, attrs + children, 0x600)


def test_duct_port_order_sizes_and_japanese_system():
    xyz = [(0, 0, 100), (50, 0, 100), (70, 90, 100)]
    name = "給気系統".encode("cp932").ljust(512, b"\0")

    def duct(fig, code, sizes, shape):
        table = b"".join(
            struct.pack("<H6xHH8xB11x", i, w, h, shape)
            for i, (w, h) in zip((2, 0), sizes, strict=True)
        )
        return equipment_record(
            fig, code, xyz, attribute(0x50A, table) + attribute(0x523, name), 0x500
        )

    rect = duct(2, b"DDCTD01SCT", [(450, 250), (300, 200)], 2)
    round_ = duct(3, b"DSPID01SCT", [(250, 250), (200, 200)], 0)
    a, b = eztfas.read(drawing(sheet("空調", 1, rect, round_))).sheets[0].equipment
    assert (a.kind, b.kind) == ("rectangular_duct_transition", "round_duct_reducer")
    assert a.system_name == b.system_name == "給気系統"
    for part in (a, b):
        assert [(p.number, p.vertex_index, p.xyz) for p in part.ports] == [
            (1, 2, xyz[2]),
            (2, 0, xyz[0]),
        ]
    assert [(p.width, p.height, p.diameter, p.nominal_diameter) for p in a.ports] == [
        (450, 250, None, None),
        (300, 200, None, None),
    ]
    assert [(p.diameter, p.width, p.height, p.nominal_diameter) for p in b.ports] == [
        (250, None, None, None),
        (200, None, None, None),
    ]


def test_pipe_diameter_and_elevation_are_independent():
    for nominal, z in ((50, 100), (80, 100), (50, 400)):
        endpoints = [(0, 0, z), (3000, 0, z)]
        raw = drawing(
            sheet("給水", 1, pipe(9, endpoints, nominal=nominal, children=line()))
        )
        doc = eztfas.read(raw)
        (s,) = doc.sheets
        (part,) = s.equipment
        assert isinstance(part, eztfas.Equipment)
        assert (part.id, part.kind, part.system_name) == (9, "straight_pipe", None)
        assert doc.raw.record(*part.source).subtype == 2
        assert s.query("LINE TEXT") == [] and s.skipped_objects == 1
        assert [
            (p.number, p.xyz, p.nominal_diameter, p.connection, p.peer)
            for p in part.ports
        ] == [(i, xyz, nominal, "open", None) for i, xyz in enumerate(endpoints, 1)]


def test_only_same_sheet_reciprocal_references_connect():
    diagonal = [(0, 0, 0), (10, 10, 0)]
    other = [(0, 10, 0), (10, 0, 0)]
    a = pipe(10, diagonal, links=[(1, 20, 0, 0)])
    b = pipe(20, [(10, 10, 0), (20, 10, 0)], links=[(0, 10, 1, 0)])
    c = pipe(30, other)
    doc = eztfas.read(
        drawing(
            sheet("接続", 1, a, b, c),
            sheet("別", 2, pipe(10, diagonal), pipe(20, diagonal)),
        )
    )
    left, right, cross = doc.sheets[0].equipment
    assert left.ports[1].peer == (20, 1) and right.ports[0].peer == (10, 2)
    assert left.ports[1].connection == right.ports[0].connection == "connected"
    assert all(p.connection == "open" for p in cross.ports)
    assert all(
        p.connection == "open" for part in doc.sheets[1].equipment for p in part.ports
    )
    # Coincident endpoints with an absent, one-sided, opaque or ambiguous peer.
    for peers in (
        [],
        [pipe(20, diagonal)],
        [pipe(20, diagonal, catalog=b"UNKNOWN")],
        [b, b],
        [pipe(20, diagonal, links=[(0, 10, 1, 2)])],
    ):
        parts = eztfas.read(drawing(sheet("接続", 1, a, *peers))).sheets[0].equipment
        assert (
            parts[0].ports[1].connection == "unresolved"
            and parts[0].ports[1].peer is None
        )
        if peers:
            for peer in parts[1:]:
                assert peer.ports[0].connection == "unresolved"


def test_incoming_reference_from_unrecognized_part_keeps_port_unresolved():
    xyz = [(0, 0, 0), (10, 0, 0)]
    opaque = pipe(99, xyz, catalog=b"UNKNOWN", links=[(1, 8, 0, 0)])
    (part,) = (
        eztfas.read(drawing(sheet("配管", 1, opaque, pipe(8, xyz)))).sheets[0].equipment
    )
    assert [(p.connection, p.peer) for p in part.ports] == [
        ("unresolved", None),
        ("open", None),
    ]


def test_bad_equipment_layout_preserves_raw_and_next_object():
    coords = [(0, 0, 0), (100, 0, 0)]
    bad = (
        pipe(1, coords, indices=(2, 0)),
        pipe(2, coords, indices=(0, 0)),
        pipe(3, [coords[0], (0, 0, float("nan"))]),
        pipe(4, coords, links=[(7, 9, 0, 0)]),
    )
    doc = eztfas.read(drawing(sheet("試験", 1, *bad, pipe(5, coords), line())))
    (s,) = doc.sheets
    assert [p.id for p in s.equipment] == [5] and len(s.query("LINE")) == 1
    assert not doc.unread_sheet_blocks and s.skipped_objects == 5
