use std::path::Path;

use backsplice_core::{
    CAUSAL_DAG_SCHEMA_NAME, CausalProvenanceDag, dag_to_record_batch, read_ipc_file,
};
use backsplice_cpython::{DecodedStackRef, decode_stackref, match_libpython_binary};
use backsplice_slice::{audit_fixture_suite, diff_run_files, slice_transcript_file};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyCapsule, PyDict};
use pyo3_arrow::PyRecordBatch;

fn to_py_err(e: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(e.to_string())
}

#[pyfunction]
fn schema_name() -> &'static str {
    CAUSAL_DAG_SCHEMA_NAME
}

#[pyfunction]
#[pyo3(signature = (transcript_path, target_addr=None, target_len=None, max_depth=32))]
fn slice_transcript_json(
    transcript_path: &str,
    target_addr: Option<u64>,
    target_len: Option<u32>,
    max_depth: u32,
) -> PyResult<String> {
    let dag = slice_transcript_file(
        Path::new(transcript_path),
        target_addr,
        target_len,
        max_depth,
    )
    .map_err(to_py_err)?;
    serde_json::to_string(&dag).map_err(to_py_err)
}

#[pyfunction]
#[pyo3(signature = (transcript_path, target_addr=None, target_len=None, max_depth=32))]
fn slice_transcript_arrow(
    transcript_path: &str,
    target_addr: Option<u64>,
    target_len: Option<u32>,
    max_depth: u32,
) -> PyResult<PyRecordBatch> {
    let dag = slice_transcript_file(
        Path::new(transcript_path),
        target_addr,
        target_len,
        max_depth,
    )
    .map_err(to_py_err)?;
    let batch = dag_to_record_batch(&dag).map_err(to_py_err)?;
    Ok(PyRecordBatch::new(batch))
}

#[pyfunction]
fn diff_runs_json(pass_path: &str, fail_path: &str) -> PyResult<String> {
    let report = diff_run_files(Path::new(pass_path), Path::new(fail_path)).map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}

#[pyfunction]
fn diff_runs_arrow(pass_path: &str, fail_path: &str) -> PyResult<PyRecordBatch> {
    let report = diff_run_files(Path::new(pass_path), Path::new(fail_path)).map_err(to_py_err)?;
    let batch = dag_to_record_batch(&report.dag).map_err(to_py_err)?;
    Ok(PyRecordBatch::new(batch))
}

#[pyfunction]
fn dag_json_to_arrow(dag_json: &str) -> PyResult<PyRecordBatch> {
    let dag: CausalProvenanceDag = serde_json::from_str(dag_json).map_err(to_py_err)?;
    dag.validate().map_err(to_py_err)?;
    let batch = dag_to_record_batch(&dag).map_err(to_py_err)?;
    Ok(PyRecordBatch::new(batch))
}

#[pyfunction]
fn read_arrow_ipc_file(path: &str) -> PyResult<PyRecordBatch> {
    let batch = read_ipc_file(Path::new(path)).map_err(to_py_err)?;
    Ok(PyRecordBatch::new(batch))
}

/// Audits a live Arrow C-Data PyCapsule pair (`__arrow_c_array__`) crossing
/// the Python <-> Rust (PyO3 0.30.1 + pyo3-arrow 0.21.0) FFI boundary.
#[pyfunction]
fn audit_arrow_capsule(
    schema_capsule: &Bound<'_, PyCapsule>,
    array_capsule: &Bound<'_, PyCapsule>,
) -> PyResult<String> {
    let rb = PyRecordBatch::from_arrow_pycapsule(schema_capsule, array_capsule)?;
    let inner = rb.into_inner();
    let fields: Vec<_> = inner
        .schema()
        .fields()
        .iter()
        .map(|f| {
            serde_json::json!({
                "name": f.name(),
                "type": format!("{:?}", f.data_type()),
                "nullable": f.is_nullable()
            })
        })
        .collect();
    let schema_metadata: std::collections::BTreeMap<String, String> = inner
        .schema()
        .metadata()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let report = serde_json::json!({
        "num_rows": inner.num_rows(),
        "num_columns": inner.num_columns(),
        "schema_metadata": schema_metadata,
        "fields": fields,
    });
    serde_json::to_string(&report).map_err(to_py_err)
}

#[pyfunction]
#[pyo3(name = "decode_stackref")]
fn py_decode_stackref<'py>(
    py: Python<'py>,
    bits: u64,
    free_threaded: bool,
    python_version_hex: u32,
) -> PyResult<Bound<'py, PyDict>> {
    let decoded = decode_stackref(bits, free_threaded, python_version_hex);
    let dict = PyDict::new(py);
    match decoded {
        DecodedStackRef::Null => {
            dict.set_item("kind", "null")?;
        }
        DecodedStackRef::TaggedInt { value } => {
            dict.set_item("kind", "tagged_int")?;
            dict.set_item("value", value)?;
        }
        DecodedStackRef::ObjectPtr { addr, deferred } => {
            dict.set_item("kind", "object_ptr")?;
            dict.set_item("addr", addr)?;
            dict.set_item("deferred", deferred)?;
        }
    }
    Ok(dict)
}

#[pyfunction]
#[pyo3(name = "match_libpython")]
fn py_match_libpython<'py>(py: Python<'py>, path: &str) -> PyResult<Option<Bound<'py, PyDict>>> {
    let Some(m) = match_libpython_binary(path) else {
        return Ok(None);
    };
    let dict = PyDict::new(py);
    dict.set_item("path", m.path)?;
    dict.set_item("minor", m.minor)?;
    dict.set_item("free_threaded", m.free_threaded)?;
    dict.set_item("is_shared", m.is_shared)?;
    dict.set_item("is_static", m.is_static)?;
    Ok(Some(dict))
}

#[pyfunction]
#[pyo3(name = "audit_fixture_suite")]
fn py_audit_fixture_suite(suite_dir: &str) -> PyResult<String> {
    let results = audit_fixture_suite(Path::new(suite_dir)).map_err(to_py_err)?;
    serde_json::to_string(&results).map_err(to_py_err)
}

#[pymodule(gil_used = false)]
fn _backsplice(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(schema_name, m)?)?;
    m.add_function(wrap_pyfunction!(slice_transcript_json, m)?)?;
    m.add_function(wrap_pyfunction!(slice_transcript_arrow, m)?)?;
    m.add_function(wrap_pyfunction!(diff_runs_json, m)?)?;
    m.add_function(wrap_pyfunction!(diff_runs_arrow, m)?)?;
    m.add_function(wrap_pyfunction!(dag_json_to_arrow, m)?)?;
    m.add_function(wrap_pyfunction!(read_arrow_ipc_file, m)?)?;
    m.add_function(wrap_pyfunction!(audit_arrow_capsule, m)?)?;
    m.add_function(wrap_pyfunction!(py_decode_stackref, m)?)?;
    m.add_function(wrap_pyfunction!(py_match_libpython, m)?)?;
    m.add_function(wrap_pyfunction!(py_audit_fixture_suite, m)?)?;
    Ok(())
}
