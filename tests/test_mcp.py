import json
import subprocess
from pathlib import Path

from backsplice import find_cli_binary

REPO_ROOT = Path(__file__).resolve().parent.parent
SUITE_DIR = REPO_ROOT / "fixtures" / "native-bug-suite"


def test_mcp_stdio_server_stateless_tools() -> None:
    binary = find_cli_binary()
    assert binary is not None, "backsplice CLI must be built before MCP test"

    requests = [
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
                    "transcript_path": str(SUITE_DIR / "bug01_silent_nan" / "trace.json")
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
                    "pass_path": str(SUITE_DIR / "bug05_batch_float_divergence" / "pass.json"),
                    "fail_path": str(SUITE_DIR / "bug05_batch_float_divergence" / "fail.json"),
                },
            },
        },
    ]
    payload = "\n".join(json.dumps(r) for r in requests) + "\n"
    proc = subprocess.run(
        [str(binary), "mcp"], input=payload, capture_output=True, text=True, check=True
    )
    replies = [json.loads(line) for line in proc.stdout.strip().splitlines()]
    assert len(replies) == 4  # notification emits no response
    assert replies[0]["result"]["serverInfo"]["name"] == "backsplice"
    tool_names = [t["name"] for t in replies[1]["result"]["tools"]]
    assert "backsplice_slice" in tool_names
    assert "backsplice_diff_runs" in tool_names
    assert "gdb_step" not in tool_names

    dag = json.loads(replies[2]["result"]["content"][0]["text"])
    assert dag["schema_version"] == "backsplice.causal_dag.v1"
    diff_rep = json.loads(replies[3]["result"]["content"][0]["text"])
    assert diff_rep["earliest_slot"] == "accum_sum"
