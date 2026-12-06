//! Read compact and wide Tfas drawing directories and supported sheet records.
mod document;
mod equipment;
mod parser;
mod shape;
mod style;
pub use document::{
    read, Document, Entity, Layout, Line, Point, RecordRef, Sheet, SheetState, Text, Viewport,
};
pub use equipment::{Connection, Equipment, Point3, Port, PortSize};
pub use shape::{Ellipse, Geometry, Rgb, Shape, TextData};
pub use style::{Color, LineType, Styles};

use std::{collections::BTreeMap, fmt, ops::Range};

/// Resource budgets per drawing. Record count includes both storage levels.
#[derive(Debug, Clone, Copy)]
pub struct ParseLimits {
    pub max_input_bytes: usize,
    pub max_block_bytes: usize,
    pub max_expanded_bytes: usize,
    pub max_records: usize,
}

impl Default for ParseLimits {
    fn default() -> Self {
        Self {
            max_input_bytes: 64 << 20,
            max_block_bytes: 32 << 20,
            max_expanded_bytes: 128 << 20,
            max_records: 1_000_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Invalid,
    Unsupported,
    Limit,
}

#[derive(Debug)]
pub struct Error {
    pub kind: ErrorKind,
    pub code: &'static str,
    /// For errors inside a stream, points to the containing outer record.
    pub file_offset: usize,
    pub expanded_offset: Option<usize>,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at file offset {:#x}", self.code, self.file_offset)?;
        if let Some(at) = self.expanded_offset {
            write!(f, ", expanded offset {at:#x}")?;
        }
        Ok(())
    }
}
impl std::error::Error for Error {}

#[derive(Debug)]
pub struct Section {
    pub number: u16,
    /// None for unused; a present section may have an empty byte range.
    pub file_range: Option<Range<usize>>,
    /// Indices into the outer record table.
    pub record_indices: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub section: u16,
    pub file_range: Range<usize>,
    pub expanded_range: Option<Range<usize>>,
}

#[derive(Debug)]
struct Record {
    group: u16,
    subtype: u16,
    range: Range<usize>,
}
#[derive(Debug)]
struct Block {
    data: Vec<u8>,
    records: Vec<Record>,
}
#[derive(Debug)]
struct Outer {
    record: Record,
    block: Option<Block>,
}

#[derive(Debug)]
pub struct RecordView<'a> {
    pub group: u16,
    pub subtype: u16,
    pub location: Location,
    /// Header and payload, excluding alignment padding.
    pub bytes: &'a [u8],
    /// Present only on outer compressed records.
    pub inner_count: Option<usize>,
}

/// One summary per storage level, group and subtype.
#[derive(Debug)]
pub struct TypeSummary {
    pub count: usize,
    pub first: Location,
}

#[derive(Debug)]
pub struct Diagnostic<'a> {
    pub code: &'static str,
    pub group: u16,
    pub subtype: u16,
    pub count: usize,
    pub first: &'a Location,
}

/// Directory encoding established from the common header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageLayout {
    Compact32,
    Wide64,
}

#[derive(Debug)]
pub struct RawScan {
    storage_layout: StorageLayout,
    input: Vec<u8>,
    sections: Vec<Section>,
    outer: Vec<Outer>,
    outer_types: BTreeMap<(u16, u16), TypeSummary>,
    inner_types: BTreeMap<(u16, u16), TypeSummary>,
    inner_count: usize,
    stream_count: usize,
    expanded_bytes: usize,
    previews: Vec<Range<usize>>,
}

impl RawScan {
    /// Directory layout of the accepted file. TFS and TFT share the compact layout.
    pub fn storage_layout(&self) -> StorageLayout {
        self.storage_layout
    }

    /// Unmodified fourth version word in the common header, at file offset 0x1c.
    pub fn header_build(&self) -> u32 {
        u32::from_le_bytes(self.input[28..32].try_into().unwrap())
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }
    pub fn outer_count(&self) -> usize {
        self.outer.len()
    }
    pub fn inner_count(&self) -> usize {
        self.inner_count
    }
    pub fn stream_count(&self) -> usize {
        self.stream_count
    }
    pub fn expanded_bytes(&self) -> usize {
        self.expanded_bytes
    }
    pub fn preview_count(&self) -> usize {
        self.previews.len()
    }

    pub fn preview_png(&self) -> Option<&[u8]> {
        self.preview_at(0)
    }
    pub fn preview_at(&self, index: usize) -> Option<&[u8]> {
        Some(&self.input[self.previews.get(index)?.clone()])
    }

    pub fn type_counts(&self, inner: bool) -> &BTreeMap<(u16, u16), TypeSummary> {
        if inner {
            &self.inner_types
        } else {
            &self.outer_types
        }
    }

    /// Informational diagnostics for structurally scanned, uninterpreted types.
    pub fn diagnostics(&self) -> impl Iterator<Item = Diagnostic<'_>> {
        self.outer_types
            .iter()
            .filter(|&(&(group, subtype), _)| {
                subtype != parser::COMPRESSED && (group, subtype) != parser::PREVIEW
            })
            .chain(self.inner_types.iter())
            .map(|(&(group, subtype), summary)| Diagnostic {
                code: "OPAQUE_RECORD_TYPE",
                group,
                subtype,
                count: summary.count,
                first: &summary.first,
            })
    }

    pub fn record(&self, outer_index: usize, inner_index: Option<usize>) -> Option<RecordView<'_>> {
        let outer = self.outer.get(outer_index)?;
        let mut location = Location {
            section: outer.record.group,
            file_range: outer.record.range.clone(),
            expanded_range: None,
        };
        let (record, data, inner_count) = match inner_index {
            Some(index) => {
                let block = outer.block.as_ref()?;
                let record = block.records.get(index)?;
                location.expanded_range = Some(record.range.clone());
                (record, &block.data, None)
            }
            None => (
                &outer.record,
                &self.input,
                outer.block.as_ref().map(|b| b.records.len()),
            ),
        };
        Some(RecordView {
            group: record.group,
            subtype: record.subtype,
            location,
            bytes: &data[record.range.clone()],
            inner_count,
        })
    }
}

/// Scan bytes and retain an owned snapshot for subsequent record access.
pub fn scan(bytes: &[u8], limits: &ParseLimits) -> Result<RawScan, Error> {
    parser::check_size(bytes.len(), limits)?;
    scan_owned(bytes.to_vec(), limits)
}

/// Transfer an already owned input buffer without copying it.
pub fn scan_owned(bytes: Vec<u8>, limits: &ParseLimits) -> Result<RawScan, Error> {
    parser::parse(bytes, limits)
}
