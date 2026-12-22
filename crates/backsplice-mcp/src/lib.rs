use std::io::{BufRead, Write};
use std::path::Path;

use backsplice_core::{CAUSAL_DAG_SCHEMA_NAME, dag_to_ipc_stream_bytes, write_ipc_file};
use backsplice_slice::{
    diff_run_files, inspect_transcript_event, list_fixture_manifests, slice_transcript_file,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Error)]
pub enum McpError {
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

fn tool_definitions() -> Value {
    json!({
        "tools": [
            {
                "name": "backsplice_slice",
                "description": "Stateless single-query cross-runtime dynamic backward dataflow slice over recorded rr RSP transcripts or memory snapshots.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "transcript_path": { "type": "string", "description": "Path to a recorded replay transcript JSON file." },
                        "target_addr": { "type": "string", "description": "Optional hex address override (e.g. 0x7fff0010)." },
                        "target_len": { "type": "integer", "description": "Optional byte width override." },
                        "max_depth": { "type": "integer", "default": 32 }
                    },
                    "required": ["transcript_path"]
                }
            },
            {
                "name": "backsplice_diff_runs",
                "description": "Twin-trace causal divergence bisection aligning FFI landmarks between a passing trace and a failing trace to isolate the earliest root state write.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "pass_path": { "type": "string" },
                        "fail_path": { "type": "string" }
                    },
                    "required": ["pass_path", "fail_path"]
                }
            },
            {
                "name": "backsplice_inspect_stack",
                "description": "Unwind unified DWARF v5 native frames stitched with out-of-process CPython 3.12..3.14t frames and _PyStackRef localsplus slots.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "transcript_path": { "type": "string" },
                        "event": { "type": "integer" }
                    },
                    "required": ["transcript_path"]
                }
            },
            {
                "name": "backsplice_export_arrow",
                "description": "Export a CausalProvenanceDag transcript slice as canonical backsplice.causal_dag.v1 Arrow IPC.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "transcript_path": { "type": "string" },
                        "output_path": { "type": "string", "description": "Optional output .arrow file path." }
                    },
                    "required": ["transcript_path"]
                }
            },
            {
                "name": "backsplice_list_fixtures",
                "description": "List the cross-FFI bug fixtures inside fixtures/native-bug-suite/.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "suite_dir": { "type": "string", "default": "fixtures/native-bug-suite" }
                    }
                }
            }
        ]
    })
}

fn parse_optional_hex(val: Option<&Value>) -> Result<Option<u64>, String> {
    let Some(v) = val else {
        return Ok(None);
    };
    if let Some(n) = v.as_u64() {
        return Ok(Some(n));
    }
    if let Some(s) = v.as_str() {
        let stripped = s
            .strip_prefix("0x")
            .or_else(|| s.strip_prefix("0X"))
            .unwrap_or(s);
        let parsed = u64::from_str_radix(stripped, 16)
            .map_err(|e| format!("invalid hex address '{s}': {e}"))?;
        return Ok(Some(parsed));
    }
    Err("target_addr must be hex string or integer".to_string())
}

fn text_result(payload: Value, is_error: bool) -> Value {
    json!({
        "content": [
            {
                "type": "text",
                "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())
            }
        ],
        "isError": is_error
    })
}

fn handle_tool_call(params: &Value) -> Value {
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let args = params.get("arguments").unwrap_or(&Value::Null);

    match name {
        "backsplice_slice" => {
            let Some(path_str) = args.get("transcript_path").and_then(|v| v.as_str()) else {
                return text_result(json!({"error": "missing transcript_path"}), true);
            };
            let addr = match parse_optional_hex(args.get("target_addr")) {
                Ok(a) => a,
                Err(e) => return text_result(json!({"error": e}), true),
            };
            let len = args
                .get("target_len")
                .and_then(|v| v.as_u64())
                .map(|v| v as u32);
            let max_depth = args.get("max_depth").and_then(|v| v.as_u64()).unwrap_or(32) as u32;
            match slice_transcript_file(Path::new(path_str), addr, len, max_depth) {
                Ok(dag) => text_result(serde_json::to_value(dag).unwrap_or(Value::Null), false),
                Err(e) => text_result(json!({"error": e.to_string()}), true),
            }
        }
        "backsplice_diff_runs" => {
            let (Some(p), Some(f)) = (
                args.get("pass_path").and_then(|v| v.as_str()),
                args.get("fail_path").and_then(|v| v.as_str()),
            ) else {
                return text_result(json!({"error": "missing pass_path or fail_path"}), true);
            };
            match diff_run_files(Path::new(p), Path::new(f)) {
                Ok(report) => {
                    text_result(serde_json::to_value(report).unwrap_or(Value::Null), false)
                }
                Err(e) => text_result(json!({"error": e.to_string()}), true),
            }
        }
        "backsplice_inspect_stack" => {
            let Some(path_str) = args.get("transcript_path").and_then(|v| v.as_str()) else {
                return text_result(json!({"error": "missing transcript_path"}), true);
            };
            let ev_filter = args.get("event").and_then(|v| v.as_u64());
            match inspect_transcript_event(Path::new(path_str), ev_filter) {
                Ok(items) => {
                    let formatted: Vec<Value> = items
                        .into_iter()
                        .map(|(ev, sym, stack)| {
                            json!({ "rr_event": ev, "symbol": sym, "stack": stack })
                        })
                        .collect();
                    text_result(json!({"frames": formatted}), false)
                }
                Err(e) => text_result(json!({"error": e.to_string()}), true),
            }
        }
        "backsplice_export_arrow" => {
            let Some(path_str) = args.get("transcript_path").and_then(|v| v.as_str()) else {
                return text_result(json!({"error": "missing transcript_path"}), true);
            };
            let dag = match slice_transcript_file(Path::new(path_str), None, None, 32) {
                Ok(d) => d,
                Err(e) => return text_result(json!({"error": e.to_string()}), true),
            };
            if let Some(out_str) = args.get("output_path").and_then(|v| v.as_str()) {
                if let Err(e) = write_ipc_file(&dag, Path::new(out_str)) {
                    return text_result(json!({"error": e.to_string()}), true);
                }
                return text_result(
                    json!({
                        "schema": CAUSAL_DAG_SCHEMA_NAME,
                        "output_path": out_str,
                        "rows": dag.nodes.len()
                    }),
                    false,
                );
            }
            match dag_to_ipc_stream_bytes(&dag) {
                Ok(bytes) => {
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    text_result(
                        json!({
                            "schema": CAUSAL_DAG_SCHEMA_NAME,
                            "rows": dag.nodes.len(),
                            "byte_len": bytes.len(),
                            "ipc_stream_base64": b64
                        }),
                        false,
                    )
                }
                Err(e) => text_result(json!({"error": e.to_string()}), true),
            }
        }
        "backsplice_list_fixtures" => {
            let dir = args
                .get("suite_dir")
                .and_then(|v| v.as_str())
                .unwrap_or("fixtures/native-bug-suite");
            match list_fixture_manifests(Path::new(dir)) {
                Ok(items) => {
                    let fixtures: Vec<Value> = items
                        .into_iter()
                        .map(|(path, m)| json!({ "path": path, "manifest": m }))
                        .collect();
                    text_result(json!({ "fixtures": fixtures }), false)
                }
                Err(e) => text_result(json!({"error": e.to_string()}), true),
            }
        }
        other => text_result(json!({"error": format!("unknown tool '{other}'")}), true),
    }
}

pub fn handle_jsonrpc_line(line: &str) -> Option<String> {
    let req: JsonRpcRequest = match serde_json::from_str(line) {
        Ok(r) => r,
        Err(e) => {
            let resp = JsonRpcResponse {
                jsonrpc: "2.0",
                id: Value::Null,
                result: None,
                error: Some(json!({ "code": -32700, "message": format!("parse error: {e}") })),
            };
            return serde_json::to_string(&resp).ok();
        }
    };

    // Notifications carry no `id` and expect no reply.
    let id = req.id?;

    let (result, error) = match req.method.as_str() {
        "initialize" => (
            Some(json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "backsplice",
                    "version": env!("CARGO_PKG_VERSION")
                }
            })),
            None,
        ),
        "ping" => (Some(json!({})), None),
        "tools/list" => (Some(tool_definitions()), None),
        "tools/call" => (Some(handle_tool_call(&req.params)), None),
        other => (
            None,
            Some(json!({ "code": -32601, "message": format!("method not found: {other}") })),
        ),
    };

    let resp = JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result,
        error,
    };
    serde_json::to_string(&resp).ok()
}

pub fn run_stdio_server() -> Result<(), McpError> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut writer = std::io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(reply) = handle_jsonrpc_line(trimmed) {
            writeln!(writer, "{reply}")?;
            writer.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_list_tools_and_notification_handling() {
        let init_reply =
            handle_jsonrpc_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
                .unwrap();
        let init_v: Value = serde_json::from_str(&init_reply).unwrap();
        assert_eq!(init_v["result"]["serverInfo"]["name"], "backsplice");

        // Notifications return None
        assert!(
            handle_jsonrpc_line(
                r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}"#
            )
            .is_none()
        );

        let list_reply =
            handle_jsonrpc_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#)
                .unwrap();
        let list_v: Value = serde_json::from_str(&list_reply).unwrap();
        let names: Vec<_> = list_v["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"backsplice_slice"));
        assert!(names.contains(&"backsplice_diff_runs"));
        assert!(names.contains(&"backsplice_export_arrow"));
        assert!(!names.contains(&"gdb_step"));
    }
}
