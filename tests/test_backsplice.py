import sys
from pathlib import Path

from backsplice import (
    audit_suite,
    decode_stackref,
    diff_runs,
    match_libpython,
    slice_transcript,
)

REPO_ROOT = Path(__file__).resolve().parent.parent
SUITE_DIR = REPO_ROOT / "fixtures" / "native-bug-suite"


def test_audit_all_five_native_bug_suite_fixtures() -> None:
    results = audit_suite(SUITE_DIR)
    assert len(results) == 5
    for row in results:
        assert row["passed"], f"Fixture failed: {row}"


def test_cpython_314_and_314t_stackref_and_matcher() -> None:
    m = match_libpython("/usr/lib/x86_64-linux-gnu/libpython3.14t.so.1.0")
    assert m is not None
    assert m["minor"] == 14
    assert m["free_threaded"] is True

    assert match_libpython("/usr/lib/libpython3.11.so") is None

    assert decode_stackref(0, False, 0x030E0000)["kind"] == "null"
    assert decode_stackref((37 << 2) | 3, False, 0x030E0000) == {
        "kind": "tagged_int",
        "value": 37,
    }
    assert decode_stackref(0x2001, True, 0x030E0000) == {
        "kind": "object_ptr",
        "addr": 0x2000,
        "deferred": True,
    }
    assert decode_stackref(0x2002, False, 0x030E0000) == {
        "kind": "object_ptr",
        "addr": 0x2000,
        "deferred": False,
    }


def test_bug01_cross_runtime_slice_and_shim_filtering() -> None:
    dag = slice_transcript(SUITE_DIR / "bug01_silent_nan" / "trace.json")
    assert dag["max_concurrent_watchpoints"] <= 4
    roots = [n for n in dag["nodes"] if n["is_divergence_root"]]
    assert len(roots) == 1
    assert roots[0]["coord"]["rr_event"] == 302
    assert roots[0]["filtered_shim_frames"] == 2
    local_names = {v["name"]: v["repr"] for v in roots[0]["python_locals"]}
    assert local_names["batch_size"] == "32"
    assert local_names["eps"] == "0"


def test_bug05_twin_trace_bisection() -> None:
    rep = diff_runs(
        SUITE_DIR / "bug05_batch_float_divergence" / "pass.json",
        SUITE_DIR / "bug05_batch_float_divergence" / "fail.json",
    )
    assert rep["diverged"] is True
    assert rep["earliest_slot"] == "accum_sum"
    assert rep["divergence_class"] == "batch_accumulation_drift"
    assert rep["pass_value"] == "1.0"
    assert rep["fail_value"] == "0.0"


def test_free_threaded_gil_stays_disabled() -> None:
    if hasattr(sys, "_is_gil_enabled") and not sys._is_gil_enabled():
        _ = decode_stackref(0x2001, True, 0x030E0000)
        dag = slice_transcript(SUITE_DIR / "bug01_silent_nan" / "trace.json")
        assert len(dag["nodes"]) >= 1
        assert sys._is_gil_enabled() is False
