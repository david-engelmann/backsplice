#!/usr/bin/env python3
"""Minimal stateless stdio MCP client example for `backsplice mcp`.

Usage:
    .venv/bin/python examples/mcp_client.py
"""

from __future__ import annotations

import json
import subprocess
from pathlib import Path
from typing import Any

from backsplice import find_cli_binary

REPO_ROOT = Path(__file__).resolve().parent.parent
SUITE_DIR = REPO_ROOT / "fixtures" / "native-bug-suite"


def call_mcp(requests: list[dict[str, Any]]) -> list[dict[str, Any]]:
    binary = find_cli_binary()
    if binary is None:
        raise FileNotFoundError(
            "Build the CLI first with: cargo build --bin backsplice"
        )
    payload = "\n".join(json.dumps(req) for req in requests) + "\n"
    proc = subprocess.run(
        [str(binary), "mcp"],
        input=payload,
        capture_output=True,
        text=True,
        check=True,
    )
    return [json.loads(line) for line in proc.stdout.strip().splitlines()]


def main() -> None:
    replies = call_mcp(
        [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}},
            {"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
            {
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "backsplice_slice",
                    "arguments": {
                        "transcript_path": str(
                            SUITE_DIR / "bug01_silent_nan" / "trace.json"
                        )
                    },
                },
            },
            {
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "backsplice_diff_runs",
                    "arguments": {
                        "pass_path": str(
                            SUITE_DIR
                            / "bug05_batch_float_divergence"
                            / "pass.json"
                        ),
                        "fail_path": str(
                            SUITE_DIR
                            / "bug05_batch_float_divergence"
                            / "fail.json"
                        ),
                    },
                },
            },
        ]
    )

    server = replies[0]["result"]["serverInfo"]
    tools = [t["name"] for t in replies[1]["result"]["tools"]]
    dag = json.loads(replies[2]["result"]["content"][0]["text"])
    diff = json.loads(replies[3]["result"]["content"][0]["text"])

    root = next(n for n in dag["nodes"] if n["is_divergence_root"])
    print(f"Server: {server['name']} v{server['version']}")
    print(f"Tools ({len(tools)}): {', '.join(tools)}")
    print(
        f"bug01 slice root: ev={root['coord']['rr_event']} "
        f"{root['symbol']} ({root['file']}:{root['line']}) "
        f"shims_filtered={root['filtered_shim_frames']}"
    )
    print(
        f"bug05 diff root: {diff['earliest_landmark']} :: {diff['earliest_slot']} "
        f"({diff['divergence_class']}) "
        f"{diff['pass_label']}={diff['pass_value']} vs "
        f"{diff['fail_label']}={diff['fail_value']}"
    )


if __name__ == "__main__":
    main()
