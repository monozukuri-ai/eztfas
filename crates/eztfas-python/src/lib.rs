mod document;

use std::{collections::BTreeMap, fs::File, io::Read, path::PathBuf};

use eztfas_core::{ErrorKind, ParseLimits as Limits};
use pyo3::exceptions::{PyException, PyIndexError};
use pyo3::prelude::*;
use pyo3::types::PyBytes;

pyo3::create_exception!(_core, TfasError, PyException);
pyo3::create_exception!(_core, InvalidTfasError, TfasError);
pyo3::create_exception!(_core, UnsupportedTfasError, TfasError);
pyo3::create_exception!(_core, TfasLimitError, TfasError);

fn as_exception(py: Python<'_>, error: eztfas_core::Error) -> PyErr {
    let message = error.to_string();
    let err = match error.kind {
        ErrorKind::Invalid => InvalidTfasError::new_err(message),
        ErrorKind::Unsupported => UnsupportedTfasError::new_err(message),
        ErrorKind::Limit => TfasLimitError::new_err(message),
    };
    let value = err.value(py);
    // These are ordinary exception instances with writable attribute dictionaries.
    for result in [
        value.setattr("code", error.code),
        value.setattr("file_offset", error.file_offset),
        value.setattr("expanded_offset", error.expanded_offset),
    ] {
        if let Err(failure) = result {
            return failure;
        }
    }
    err
}

#[pyclass(module = "eztfas._core", frozen, get_all)]
struct ParseLimits {
    max_input_bytes: usize,
    max_block_bytes: usize,
    max_expanded_bytes: usize,
    max_records: usize,
}
#[pymethods]
impl ParseLimits {
    #[new]
    #[pyo3(signature = (*, max_input_bytes=None, max_block_bytes=None, max_expanded_bytes=None, max_records=None))]
    fn new(
        max_input_bytes: Option<usize>,
        max_block_bytes: Option<usize>,
        max_expanded_bytes: Option<usize>,
        max_records: Option<usize>,
    ) -> Self {
        let base = Limits::default();
        Self {
            max_input_bytes: max_input_bytes.unwrap_or(base.max_input_bytes),
            max_block_bytes: max_block_bytes.unwrap_or(base.max_block_bytes),
            max_expanded_bytes: max_expanded_bytes.unwrap_or(base.max_expanded_bytes),
            max_records: max_records.unwrap_or(base.max_records),
        }
    }
}
fn limits(value: Option<&ParseLimits>) -> Limits {
    value.map_or_else(Limits::default, |l| Limits {
        max_input_bytes: l.max_input_bytes,
        max_block_bytes: l.max_block_bytes,
        max_expanded_bytes: l.max_expanded_bytes,
        max_records: l.max_records,
    })
}

#[pyclass(module = "eztfas._core", frozen, get_all)]
struct Section {
    number: u16,
    file_range: Option<(usize, usize)>,
    record_indices: (usize, usize),
}

#[pyclass(module = "eztfas._core", frozen, get_all)]
struct Record {
    section: u16,
    group: u16,
    subtype: u16,
    file_range: (usize, usize),
    expanded_range: Option<(usize, usize)>,
    inner_count: Option<usize>,
}

#[pyclass(module = "eztfas._core", frozen, get_all)]
struct Diagnostic {
    code: &'static str,
    group: u16,
    subtype: u16,
    count: usize,
    section: u16,
    file_range: (usize, usize),
    expanded_range: Option<(usize, usize)>,
}

#[pyclass(module = "eztfas._core", frozen)]
struct RawScan(eztfas_core::RawScan);

#[pymethods]
impl RawScan {
    #[getter]
    fn storage_layout(&self) -> &'static str {
        match self.0.storage_layout() {
            eztfas_core::StorageLayout::Compact32 => "compact32",
            eztfas_core::StorageLayout::Wide64 => "wide64",
        }
    }
    #[getter]
    fn header_build(&self) -> u32 {
        self.0.header_build()
    }
    #[getter]
    fn sections(&self) -> Vec<Section> {
        self.0
            .sections()
            .iter()
            .map(|s| Section {
                number: s.number,
                file_range: s.file_range.as_ref().map(|r| (r.start, r.end)),
                record_indices: (s.record_indices.start, s.record_indices.end),
            })
            .collect()
    }
    #[getter]
    fn outer_count(&self) -> usize {
        self.0.outer_count()
    }
    #[getter]
    fn inner_count(&self) -> usize {
        self.0.inner_count()
    }
    #[getter]
    fn stream_count(&self) -> usize {
        self.0.stream_count()
    }
    #[getter]
    fn expanded_bytes(&self) -> usize {
        self.0.expanded_bytes()
    }
    #[getter]
    fn preview_count(&self) -> usize {
        self.0.preview_count()
    }
    #[pyo3(signature = (index=0))]
    fn preview_png<'py>(&self, py: Python<'py>, index: usize) -> Option<Bound<'py, PyBytes>> {
        self.0.preview_at(index).map(|data| PyBytes::new(py, data))
    }
    #[pyo3(signature = (*, inner=false))]
    fn type_counts(&self, inner: bool) -> BTreeMap<(u16, u16), usize> {
        self.0
            .type_counts(inner)
            .iter()
            .map(|(key, s)| (*key, s.count))
            .collect()
    }
    #[getter]
    fn diagnostics(&self) -> Vec<Diagnostic> {
        self.0
            .diagnostics()
            .map(|s| Diagnostic {
                code: s.code,
                group: s.group,
                subtype: s.subtype,
                count: s.count,
                section: s.first.section,
                file_range: (s.first.file_range.start, s.first.file_range.end),
                expanded_range: s.first.expanded_range.as_ref().map(|r| (r.start, r.end)),
            })
            .collect()
    }
    #[pyo3(signature = (outer_index, inner_index=None))]
    fn record(&self, outer_index: usize, inner_index: Option<usize>) -> PyResult<Record> {
        let r = self.lookup(outer_index, inner_index)?;
        let location = r.location;
        Ok(Record {
            group: r.group,
            subtype: r.subtype,
            section: location.section,
            file_range: (location.file_range.start, location.file_range.end),
            expanded_range: location.expanded_range.map(|r| (r.start, r.end)),
            inner_count: r.inner_count,
        })
    }
    #[pyo3(signature = (outer_index, inner_index=None))]
    fn record_bytes<'py>(
        &self,
        py: Python<'py>,
        outer_index: usize,
        inner_index: Option<usize>,
    ) -> PyResult<Bound<'py, PyBytes>> {
        Ok(PyBytes::new(
            py,
            self.lookup(outer_index, inner_index)?.bytes,
        ))
    }
}
impl RawScan {
    fn lookup(&self, outer: usize, inner: Option<usize>) -> PyResult<eztfas_core::RecordView<'_>> {
        self.0
            .record(outer, inner)
            .ok_or_else(|| PyIndexError::new_err("record index out of range"))
    }
}

#[pyfunction]
#[pyo3(signature = (data, options=None))]
fn scan_bytes(py: Python<'_>, data: &[u8], options: Option<&ParseLimits>) -> PyResult<RawScan> {
    let options = limits(options);
    py.detach(|| eztfas_core::scan(data, &options))
        .map(RawScan)
        .map_err(|e| as_exception(py, e))
}

#[pyfunction]
#[pyo3(signature = (path, options=None))]
fn scan_file(py: Python<'_>, path: PathBuf, options: Option<&ParseLimits>) -> PyResult<RawScan> {
    let options = limits(options);
    let data = py.detach(|| -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take((options.max_input_bytes as u64).saturating_add(1))
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    })?;
    py.detach(|| eztfas_core::scan_owned(data, &options))
        .map(RawScan)
        .map_err(|e| as_exception(py, e))
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add("TfasError", py.get_type::<TfasError>())?;
    m.add("InvalidTfasError", py.get_type::<InvalidTfasError>())?;
    m.add(
        "UnsupportedTfasError",
        py.get_type::<UnsupportedTfasError>(),
    )?;
    m.add("TfasLimitError", py.get_type::<TfasLimitError>())?;
    document::register(m)?;
    m.add_class::<ParseLimits>()?;
    m.add_class::<RawScan>()?;
    m.add_class::<Section>()?;
    m.add_class::<Record>()?;
    m.add_class::<Diagnostic>()?;
    m.add_function(wrap_pyfunction!(scan_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(scan_file, m)?)?;
    Ok(())
}
