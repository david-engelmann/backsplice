use std::collections::BTreeMap;

use backsplice_core::{ExecCoord, SnapshotAddressSpace};
use serde::{Deserialize, Serialize};

use crate::codec::{parse_stop_reply_thread, parse_stop_reply_watch_addr};

/// Maximum concurrent x86 hardware debug registers (DR0..DR3).
pub const MAX_HW_WATCHPOINTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WatchpointSpec {
    pub addr: u64,
    pub len: u32,
}

impl WatchpointSpec {
    pub fn new(addr: u64, len: u32) -> Self {
        Self { addr, len }
    }

    pub fn overlaps(&self, other_addr: u64, other_len: u32) -> bool {
        let a_end = self.addr.saturating_add(self.len as u64);
        let b_end = other_addr.saturating_add(other_len as u64);
        self.addr < b_end && other_addr < a_end
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StopReason {
    WriteWatchpoint { signal: u8, addr: u64, tid: u32 },
    ReadWatchpoint { signal: u8, addr: u64, tid: u32 },
    AccessWatchpoint { signal: u8, addr: u64, tid: u32 },
    ReplayLogBegin,
    ReplayLogEnd,
    Signal { signal: u8, tid: u32 },
    Exited { code: u8 },
    Terminated { signal: u8 },
    Raw { reply: String },
}

impl StopReason {
    pub fn parse_rsp(reply: &str) -> Self {
        if reply.starts_with("T05replaylog:begin;") || reply == "T05replaylog:begin" {
            return Self::ReplayLogBegin;
        }
        if reply.starts_with("T05replaylog:end;") || reply == "T05replaylog:end" {
            return Self::ReplayLogEnd;
        }
        if let Some(rest) = reply.strip_prefix('T')
            && rest.len() >= 2
            && let Ok(sig) = u8::from_str_radix(&rest[..2], 16)
        {
            let tid = parse_stop_reply_thread(reply).unwrap_or(1);
            if rest.contains("replaylog:begin;") {
                return Self::ReplayLogBegin;
            }
            if rest.contains("replaylog:end;") {
                return Self::ReplayLogEnd;
            }
            if let Some((kind, addr)) = parse_stop_reply_watch_addr(reply) {
                return match kind.as_str() {
                    "watch" => Self::WriteWatchpoint {
                        signal: sig,
                        addr,
                        tid,
                    },
                    "rwatch" => Self::ReadWatchpoint {
                        signal: sig,
                        addr,
                        tid,
                    },
                    _ => Self::AccessWatchpoint {
                        signal: sig,
                        addr,
                        tid,
                    },
                };
            }
            return Self::Signal { signal: sig, tid };
        }
        if let Some(rest) = reply.strip_prefix('S')
            && let Ok(sig) = u8::from_str_radix(rest, 16)
        {
            return Self::Signal {
                signal: sig,
                tid: 1,
            };
        }
        if let Some(rest) = reply.strip_prefix('W')
            && let Ok(code) = u8::from_str_radix(rest, 16)
        {
            return Self::Exited { code };
        }
        if let Some(rest) = reply.strip_prefix('X')
            && let Ok(sig) = u8::from_str_radix(rest, 16)
        {
            return Self::Terminated { signal: sig };
        }
        Self::Raw {
            reply: reply.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendCapabilities {
    pub backend_name: String,
    pub max_hw_watchpoints: usize,
    pub supports_reverse_continue: bool,
    pub supports_rr_qcmd: bool,
    pub is_live_linux_rr: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WirePacketRecord {
    pub direction: String,
    pub payload: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedFrameHint {
    pub runtime_kind: String,
    pub symbol: String,
    pub file: String,
    pub line: u32,
    #[serde(default)]
    pub module: String,
    #[serde(default)]
    pub cfa: u64,
    #[serde(default)]
    pub ip: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedOperandDep {
    pub addr: u64,
    pub len: u32,
    pub reason: String,
    #[serde(default)]
    pub edge_kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedPythonContext {
    pub libpython_name: String,
    pub runtime_addr: u64,
    pub thread_state_addr: u64,
    pub python_version_hex: u64,
    pub free_threaded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedWriteEvent {
    pub coord: ExecCoord,
    #[serde(default)]
    pub registers: BTreeMap<String, u64>,
    #[serde(default)]
    pub symbol: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub line: u32,
    #[serde(default)]
    pub runtime_kind: String,
    #[serde(default)]
    pub value_before: String,
    #[serde(default)]
    pub value_after: String,
    #[serde(default)]
    pub is_divergence_root: bool,
    #[serde(default)]
    pub operand_deps: Vec<RecordedOperandDep>,
    #[serde(default)]
    pub native_frames: Vec<RecordedFrameHint>,
    #[serde(default)]
    pub python_context: Option<RecordedPythonContext>,
    #[serde(default)]
    pub dwarf_object_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayTranscript {
    pub trace_id: String,
    pub description: String,
    pub initial_event: u64,
    pub initial_ticks: u64,
    pub initial_tid: u32,
    pub initial_ip: u64,
    #[serde(default)]
    pub initial_registers: BTreeMap<String, u64>,
    pub target_addr: u64,
    pub target_len: u32,
    pub events: Vec<RecordedWriteEvent>,
    pub memory: SnapshotAddressSpace,
    #[serde(default)]
    pub expected_root_event: Option<u64>,
    #[serde(default)]
    pub expected_filtered_shims: Option<u32>,
}
