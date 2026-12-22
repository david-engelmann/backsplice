import json
from pathlib import Path

import pyarrow as pa

from backsplice import (
    audit_arrow_capsule,
    diff_runs_arrow,
    schema_name,
    slice_transcript_arrow,
)
from backsplice.cross_repo_schemas import (
    BACKSPLICE_CAUSAL_DAG_V1,
    make_chronicle_twin_path_sample,
    make_trammel_step_trace_sample,
)

REPO_ROOT = Path(__file__).resolve().parent.parent
SUITE_DIR = REPO_ROOT / "fixtures" / "native-bug-suite"


def test_causal_dag_v1_zero_copy_pycapsule_to_pyarrow() -> None:
    assert schema_name() == "backsplice.causal_dag.v1"
    rb_rust = slice_transcript_arrow(str(SUITE_DIR / "bug04_stride_panic" / "trace.json"))
    table = pa.record_batch(rb_rust)
    assert table.num_rows == 6
    assert table.schema.names == BACKSPLICE_CAUSAL_DAG_V1.names
    for expected, actual in zip(BACKSPLICE_CAUSAL_DAG_V1, table.schema, strict=True):
        assert actual.name == expected.name
        assert actual.type == expected.type


def test_diff_runs_exports_causal_dag_arrow_pycapsule() -> None:
    rb_rust = diff_runs_arrow(
        str(SUITE_DIR / "bug05_batch_float_divergence" / "pass.json"),
        str(SUITE_DIR / "bug05_batch_float_divergence" / "fail.json"),
    )
    rb = pa.record_batch(rb_rust)
    assert rb.num_rows >= 2
    assert rb.column("is_divergence_root").to_pylist().count(True) == 1


def test_audit_cross_repo_arrow_capsules() -> None:
    # Real PyO3 0.30.1 + pyo3-arrow 0.21.0 capsule audit matching chronicle-impact & trammel contracts.
    for maker, expected_schema in [
        (make_chronicle_twin_path_sample, "chronicle.twin_path.v1"),
        (make_trammel_step_trace_sample, "trammel.step_trace.v1"),
    ]:
        batch = maker()
        schema_cap, array_cap = batch.__arrow_c_array__()
        report = json.loads(audit_arrow_capsule(schema_cap, array_cap))
        assert report["num_rows"] == 1
        assert report["schema_metadata"]["contract.schema"] == expected_schema
