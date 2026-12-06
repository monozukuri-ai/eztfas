use crate::{scan_bytes, scan_file, ParseLimits, RawScan};
use eztfas_core::{
    Color, Connection, Geometry, Layout, LineType, Point, Point3, PortSize, RecordRef, Rgb, Styles,
};
use pyo3::{exceptions::PyValueError, prelude::*};
use std::path::PathBuf;

/// Fields shared by every drawing primitive.
#[pyclass(module = "eztfas._core", frozen, get_all, subclass)]
pub(crate) struct Shape {
    source: RecordRef,
    figure: u32,
    figure_type: u32,
    owner_type: u32,
    depth: u32,
    flags: u16,
    hidden: bool,
    layer: (u8, u16),
    color: u32,
    line_type: u16,
    line_width: u16,
    attributes: (u32, u32, u32),
    layer_name: Option<String>,
    layer_displayed: Option<bool>,
    color_index: Option<u32>,
    color_rgb: Option<Rgb>,
    line_type_kind: Option<&'static str>,
    line_type_code: Option<u32>,
    line_type_name: Option<String>,
    line_width_mm: Option<f64>,
}

#[pyclass(module = "eztfas._core", frozen, get_all, extends = Shape)]
pub(crate) struct Line {
    start: Point,
    end: Point,
}

#[pyclass(module = "eztfas._core", frozen, get_all, extends = Shape)]
pub(crate) struct Arc {
    center: Point,
    radius: f64,
    start: Point,
    end: Point,
}

#[pyclass(module = "eztfas._core", frozen, get_all, extends = Shape)]
pub(crate) struct Circle {
    center: Point,
    radius: f64,
}

#[pyclass(module = "eztfas._core", frozen, get_all, extends = Shape)]
pub(crate) struct Polyline {
    points: Vec<Point>,
    closed: bool,
    fill: Option<Rgb>,
}

#[pyclass(module = "eztfas._core", frozen, get_all, extends = Shape)]
pub(crate) struct Ellipse {
    center: Point,
    radii: (f64, f64),
    rotation_degrees: f64,
    start: Option<Point>,
    end: Option<Point>,
}

#[pyclass(name = "Point", module = "eztfas._core", frozen, get_all, extends = Shape)]
pub(crate) struct PointShape {
    position: Point,
}

#[pyclass(module = "eztfas._core", frozen, get_all, extends = Shape)]
pub(crate) struct Text {
    text: String,
    insert: Point,
    rotation_degrees: f64,
    height: f64,
    width: f64,
    paper_sized: bool,
    anchor: u8,
    font: Option<String>,
}

const KINDS: [&str; 7] = [
    "POINT", "LINE", "ARC", "CIRCLE", "POLYLINE", "ELLIPSE", "TEXT",
];

fn kind(geometry: &Geometry) -> usize {
    match geometry {
        Geometry::Point(_) => 0,
        Geometry::Line { .. } => 1,
        Geometry::Arc { .. } => 2,
        Geometry::Circle { .. } => 3,
        Geometry::Polyline { .. } => 4,
        Geometry::Ellipse(_) => 5,
        Geometry::Text(_) => 6,
    }
}

/// Which kinds a space-separated list names, limited to `allowed`.
fn selection(types: &str, allowed: &[&str]) -> PyResult<[bool; 7]> {
    let mut selected = [false; 7];
    for token in types.split_whitespace() {
        match KINDS
            .iter()
            .position(|&name| name == token && allowed.contains(&name))
        {
            Some(index) => selected[index] = true,
            None => {
                return Err(PyValueError::new_err(format!(
                    "Unknown entity type: {token}"
                )))
            }
        }
    }
    Ok(selected)
}

fn shape(py: Python<'_>, shape: &eztfas_core::Shape, styles: &Styles) -> PyResult<Py<PyAny>> {
    let [layer, color, line] = shape.attributes;
    let (color_index, color_rgb) = match styles.color(shape) {
        Some(&Color::Index(index)) => (Some(index), None),
        Some(&Color::Rgb(rgb)) => (None, Some(rgb)),
        None => (None, None),
    };
    let (line_type_kind, line_type_code, line_type_name) = match styles.line_type(shape) {
        Some(&LineType::Basic(code)) => (Some("basic"), Some(code), None),
        Some(&LineType::Extended(code)) => (Some("extended"), Some(code), None),
        Some(LineType::Custom(name)) => (Some("custom"), None, Some(name.clone())),
        None => (None, None, None),
    };
    let base = PyClassInitializer::from(Shape {
        source: shape.source,
        figure: shape.figure,
        figure_type: shape.figure_type,
        owner_type: shape.owner_type,
        depth: shape.depth,
        flags: shape.flags,
        hidden: shape.hidden(),
        layer: shape.layer(),
        color: shape.color(),
        line_type: shape.line_type(),
        line_width: shape.line_width(),
        attributes: (layer, color, line),
        layer_name: styles.layer_name(shape).map(str::to_owned),
        layer_displayed: styles.layer_displayed(shape),
        color_index,
        color_rgb,
        line_type_kind,
        line_type_code,
        line_type_name,
        line_width_mm: styles.line_width_mm(shape),
    });
    Ok(match &shape.geometry {
        &Geometry::Point(position) => {
            Py::new(py, base.add_subclass(PointShape { position }))?.into_any()
        }
        &Geometry::Line { start, end } => {
            Py::new(py, base.add_subclass(Line { start, end }))?.into_any()
        }
        &Geometry::Arc {
            center,
            radius,
            start,
            end,
        } => Py::new(
            py,
            base.add_subclass(Arc {
                center,
                radius,
                start,
                end,
            }),
        )?
        .into_any(),
        &Geometry::Circle { center, radius } => {
            Py::new(py, base.add_subclass(Circle { center, radius }))?.into_any()
        }
        Geometry::Polyline {
            points,
            closed,
            fill,
        } => Py::new(
            py,
            base.add_subclass(Polyline {
                points: points.clone(),
                closed: *closed,
                fill: *fill,
            }),
        )?
        .into_any(),
        Geometry::Ellipse(e) => Py::new(
            py,
            base.add_subclass(Ellipse {
                center: e.center,
                radii: e.radii,
                rotation_degrees: e.rotation_degrees,
                start: e.span.map(|(start, _)| start),
                end: e.span.map(|(_, end)| end),
            }),
        )?
        .into_any(),
        Geometry::Text(t) => Py::new(
            py,
            base.add_subclass(Text {
                text: t.text.clone(),
                insert: t.insert,
                rotation_degrees: t.rotation_degrees,
                height: t.height,
                width: t.width,
                paper_sized: t.paper_sized,
                anchor: t.anchor,
                font: t.font.clone(),
            }),
        )?
        .into_any(),
    })
}

#[pyclass(module = "eztfas._core", frozen, get_all, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct Viewport {
    origin: Point3,
    width: Point3,
    height: Point3,
    placement: Point3,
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
    fn displayed(&self) -> Option<bool> {
        self.0.state.map(|state| state.displayed)
    }
    #[getter]
    fn editable(&self) -> Option<bool> {
        self.0.state.map(|state| state.editable)
    }
    #[getter]
    fn current(&self) -> Option<bool> {
        self.0.state.map(|state| state.current)
    }
    #[getter]
    fn in_model(&self) -> Option<bool> {
        self.0
            .layout
            .as_ref()
            .map(|layout| matches!(layout, Layout::Model))
    }
    #[getter]
    fn layout_key(&self) -> Option<(u32, u32)> {
        match self.0.layout {
            Some(Layout::Page { key, .. }) => Some(key),
            _ => None,
        }
    }
    #[getter]
    fn viewport(&self) -> Option<Viewport> {
        match &self.0.layout {
            Some(Layout::Page { viewport: v, .. }) => Some(Viewport {
                origin: v.origin,
                width: v.width,
                height: v.height,
                placement: v.placement,
            }),
            _ => None,
        }
    }
    #[getter]
    fn skipped_objects(&self) -> usize {
        self.0.skipped_objects
    }
    #[getter]
    fn unread_shapes(&self) -> usize {
        self.0.unread_shapes
    }
    #[getter]
    fn spatial_shapes(&self) -> usize {
        self.0.spatial_shapes
    }
    #[getter]
    fn equipment(&self) -> Vec<Equipment> {
        self.0.equipment.iter().map(Equipment::from).collect()
    }
    /// Lines and single-line text which are sheet-level figures of their own.
    fn query(&self, py: Python<'_>, types: &str) -> PyResult<Vec<Py<PyAny>>> {
        let selected = selection(types, &["LINE", "TEXT"])?;
        self.0
            .direct
            .iter()
            .map(|&index| &self.0.shapes[index])
            .filter(|s| selected[kind(&s.geometry)])
            .map(|s| shape(py, s, &self.0.styles))
            .collect()
    }
    /// Drawing primitives at every nesting level, in file order.
    #[pyo3(signature = (types=None))]
    fn shapes(&self, py: Python<'_>, types: Option<&str>) -> PyResult<Vec<Py<PyAny>>> {
        let selected = match types {
            Some(types) => selection(types, &KINDS)?,
            None => [true; 7],
        };
        self.0
            .shapes
            .iter()
            .filter(|s| selected[kind(&s.geometry)])
            .map(|s| shape(py, s, &self.0.styles))
            .collect()
    }
}

#[pyclass(module = "eztfas._core", frozen, get_all)]
pub(crate) struct Document {
    raw: Py<RawScan>,
    saved_discipline: Option<String>,
    scale_denominator: Option<f64>,
    paper: Option<(Point, Point)>,
    sheets: Vec<Py<Sheet>>,
    unread_sheet_blocks: Vec<usize>,
}

fn document(py: Python<'_>, raw: RawScan) -> PyResult<Document> {
    let doc = py.detach(move || eztfas_core::Document::from_scan(raw.0));
    Ok(Document {
        raw: Py::new(py, RawScan(doc.raw))?,
        saved_discipline: doc.saved_discipline,
        scale_denominator: doc.scale_denominator,
        paper: doc.paper,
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
    m.add_class::<Viewport>()?;
    m.add_class::<Shape>()?;
    m.add_class::<PointShape>()?;
    m.add_class::<Line>()?;
    m.add_class::<Arc>()?;
    m.add_class::<Circle>()?;
    m.add_class::<Polyline>()?;
    m.add_class::<Ellipse>()?;
    m.add_class::<Text>()?;
    m.add_function(wrap_pyfunction!(read_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(read_file, m)?)?;
    Ok(())
}
