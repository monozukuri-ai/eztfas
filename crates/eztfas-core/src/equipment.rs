//! Direct equipment records observed in the Tfas pipe and duct comparison drawings.
use crate::document::{japanese, number, shape_data, u32_at};
use crate::RecordRef;
use std::collections::{HashMap, HashSet};

pub type Point3 = (f64, f64, f64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortSize {
    /// Nominal pipe designation (50 for 50A).
    Nominal(u16),
    /// Round duct diameter in millimetres.
    Round(u16),
    /// Rectangular duct dimensions in millimetres.
    Rectangular { width: u16, height: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Open,
    Connected { part_id: u32, port_number: u16 },
    Unresolved,
}

#[derive(Clone, Debug)]
pub struct Port {
    /// One-based Tfas port number, in the order of the port table.
    pub number: u16,
    /// Zero-based index into the shape vertices.
    pub vertex_index: u16,
    /// Port centre in drawing coordinates, in millimetres in the verified drawings.
    pub xyz: Point3,
    pub size: PortSize,
    pub connection: Connection,
}

#[derive(Clone, Debug)]
pub struct Equipment {
    /// Native figure number. Resolve connections within the owning sheet.
    pub id: u32,
    pub kind: &'static str,
    pub catalog_code: String,
    pub system_name: Option<String>,
    pub ports: Vec<Port>,
    /// Outer/inner indices of the native object header.
    pub source: RecordRef,
}

type Vertex = (u32, u16);

#[derive(Default)]
pub(crate) struct Builder<'a> {
    geometry: Option<&'a [u8]>,
    catalog: Option<&'a [u8]>,
    system: Option<&'a [u8]>,
    pipe: Option<&'a [u8]>,
    duct: Option<&'a [u8]>,
    links: Option<&'a [u8]>,
}

fn word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn c_string(data: &[u8]) -> Option<&[u8]> {
    data.get(..data.iter().position(|&b| b == 0)?)
}

// Only catalog codes checked against the native IFC part descriptions.
fn profile(code: &str) -> Option<(&'static str, usize)> {
    Some(match code {
        "PIPEGPVA" | "PIPESGPW" | "PIPEPVLP" | "PIPEPELP" | "PIPEDVLP" | "PIPEPSGP" => {
            ("straight_pipe", 2)
        }
        "JVLPT92S00" | "JNEJT92S00" | "JYOST92S00" => ("pipe_tee", 3),
        "JDVPT92S00" | "JMDJT92S00" | "JMDJT92L00" | "JDVPT92L00" => ("pipe_wye", 3),
        "JVLPT91S00" | "JDVPT91L00" | "JMDJT91L00" | "JNEJT91S00" | "JYOST91S00" | "JVLPT41S00" => {
            ("pipe_elbow", 2)
        }
        "JVLPT01SCT" | "JDVPT01SCT" | "JMDJT01SCT" | "JNEJT01SCT" | "JYOST01SCT" => {
            ("pipe_socket", 2)
        }
        "ZVLVGB10IS" => ("gate_valve", 2),
        "ZFDRTCOA00" => ("cleanout", 1),
        "DDCTD01STT" => ("straight_rectangular_duct", 2),
        "DDCTD91L00" | "DDCTD41L00" | "DDCTD91SSL" => ("rectangular_duct_elbow", 2),
        "DDCTD01SCT" => ("rectangular_duct_transition", 2),
        "DSPID01STT" => ("straight_round_duct", 2),
        "DSPID01SCT" => ("round_duct_reducer", 2),
        "DSPID91S00" | "DSPID41S00" => ("round_duct_elbow", 2),
        "DSPID92S00" => ("round_duct_tee", 3),
        "DSPIDMP0VD" => ("volume_damper", 2),
        "DSPID01CAL" => ("round_duct_collar", 2),
        "DFLXDFL001" => ("flexible_duct", 2),
        _ => return None,
    })
}

impl<'a> Builder<'a> {
    /// Collect only records at the object's own depth.
    pub(crate) fn record(&mut self, tag: u16, body: &'a [u8]) -> bool {
        if tag == 3 {
            return self.geometry.replace(body).is_none();
        }
        let slot = match u32_at(body, 0) {
            Some(0x0501) => &mut self.links,
            Some(0x0503) => &mut self.catalog,
            Some(0x050a) => &mut self.duct,
            Some(0x050b) => &mut self.pipe,
            Some(0x0523) => &mut self.system,
            None => return false,
            _ => return true,
        };
        slot.replace(&body[4..]).is_none()
    }

    pub(crate) fn finish(self, id: u32, source: RecordRef) -> Option<Equipment> {
        let catalog = self.catalog?;
        if catalog.len() != 40 {
            return None;
        }
        let code = std::str::from_utf8(c_string(&catalog[..13])?).ok()?;
        let (kind, count) = profile(code)?;
        let geometry = shape_data(self.geometry?)?;
        let vertices = geometry.get(24..)?;
        if u32_at(geometry, 0)? != 0x40000068
            || vertices.len() % 24 != 0
            || u32_at(geometry, 16)? as usize != vertices.len() / 24
        {
            return None;
        }
        let (table, stride) = match (self.pipe, self.duct) {
            (Some(table), None) if !code.starts_with('D') => (table, 24),
            (None, Some(table)) if code.starts_with('D') => (table, 32),
            _ => return None,
        };
        if table.len() != count * stride {
            return None;
        }
        let mut ports = Vec::with_capacity(count);
        for (i, row) in table.chunks_exact(stride).enumerate() {
            let index = word(row, 0)?;
            if ports.iter().any(|p: &Port| p.vertex_index == index) {
                return None;
            }
            let off = usize::from(index) * 24;
            let xyz = (
                number(vertices, off)?,
                number(vertices, off + 8)?,
                number(vertices, off + 16)?,
            );
            let size = if stride == 24 {
                PortSize::Nominal(word(row, 6)?)
            } else {
                let (w, h) = (word(row, 8)?, word(row, 10)?);
                match (row[20], code.starts_with("DDCT")) {
                    (1 | 2, true) => PortSize::Rectangular {
                        width: w,
                        height: h,
                    },
                    (0 | 255, false) if w == h => PortSize::Round(w),
                    _ => return None,
                }
            };
            ports.push(Port {
                number: (i + 1) as u16,
                vertex_index: index,
                xyz,
                size,
                connection: Connection::Open,
            });
        }
        let records = self.links.unwrap_or_default();
        // The supported profiles have at most one stored reference per port.
        // Extra rows can describe side taps outside the primary port table.
        if records.len() % 16 != 0 || records.len() / 16 > ports.len() {
            return None;
        }
        for row in records.chunks_exact(16) {
            let local = word(row, 8)?;
            if !ports.iter().any(|p| p.vertex_index == local) {
                return None;
            }
        }
        let system_name = match self.system {
            Some(s) if s.len() == 512 => Some(japanese(c_string(s)?)?),
            Some(_) => return None,
            None => None,
        };
        Some(Equipment {
            id,
            kind,
            catalog_code: code.to_owned(),
            system_name: system_name.filter(|s| !s.is_empty()),
            ports,
            source,
        })
    }
}

// Each eligible port needs exactly one outgoing and one reciprocal incoming
// claim. Preserve dangling, asymmetric and ambiguous claims as unresolved.
pub(crate) fn resolve(
    parts: &mut [Equipment],
    tables: &[(u32, &[u8])],
    duplicate_ids: &HashSet<u32>,
) {
    let mut numbers = HashMap::new();
    for part in parts.iter() {
        if !duplicate_ids.contains(&part.id) {
            for p in &part.ports {
                numbers.insert((part.id, p.vertex_index), p.number);
            }
        }
    }
    let mut outgoing = HashMap::new();
    let mut incoming = HashMap::new();
    for &(id, table) in tables {
        for row in table.chunks_exact(16) {
            let from: Vertex = (id, u16::from_le_bytes([row[8], row[9]]));
            let to: Vertex = (
                u32::from_le_bytes([row[0], row[1], row[2], row[3]]),
                u16::from_le_bytes([row[4], row[5]]),
            );
            if numbers.contains_key(&from) {
                let standard = row[10..16] == [0; 6];
                outgoing
                    .entry(from)
                    .and_modify(|slot| *slot = None)
                    .or_insert(standard.then_some(to));
            }
            if numbers.contains_key(&to) {
                *incoming.entry(to).or_insert(0usize) += 1;
            }
        }
    }
    for part in parts {
        for port in &mut part.ports {
            let key = (part.id, port.vertex_index);
            port.connection = match (outgoing.get(&key), incoming.get(&key)) {
                _ if duplicate_ids.contains(&part.id) => Connection::Unresolved,
                (None, None) => Connection::Open,
                (Some(Some(peer)), Some(1))
                    if peer.0 != part.id
                        && numbers.contains_key(peer)
                        && outgoing.get(peer) == Some(&Some(key))
                        && incoming.get(peer) == Some(&1) =>
                {
                    Connection::Connected {
                        part_id: peer.0,
                        port_number: numbers[peer],
                    }
                }
                _ => Connection::Unresolved,
            };
        }
    }
}
