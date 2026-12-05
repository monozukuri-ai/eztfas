//! Drawing primitives stored at any depth below a sheet-level figure.
use crate::document::{japanese, number, u32_at, Point, RecordRef};

/// Red, green and blue of a solid fill.
pub type Rgb = (u8, u8, u8);

#[derive(Clone, Debug, PartialEq)]
pub struct Ellipse {
    pub center: Point,
    /// Radii along the X and Y axes of the ellipse before it is rotated.
    pub radii: (f64, f64),
    pub rotation_degrees: f64,
    /// Start and end points of an elliptical arc, counter-clockwise.
    /// Absent for a full ellipse.
    pub span: Option<(Point, Point)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextData {
    /// Lines of a multi-line text are separated by a line feed.
    pub text: String,
    /// Tfas text reference point in drawing coordinates.
    pub insert: Point,
    pub rotation_degrees: f64,
    /// Height and width of one character cell.
    pub height: f64,
    pub width: f64,
    /// The cell size is in paper millimetres rather than drawing units.
    pub paper_sized: bool,
    /// Stored code of the point of the text which sits on `insert`.
    pub anchor: u8,
    pub font: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Point(Point),
    Line {
        start: Point,
        end: Point,
    },
    /// Counter-clockwise from `start` to `end`.
    Arc {
        center: Point,
        radius: f64,
        start: Point,
        end: Point,
    },
    Circle {
        center: Point,
        radius: f64,
    },
    Polyline {
        points: Vec<Point>,
        closed: bool,
        /// Solid fill stored by the owning figure, in the one layout which is read.
        fill: Option<Rgb>,
    },
    Ellipse(Box<Ellipse>),
    Text(Box<TextData>),
}

/// One drawing primitive with its place in the figure tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub geometry: Geometry,
    /// The shape record.
    pub source: RecordRef,
    /// Native number of the sheet-level figure which contains the shape.
    pub figure: u32,
    /// Type word of that figure.
    pub figure_type: u32,
    /// Type word of the group which directly contains the shape.
    pub owner_type: u32,
    /// Nesting level of that group. A sheet-level figure is level 1.
    pub depth: u32,
    /// Upper half of the shape's own type word.
    pub flags: u16,
    /// Layer, colour and line words stored with the shape, unchanged.
    pub attributes: [u32; 3],
}

impl Shape {
    /// The outline is stored as not drawn. Observed on construction geometry,
    /// alternative representations, fill regions, and the end line of a pipe or
    /// duct which continues in the next part.
    pub fn hidden(&self) -> bool {
        self.flags & 0x4000 != 0 || self.flags & 0x8001 == 0x8001
    }

    /// Layer group and layer number within the group.
    pub fn layer(&self) -> (u8, u16) {
        let word = self.attributes[0];
        (((word >> 24) & 0x7f) as u8, word as u16)
    }

    /// Number in the drawing's colour table.
    pub fn color(&self) -> u32 {
        self.attributes[1] & 0x7fff_ffff
    }

    /// Number in the drawing's line type table.
    pub fn line_type(&self) -> u16 {
        (self.attributes[2] & 0x7fff) as u16
    }

    /// Number in the drawing's line width table.
    pub fn line_width(&self) -> u16 {
        ((self.attributes[2] >> 16) & 0x7fff) as u16
    }
}

pub(crate) struct Header {
    pub kind: u16,
    pub flags: u16,
    pub attributes: [u32; 3],
}

pub(crate) enum Decoded {
    Shape(Geometry),
    /// A vertex list with heights, which belongs to the 3D model.
    Spatial,
    Unread,
}

fn point(data: &[u8], at: usize) -> Option<Point> {
    Some((number(data, at)?, number(data, at + 8)?))
}

/// Split shape data into its header and geometry. `None` when the header is cut short.
pub(crate) fn decode(data: &[u8]) -> Option<(Header, Decoded)> {
    let word = |at| u32_at(data, at);
    let head = Header {
        kind: word(0)? as u16,
        flags: (word(0)? >> 16) as u16,
        attributes: [word(4)?, word(8)?, word(12)?],
    };
    let decoded = match geometry(head.kind, data) {
        Some(geometry) => Decoded::Shape(geometry),
        None if head.kind == 0x68 => Decoded::Spatial,
        None => Decoded::Unread,
    };
    Some((head, decoded))
}

fn geometry(kind: u16, data: &[u8]) -> Option<Geometry> {
    let n = |at| number(data, at);
    Some(match (kind, data.len()) {
        (0x08, 32) => Geometry::Point(point(data, 16)?),
        (0x10, 48) => Geometry::Line {
            start: point(data, 16)?,
            end: point(data, 32)?,
        },
        // Horizontal, common Y first.
        (0x18, 40) => Geometry::Line {
            start: (n(24)?, n(16)?),
            end: (n(32)?, n(16)?),
        },
        // Vertical, common X first.
        (0x20, 40) => Geometry::Line {
            start: (n(16)?, n(24)?),
            end: (n(16)?, n(32)?),
        },
        (0x38 | 0x39, _) => {
            let count = u32_at(data, 16)? as usize;
            let closed = match u32_at(data, 20)? {
                0 => true,
                1 => false,
                _ => return None,
            };
            if count < 2 || data.len() != count.checked_mul(16)?.checked_add(24)? {
                return None;
            }
            Geometry::Polyline {
                points: (0..count)
                    .map(|i| point(data, 24 + 16 * i))
                    .collect::<Option<_>>()?,
                closed,
                fill: None,
            }
        }
        (0x40, 40) => Geometry::Circle {
            center: point(data, 16)?,
            radius: n(32)?,
        },
        (0x48, 72) => Geometry::Arc {
            center: point(data, 16)?,
            radius: n(32)?,
            start: point(data, 40)?,
            end: point(data, 56)?,
        },
        (0x50, 56) | (0x58, 88) => Geometry::Ellipse(Box::new(Ellipse {
            center: point(data, 16)?,
            radii: (n(32)?, n(40)?),
            rotation_degrees: n(48)?,
            span: match kind {
                0x58 => Some((point(data, 56)?, point(data, 72)?)),
                _ => None,
            },
        })),
        (0x70, _) => Geometry::Text(Box::new(text(data)?)),
        _ => return None,
    })
}

fn text(data: &[u8]) -> Option<TextData> {
    let insert = point(data, 16)?;
    let rotation_degrees = number(data, 32)?;
    // After the fixed fields: NUL-terminated font, text, LF NUL, 16 style bytes.
    let fields = data.get(79..data.len().checked_sub(16)?)?;
    let (font, value) = fields.split_at_checked(fields.iter().position(|&b| b == 0)? + 1)?;
    let value = value.strip_suffix(b"\n\0")?;
    if value.iter().any(|b| matches!(b, 0 | b'\r')) {
        return None;
    }
    Some(TextData {
        text: japanese(value)?,
        insert,
        rotation_degrees,
        height: number(data, 40).unwrap_or(0.0),
        width: number(data, 48).unwrap_or(0.0),
        paper_sized: data[74] & 0x20 == 0,
        anchor: data[78],
        font: japanese(&font[..font.len() - 1]).filter(|name| !name.is_empty()),
    })
}

/// Colour of attribute 0x116 in its plain form: one colour for the closed
/// polygons directly in the group.
pub(crate) fn solid_fill(payload: &[u8]) -> Option<Rgb> {
    let [r, g, b, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] = *payload else {
        return None;
    };
    Some((r, g, b))
}
