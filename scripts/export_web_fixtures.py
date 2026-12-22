#!/usr/bin/env python3
"""Exports web/src/data/fixtures.json directly from the real backsplice CLI."""

from __future__ import annotations

import json
import subprocess
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SUITE_DIR = REPO_ROOT / "fixtures" / "native-bug-suite"
OUT_PATH = REPO_ROOT / "web" / "src" / "data" / "fixtures.json"


def find_cli() -> Path:
    for profile in ("debug", "release"):
        cand = REPO_ROOT / "target" / profile / "backsplice"
        if cand.exists():
            return cand
    raise FileNotFoundError("Build backsplice CLI before exporting web fixtures")


def main() -> None:
    cli = find_cli()
    bundle = []
    for d in sorted(SUITE_DIR.iterdir()):
        manifest_path = d / "manifest.json"
        if not manifest_path.exists():
            continue
        m = json.loads(manifest_path.read_text(encoding="utf-8"))
        if m["mode"] == "slice":
            raw = subprocess.run(
                [
                    str(cli),
                    "slice",
                    "--transcript",
                    str(d / m["transcript"]),
                    "--format",
                    "json",
                ],
                check=True,
                capture_output=True,
                text=True,
            ).stdout
            dag = json.loads(raw)
            bundle.append(
                {
                    "id": m["id"],
                    "title": m["title"],
                    "bug_class": m["bug_class"],
                    "mode": "slice",
                    "description": m["description"],
                    "dag": dag,
                }
            )
        else:
            raw = subprocess.run(
                [
                    str(cli),
                    "diff-runs",
                    "--pass",
                    str(d / m["pass_trace"]),
                    "--fail",
                    str(d / m["fail_trace"]),
                    "--format",
                    "json",
                ],
                check=True,
                capture_output=True,
                text=True,
            ).stdout
            diff = json.loads(raw)
            bundle.append(
                {
                    "id": m["id"],
                    "title": m["title"],
                    "bug_class": m["bug_class"],
                    "mode": "diff",
                    "description": m["description"],
                    "dag": diff["dag"],
                    "diff": diff,
                }
            )
    OUT_PATH.parent.mkdir(parents=True, exist_ok=True)
    OUT_PATH.write_text(json.dumps(bundle, indent=2) + "\n", encoding="utf-8")
    print(f"Exported {len(bundle)} real CLI DAG entries to {OUT_PATH}")


if __name__ == "__main__":
    main()
