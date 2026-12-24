"""Python interface to backsplice: stateless cross-runtime backward slicing."""

from __future__ import annotations

import json
import shutil
import subprocess
from pathlib import Path
from typing import Any

from backsplice._backsplice import (
    audit_arrow_capsule,
    audit_fixture_suite,
    dag_json_to_arrow,
    decode_stackref,
    diff_runs_arrow,
    diff_runs_json,
    match_libpython,
    read_arrow_ipc_file,
    schema_name,
    slice_transcript_arrow,
    slice_transcript_json,
)

__version__ = "0.1.1"

__all__ = [
    "__version__",
    "schema_name",
    "slice_transcript",
    "slice_transcript_arrow",
    "diff_runs",
    "diff_runs_arrow",
    "dag_json_to_arrow",
    "read_arrow_ipc_file",
    "audit_arrow_capsule",
    "decode_stackref",
    "match_libpython",
    "audit_suite",
    "find_cli_binary",
    "run_cli",
]


def slice_transcript(
    transcript_path: str | Path,
    target_addr: int | None = None,
    target_len: int | None = None,
    max_depth: int = 32,
) -> dict[str, Any]:
    raw = slice_transcript_json(str(transcript_path), target_addr, target_len, max_depth)
    return json.loads(raw)


def diff_runs(pass_path: str | Path, fail_path: str | Path) -> dict[str, Any]:
    raw = diff_runs_json(str(pass_path), str(fail_path))
    return json.loads(raw)


def audit_suite(suite_dir: str | Path = "fixtures/native-bug-suite") -> list[dict[str, Any]]:
    raw = audit_fixture_suite(str(suite_dir))
    return json.loads(raw)


def find_cli_binary() -> Path | None:
    on_path = shutil.which("backsplice")
    if on_path:
        return Path(on_path)
    repo_root = Path(__file__).resolve().parent.parent.parent
    for profile in ("debug", "release"):
        cand = repo_root / "target" / profile / "backsplice"
        if cand.exists():
            return cand
    return None


def run_cli(*args: str) -> subprocess.CompletedProcess[str]:
    binary = find_cli_binary()
    if binary is None:
        raise FileNotFoundError(
            "backsplice CLI binary not found on PATH or target/{debug,release}/backsplice"
        )
    return subprocess.run([str(binary), *args], check=True, capture_output=True, text=True)
