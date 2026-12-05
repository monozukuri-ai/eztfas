use eztfas_core::{scan, ErrorKind, ParseLimits, StorageLayout};

const TABLE: usize = 0x58;
const WIDE_HEADER: usize = TABLE + 64 * 16;

fn header() -> Vec<u8> {
    let mut data = vec![0; WIDE_HEADER];
    data[..4].copy_from_slice(b"TFAS");
    data[8..10].copy_from_slice(&0x8003u16.to_le_bytes());
    data[TABLE..].fill(0xff);
    data
}

fn set_range(data: &mut [u8], number: usize, start: u64, end: u64) {
    let at = TABLE + (number - 1) * 16;
    data[at..at + 8].copy_from_slice(&start.to_le_bytes());
    data[at + 8..at + 16].copy_from_slice(&end.to_le_bytes());
}

#[test]
fn wide_directory_indexes_a_record_in_its_last_slot() {
    let mut data = header();
    let start = WIDE_HEADER as u64;
    set_range(&mut data, 5, start, start);
    set_range(&mut data, 64, start, start + 16);
    data.extend([9, 0, 0, 0, 7, 0, 64, 0, 42, 0, 0, 0, 0, 0, 0, 0]);
    let raw = scan(&data, &ParseLimits::default()).unwrap();
    assert_eq!(raw.storage_layout(), StorageLayout::Wide64);
    assert_eq!(raw.sections().len(), 64);
    assert_eq!(raw.sections()[0].file_range, None);
    assert_eq!(raw.sections()[4].file_range, Some(WIDE_HEADER..WIDE_HEADER));
    assert_eq!(raw.sections()[63].record_indices, 0..1);
    let record = raw.record(0, None).unwrap();
    assert_eq!((record.group, record.subtype), (64, 7));
    assert_eq!(record.location.file_range, WIDE_HEADER..WIDE_HEADER + 9);
}

#[test]
fn wide_offsets_are_checked_in_full_before_indexing() {
    for (start, end) in [
        (WIDE_HEADER as u64, (1u64 << 32) + WIDE_HEADER as u64),
        (WIDE_HEADER as u64, u64::MAX),
        (u32::MAX.into(), u32::MAX.into()),
        (u64::MAX, WIDE_HEADER as u64),
    ] {
        let mut data = header();
        set_range(&mut data, 64, start, end);
        let err = scan(&data, &ParseLimits::default()).unwrap_err();
        assert_eq!(err.code, "INVALID_SECTION_RANGE");
        assert_eq!(err.file_offset, WIDE_HEADER - 16);
    }
    let mut data = header();
    let err = scan(&data[..WIDE_HEADER - 1], &ParseLimits::default()).unwrap_err();
    assert_eq!(err.code, "SHORT_HEADER");
    data[8..10].copy_from_slice(&0x8004u16.to_le_bytes());
    let err = scan(&data, &ParseLimits::default()).unwrap_err();
    assert_eq!((err.kind, err.file_offset), (ErrorKind::Unsupported, 8));
}
