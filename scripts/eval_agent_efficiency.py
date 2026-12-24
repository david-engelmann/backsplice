#!/usr/bin/env python3
"""Deterministic offline MCP vs. scripted interactive gdb/rr efficiency harness.

Measures exact UTF-8 JSON-RPC request+response byte counts (and ceil(bytes / 4)
token estimates) for a single stateless `backsplice mcp` query across all five
fixtures in `fixtures/native-bug-suite/`, compared against an explicitly modeled
scripted interactive gdb/rr command transcript over the exact same fixture hops,
watchpoint passes, and stack frames.

NOTE: This is a deterministic offline wire-payload comparison over recorded
fixtures. It does NOT claim live LLM pass@1 rates or cloud GPU results.
"""

from __future__ import annotations

import argparse
import json
import math
import subprocess
from pathlib import Path
from typing import Any

from backsplice import find_cli_binary

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_SUITE_DIR = REPO_ROOT / "fixtures" / "native-bug-suite"


def est_tokens(num_bytes: int) -> int:
    return math.ceil(num_bytes / 4)


def run_mcp_call(binary: Path, tool_name: str, arguments: dict[str, Any]) -> tuple[int, str, dict[str, Any]]:
    req = {
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": tool_name, "arguments": arguments},
    }
    req_line = json.dumps(req, separators=(",", ":")) + "\n"
    proc = subprocess.run(
        [str(binary), "mcp"],
        input=req_line,
        capture_output=True,
        text=True,
        check=True,
    )
    resp_line = proc.stdout.strip().splitlines()[0]
    resp = json.loads(resp_line)
    payload_text = resp["result"]["content"][0]["text"]
    total_bytes = len(req_line.encode("utf-8")) + len(resp_line.encode("utf-8"))
    return total_bytes, resp_line, json.loads(payload_text)


def build_scripted_gdb_transcript(dag: dict[str, Any], is_diff: bool) -> tuple[int, int, int]:
    """Build a deterministic interactive gdb/rr transcript for the same DAG.

    Per causal write node, an interactive gdb/rr session issues:
      - watch *(uint64_t*)0x<addr>
      - reverse-continue
      - bt (native frames + CPython shim noise)
      - frame 0; info locals
      - x/2gx 0x<addr>
      - py-bt (when python_locals are present)
    For diff runs, the scripted baseline repeats the inspection across both traces.

    Returns `(num_commands, raw_bytes, cumulative_multiturn_bytes)` where
    `cumulative_multiturn_bytes` models standard stateless LLM context replay:
    on turn `k`, the full transcript of turns `1..k` is re-sent as input.
    """
    commands: list[tuple[str, str]] = []
    multiplier = 2 if is_diff else 1
    nodes = dag["nodes"]
    for run_idx in range(multiplier):
        tag = "pass" if (is_diff and run_idx == 0) else ("fail" if is_diff else "run")
        commands.append((f"(rr:{tag}) set pagination off", ""))
        for node in nodes:
            coord = node["coord"]
            addr = coord["watched_addr"]
            sym = node["symbol"]
            file_ = node["file"]
            line = node["line"]
            shims = node.get("filtered_shim_frames", 0)
            commands.append(
                (
                    f"(rr:{tag}) watch -l *(uint64_t*)0x{addr:x}",
                    f"Hardware watchpoint {node['node_id']}: *(uint64_t*)0x{addr:x}\n",
                )
            )
            commands.append(
                (
                    f"(rr:{tag}) reverse-continue",
                    (
                        f"Continuing.\nHardware watchpoint {node['node_id']}: "
                        f"*(uint64_t*)0x{addr:x}\n"
                        f"Old value = {node['value_after']}\n"
                        f"New value = {node['value_before']}\n"
                        f"{sym} () at {file_}:{line} (event {coord['rr_event']}, ticks {coord['rr_ticks']})\n"
                    ),
                )
            )
            bt_lines = [f"#0  0x{coord['ip']:x} in {sym} () at {file_}:{line}"]
            for s in range(shims):
                bt_lines.append(
                    f"#{s + 1}  0x7ffff700{s:04x} in _PyEval_EvalFrameDefault "
                    f"(frame_owner={'3' if s % 2 == 0 else '4'}) at Python/ceval.c:{1200 + s}"
                )
            bt_lines.append(
                f"#{shims + 1}  0x7ffff7200010 in PyObject_Vectorcall () at Objects/call.c:327"
            )
            commands.append((f"(rr:{tag}) bt", "\n".join(bt_lines) + "\n"))
            commands.append(
                (
                    f"(rr:{tag}) x/2gx 0x{addr:x}",
                    (
                        f"0x{addr:x}:  0x{coord['before_bytes']}  0x{coord['after_bytes']}\n"
                    ),
                )
            )
            py_locals = node.get("python_locals", [])
            if py_locals:
                locals_out = "\n".join(f"{v['name']} = {v['repr']}" for v in py_locals)
                commands.append(
                    (
                        f"(rr:{tag}) info locals",
                        f"{locals_out}\n",
                    )
                )
                commands.append(
                    (
                        f"(rr:{tag}) py-bt",
                        f"Traceback (most recent call first):\n  File \"{file_}\", line {line}, in {sym}\n",
                    )
                )

    raw = "".join(f"{cmd}\n{out}" for cmd, out in commands)
    cumulative = 0
    running = 0
    for cmd, out in commands:
        running += len(f"{cmd}\n{out}".encode("utf-8"))
        cumulative += running
    return len(commands), len(raw.encode("utf-8")), cumulative


def evaluate_suite(suite_dir: Path) -> list[dict[str, Any]]:
    binary = find_cli_binary()
    if binary is None:
        raise FileNotFoundError("backsplice CLI binary not found; run `cargo build --bin backsplice`")

    rows: list[dict[str, Any]] = []
    for entry in sorted(suite_dir.iterdir()):
        manifest_path = entry / "manifest.json"
        if not manifest_path.exists():
            continue
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        fixture_id = manifest["id"]
        is_diff = manifest["mode"] == "diff"

        if is_diff:
            mcp_bytes, _, payload = run_mcp_call(
                binary,
                "backsplice_diff_runs",
                {
                    "pass_path": str(entry / "pass.json"),
                    "fail_path": str(entry / "fail.json"),
                },
            )
            dag = payload["dag"]
            expected_root = manifest.get("expected_root_slot")
            root_matched = payload["earliest_slot"] == expected_root
        else:
            mcp_bytes, _, dag = run_mcp_call(
                binary,
                "backsplice_slice",
                {"transcript_path": str(entry / "trace.json")},
            )
            roots = [n for n in dag["nodes"] if n["is_divergence_root"]]
            expected_ev = manifest.get("expected_root_event")
            root_matched = len(roots) == 1 and roots[0]["coord"]["rr_event"] == expected_ev

        gdb_cmds, gdb_bytes, gdb_cum_bytes = build_scripted_gdb_transcript(dag, is_diff=is_diff)
        cum_reduction_pct = (
            round((1.0 - (mcp_bytes / gdb_cum_bytes)) * 100.0, 1) if gdb_cum_bytes else 0.0
        )
        rows.append(
            {
                "fixture": fixture_id,
                "mode": manifest["mode"],
                "nodes": len(dag["nodes"]),
                "mcp_tool_calls": 1,
                "mcp_bytes": mcp_bytes,
                "mcp_est_tokens": est_tokens(mcp_bytes),
                "gdb_scripted_cmds": gdb_cmds,
                "gdb_baseline_bytes": gdb_bytes,
                "gdb_est_tokens": est_tokens(gdb_bytes),
                "gdb_cumulative_bytes": gdb_cum_bytes,
                "gdb_cumulative_est_tokens": est_tokens(gdb_cum_bytes),
                "cumulative_reduction_pct": cum_reduction_pct,
                "mcp_root_matched": root_matched,
            }
        )
    return rows


def render_markdown(rows: list[dict[str, Any]]) -> str:
    lines = [
        "| Fixture | Mode | MCP Calls | MCP Wire B (est. tok) | Scripted `gdb`/`rr` Cmds | Single-Pass `gdb` B | Multi-Turn Replay B (est. tok) | Replay Reduction | Root |",
        "| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | :---: |",
    ]
    for r in rows:
        lines.append(
            f"| `{r['fixture']}` | `{r['mode']}` | {r['mcp_tool_calls']} | "
            f"{r['mcp_bytes']} ({r['mcp_est_tokens']}) | {r['gdb_scripted_cmds']} | "
            f"{r['gdb_baseline_bytes']} | "
            f"{r['gdb_cumulative_bytes']} ({r['gdb_cumulative_est_tokens']}) | "
            f"{r['cumulative_reduction_pct']:.1f}% | {'yes' if r['mcp_root_matched'] else 'no'} |"
        )
    return "\n".join(lines)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--suite-dir", type=Path, default=DEFAULT_SUITE_DIR)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--json", action="store_true", help="Emit JSON output")
    group.add_argument("--markdown", action="store_true", help="Emit Markdown table")
    args = parser.parse_args()

    rows = evaluate_suite(args.suite_dir)
    if args.markdown:
        print(render_markdown(rows))
    else:
        print(json.dumps(rows, indent=2))


if __name__ == "__main__":
    main()
