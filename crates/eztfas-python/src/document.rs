use crate::{scan_bytes, scan_file, ParseLimits, RawScan};
use eztfas_core::{Connection, Entity, Point, Point3, PortSize, RecordRef};
use pyo3::{exceptions::PyValueError, prelude::*};
use std::path::PathBuf;

#[pyclass(module = "eztfas._core", frozen, get_all)]
pub(crate) struct Line {
    start: Point,
    end: Point,
    source: RecordRef,
}

#[pyclass(module = "eztfas._core", frozen, get_all)]
pub(crate) struct Text {
    text: String,
    insert: Point,
    rotation_degrees: f64,
    source: RecordRef,
}

#[pyclass(module = "eztfas._core", frozen, get_all, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct Port {
    number: u16,
    vertex_index: u16,
    xyz: Point3,
    nominal_diameter: Option<u16>,
    diameter: Option<u16>,
    width: Option<u16>,
    height: Option<u16>,
    connection: &'static str,
    peer: Option<(u32, u16)>,
}

impl From<&eztfas_core::Port> for Port {
    fn from(p: &eztfas_core::Port) -> Self {
        let (connection, peer) = match p.connection {
            Connection::Open => ("open", None),
            Connection::Unresolved => ("unresolved", None),
            Connection::Connected {
                part_id,
                port_number,
            } => ("connected", Some((part_id, port_number))),
        };
        let (nominal_diameter, diameter, width, height) = match p.size {
            PortSize::Nominal(d) => (Some(d), None, None, None),
            PortSize::Round(d) => (None, Some(d), None, None),
            PortSize::Rectangular { width, height } => (None, None, Some(width), Some(height)),
        };
        Self {
            number: p.number,
            vertex_index: p.vertex_index,
            xyz: p.xyz,
            nominal_diameter,
            diameter,
            width,
            height,
            connection,
            peer,
        }
    }
}

#[pyclass(module = "eztfas._core", frozen, get_all)]
pub(crate) struct Equipment {
    id: u32,
    kind: &'static str,
    catalog_code: String,
    system_name: Option<String>,
    ports: Vec<Port>,
    source: RecordRef,
}

impl From<&eztfas_core::Equipment> for Equipment {
    fn from(e: &eztfas_core::Equipment) -> Self {
        Self {
            id: e.id,
            kind: e.kind,
            catalog_code: e.catalog_code.clone(),
            system_name: e.system_name.clone(),
            ports: e.ports.iter().map(Port::from).collect(),
            source: e.source,
        }
    }
}

#[derive(IntoPyObject)]
enum QueryResult {
    Line(Line),
    Text(Text),
}

#[pyclass(module = "eztfas._core", frozen)]
pub(crate) struct Sheet(eztfas_core::Sheet);

#[pymethods]
impl Sheet {
    #[getter]
    fn name(&self) -> &str {
        &self.0.name
    }
    #[getter]
    fn source(&self) -> RecordRef {
        self.0.source
    }
    #[getter]
    fn native_key(&self) -> Option<(u32, u32)> {
        self.0.native_key
    }
    #[getter]
    fn scale_denominator(&self) -> Option<u32> {
        self.0.scale_denominator
    }
    #[getter]
    fn skipped_objects(&self) -> usize {
        self.0.skipped_objects
    }
    #[getter]
    fn equipment(&self) -> Vec<Equipment> {
        self.0.equipment.iter().map(Equipment::from).collect()
    }
    fn query(&self, types: &str) -> PyResult<Vec<QueryResult>> {
        let mut lines = false;
        let mut texts = false;
        for token in types.split_whitespace() {
            match token {
                "LINE" => lines = true,
                "TEXT" => texts = true,
                _ => {
                    return Err(PyValueError::new_err(format!(
                        "Unknown entity type: {token}"
                    )))
                }
            }
        }
        Ok(self
            .0
            .entities
            .iter()
            .filter_map(|e| match e {
                Entity::Line(l) if lines => Some(QueryResult::Line(Line {
                    start: l.start,
                    end: l.end,
                    source: l.source,
                })),
                Entity::Text(t) if texts => Some(QueryResult::Text(Text {
                    text: t.text.clone(),
                    insert: t.insert,
                    rotation_degrees: t.rotation_degrees,
                    source: t.source,
                })),
                _ => None,
            })
            .collect())
    }
}

#[pyclass(module = "eztfas._core", frozen, get_all)]
pub(crate) struct Document {
    raw: Py<RawScan>,
    saved_discipline: Option<String>,
    sheets: Vec<Py<Sheet>>,
    unread_sheet_blocks: Vec<usize>,
}

fn document(py: Python<'_>, raw: RawScan) -> PyResult<Document> {
    let doc = py.detach(move || eztfas_core::Document::from_scan(raw.0));
    Ok(Document {
        raw: Py::new(py, RawScan(doc.raw))?,
        saved_discipline: doc.saved_discipline,
        sheets: doc
            .sheets
            .into_iter()
            .map(|s| Py::new(py, Sheet(s)))
            .collect::<PyResult<_>>()?,
        unread_sheet_blocks: doc.unread_sheet_blocks,
    })
}

#[pyfunction]
#[pyo3(signature = (data, options=None))]
fn read_bytes(py: Python<'_>, data: &[u8], options: Option<&ParseLimits>) -> PyResult<Document> {
    document(py, scan_bytes(py, data, options)?)
}

#[pyfunction]
#[pyo3(signature = (path, options=None))]
fn read_file(py: Python<'_>, path: PathBuf, options: Option<&ParseLimits>) -> PyResult<Document> {
    document(py, scan_file(py, path, options)?)
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Equipment>()?;
    m.add_class::<Port>()?;
    m.add_class::<Document>()?;
    m.add_class::<Sheet>()?;
    m.add_class::<Line>()?;
    m.add_class::<Text>()?;
    m.add_function(wrap_pyfunction!(read_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(read_file, m)?)?;
    Ok(())
}
