use eztfas_core::{scan, ErrorKind, ParseLimits};
use flate2::{write::ZlibEncoder, Compression};
use std::io::Write;

const SAMPLE: &[u8] = include_bytes!("fixtures/structural.tfs");
const HEADER: usize = 328;

fn scan_default(data: &[u8]) -> Result<eztfas_core::RawScan, eztfas_core::Error> {
    scan(data, &ParseLimits::default())
}

fn record(group: u16, subtype: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::from(((8 + body.len()) as u32).to_le_bytes());
    bytes.extend(subtype.to_le_bytes());
    bytes.extend(group.to_le_bytes());
    bytes.extend(body);
    bytes
}

fn with_records(records: &[Vec<u8>]) -> Vec<u8> {
    let mut data = SAMPLE[..HEADER].to_vec();
    data[88..].fill(255);
    for r in records {
        data.extend(r);
        data.resize(data.len().next_multiple_of(8), 0);
    }
    let end = data.len() as u32;
    data[88..92].copy_from_slice(&(HEADER as u32).to_le_bytes());
    data[92..96].copy_from_slice(&end.to_le_bytes());
    data
}

fn compress(raw: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw).unwrap();
    enc.finish().unwrap()
}

#[test]
fn shared_fixture_keeps_source_and_expanded_spans() {
    // Hand-authored: one opaque record, an empty slot, two packed records,
    // and a grayscale 1x1 PNG followed by four bytes belonging to Tfas.
    let doc = scan_default(SAMPLE).unwrap();
    assert_eq!(
        (doc.outer_count(), doc.inner_count(), doc.stream_count()),
        (3, 2, 1)
    );
    assert_eq!(doc.sections().len(), 30);
    assert_eq!(doc.sections()[1].file_range, Some(344..344));
    assert_eq!(doc.sections()[2].file_range, None);
    assert_eq!(doc.sections()[3].record_indices, 1..2);
    assert_eq!(doc.record(0, None).unwrap().location.file_range, 328..337);
    assert_eq!(doc.record(1, None).unwrap().inner_count, Some(2));
    let inner = doc.record(1, Some(1)).unwrap();
    assert_eq!(inner.group, 5);
    assert_eq!(inner.location.section, 4);
    assert_eq!(inner.location.file_range, 344..377);
    assert_eq!(inner.location.expanded_range, Some(10..19));
    assert_eq!(inner.bytes, record(5, 10, b"c"));
    assert_eq!(doc.type_counts(true)[&(5, 10)].count, 1);
    assert_eq!(doc.diagnostics().count(), 3);
    assert!(doc.record(3, None).is_none() && doc.record(0, Some(0)).is_none());
    assert_eq!(doc.preview_png().unwrap(), &SAMPLE[400..467]);
}

#[test]
fn boundaries_and_signatures_have_distinct_errors() {
    for (data, code) in [
        (&b"TF"[..], "SHORT_SIGNATURE"),
        (&SAMPLE[..327], "SHORT_HEADER"),
        (&SAMPLE[..471], "INVALID_SECTION_RANGE"),
    ] {
        let err = scan_default(data).unwrap_err();
        assert_eq!((err.kind, err.code), (ErrorKind::Invalid, code));
    }
    assert_eq!(
        scan_default(b"ABCD").unwrap_err().kind,
        ErrorKind::Unsupported
    );
    let mut sample = SAMPLE.to_vec();
    sample.push(0);
    assert_eq!(scan_default(&sample).unwrap_err().code, "UNACCOUNTED_BYTES");
    for pos in [88, 92, 96] {
        let mut sample = SAMPLE.to_vec();
        sample[pos] ^= 1;
        assert_eq!(
            scan_default(&sample).unwrap_err().code,
            "INVALID_SECTION_RANGE"
        );
    }
    assert_eq!(
        scan_default(&with_records(&[record(2, 0, b"x")]))
            .unwrap_err()
            .file_offset,
        328
    );
    assert_eq!(
        scan_default(&with_records(&[])).unwrap().preview_png(),
        None
    );
}

#[test]
fn invalid_outer_or_inner_length_reports_the_correct_space() {
    let mut sample = SAMPLE.to_vec();
    sample[328..332].copy_from_slice(&7u32.to_le_bytes());
    assert_eq!(
        scan_default(&sample).unwrap_err().code,
        "INVALID_RECORD_LENGTH"
    );
    let mut raw = record(4, 3, b"abc");
    raw.extend([9, 0, 0]); // Fewer than eight bytes remain after the packed record.
    let err = scan_default(&with_records(&[record(1, 0x2001, &compress(&raw))])).unwrap_err();
    assert_eq!(
        (err.file_offset, err.expanded_offset, err.code),
        (328, Some(11), "SHORT_RECORD_HEADER")
    );
}

#[test]
fn zlib_requires_one_complete_stream() {
    let stream = compress(&record(1, 11, b"abc"));
    for broken in [
        stream[..stream.len() - 1].to_vec(),
        vec![0u8; 5],
        [stream.as_slice(), &[0]].concat(),
        stream.repeat(2),
    ] {
        let err = scan_default(&with_records(&[record(1, 0x2001, &broken)])).unwrap_err();
        assert_eq!((err.kind, err.file_offset), (ErrorKind::Invalid, 328));
    }
    let empty = scan_default(&with_records(&[record(1, 0x2001, &compress(&[]))])).unwrap();
    assert_eq!(empty.record(0, None).unwrap().inner_count, Some(0));
}

#[test]
fn bounded_streams_cover_exact_limits_and_multiple_output_chunks() {
    let raw = record(4, 2, &vec![0x42; 65536]);
    let outer = record(1, 0x2001, &compress(&raw));
    let sample = with_records(&[outer.clone(), outer]);
    let limits = ParseLimits {
        max_input_bytes: sample.len(),
        max_block_bytes: raw.len(),
        max_expanded_bytes: raw.len() * 2,
        max_records: 4,
    };
    let doc = scan(&sample, &limits).unwrap();
    assert_eq!(doc.expanded_bytes(), raw.len() * 2);
    assert_eq!(doc.type_counts(true)[&(4, 2)].count, 2);
    for (l, code) in [
        (
            ParseLimits {
                max_input_bytes: sample.len() - 1,
                ..limits
            },
            "INPUT_LIMIT",
        ),
        (
            ParseLimits {
                max_block_bytes: raw.len() - 1,
                ..limits
            },
            "BLOCK_LIMIT",
        ),
        (
            ParseLimits {
                max_expanded_bytes: raw.len() * 2 - 1,
                ..limits
            },
            "EXPANDED_LIMIT",
        ),
        (
            ParseLimits {
                max_records: 3,
                ..limits
            },
            "RECORD_LIMIT",
        ),
    ] {
        let err = scan(&sample, &l).unwrap_err();
        assert_eq!((err.kind, err.code), (ErrorKind::Limit, code));
    }
}

#[test]
fn preview_checks_length_and_chunk_integrity_and_excludes_trailer() {
    for index in [396, 400, 429, 466] {
        let mut data = SAMPLE.to_vec();
        data[index] ^= 1;
        assert_eq!(scan_default(&data).unwrap_err().code, "INVALID_PREVIEW");
    }
    let mut data = SAMPLE.to_vec();
    data[467..471].fill(0);
    assert_eq!(
        scan_default(&data).unwrap().preview_png(),
        Some(&SAMPLE[400..467])
    );
}
