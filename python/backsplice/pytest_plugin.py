"""pytest plugin providing `--backsplice-on-fail` causal provenance reports."""

from __future__ import annotations

import json
import sys
import traceback
from pathlib import Path
from typing import Any

import pytest

from backsplice import schema_name, slice_transcript


def pytest_addoption(parser: pytest.Parser) -> None:
    group = parser.getgroup("backsplice", "backsplice cross-runtime provenance slicing")
    group.addoption(
        "--backsplice-on-fail",
        action="store_true",
        default=False,
        help="Emit a backsplice causal provenance summary when a test fails.",
    )
    group.addoption(
        "--backsplice-transcript",
        action="store",
        default=None,
        help="Optional recorded RSP transcript JSON to slice automatically on failure.",
    )
    group.addoption(
        "--backsplice-out",
        action="store",
        default=None,
        help="Optional directory to write failure causal DAG JSON/Arrow artifacts.",
    )


def _capture_failure_summary(
    nodeid: str,
    exc_info: pytest.ExceptionInfo[BaseException] | None,
    transcript_path: str | None,
    out_dir: str | None,
) -> dict[str, Any]:
    summary: dict[str, Any] = {
        "schema": schema_name(),
        "nodeid": nodeid,
        "python_version": sys.version.split()[0],
        "live_rr_available": sys.platform.startswith("linux"),
    }
    if transcript_path and Path(transcript_path).exists():
        dag = slice_transcript(transcript_path)
        roots = [n for n in dag.get("nodes", []) if n.get("is_divergence_root")]
        summary["mode"] = "transcript_slice"
        summary["nodes"] = len(dag.get("nodes", []))
        summary["max_concurrent_watchpoints"] = dag.get("max_concurrent_watchpoints", 0)
        summary["divergence_roots"] = [
            {
                "rr_event": r["coord"]["rr_event"],
                "symbol": r["symbol"],
                "file": r["file"],
                "line": r["line"],
                "value_after": r["value_after"],
            }
            for r in roots
        ]
        if out_dir:
            dest = Path(out_dir)
            dest.mkdir(parents=True, exist_ok=True)
            safe_name = nodeid.replace("/", "_").replace("::", "_").replace(" ", "_")
            (dest / f"{safe_name}.backsplice.json").write_text(
                json.dumps(dag, indent=2) + "\n", encoding="utf-8"
            )
    else:
        summary["mode"] = "postmortem_python_frame"
        summary["note"] = (
            "Live rr hardware watchpoint recording requires Linux x86 PMU; "
            "pass --backsplice-transcript for replay slicing."
        )
        if exc_info is not None:
            summary["exception"] = f"{exc_info.type.__name__}: {exc_info.value}"
            tb = traceback.extract_tb(exc_info.tb)
            summary["frames"] = [
                {"file": f.filename, "line": f.lineno, "symbol": f.name} for f in tb[-8:]
            ]
    return summary


@pytest.hookimpl(hookwrapper=True)
def pytest_runtest_makereport(item: pytest.Item, call: pytest.CallInfo[None]) -> Any:
    outcome = yield
    report = outcome.get_result()
    if report.when != "call" or not report.failed:
        return
    if not item.config.getoption("--backsplice-on-fail"):
        return

    transcript_path = item.config.getoption("--backsplice-transcript")
    out_dir = item.config.getoption("--backsplice-out")
    summary = _capture_failure_summary(
        item.nodeid, call.excinfo, transcript_path, out_dir
    )
    report.sections.append(
        ("backsplice causal provenance", json.dumps(summary, indent=2))
    )
