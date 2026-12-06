use eztfas_core::{read, Color, Geometry, Layout, LineType, ParseLimits, SheetState};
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

fn blob(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x0f];
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out
}

/// A line with its attribute words and the definitions stored after it.
fn styled_line(words: [u32; 3], definitions: &[u8]) -> Vec<u8> {
    let mut data = vec![0x10, 0, 0, 0];
    data.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    data.extend(numbers(&[0.0, 0.0, 1.0, 1.0]));
    let mut body = vec![0x1e];
    body.extend((data.len() as u32).to_le_bytes());
    body.extend(blob(&data));
    body.push(0x1e);
    body.extend((definitions.len() as u32).to_le_bytes());
    if !definitions.is_empty() {
        body.extend(blob(definitions));
    }
    record(3, &body)
}

#[test]
fn numbers_resolve_through_the_definitions_of_their_first_use() {
    const FIRST: u32 = 0x8000_0000;
    const LAYER: u32 = 0x0400_0003;
    let name = [0x8b, 0x8b, 0x90, 0x85]; // 給水 in Shift_JIS
    let definitions = [
        // Layer: class, a byte, the length of the name and the name.
        vec![0x05],
        blob(&[0x11, 0xd0, 0, 0]),
        vec![0x14, 4, 0x1e, 4, 0, 0, 0],
        blob(&name),
        vec![0x0a],
        // Colour 274 as red, green and blue.
        blob(&[0x12, 0x80, 0, 0]),
        blob(&[0, 0, 0, 2, 0x80, 0x00, 0x7f, 0]),
        // Line type 4 as basic line type 3.
        blob(&[0x13, 0x80, 1, 0]),
        blob(
            &[
                &[3u8, 0, 0, 1, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0][..],
                &numbers(&[1.0]),
            ]
            .concat(),
        ),
        // Width 7 as 0.2 mm.
        blob(&[0x14, 0, 1, 0]),
        blob(&[&[0u8, 0, 0, 1, 0, 0, 0, 0][..], &numbers(&[0.2])].concat()),
    ]
    .concat();
    let figure = group(
        1,
        0x170,
        &[
            styled_line(
                [FIRST | LAYER, FIRST | 274, FIRST | 0x0007_8004],
                &definitions,
            ),
            styled_line([LAYER, 274, 0x0007_0004], &[]),
            styled_line([LAYER, 5, 0x0009_0001], &[]),
        ],
    );
    let data = drawing([1, 0, 1, 0], 0x1000, (0, 0), &[figure]);
    let doc = read(&data, &ParseLimits::default()).unwrap();
    let sheet = &doc.sheets[0];
    let [first, again, unknown] = &sheet.shapes[..] else {
        panic!("expected three shapes");
    };
    for shape in [first, again] {
        assert_eq!(sheet.styles.layer_name(shape), Some("給水"));
        assert_eq!(
            sheet.styles.color(shape),
            Some(&Color::Rgb((0x80, 0x00, 0x7f)))
        );
        assert_eq!(sheet.styles.line_type(shape), Some(&LineType::Basic(3)));
        assert_eq!(sheet.styles.line_width_mm(shape), Some(0.2));
    }
    assert_eq!(
        (first.color(), first.line_type(), first.line_width()),
        (274, 4, 7)
    );
    assert_eq!(sheet.styles.layer_name(unknown), Some("給水"));
    assert_eq!(sheet.styles.color(unknown), None);
    assert_eq!(sheet.styles.line_type(unknown), None);
    assert_eq!(sheet.styles.line_width_mm(unknown), None);
}

/// Put a settings stream with these inner records before the sheet of `file`.
fn with_settings(file: &[u8], records: &[u8]) -> Vec<u8> {
    let mut packer = ZlibEncoder::new(Vec::new(), Compression::default());
    packer.write_all(records).unwrap();
    let packed = packer.finish().unwrap();
    let mut out = file[..328].to_vec();
    out.extend(((8 + packed.len()) as u32).to_le_bytes());
    out.extend(0x2001u16.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(packed);
    out.resize(out.len().next_multiple_of(8), 0);
    let sheets = out.len() as u32;
    out.extend(&file[328..]);
    let end = out.len() as u32;
    out[96..100].copy_from_slice(&328u32.to_le_bytes());
    out[100..104].copy_from_slice(&sheets.to_le_bytes());
    out[120..124].copy_from_slice(&sheets.to_le_bytes());
    out[124..128].copy_from_slice(&end.to_le_bytes());
    out
}

#[test]
fn layer_table_tells_which_layers_are_displayed() {
    const SHOWN: u32 = 0x0400_0003;
    const OFF: u32 = 0x0400_0005;
    // One entry: the layer word, its state, and the numbers of its colour,
    // line type and line width, none of them defined here.
    let entry = |layer: u32, state: u8| {
        [
            vec![0x05],
            blob(&layer.to_le_bytes()),
            vec![0x05, 0x14, state],
            blob(&1u32.to_le_bytes()),
            blob(&1u16.to_le_bytes()),
            blob(&1u16.to_le_bytes()),
            vec![0x1e, 0, 0, 0, 0],
            blob(&[]),
            vec![0x0a, 0x05, 0x1e, 1, 0, 0, 0, 0x0a, 0x1e, 0, 0, 0, 0, 0x0a],
        ]
        .concat()
    };
    let table = [
        vec![1, 0, 0, 0, 0, 0, 0, 0],
        vec![0x05, 0x1e, 0, 0, 0, 0, 0x05, 0x1e, 0, 0, 0, 0, 0x0a],
        // Group 4 with two layers, then the order list of the group.
        vec![0x05, 0x19, 4, 0, 0x1e, 2, 0, 0, 0],
        entry(SHOWN, 3),
        entry(OFF, 0),
        vec![0x05, 0x1e, 0, 0, 0, 0, 0x0a, 0x0a, 0x0a],
    ]
    .concat();
    let mut records = ((8 + table.len()) as u32).to_le_bytes().to_vec();
    records.extend(0x1001u16.to_le_bytes());
    records.extend(2u16.to_le_bytes());
    records.extend(&table);

    let figure = group(
        1,
        0x170,
        &[
            styled_line([SHOWN, 0, 0], &[]),
            styled_line([OFF, 0, 0], &[]),
            styled_line([0x0400_0009, 0, 0], &[]),
        ],
    );
    let plain = drawing([1, 0, 1, 0], 0x1000, (0, 0), &[figure]);
    let doc = read(&with_settings(&plain, &records), &ParseLimits::default()).unwrap();
    let sheet = &doc.sheets[0];
    let states: Vec<_> = sheet
        .shapes
        .iter()
        .map(|shape| sheet.styles.layer_displayed(shape))
        .collect();
    assert_eq!(states, [Some(true), Some(false), None]);

    let doc = read(&plain, &ParseLimits::default()).unwrap();
    let sheet = &doc.sheets[0];
    assert!(sheet
        .shapes
        .iter()
        .all(|shape| sheet.styles.layer_displayed(shape).is_none()));
}

#[test]
fn a_shape_which_follows_its_layer_takes_the_colour_of_the_layer() {
    const FIRST: u32 = 0x8000_0000;
    const LAYER: u32 = 0x0400_0003;
    let class = blob(&[0x12, 0x80, 0, 0]);
    // The layer has colour 40, defined here as indexed colour 3.
    let table = [
        vec![1, 0, 0, 0, 0, 0, 0, 0],
        vec![0x05, 0x1e, 0, 0, 0, 0, 0x05, 0x1e, 0, 0, 0, 0, 0x0a],
        vec![0x05, 0x19, 4, 0, 0x1e, 1, 0, 0, 0, 0x05],
        blob(&LAYER.to_le_bytes()),
        vec![0x05, 0x14, 3],
        blob(&(FIRST | 40).to_le_bytes()),
        class.clone(),
        blob(&[0, 0, 0, 1, 3, 0, 0, 0]),
        blob(&1u16.to_le_bytes()),
        blob(&1u16.to_le_bytes()),
        vec![0x0a, 0x0a, 0x0a, 0x0a],
    ]
    .concat();
    let mut records = ((8 + table.len()) as u32).to_le_bytes().to_vec();
    records.extend(0x1001u16.to_le_bytes());
    records.extend(2u16.to_le_bytes());
    records.extend(&table);

    // Colour 17 names no value: the shape follows its layer. Colour 23 is the
    // one kept for reference lines.
    let by_layer = [class.clone(), blob(&[2, 0, 0, 0x7f, 0, 0, 0, 0])].concat();
    let reference = [class, blob(&[0x14, 0, 0x10, 0x7f, 0x10, 0, 0, 0])].concat();
    let figure = group(
        1,
        0x170,
        &[
            styled_line([LAYER, FIRST | 17, 0], &by_layer),
            styled_line([0x0400_0009, 17, 0], &[]),
            styled_line([LAYER, FIRST | 23, 0], &reference),
        ],
    );
    let plain = drawing([1, 0, 1, 0], 0x1000, (0, 0), &[figure]);
    let doc = read(&with_settings(&plain, &records), &ParseLimits::default()).unwrap();
    let sheet = &doc.sheets[0];
    let colors: Vec<_> = sheet
        .shapes
        .iter()
        .map(|shape| sheet.styles.color(shape))
        .collect();
    assert_eq!(
        colors,
        [
            Some(&Color::Index(3)),
            None,
            Some(&Color::Rgb((128, 128, 128)))
        ]
    );

    let doc = read(&plain, &ParseLimits::default()).unwrap();
    let sheet = &doc.sheets[0];
    assert_eq!(sheet.styles.color(&sheet.shapes[0]), None);
}
