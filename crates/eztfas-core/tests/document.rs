use eztfas_core::{read, Entity, Geometry, ParseLimits};

#[test]
fn direct_primitives_point_back_into_the_same_scan() {
    let doc = read(
        include_bytes!("fixtures/direct-2d.tfs"),
        &ParseLimits::default(),
    )
    .unwrap();
    assert!(doc.unread_sheet_blocks.is_empty());
    assert_eq!(doc.sheets.len(), 2);
    let sheet = &doc.sheets[0];
    assert_eq!(sheet.name, "設備甲");
    assert_eq!(sheet.native_key, Some((1, 777)));
    assert_eq!(sheet.skipped_objects, 0);
    let [Entity::Line(line), Entity::Text(label)] = &sheet.entities[..] else {
        panic!("expected one direct line followed by one text");
    };
    assert_eq!((line.start, line.end), ((-12.5, 4.25), (8.0, -42.25)));
    assert_eq!(label.text, "検査点");
    assert_eq!(
        (label.insert, label.rotation_degrees),
        ((125.5, -375.25), 32.5)
    );
    for (outer, inner) in [line.source, label.source] {
        let record = doc.raw.record(outer, Some(inner)).unwrap();
        assert_eq!((record.location.section, record.subtype), (5, 3));
    }
    assert!(doc.sheets[1].entities.is_empty());

    // The same two figures through the list of shapes.
    assert_eq!(sheet.direct, [0, 1]);
    let [first, second] = &sheet.shapes[..] else {
        panic!("expected two shapes");
    };
    assert_eq!((first.source, second.source), (line.source, label.source));
    assert_eq!(
        first.geometry,
        Geometry::Line {
            start: line.start,
            end: line.end
        }
    );
    let Geometry::Text(text) = &second.geometry else {
        panic!("expected a text shape");
    };
    assert_eq!(
        (text.text.as_str(), text.insert),
        (label.text.as_str(), label.insert)
    );
    assert!(!first.hidden() && !second.hidden());
    assert_eq!((first.depth, first.figure_type as u16), (1, 0x10));
    assert_eq!((sheet.unread_shapes, sheet.spatial_shapes), (0, 0));
    assert!(doc.sheets[1].shapes.is_empty());
}
