//! Sheets, drawing primitives and equipment in section 5 streams.
use crate::equipment::{self, Builder, Equipment, Point3};
use crate::shape::{self, Decoded, Geometry, Rgb, Shape};
use crate::style::{self, Styles};
use crate::{scan, Error, ParseLimits, RawScan};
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

/// Display state saved with a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheetState {
    /// The sheet is shown. The current sheet is always shown.
    pub displayed: bool,
    /// Figures on the sheet can be edited. The current sheet is always editable.
    pub editable: bool,
    /// The sheet which was being drawn on when the file was saved.
    pub current: bool,
}

/// Window of the model which a sheet of another layout shows on its page.
#[derive(Clone, Debug, PartialEq)]
pub struct Viewport {
    /// Corner of the window in model coordinates.
    pub origin: Point3,
    /// Edge of the window along its width, from `origin`.
    pub width: Point3,
    /// Edge of the window along its height, from `origin`.
    pub height: Point3,
    /// Position of `origin` on the page.
    pub placement: Point3,
}

/// Layout which a sheet belongs to.
#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    /// The layout which holds the drawing itself.
    Model,
    /// A print layout, identified by its stored key.
    Page { key: (u32, u32), viewport: Viewport },
}

#[derive(Debug)]
pub struct Sheet {
    pub name: String,
    /// Pair stored in the sheet metadata, when its tagged layout is recognized.
    pub native_key: Option<(u32, u32)>,
    /// Denominator of an explicit 1:N sheet scale. Absent for drawing-scale sheets
    /// and settings whose encoding has not been identified.
    pub scale_denominator: Option<u32>,
    /// Absent when the state record has another form.
    pub state: Option<SheetState>,
    /// Absent when the sheet metadata has another form.
    pub layout: Option<Layout>,
    /// The sheet-name record.
    pub source: RecordRef,
    /// Lines and single-line text which are sheet-level figures of their own.
    pub entities: Vec<Entity>,
    /// Index into `shapes` for each of `entities`, in the same order.
    pub direct: Vec<usize>,
    /// Drawing primitives at every nesting level, in file order. Includes the
    /// primitives whose outline is stored as not drawn; see `Shape::hidden`.
    pub shapes: Vec<Shape>,
    /// Layer names, colours, line types and line widths of the shapes.
    pub styles: Styles,
    /// Shape records of a kind or layout which is not read.
    pub unread_shapes: usize,
    /// Vertex lists with heights, which belong to the 3D model and are not returned.
    pub spatial_shapes: usize,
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
    /// Denominator of the drawing scale.
    pub scale_denominator: Option<f64>,
    /// Opposite corners of the paper in drawing coordinates.
    pub paper: Option<(Point, Point)>,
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
        let table = layer_table(&raw);
        style::share(sheets.iter_mut().map(|sheet| &mut sheet.styles), &table);
        Self {
            saved_discipline: saved_discipline(&raw),
            scale_denominator: drawing_scale(&raw),
            paper: paper(&raw),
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

/// Body of the only plain section 2 record of one subtype.
fn setting(raw: &RawScan, subtype: u16) -> Option<&[u8]> {
    let mut records = raw.sections()[1]
        .record_indices
        .clone()
        .filter_map(|index| raw.record(index, None))
        .filter(|record| record.subtype == subtype && record.inner_count.is_none());
    let record = records.next()?;
    if records.next().is_some() {
        return None;
    }
    record.bytes.get(8..)
}

/// The layer table: record 0x1001 in a stream of section 2, after two counts.
fn layer_table(raw: &RawScan) -> Styles {
    raw.sections()[1]
        .record_indices
        .clone()
        .filter_map(|outer| Some((outer, raw.outer[outer].block.as_ref()?.records.len())))
        .flat_map(|(outer, count)| (0..count).filter_map(move |i| raw.record(outer, Some(i))))
        .find(|record| record.group == 2 && record.subtype == 0x1001)
        .and_then(|record| record.bytes.get(16..))
        .map(Styles::layer_table)
        .unwrap_or_default()
}

fn drawing_scale(raw: &RawScan) -> Option<f64> {
    let body = setting(raw, 1).filter(|body| body.len() == 32)?;
    let (ratio, denominator) = (number(body, 16)?, number(body, 24)?);
    // The ratio and its reciprocal are stored side by side.
    (denominator > 0.0 && (ratio * denominator - 1.0).abs() < 1e-9).then_some(denominator)
}

fn paper(raw: &RawScan) -> Option<(Point, Point)> {
    let body = setting(raw, 2).filter(|body| body.len() == 72)?;
    let min = (number(body, 0)?, number(body, 8)?);
    let max = (number(body, 16)?, number(body, 24)?);
    (min.0 < max.0 && min.1 < max.1).then_some((min, max))
}

fn saved_discipline(raw: &RawScan) -> Option<String> {
    let slot = usize::from(raw.input[11].checked_sub(1)?);
    let body = setting(raw, 7)?;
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

fn sheet_state(body: &[u8]) -> Option<SheetState> {
    let [displayed @ 0..=1, 0, editable @ 0..=1, current @ 0..=1] = *body.get(8..12)? else {
        return None;
    };
    let current = current == 1;
    Some(SheetState {
        displayed: displayed == 1 || current,
        editable: editable == 1 || current,
        current,
    })
}

/// After the sheet's own key: a flag word, three keys and twelve numbers.
fn sheet_layout(body: &[u8]) -> Option<Layout> {
    if *body.get(13)? != 0x1e {
        return None;
    }
    let in_page = u32_at(body, 14)? & 0x1_0000 != 0;
    let key = |at: usize| {
        let part = body.get(at..at + 12)?;
        (part[0] == 5 && part[1] == 0x1e && part[6] == 0x1e && part[11] == 0x0a)
            .then_some((u32_at(part, 2)?, u32_at(part, 7)?))
    };
    let layout = key(18)?;
    key(30)?;
    key(42)?;
    let mut values = [0.0; 12];
    for (i, value) in values.iter_mut().enumerate() {
        let at = 54 + 9 * i;
        if *body.get(at)? != 0x2d {
            return None;
        }
        *value = number(body, at + 1)?;
    }
    // The model layout has the zero key.
    if in_page == (layout == (0, 0)) {
        return None;
    }
    if !in_page {
        return Some(Layout::Model);
    }
    let vector = |i: usize| (values[i], values[i + 1], values[i + 2]);
    Some(Layout::Page {
        key: layout,
        viewport: Viewport {
            origin: vector(0),
            width: vector(3),
            height: vector(6),
            placement: vector(9),
        },
    })
}

struct Group {
    type_word: u32,
    /// First entry of the sheet's shapes which can belong to the group.
    first_shape: usize,
    fill: Option<Rgb>,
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
    let mut layout = None;
    let mut scale = None;
    let mut state = None;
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
            0x1006 => {
                key = sheet_key(body);
                layout = key.and_then(|_| sheet_layout(body));
            }
            0x1004 => {
                let known = !scale_record_seen && body.len() == 160;
                scale = if known && u32_at(body, 0) == Some(1) {
                    u32_at(body, 4).filter(|d| (1..=1_000_000).contains(d))
                } else {
                    None
                };
                state = known.then(|| sheet_state(body)).flatten();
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
        state,
        layout,
        source: (outer, i),
        entities: Vec::new(),
        direct: Vec::new(),
        shapes: Vec::new(),
        styles: Styles::default(),
        unread_shapes: 0,
        spatial_shapes: 0,
        equipment: Vec::new(),
        skipped_objects: 0,
    };
    let mut depth = 0usize;
    let mut kind = None;
    let mut entity = None;
    let mut builder: Option<(Builder, u32, RecordRef)> = None;
    let mut figure_id = None;
    // Number and type word of the open sheet-level figure.
    let mut figure = (0, 0);
    let mut groups: Vec<Group> = Vec::new();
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
                let header = (r.bytes.len() == 16)
                    .then(|| Some((u32_at(r.bytes, 8)?, u32_at(r.bytes, 12)?)))
                    .flatten();
                if depth == 0 {
                    figure = header.unwrap_or_default();
                    if let Some((id, object_type)) = header {
                        figure_id = Some(id);
                        if !ids.insert(id) {
                            duplicate_ids.insert(id);
                        }
                        kind = Some(object_type as u16);
                        if matches!(object_type, 0x500 | 0x600) {
                            builder = Some((Builder::default(), id, (outer, i)));
                        }
                    }
                }
                groups.push(Group {
                    type_word: header.map_or(0, |(_, object_type)| object_type),
                    first_shape: sheet.shapes.len(),
                    fill: None,
                });
                entity = None;
                depth += 1;
            }
            3 if depth > 0 => {
                let body = &r.bytes[8..];
                let data = shape_data(body);
                let decoded = data.and_then(shape::decode);
                if let (Some(data), Some((head, _))) = (data, &decoded) {
                    // Also for the shapes which are not returned: any record
                    // can be the first to use a number.
                    sheet
                        .styles
                        .define(head.attributes, definitions(body, data.len()));
                }
                let stored = match decoded {
                    Some((head, Decoded::Shape(geometry))) => {
                        sheet.shapes.push(Shape {
                            geometry,
                            source: (outer, i),
                            figure: figure.0,
                            figure_type: figure.1,
                            owner_type: groups.last()?.type_word,
                            depth: depth as u32,
                            flags: head.flags,
                            attributes: head.attributes,
                        });
                        Some(head.kind)
                    }
                    Some((_, Decoded::Spatial)) => {
                        sheet.spatial_shapes += 1;
                        None
                    }
                    _ => {
                        sheet.unread_shapes += 1;
                        None
                    }
                };
                if depth == 1 {
                    entity = kind
                        .take()
                        .filter(|&k| stored == Some(k))
                        .and_then(|_| direct(&sheet.shapes));
                }
            }
            5 => {
                depth = depth.checked_sub(1)?;
                let group = groups.pop()?;
                if let Some(rgb) = group.fill {
                    // The fill belongs to the polygons directly in the group.
                    for shape in &mut sheet.shapes[group.first_shape..] {
                        if shape.depth as usize != depth + 1 {
                            continue;
                        }
                        if let Geometry::Polyline {
                            closed: true, fill, ..
                        } = &mut shape.geometry
                        {
                            *fill = Some(rgb);
                        }
                    }
                }
                if depth == 0 {
                    figure_id = None;
                    if let Some(part) = builder
                        .take()
                        .and_then(|(b, id, source)| b.finish(id, source))
                    {
                        sheet.equipment.push(part);
                    }
                    match entity.take() {
                        Some((e, index)) => {
                            sheet.entities.push(e);
                            sheet.direct.push(index);
                        }
                        None => sheet.skipped_objects += 1,
                    }
                }
            }
            4 if depth > 0 => {
                let body = &r.bytes[8..];
                if u32_at(body, 0) == Some(0x116) {
                    groups.last_mut()?.fill = shape::solid_fill(&body[4..]);
                }
            }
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

/// What follows the shape data: `1e <length>` and, unless the length is zero,
/// `0f <length>` and that many bytes of definitions.
fn definitions(body: &[u8], data_len: usize) -> &[u8] {
    let rest = body.get(10 + data_len..).unwrap_or_default();
    if rest.first() != Some(&0x1e) || rest.get(5) != Some(&0x0f) {
        return &[];
    }
    match (u32_at(rest, 1), u32_at(rest, 6)) {
        (Some(len), Some(again)) if len == again => rest
            .get(10..)
            .and_then(|found| found.get(..len as usize))
            .unwrap_or_default(),
        _ => &[],
    }
}

/// The shape read last and its index, when it is a line or a single-line text.
fn direct(shapes: &[Shape]) -> Option<(Entity, usize)> {
    let shape = shapes.last()?;
    let source = shape.source;
    let entity = match &shape.geometry {
        Geometry::Line { start, end } => Entity::Line(Line {
            start: *start,
            end: *end,
            source,
        }),
        Geometry::Text(label) if !label.text.contains('\n') => Entity::Text(Text {
            text: label.text.clone(),
            insert: label.insert,
            rotation_degrees: label.rotation_degrees,
            source,
        }),
        _ => return None,
    };
    Some((entity, shapes.len() - 1))
}
