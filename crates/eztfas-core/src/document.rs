//! Sheets, direct drawing primitives and equipment in section 5 streams.
use crate::equipment::{self, Builder, Equipment};
use crate::{scan, Error, ParseLimits, RawScan, RecordView};
use encoding_rs::SHIFT_JIS;
use std::collections::HashSet;

/// Indices accepted by `RawScan::record(outer, Some(inner))`.
pub type RecordRef = (usize, usize);
pub type Point = (f64, f64);

#[derive(Debug)]
pub struct Line {
    pub start: Point,
    pub end: Point,
    pub source: RecordRef,
}

#[derive(Debug)]
pub struct Text {
    pub text: String,
    /// Tfas text reference point in drawing coordinates.
    pub insert: Point,
    pub rotation_degrees: f64,
    pub source: RecordRef,
}

#[derive(Debug)]
pub enum Entity {
    Line(Line),
    Text(Text),
}

#[derive(Debug)]
pub struct Sheet {
    pub name: String,
    /// Pair stored in the sheet metadata, when its tagged layout is recognized.
    pub native_key: Option<(u32, u32)>,
    /// Denominator of an explicit 1:N sheet scale. Absent for drawing-scale sheets
    /// and settings whose encoding has not been identified.
    pub scale_denominator: Option<u32>,
    /// The sheet-name record.
    pub source: RecordRef,
    pub entities: Vec<Entity>,
    /// Recognized direct pipe and duct parts in file order.
    pub equipment: Vec<Equipment>,
    /// Direct groups which did not yield a 2D LINE or TEXT (including equipment).
    pub skipped_objects: usize,
}

#[derive(Debug)]
pub struct Document {
    pub raw: RawScan,
    /// Discipline selected in the file header and named in the section 2 table.
    pub saved_discipline: Option<String>,
    pub sheets: Vec<Sheet>,
    /// Section 5 streams which could not be interpreted as a complete sheet.
    pub unread_sheet_blocks: Vec<usize>,
}

pub fn read(bytes: &[u8], limits: &ParseLimits) -> Result<Document, Error> {
    Ok(Document::from_scan(scan(bytes, limits)?))
}

impl Document {
    pub fn from_scan(raw: RawScan) -> Self {
        let mut sheets = Vec::new();
        let mut unread_sheet_blocks = Vec::new();
        for outer in raw.sections()[4].record_indices.clone() {
            if let Some(block) = &raw.outer[outer].block {
                match read_sheet(&raw, outer, block.records.len()) {
                    Some(sheet) => sheets.push(sheet),
                    None => unread_sheet_blocks.push(outer),
                }
            }
        }
        Self {
            saved_discipline: saved_discipline(&raw),
            raw,
            sheets,
            unread_sheet_blocks,
        }
    }
}

pub(crate) fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

pub(crate) fn number(bytes: &[u8], offset: usize) -> Option<f64> {
    let value = f64::from_le_bytes(bytes.get(offset..offset + 8)?.try_into().ok()?);
    value.is_finite().then_some(value)
}

pub(crate) fn japanese(bytes: &[u8]) -> Option<String> {
    SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|s| s.into_owned())
}

fn saved_discipline(raw: &RawScan) -> Option<String> {
    let slot = usize::from(raw.input[11].checked_sub(1)?);
    let mut tables = raw.sections()[1]
        .record_indices
        .clone()
        .filter_map(|index| raw.record(index, None))
        .filter(|record| record.subtype == 7);
    let record = tables.next()?;
    if tables.next().is_some() {
        return None;
    }
    let body = record.bytes.get(8..)?;
    let len = u16::from_le_bytes(body.get(..2)?.try_into().ok()?) as usize;
    let names = body
        .get(2..2 + len)?
        .strip_suffix(&[0])?
        .strip_suffix(b",")?;
    if names.contains(&0) || names.iter().filter(|&&b| b == b',').count() != 15 {
        return None;
    }
    let name = names.split(|&b| b == b',').nth(slot)?;
    if name.is_empty() {
        return None;
    }
    japanese(name)
}

fn sheet_name(body: &[u8]) -> Option<String> {
    if *body.get(3)? != 0x80 {
        return None;
    }
    let field = body.get(4..)?;
    let end = field.iter().position(|&b| b == 0)?;
    let after_name = (end + 1).next_multiple_of(4);
    if field.get(end..after_name)?.iter().any(|&b| b != 0) || *field.get(after_name)? != 0x0f {
        return None;
    }
    japanese(&field[..end])
}

fn sheet_key(body: &[u8]) -> Option<(u32, u32)> {
    if body.get(..3)? != [5, 5, 0x1e] || *body.get(7)? != 0x1e || *body.get(12)? != 0x0a {
        return None;
    }
    Some((u32_at(body, 3)?, u32_at(body, 8)?))
}

fn read_sheet(raw: &RawScan, outer: usize, count: usize) -> Option<Sheet> {
    let mut records = (0..count)
        .filter_map(|i| raw.record(outer, Some(i)))
        .enumerate();
    let (_, first) = records.next()?;
    if first.group != 5 || !matches!(first.subtype, 0x1001 | 0x1002) {
        return None;
    }
    let mut name = None;
    let mut key = None;
    let mut scale = None;
    let mut scale_record_seen = false;
    loop {
        let (i, r) = records.next()?;
        let body = &r.bytes[8..];
        if r.group != 5 {
            return None;
        }
        match r.subtype {
            0x1003 => break,
            0x1005 if name.is_none() => {
                name = Some((i, sheet_name(body)?));
            }
            0x1006 => key = sheet_key(body),
            0x1004 => {
                scale = if !scale_record_seen && body.len() == 160 && u32_at(body, 0) == Some(1) {
                    u32_at(body, 4).filter(|d| (1..=1_000_000).contains(d))
                } else {
                    None
                };
                scale_record_seen = true;
            }
            0x1007..=0x100d => (),
            _ => return None,
        }
    }
    let (i, name) = name?;
    let mut sheet = Sheet {
        name,
        native_key: key,
        scale_denominator: scale,
        source: (outer, i),
        entities: Vec::new(),
        equipment: Vec::new(),
        skipped_objects: 0,
    };
    let mut depth = 0usize;
    let mut kind = None;
    let mut entity = None;
    let mut builder: Option<(Builder, u32, RecordRef)> = None;
    let mut figure_id = None;
    let mut link_tables = Vec::new();
    let mut ids = HashSet::new();
    let mut duplicate_ids = HashSet::new();
    for (i, r) in records {
        if r.group != 5 {
            return None;
        }
        if depth == 1 && matches!(r.subtype, 3 | 4) {
            let body = &r.bytes[8..];
            if r.subtype == 4 && u32_at(body, 0) == Some(0x501) {
                if let Some(id) = figure_id {
                    link_tables.push((id, &body[4..]));
                }
            }
            if let Some((fields, _, _)) = &mut builder {
                if !fields.record(r.subtype, body) {
                    builder = None;
                }
            }
        }
        match r.subtype {
            2 => {
                // Nested groups are display geometry of the surrounding object.
                kind = None;
                if depth == 0 && r.bytes.len() == 16 {
                    let id = u32_at(r.bytes, 8)?;
                    figure_id = Some(id);
                    if !ids.insert(id) {
                        duplicate_ids.insert(id);
                    }
                    let object_type = u32_at(r.bytes, 12)?;
                    kind = Some(object_type as u16);
                    if matches!(object_type, 0x500 | 0x600) {
                        builder = Some((Builder::default(), id, (outer, i)));
                    }
                }
                entity = None;
                depth += 1;
            }
            3 if depth == 1 => {
                entity = kind.take().and_then(|k| primitive(k, &r, (outer, i)));
            }
            5 => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    figure_id = None;
                    if let Some(part) = builder
                        .take()
                        .and_then(|(b, id, source)| b.finish(id, source))
                    {
                        sheet.equipment.push(part);
                    }
                    match entity.take() {
                        Some(e) => sheet.entities.push(e),
                        None => sheet.skipped_objects += 1,
                    }
                }
            }
            4 if depth > 0 => (), // Attribute record.
            3 if depth > 1 => (),
            // Unrecognized object data makes this object opaque. Resume at its end.
            tag if depth > 0 && tag < 0x1000 => {
                if depth == 1 {
                    builder = None;
                }
                kind = None;
                entity = None;
            }
            _ => return None,
        }
    }
    equipment::resolve(&mut sheet.equipment, &link_tables, &duplicate_ids);
    (depth == 0).then_some(sheet)
}

pub(crate) fn shape_data(body: &[u8]) -> Option<&[u8]> {
    if body.first() != Some(&0x1e) || body.get(5) != Some(&0x0f) {
        return None;
    }
    let len = u32_at(body, 1)?;
    if u32_at(body, 6)? != len {
        return None;
    }
    body.get(10..)?.get(..len as usize)
}

fn primitive(kind: u16, record: &RecordView<'_>, source: RecordRef) -> Option<Entity> {
    let data = shape_data(&record.bytes[8..])?;
    if data.get(..2)? != kind.to_le_bytes() {
        return None;
    }
    let a = number(data, 16)?;
    let b = number(data, 24)?;
    let c = number(data, 32)?;
    let (start, end) = match (kind, data.len()) {
        (0x10, 48) => ((a, b), (c, number(data, 40)?)),
        (0x18, 40) => ((b, a), (c, a)), // Horizontal, common Y first.
        (0x20, 40) => ((a, b), (a, c)), // Vertical, common X first.
        (0x70, _) => {
            // After the fixed fields: NUL-terminated font, text, LF NUL, 16 style bytes.
            let fields = data.get(79..data.len().checked_sub(16)?)?;
            let (_, value) = fields.split_at_checked(fields.iter().position(|&b| b == 0)? + 1)?;
            let value = value.strip_suffix(b"\n\0")?;
            if value.iter().any(|b| matches!(b, 0 | b'\n' | b'\r')) {
                return None;
            }
            return Some(Entity::Text(Text {
                text: japanese(value)?,
                insert: (a, b),
                rotation_degrees: c,
                source,
            }));
        }
        _ => return None,
    };
    Some(Entity::Line(Line { start, end, source }))
}
