use eztfas_core::{read, Geometry, Layout, ParseLimits, SheetState};
use flate2::{write::ZlibEncoder, Compression};
use std::io::Write;

fn record(tag: u16, body: &[u8]) -> Vec<u8> {
    let mut out = ((8 + body.len()) as u32).to_le_bytes().to_vec();
    out.extend(tag.to_le_bytes());
    out.extend(5u16.to_le_bytes());
    out.extend(body);
    out
}

fn numbers(values: &[f64]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

const WORDS: [u32; 3] = [0x8300_0015, 0x8000_0102, 0x8005_8009];

fn shape(kind: u16, flags: u16, payload: &[u8]) -> Vec<u8> {
    let mut data = kind.to_le_bytes().to_vec();
    data.extend(flags.to_le_bytes());
    data.extend(WORDS.iter().flat_map(|w| w.to_le_bytes()));
    data.extend(payload);
    let size = (data.len() as u32).to_le_bytes();
    let mut body = vec![0x1e];
    body.extend(size);
    body.push(0x0f);
    body.extend(size);
    body.extend(data);
    body.extend([0x1e, 0, 0, 0, 0]);
    record(3, &body)
}

fn polygon(flags: u16, open: u32, points: &[(f64, f64)]) -> Vec<u8> {
    let mut payload = (points.len() as u32).to_le_bytes().to_vec();
    payload.extend(open.to_le_bytes());
    for &(x, y) in points {
        payload.extend(numbers(&[x, y]));
    }
    shape(0x38, flags, &payload)
}

fn group(figure: u32, kind: u32, members: &[Vec<u8>]) -> Vec<u8> {
    let mut head = figure.to_le_bytes().to_vec();
    head.extend(kind.to_le_bytes());
    let mut out = record(2, &head);
    out.extend(members.concat());
    out.extend(record(5, &[]));
    out
}

fn key(pair: (u32, u32)) -> Vec<u8> {
    let mut out = vec![5, 0x1e];
    out.extend(pair.0.to_le_bytes());
    out.push(0x1e);
    out.extend(pair.1.to_le_bytes());
    out.push(0x0a);
    out
}

/// One sheet in section 5 of an otherwise empty compact drawing.
fn drawing(state: [u8; 4], flags: u32, layout: (u32, u32), figures: &[Vec<u8>]) -> Vec<u8> {
    let mut stream = record(0x1002, &[]);
    let mut settings = vec![0; 160];
    settings[8..12].copy_from_slice(&state);
    stream.extend(record(0x1004, &settings));
    stream.extend(record(
        0x1005,
        b"\0\0\0\x80A\0\0\0\x0f\x04\0\0\0\x12\x80\0\0",
    ));
    let mut link = vec![5];
    link.extend(key((1, 777)));
    link.push(0x1e);
    link.extend(flags.to_le_bytes());
    for pair in [layout, (3, 4), (0, 0)] {
        link.extend(key(pair));
    }
    for value in 1..=12 {
        link.push(0x2d);
        link.extend(f64::from(value).to_le_bytes());
    }
    stream.extend(record(0x1006, &link));
    stream.extend(record(0x1003, &[]));
    stream.extend(figures.concat());
    let mut packer = ZlibEncoder::new(Vec::new(), Compression::default());
    packer.write_all(&stream).unwrap();
    let packed = packer.finish().unwrap();

    let mut out = b"TFAS".to_vec();
    out.resize(88, 0);
    out.resize(328, 0xff);
    out.extend(((8 + packed.len()) as u32).to_le_bytes());
    out.extend(0x2001u16.to_le_bytes());
    out.extend(5u16.to_le_bytes());
    out.extend(packed);
    out.resize(out.len().next_multiple_of(8), 0);
    let end = out.len() as u32;
    out[120..124].copy_from_slice(&328u32.to_le_bytes());
    out[124..128].copy_from_slice(&end.to_le_bytes());
    out
}

#[test]
fn nested_shapes_keep_flags_fill_and_owner() {
    let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
    let mut paint = 0x116u32.to_le_bytes().to_vec();
    paint.extend([0x80, 0xff, 0x00, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let duct = group(
        7,
        0x500,
        &[
            group(
                8,
                0x508,
                &[
                    record(4, &paint),
                    polygon(0x4000, 0, &square),
                    polygon(0, 1, &square[..3]),
                ],
            ),
            group(
                9,
                0x5f0,
                &[
                    shape(0x20, 0x0001, &numbers(&[0.0, 5.0, -5.0])),
                    shape(0x20, 0x8001, &numbers(&[90.0, 5.0, -5.0])),
                    shape(0x48, 0x8000, &numbers(&[1.0, 2.0, 3.0, 4.0, 2.0, 1.0, 5.0])),
                ],
            ),
            shape(
                0x68,
                0x4000,
                &[&[1u8, 0, 0, 0, 1, 0, 0, 0][..], &numbers(&[0.0; 3])].concat(),
            ),
            shape(0x99, 0, &[]),
        ],
    );
    let data = drawing([1, 0, 0, 0], 0x1000, (0, 0), &[duct]);
    let doc = read(&data, &ParseLimits::default()).unwrap();
    assert!(doc.unread_sheet_blocks.is_empty());
    let sheet = &doc.sheets[0];
    assert!(sheet.entities.is_empty() && sheet.direct.is_empty());
    assert_eq!(
        (
            sheet.skipped_objects,
            sheet.spatial_shapes,
            sheet.unread_shapes
        ),
        (1, 1, 1)
    );
    assert_eq!(
        sheet.state,
        Some(SheetState {
            displayed: true,
            editable: false,
            current: false
        })
    );
    assert_eq!(sheet.layout, Some(Layout::Model));

    let [region, path, free_end, joined_end, bend] = &sheet.shapes[..] else {
        panic!("expected five shapes, got {}", sheet.shapes.len());
    };
    assert_eq!(
        region.geometry,
        Geometry::Polyline {
            points: square.to_vec(),
            closed: true,
            fill: Some((0x80, 0xff, 0x00)),
        }
    );
    assert!(matches!(
        &path.geometry,
        Geometry::Polyline { points, closed: false, fill: None } if points.len() == 3
    ));
    assert_eq!(
        free_end.geometry,
        Geometry::Line {
            start: (0.0, 5.0),
            end: (0.0, -5.0)
        }
    );
    assert_eq!(
        bend.geometry,
        Geometry::Arc {
            center: (1.0, 2.0),
            radius: 3.0,
            start: (4.0, 2.0),
            end: (1.0, 5.0),
        }
    );
    assert_eq!(
        sheet.shapes.iter().map(|s| s.hidden()).collect::<Vec<_>>(),
        [true, false, false, true, false]
    );
    for shape in &sheet.shapes {
        assert_eq!(
            (shape.figure, shape.figure_type, shape.depth),
            (7, 0x500, 2)
        );
        assert_eq!(shape.attributes, WORDS);
        assert_eq!(
            (
                shape.layer(),
                shape.color(),
                shape.line_type(),
                shape.line_width()
            ),
            ((3, 21), 258, 9, 5)
        );
        let (outer, inner) = shape.source;
        assert_eq!(doc.raw.record(outer, Some(inner)).unwrap().subtype, 3);
    }
    assert_eq!(region.owner_type, 0x508);
    assert_eq!(joined_end.owner_type, 0x5f0);
}

#[test]
fn sheet_of_a_print_layout_reports_its_window() {
    let data = drawing([0, 0, 0, 1], 0x1_1300, (0x51, 9), &[]);
    let doc = read(&data, &ParseLimits::default()).unwrap();
    let sheet = &doc.sheets[0];
    assert_eq!(sheet.native_key, Some((1, 777)));
    // The current sheet is shown and editable whatever its stored switches say.
    assert_eq!(
        sheet.state,
        Some(SheetState {
            displayed: true,
            editable: true,
            current: true
        })
    );
    let Some(Layout::Page { key, viewport }) = &sheet.layout else {
        panic!("expected a print layout");
    };
    assert_eq!(*key, (0x51, 9));
    assert_eq!(
        (
            viewport.origin,
            viewport.width,
            viewport.height,
            viewport.placement
        ),
        (
            (1.0, 2.0, 3.0),
            (4.0, 5.0, 6.0),
            (7.0, 8.0, 9.0),
            (10.0, 11.0, 12.0)
        )
    );
    assert_eq!((doc.paper, doc.scale_denominator), (None, None));

    // A layout key which contradicts the flag word leaves the layout unknown.
    for (flags, layout) in [(0x1000, (0x51, 9)), (0x1_1300, (0, 0))] {
        let data = drawing([1, 0, 1, 0], flags, layout, &[]);
        let doc = read(&data, &ParseLimits::default()).unwrap();
        assert_eq!(doc.sheets[0].layout, None);
        assert_eq!(doc.sheets[0].native_key, Some((1, 777)));
    }
}
