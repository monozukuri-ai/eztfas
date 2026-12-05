use super::*;
use flate2::{Decompress, FlushDecompress, Status};

const DIRECTORY: usize = 0x58;
pub(super) const COMPRESSED: u16 = 0x2001;
pub(super) const PREVIEW: (u16, u16) = (6, 0x25);

fn error(kind: ErrorKind, code: &'static str, file_offset: usize) -> Error {
    Error {
        kind,
        code,
        file_offset,
        expanded_offset: None,
    }
}
pub(super) fn check_size(size: usize, limits: &ParseLimits) -> Result<(), Error> {
    if size > limits.max_input_bytes {
        return Err(error(ErrorKind::Limit, "INPUT_LIMIT", 0));
    }
    Ok(())
}

// The caller supplies a field inside a previously bounded header.
fn u32le(field: &[u8]) -> u32 {
    u32::from_le_bytes(field[..4].try_into().unwrap())
}

fn record_at(data: &[u8], offset: usize, parent: Option<usize>) -> Result<(Record, usize), Error> {
    let invalid = |code| Error {
        kind: ErrorKind::Invalid,
        code,
        file_offset: parent.unwrap_or(offset),
        expanded_offset: parent.map(|_| offset),
    };
    let remaining = &data[offset..];
    let header = remaining
        .get(..8)
        .ok_or_else(|| invalid("SHORT_RECORD_HEADER"))?;
    let length = u32le(header) as usize;
    if length < 8 || length > remaining.len() {
        return Err(invalid("INVALID_RECORD_LENGTH"));
    }
    let end = offset + length;
    let padding = if parent.is_none() {
        (8 - length % 8) % 8
    } else {
        0
    };
    if padding > data.len() - end {
        return Err(invalid("RECORD_PADDING_OUT_OF_RANGE"));
    }
    Ok((
        Record {
            range: offset..end,
            subtype: u16::from_le_bytes([header[4], header[5]]),
            group: u16::from_le_bytes([header[6], header[7]]),
        },
        end + padding,
    ))
}

fn count_type(
    table: &mut BTreeMap<(u16, u16), TypeSummary>,
    record: &Record,
    location: impl FnOnce() -> Location,
) {
    let summary = table
        .entry((record.group, record.subtype))
        .or_insert_with(|| TypeSummary {
            count: 0,
            first: location(),
        });
    summary.count += 1;
}

fn inflate(input: &[u8], at: usize, limits: &ParseLimits, used: usize) -> Result<Vec<u8>, Error> {
    let mut decoder = Decompress::new(true);
    let mut output = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let start = decoder.total_in() as usize;
        let status = decoder
            .decompress(&input[start..], &mut chunk, FlushDecompress::None)
            .map_err(|_| error(ErrorKind::Invalid, "INVALID_ZLIB", at))?;
        let written = decoder.total_out() - output.len() as u64;
        let size = written as usize; // At most one scratch buffer.
        if size > limits.max_block_bytes - output.len() {
            return Err(error(ErrorKind::Limit, "BLOCK_LIMIT", at));
        }
        if size > limits.max_expanded_bytes - used - output.len() {
            return Err(error(ErrorKind::Limit, "EXPANDED_LIMIT", at));
        }
        output.extend_from_slice(&chunk[..size]);
        if status == Status::StreamEnd {
            if decoder.total_in() as usize != input.len() {
                return Err(error(ErrorKind::Invalid, "TRAILING_ZLIB_BYTES", at));
            }
            return Ok(output);
        }
        if decoder.total_in() as usize == start && size == 0 {
            return Err(error(ErrorKind::Invalid, "INCOMPLETE_ZLIB", at));
        }
    }
}

fn preview_range(input: &[u8], record: &Record) -> Result<Range<usize>, Error> {
    let at = record.range.start;
    let bad = || error(ErrorKind::Invalid, "INVALID_PREVIEW", at);
    let body = &input[at + 8..record.range.end];
    let header = body.get(..8).ok_or_else(bad)?;
    let size = u32le(&header[4..]) as usize;
    let png = body[8..].get(..size).ok_or_else(bad)?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(bad());
    }
    // Check chunk framing and CRCs without allocating a raster.
    let mut chunks = &png[8..];
    let mut first = true;
    let mut has_image_data = false;
    while chunks.len() >= 12 {
        let length = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
        if length > chunks.len() - 12 {
            return Err(bad());
        }
        let tag = &chunks[4..8];
        if first && (tag != b"IHDR" || length != 13) {
            return Err(bad());
        }
        if tag == b"IHDR" && (!first || chunks[8..12] == [0; 4] || chunks[12..16] == [0; 4]) {
            return Err(bad());
        }
        first = false;
        let crc = u32::from_be_bytes(chunks[8 + length..12 + length].try_into().unwrap());
        if crc32fast::hash(&chunks[4..8 + length]) != crc {
            return Err(bad());
        }
        has_image_data |= tag == b"IDAT";
        chunks = &chunks[12 + length..];
        if tag == b"IEND" {
            if length != 0 || !has_image_data || !chunks.is_empty() {
                return Err(bad());
            }
            let start = at + 16;
            return Ok(start..start + size);
        }
    }
    Err(bad())
}

pub(super) fn parse(input: Vec<u8>, limits: &ParseLimits) -> Result<RawScan, Error> {
    check_size(input.len(), limits)?;
    if input.len() < 4 {
        return Err(error(ErrorKind::Invalid, "SHORT_SIGNATURE", 0));
    }
    if !input.starts_with(b"TFAS") {
        return Err(error(ErrorKind::Unsupported, "UNKNOWN_SIGNATURE", 0));
    }
    // Validate the complete directory before following offsets into the drawing.
    let (storage_layout, mut sections) = directory(&input)?;
    let mut scan = RawScan {
        input,
        storage_layout,
        sections: Vec::new(),
        outer: Vec::new(),
        outer_types: BTreeMap::new(),
        inner_types: BTreeMap::new(),
        inner_count: 0,
        stream_count: 0,
        expanded_bytes: 0,
        previews: Vec::new(),
    };
    for section in &mut sections {
        section.record_indices.start = scan.outer.len();
        if let Some(range) = &section.file_range {
            let mut at = range.start;
            while at < range.end {
                let (record, next) = record_at(&scan.input[..range.end], at, None)?;
                scan.index_outer(section.number, record, limits)?;
                at = next;
            }
        }
        section.record_indices.end = scan.outer.len();
    }
    scan.sections = sections;
    Ok(scan)
}

fn directory(input: &[u8]) -> Result<(StorageLayout, Vec<Section>), Error> {
    let short = || error(ErrorKind::Invalid, "SHORT_HEADER", input.len());
    let header = input.get(..DIRECTORY).ok_or_else(short)?;
    let (layout, slots, width) = match u16::from_le_bytes([header[8], header[9]]) {
        // Zero occurs in older hand-authored fixtures for the compact layout.
        0 | 3 => (StorageLayout::Compact32, 30, 4),
        0x8003 => (StorageLayout::Wide64, 64, 8),
        _ => return Err(error(ErrorKind::Unsupported, "UNSUPPORTED_LAYOUT", 8)),
    };
    let data_start = DIRECTORY + slots * width * 2;
    let table = input.get(DIRECTORY..data_start).ok_or_else(short)?;
    let mut sections = Vec::with_capacity(slots);
    let mut cursor = data_start;
    for (i, slot) in table.chunks_exact(width * 2).enumerate() {
        let file_range = if slot.iter().all(|&byte| byte == 0xff) {
            None
        } else {
            let (start, end) = if width == 8 {
                (
                    u64::from_le_bytes(slot[..8].try_into().unwrap()),
                    u64::from_le_bytes(slot[8..].try_into().unwrap()),
                )
            } else {
                (u64::from(u32le(slot)), u64::from(u32le(&slot[4..])))
            };
            if start != cursor as u64 || end < start || end > input.len() as u64 || end % 8 != 0 {
                return Err(error(
                    ErrorKind::Invalid,
                    "INVALID_SECTION_RANGE",
                    DIRECTORY + i * width * 2,
                ));
            }
            let range = cursor..end as usize; // Bounds checked before narrowing.
            cursor = range.end;
            Some(range)
        };
        sections.push(Section {
            number: (i + 1) as u16,
            file_range,
            record_indices: 0..0,
        });
    }
    if cursor != input.len() {
        return Err(error(ErrorKind::Invalid, "UNACCOUNTED_BYTES", cursor));
    }
    Ok((layout, sections))
}

impl RawScan {
    fn index_outer(
        &mut self,
        section: u16,
        record: Record,
        limits: &ParseLimits,
    ) -> Result<(), Error> {
        let at = record.range.start;
        let used = self.outer.len() + self.inner_count;
        if used >= limits.max_records {
            return Err(error(ErrorKind::Limit, "RECORD_LIMIT", at));
        }
        if record.group != section {
            return Err(error(ErrorKind::Invalid, "OUTER_GROUP_MISMATCH", at));
        }
        let location = Location {
            section,
            file_range: record.range.clone(),
            expanded_range: None,
        };
        count_type(&mut self.outer_types, &record, || location.clone());

        let block = if record.subtype == COMPRESSED {
            let payload = &self.input[at + 8..record.range.end];
            let data = inflate(payload, at, limits, self.expanded_bytes)?;
            let block = index_block(
                data,
                &location,
                limits.max_records - used - 1,
                &mut self.inner_types,
            )?;
            self.inner_count += block.records.len();
            self.expanded_bytes += block.data.len();
            self.stream_count += 1;
            Some(block)
        } else {
            if (section, record.subtype) == PREVIEW {
                self.previews.push(preview_range(&self.input, &record)?);
            }
            None
        };
        self.outer.push(Outer { record, block });
        Ok(())
    }
}

fn index_block(
    data: Vec<u8>,
    outer: &Location,
    remaining_records: usize,
    types: &mut BTreeMap<(u16, u16), TypeSummary>,
) -> Result<Block, Error> {
    let mut records = Vec::new();
    let mut offset = 0;
    while offset < data.len() {
        if records.len() == remaining_records {
            return Err(Error {
                kind: ErrorKind::Limit,
                code: "RECORD_LIMIT",
                file_offset: outer.file_range.start,
                expanded_offset: Some(offset),
            });
        }
        let (record, next) = record_at(&data, offset, Some(outer.file_range.start))?;
        count_type(types, &record, || Location {
            expanded_range: Some(record.range.clone()),
            ..outer.clone()
        });
        records.push(record);
        offset = next;
    }
    Ok(Block { data, records })
}
