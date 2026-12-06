//! Layer names, colours, line types and line widths behind the numbers in the
//! attribute words of shapes.
//!
//! The first shape record of a sheet which uses a number carries its
//! definition after the shape data, and marks the word that uses it. The layer
//! table of the drawing settings lists every layer in the same way, with the
//! state of the layer and the numbers of its own colour, line type and width.
use crate::document::{japanese, number, u32_at};
use crate::shape::{Rgb, Shape};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::hash::Hash;

#[derive(Clone, Debug, PartialEq)]
pub enum Color {
    /// Number of an indexed colour, as in the colour index of DXF. 7 and 0
    /// are the colour which contrasts with the background.
    Index(u32),
    Rgb(Rgb),
}

#[derive(Clone, Debug, PartialEq)]
pub enum LineType {
    /// One of the basic line types; 0 is a solid line.
    Basic(u32),
    /// Number in the list of extended line types.
    Extended(u32),
    /// A line type with a pattern of its own, by its name.
    Custom(String),
}

/// What a number stands for: a value, or the value of the shape's layer.
#[derive(Clone, Debug, PartialEq)]
enum Stored<T> {
    Value(T),
    ByLayer,
}

/// A layer of the layer table: its state and the numbers of its attributes.
#[derive(Clone, Debug, PartialEq)]
struct Layer {
    state: u8,
    color: u32,
    line_type: u16,
    line_width: u16,
}

/// Layer names, colours, line types and line widths of the shapes of a sheet,
/// and the layers of the drawing.
///
/// A shape without a value has none of its own which this crate reads: the
/// application then chooses one as it draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Styles {
    names: HashMap<u32, String>,
    colors: HashMap<u32, Stored<Color>>,
    line_types: HashMap<u16, Stored<LineType>>,
    line_widths: HashMap<u16, Stored<f64>>,
    layers: HashMap<u32, Layer>,
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn tag(&mut self, tag: u8) -> Option<()> {
        self.0 = self.0.strip_prefix(&[tag])?;
        Some(())
    }
    fn byte(&mut self) -> Option<u8> {
        self.tag(0x14)?;
        let (&value, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(value)
    }
    fn word(&mut self) -> Option<u32> {
        self.tag(0x1e)?;
        let value = u32_at(self.0, 0)?;
        self.0 = &self.0[4..];
        Some(value)
    }
    fn blob(&mut self) -> Option<&'a [u8]> {
        self.tag(0x0f)?;
        let len = u32_at(self.0, 0)? as usize;
        let value = self.0.get(4..)?.get(..len)?;
        self.0 = &self.0[4 + len..];
        Some(value)
    }
    /// The four bytes which open a definition, starting with its class.
    fn class(&mut self, class: u8) -> Option<()> {
        matches!(self.blob()?, [first, _, _, _] if *first == class).then_some(())
    }
    /// A number stored as a blob of four bytes.
    fn word_blob(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.blob()?.try_into().ok()?))
    }
    /// A number stored as a blob of two bytes.
    fn half_blob(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.blob()?.try_into().ok()?))
    }
    /// Pass one value: a number, a blob, or a group with everything in it.
    fn skip(&mut self, depth: u8) -> Option<()> {
        let (&tag, rest) = self.0.split_first()?;
        let len = match tag {
            0x05 => {
                self.0 = rest;
                return self.close(depth.checked_sub(1)?);
            }
            0x0f => return self.blob().map(drop),
            0x14 => 1,
            0x19 => 2,
            0x1e => 4,
            0x2d => 8,
            _ => return None,
        };
        self.0 = rest.get(len..)?;
        Some(())
    }
    /// Pass the rest of a group and its end.
    fn close(&mut self, depth: u8) -> Option<()> {
        while *self.0.first()? != 0x0a {
            self.skip(depth)?;
        }
        self.0 = &self.0[1..];
        Some(())
    }
}

/// How deep the groups of the layer table may nest.
const DEPTH: u8 = 16;
/// Kind of a definition which names no value. Its first byte then tells where
/// the value comes from.
const NO_VALUE: u8 = 0x7f;
const BY_LAYER: u8 = 2;
/// First byte of the colour the application keeps for reference lines. It
/// draws them grey.
const REFERENCE_COLOR: u8 = 0x14;
const REFERENCE_GREY: Rgb = (128, 128, 128);

fn set<K: Eq + Hash, V>(table: &mut HashMap<K, V>, key: K, value: Option<V>) {
    match value {
        Some(value) => table.insert(key, value),
        None => table.remove(&key),
    };
}

fn layer_key(shape: &Shape) -> u32 {
    shape.attributes[0] & 0x7fff_ffff
}

impl Styles {
    /// The value behind a number of a shape: its own, or the one behind the
    /// number its layer has in the layer table.
    fn resolve<'a, K: Eq + Hash, V>(
        &'a self,
        table: &'a HashMap<K, Stored<V>>,
        own: K,
        shape: &Shape,
        of_layer: impl Fn(&Layer) -> K,
    ) -> Option<&'a V> {
        match table.get(&own)? {
            Stored::Value(value) => Some(value),
            Stored::ByLayer => match table.get(&of_layer(self.layers.get(&layer_key(shape))?))? {
                Stored::Value(value) => Some(value),
                Stored::ByLayer => None,
            },
        }
    }

    /// Layer name of a shape, when its layer is defined.
    pub fn layer_name(&self, shape: &Shape) -> Option<&str> {
        self.names.get(&layer_key(shape)).map(String::as_str)
    }

    /// Whether the layer of a shape was displayed when the drawing was saved.
    /// Absent for a layer which the layer table of the drawing does not list.
    pub fn layer_displayed(&self, shape: &Shape) -> Option<bool> {
        let layer = self.layers.get(&layer_key(shape))?;
        Some(layer.state & 1 != 0)
    }

    /// Colour of a shape: its own, or that of its layer where it follows the layer.
    pub fn color(&self, shape: &Shape) -> Option<&Color> {
        self.resolve(&self.colors, shape.color(), shape, |layer| layer.color)
    }

    /// Line type of a shape: its own, or that of its layer where it follows the layer.
    pub fn line_type(&self, shape: &Shape) -> Option<&LineType> {
        self.resolve(&self.line_types, shape.line_type(), shape, |layer| {
            layer.line_type
        })
    }

    /// Line width of a shape on paper in millimetres: its own, or that of its
    /// layer where it follows the layer.
    pub fn line_width_mm(&self, shape: &Shape) -> Option<f64> {
        self.resolve(&self.line_widths, shape.line_width(), shape, |layer| {
            layer.line_width
        })
        .copied()
    }

    /// Read the definitions a shape record carries for the marked words of
    /// its attributes: layer, colour, line type and line width, in this order.
    /// Stops at the first definition which has another form.
    pub(crate) fn define(&mut self, words: [u32; 3], definitions: &[u8]) -> Option<()> {
        let mut at = Cursor(definitions);
        let [layer, color, line] = words;
        if layer >> 31 != 0 {
            self.define_layer(&mut at, layer)?;
        }
        if color >> 31 != 0 {
            self.define_color(&mut at, color)?;
        }
        if line & 0x8000 != 0 {
            self.define_line_type(&mut at, line as u16)?;
        }
        if line >> 31 != 0 {
            self.define_line_width(&mut at, (line >> 16) as u16)?;
        }
        Some(())
    }

    fn define_layer(&mut self, at: &mut Cursor, word: u32) -> Option<()> {
        at.tag(0x05)?;
        at.class(0x11)?;
        at.byte()?;
        at.word()?;
        let name = at.blob()?;
        at.tag(0x0a)?;
        set(&mut self.names, word & 0x7fff_ffff, japanese(name));
        Some(())
    }

    fn define_color(&mut self, at: &mut Cursor, word: u32) -> Option<()> {
        at.class(0x12)?;
        let value = match *at.blob()? {
            [_, _, _, 1, a, b, c, d] => Some(Stored::Value(Color::Index(u32::from_le_bytes([
                a, b, c, d,
            ])))),
            [_, _, _, 2, r, g, b, _] => Some(Stored::Value(Color::Rgb((r, g, b)))),
            [BY_LAYER, _, _, NO_VALUE, _, _, _, _] => Some(Stored::ByLayer),
            [REFERENCE_COLOR, 0, 0x10, NO_VALUE, 0x10, 0, 0, 0] => {
                Some(Stored::Value(Color::Rgb(REFERENCE_GREY)))
            }
            _ => None,
        };
        set(&mut self.colors, word & 0x7fff_ffff, value);
        Some(())
    }

    fn define_line_type(&mut self, at: &mut Cursor, word: u16) -> Option<()> {
        at.class(0x13)?;
        let body = at.blob()?;
        let value = if body.len() == 24 {
            match (body[0], body[3]) {
                // Kind 1 names a line type of the application by its number.
                (_, 1) => {
                    let code = u32_at(body, 8).unwrap_or(0);
                    Some(Stored::Value(match body[2] & 0x20 {
                        0 => LineType::Basic(code),
                        _ => LineType::Extended(code),
                    }))
                }
                (BY_LAYER, NO_VALUE) => Some(Stored::ByLayer),
                _ => None,
            }
        } else {
            // A pattern of its own, followed by the length of its name and the name.
            at.word()?;
            japanese(at.blob()?).map(|name| Stored::Value(LineType::Custom(name)))
        };
        set(&mut self.line_types, word & 0x7fff, value);
        Some(())
    }

    fn define_line_width(&mut self, at: &mut Cursor, word: u16) -> Option<()> {
        at.class(0x14)?;
        let body = at.blob()?;
        let value = match body {
            [_, _, _, 1, ..] if body.len() == 16 => {
                number(body, 8).filter(|mm| *mm > 0.0).map(Stored::Value)
            }
            [BY_LAYER, _, _, NO_VALUE, ..] => Some(Stored::ByLayer),
            _ => None,
        };
        set(&mut self.line_widths, word & 0x7fff, value);
        Some(())
    }

    /// Read the layer table of the drawing settings: the layers by group, each
    /// with its name, its state and the numbers of its colour, line type and
    /// line width, defined at their first use as in a shape record. Keeps what
    /// was read before the first entry of another form.
    pub(crate) fn layer_table(table: &[u8]) -> Self {
        let mut styles = Self::default();
        let _ = styles.read_layer_table(table);
        styles
    }

    fn read_layer_table(&mut self, table: &[u8]) -> Option<()> {
        let mut at = Cursor(table);
        at.tag(0x05)?;
        at.word()?;
        at.skip(DEPTH)?;
        // A group of layers opens with its number.
        while at.0.starts_with(&[0x05, 0x19]) {
            at.0 = at.0.get(4..)?;
            for _ in 0..at.word()? {
                at.tag(0x05)?;
                let word = at.word_blob()?;
                if word >> 31 != 0 {
                    self.define_layer(&mut at, word)?;
                }
                at.tag(0x05)?;
                let state = at.byte()?;
                let color = at.word_blob()?;
                if color >> 31 != 0 {
                    self.define_color(&mut at, color)?;
                }
                let line_type = at.half_blob()?;
                if line_type & 0x8000 != 0 {
                    self.define_line_type(&mut at, line_type)?;
                }
                let line_width = at.half_blob()?;
                if line_width & 0x8000 != 0 {
                    self.define_line_width(&mut at, line_width)?;
                }
                at.close(DEPTH)?;
                at.close(DEPTH)?;
                self.layers.insert(
                    word & 0x7fff_ffff,
                    Layer {
                        state,
                        color: color & 0x7fff_ffff,
                        line_type: line_type & 0x7fff,
                        line_width: line_width & 0x7fff,
                    },
                );
            }
            at.close(DEPTH)?;
        }
        Some(())
    }
}

/// Entries of several sheets by number; `None` where the sheets disagree.
#[derive(Default)]
struct Shared {
    names: HashMap<u32, Option<String>>,
    colors: HashMap<u32, Option<Stored<Color>>>,
    line_types: HashMap<u16, Option<Stored<LineType>>>,
    line_widths: HashMap<u16, Option<Stored<f64>>>,
}

fn collect<K: Copy + Eq + Hash, V: Clone + PartialEq>(
    all: &mut HashMap<K, Option<V>>,
    part: &HashMap<K, V>,
) {
    for (key, value) in part {
        match all.entry(*key) {
            Entry::Vacant(entry) => {
                entry.insert(Some(value.clone()));
            }
            Entry::Occupied(mut entry) => {
                if entry.get().as_ref() != Some(value) {
                    entry.insert(None);
                }
            }
        }
    }
}

fn fill<K: Copy + Eq + Hash, V: Clone>(part: &mut HashMap<K, V>, all: &HashMap<K, Option<V>>) {
    for (key, value) in all {
        if let Some(value) = value {
            part.entry(*key).or_insert_with(|| value.clone());
        }
    }
}

/// A number means the same in every sheet of a file, but only the first sheet
/// record which uses it defines it: give each sheet the definitions it lacks,
/// from the other sheets and from the layer table, and the layers of the table.
pub(crate) fn share<'a>(sheets: impl Iterator<Item = &'a mut Styles>, table: &Styles) {
    let mut sheets: Vec<_> = sheets.collect();
    let mut all = Shared::default();
    for styles in sheets.iter().map(|styles| &**styles).chain([table]) {
        collect(&mut all.names, &styles.names);
        collect(&mut all.colors, &styles.colors);
        collect(&mut all.line_types, &styles.line_types);
        collect(&mut all.line_widths, &styles.line_widths);
    }
    for styles in &mut sheets {
        fill(&mut styles.names, &all.names);
        fill(&mut styles.colors, &all.colors);
        fill(&mut styles.line_types, &all.line_types);
        fill(&mut styles.line_widths, &all.line_widths);
        styles.layers.clone_from(&table.layers);
    }
}
