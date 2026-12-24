import json
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SCRIPT = REPO_ROOT / "scripts" / "eval_agent_efficiency.py"


def test_eval_harness_deterministic_offline_comparison() -> None:
    proc = subprocess.run(
        [sys.executable, str(SCRIPT), "--json"],
        capture_output=True,
        text=True,
        check=True,
    )
    rows = json.loads(proc.stdout)
    assert len(rows) == 5
    required_keys = {
        "fixture",
        "mode",
        "nodes",
        "mcp_tool_calls",
        "mcp_bytes",
        "mcp_est_tokens",
        "gdb_scripted_cmds",
        "gdb_baseline_bytes",
        "gdb_est_tokens",
        "gdb_cumulative_bytes",
        "gdb_cumulative_est_tokens",
        "cumulative_reduction_pct",
        "mcp_root_matched",
    }
    for row in rows:
        assert set(row.keys()) == required_keys
        assert row["mcp_tool_calls"] == 1
        assert row["mcp_root_matched"] is True
        assert row["gdb_scripted_cmds"] > row["mcp_tool_calls"]
        assert row["mcp_bytes"] > 0
        assert row["gdb_baseline_bytes"] > 0
        assert row["gdb_cumulative_bytes"] > row["mcp_bytes"]
