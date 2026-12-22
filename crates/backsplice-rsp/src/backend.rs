use std::collections::BTreeMap;
use std::path::Path;

use backsplice_core::{AddressSpaceReader, ExecCoord};

use crate::codec::{
    decode_qcmd_hex_output, encode_qcmd, format_z2_clear, format_z2_set, parse_rr_when_event,
    parse_rr_when_ticks,
};
use crate::error::{RspError, RspResult};
use crate::types::{
    BackendCapabilities, MAX_HW_WATCHPOINTS, RecordedWriteEvent, ReplayTranscript, StopReason,
    WatchpointSpec, WirePacketRecord,
};

pub trait ReplayBackend {
    fn capabilities(&self) -> BackendCapabilities;
    fn current_coord(&self) -> ExecCoord;
    fn set_write_watchpoint(&mut self, spec: WatchpointSpec) -> RspResult<()>;
    fn clear_write_watchpoint(&mut self, spec: WatchpointSpec) -> RspResult<()>;
    fn reverse_continue(&mut self) -> RspResult<StopReason>;
    fn query_when(&mut self) -> RspResult<u64>;
    fn query_when_ticks(&mut self) -> RspResult<u64>;
    fn read_memory(&mut self, addr: u64, len: usize) -> RspResult<Vec<u8>>;
    fn read_registers(&mut self) -> RspResult<BTreeMap<String, u64>>;
    fn send_raw_packet(&mut self, payload: &str) -> RspResult<String>;
    fn wire_log(&self) -> &[WirePacketRecord];
    fn active_watchpoints(&self) -> &[WatchpointSpec];
    fn address_space(&self) -> &dyn AddressSpaceReader;
    fn last_matched_event(&self) -> Option<&RecordedWriteEvent> {
        None
    }
    fn seek_event_ceiling(&mut self, _event_ceiling: u64) {}
}

/// Cross-platform deterministic replay backend driven by recorded RSP + memory
/// snapshot transcripts. Runs identically on macOS and Linux (INV-05).
#[derive(Debug)]
pub struct TranscriptReplayBackend {
    transcript: ReplayTranscript,
    current_event: u64,
    current_ticks: u64,
    current_tid: u32,
    current_ip: u64,
    current_regs: BTreeMap<String, u64>,
    active_watchpoints: Vec<WatchpointSpec>,
    wire_log: Vec<WirePacketRecord>,
    last_matched_idx: Option<usize>,
    cursor_event_ceiling: u64,
}

impl TranscriptReplayBackend {
    pub fn new(mut transcript: ReplayTranscript) -> RspResult<Self> {
        transcript.memory.hydrate()?;
        transcript.events.sort_by_key(|e| e.coord.rr_event);
        let initial_event = transcript.initial_event;
        let initial_ticks = transcript.initial_ticks;
        let initial_tid = transcript.initial_tid;
        let initial_ip = transcript.initial_ip;
        let initial_regs = transcript.initial_registers.clone();
        Ok(Self {
            transcript,
            current_event: initial_event,
            current_ticks: initial_ticks,
            current_tid: initial_tid,
            current_ip: initial_ip,
            current_regs: initial_regs,
            active_watchpoints: Vec::new(),
            wire_log: Vec::new(),
            last_matched_idx: None,
            cursor_event_ceiling: initial_event.saturating_add(1),
        })
    }

    pub fn from_file(path: &Path) -> RspResult<Self> {
        let raw = std::fs::read_to_string(path)?;
        let transcript: ReplayTranscript = serde_json::from_str(&raw)?;
        Self::new(transcript)
    }

    pub fn transcript(&self) -> &ReplayTranscript {
        &self.transcript
    }

    pub fn reset_to(&mut self, event: u64, ticks: u64) {
        self.current_event = event;
        self.current_ticks = ticks;
        self.cursor_event_ceiling = event;
        self.last_matched_idx = None;
    }

    fn record_tx(&mut self, payload: impl Into<String>) {
        self.wire_log.push(WirePacketRecord {
            direction: "tx".to_string(),
            payload: payload.into(),
        });
    }

    fn record_rx(&mut self, payload: impl Into<String>) {
        self.wire_log.push(WirePacketRecord {
            direction: "rx".to_string(),
            payload: payload.into(),
        });
    }
}

impl ReplayBackend for TranscriptReplayBackend {
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            backend_name: "transcript".to_string(),
            max_hw_watchpoints: MAX_HW_WATCHPOINTS,
            supports_reverse_continue: true,
            supports_rr_qcmd: true,
            is_live_linux_rr: false,
        }
    }

    fn current_coord(&self) -> ExecCoord {
        if let Some(idx) = self.last_matched_idx
            && let Some(ev) = self.transcript.events.get(idx)
        {
            return ev.coord.clone();
        }
        ExecCoord {
            rr_event: self.current_event,
            rr_ticks: self.current_ticks,
            tid: self.current_tid,
            ip: self.current_ip,
            watched_addr: 0,
            watch_len: 0,
            before_bytes: Vec::new(),
            after_bytes: Vec::new(),
        }
    }

    fn set_write_watchpoint(&mut self, spec: WatchpointSpec) -> RspResult<()> {
        if self.active_watchpoints.len() >= MAX_HW_WATCHPOINTS {
            return Err(RspError::WatchpointLimitExceeded {
                attempted: self.active_watchpoints.len() + 1,
                max: MAX_HW_WATCHPOINTS,
            });
        }
        let pkt = format_z2_set(spec.addr, spec.len);
        self.record_tx(pkt);
        self.active_watchpoints.push(spec);
        self.record_rx("OK");
        Ok(())
    }

    fn clear_write_watchpoint(&mut self, spec: WatchpointSpec) -> RspResult<()> {
        let pkt = format_z2_clear(spec.addr, spec.len);
        self.record_tx(pkt);
        self.active_watchpoints.retain(|w| w != &spec);
        self.record_rx("OK");
        Ok(())
    }

    fn reverse_continue(&mut self) -> RspResult<StopReason> {
        self.record_tx("vCont;bc");
        let ceiling = self.cursor_event_ceiling;
        let matched = self
            .transcript
            .events
            .iter()
            .enumerate()
            .rev()
            .find(|(_, ev)| {
                ev.coord.rr_event < ceiling
                    && self
                        .active_watchpoints
                        .iter()
                        .any(|wp| wp.overlaps(ev.coord.watched_addr, ev.coord.watch_len))
            })
            .map(|(idx, _)| idx);

        if let Some(idx) = matched {
            let ev = self.transcript.events[idx].clone();
            self.last_matched_idx = Some(idx);
            self.current_event = ev.coord.rr_event;
            self.current_ticks = ev.coord.rr_ticks;
            self.current_tid = ev.coord.tid;
            self.current_ip = ev.coord.ip;
            self.cursor_event_ceiling = ev.coord.rr_event;
            if !ev.registers.is_empty() {
                self.current_regs = ev.registers;
            }
            let reply = format!(
                "T05watch:{:x};thread:p{:x}.{:x};",
                ev.coord.watched_addr, ev.coord.tid, ev.coord.tid
            );
            self.record_rx(&reply);
            Ok(StopReason::parse_rsp(&reply))
        } else {
            self.last_matched_idx = None;
            self.current_event = 0;
            self.current_ticks = 0;
            let reply = "T05replaylog:begin;thread:p1.1;";
            self.record_rx(reply);
            Ok(StopReason::parse_rsp(reply))
        }
    }

    fn query_when(&mut self) -> RspResult<u64> {
        let pkt = encode_qcmd("when");
        self.record_tx(pkt);
        let text = format!("Current event: {}\n", self.current_event);
        let reply = format!("O{}", hex::encode(text.as_bytes()));
        self.record_rx(&reply);
        let decoded = decode_qcmd_hex_output(&reply)?;
        parse_rr_when_event(&decoded)
    }

    fn query_when_ticks(&mut self) -> RspResult<u64> {
        let pkt = encode_qcmd("when-ticks");
        self.record_tx(pkt);
        let text = format!("Current tick: {}\n", self.current_ticks);
        let reply = format!("O{}", hex::encode(text.as_bytes()));
        self.record_rx(&reply);
        let decoded = decode_qcmd_hex_output(&reply)?;
        parse_rr_when_ticks(&decoded)
    }

    fn read_memory(&mut self, addr: u64, len: usize) -> RspResult<Vec<u8>> {
        self.record_tx(format!("m{addr:x},{len:x}"));
        let bytes = self.transcript.memory.read_bytes(addr, len)?;
        self.record_rx(hex::encode(&bytes));
        Ok(bytes)
    }

    fn read_registers(&mut self) -> RspResult<BTreeMap<String, u64>> {
        self.record_tx("g");
        self.record_rx("OK");
        Ok(self.current_regs.clone())
    }

    fn send_raw_packet(&mut self, payload: &str) -> RspResult<String> {
        self.record_tx(payload);
        if payload == "vCont;bc" {
            let stop = self.reverse_continue()?;
            return Ok(format!("{stop:?}"));
        }
        if payload == encode_qcmd("when") {
            let ev = self.query_when()?;
            return Ok(format!("Current event: {ev}"));
        }
        if payload == encode_qcmd("when-ticks") {
            let ticks = self.query_when_ticks()?;
            return Ok(format!("Current tick: {ticks}"));
        }
        self.record_rx("");
        Ok(String::new())
    }

    fn wire_log(&self) -> &[WirePacketRecord] {
        &self.wire_log
    }

    fn active_watchpoints(&self) -> &[WatchpointSpec] {
        &self.active_watchpoints
    }

    fn address_space(&self) -> &dyn AddressSpaceReader {
        &self.transcript.memory
    }

    fn last_matched_event(&self) -> Option<&RecordedWriteEvent> {
        self.last_matched_idx
            .and_then(|idx| self.transcript.events.get(idx))
    }

    fn seek_event_ceiling(&mut self, event_ceiling: u64) {
        self.cursor_event_ceiling = event_ceiling;
        self.last_matched_idx = None;
    }
}

/// Live Linux `rr replay -s <port>` RSP backend. Guarded behind Linux cfg;
/// on macOS or hosts without PMU access, construction fails explicitly.
#[derive(Debug)]
pub struct LiveRrBackend {
    endpoint: String,
    #[cfg(target_os = "linux")]
    stream: std::net::TcpStream,
    #[cfg(target_os = "linux")]
    no_ack_mode: bool,
    current_event: u64,
    current_ticks: u64,
    active_watchpoints: Vec<WatchpointSpec>,
    wire_log: Vec<WirePacketRecord>,
    fallback_space: backsplice_core::SnapshotAddressSpace,
}

impl LiveRrBackend {
    #[cfg(target_os = "linux")]
    pub fn connect(endpoint: impl Into<String>) -> RspResult<Self> {
        use std::io::{Read, Write};
        use std::net::TcpStream;

        let endpoint_str = endpoint.into();
        let mut stream = TcpStream::connect(&endpoint_str)
            .map_err(|e| RspError::Transport(format!("connect {endpoint_str}: {e}")))?;
        stream.set_nodelay(true)?;

        // Attempt QStartNoAckMode handshake.
        let pkt = crate::codec::encode_packet("QStartNoAckMode");
        stream.write_all(pkt.as_bytes())?;
        stream.flush()?;
        let mut buf = [0u8; 64];
        let n = stream.read(&mut buf)?;
        let reply = String::from_utf8_lossy(&buf[..n]).into_owned();
        let no_ack_mode = reply.contains("OK");

        Ok(Self {
            endpoint: endpoint_str,
            stream,
            no_ack_mode,
            current_event: 0,
            current_ticks: 0,
            active_watchpoints: Vec::new(),
            wire_log: Vec::new(),
            fallback_space: backsplice_core::SnapshotAddressSpace::default(),
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn connect(endpoint: impl Into<String>) -> RspResult<Self> {
        let _ = endpoint.into();
        Err(RspError::PlatformUnsupported(
            "LiveRrBackend requires Linux with rr and hardware PMU access; use TranscriptReplayBackend on this host".to_string(),
        ))
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    #[cfg(target_os = "linux")]
    fn exchange(&mut self, payload: &str) -> RspResult<String> {
        use std::io::{Read, Write};

        self.wire_log.push(WirePacketRecord {
            direction: "tx".to_string(),
            payload: payload.to_string(),
        });
        let encoded = crate::codec::encode_packet(payload);
        self.stream.write_all(encoded.as_bytes())?;
        self.stream.flush()?;

        let mut raw = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            let n = self.stream.read(&mut byte)?;
            if n == 0 {
                return Err(RspError::Transport("EOF from rr RSP server".to_string()));
            }
            let ch = byte[0];
            if ch == b'+' || ch == b'-' {
                continue;
            }
            raw.push(ch);
            if raw.len() >= 4 && raw[raw.len() - 3] == b'#' {
                break;
            }
        }
        if !self.no_ack_mode {
            self.stream.write_all(b"+")?;
            self.stream.flush()?;
        }
        let frame = String::from_utf8_lossy(&raw).into_owned();
        let decoded = crate::codec::decode_packet(&frame)?;
        self.wire_log.push(WirePacketRecord {
            direction: "rx".to_string(),
            payload: decoded.clone(),
        });
        Ok(decoded)
    }

    #[cfg(not(target_os = "linux"))]
    fn exchange(&mut self, _payload: &str) -> RspResult<String> {
        Err(RspError::PlatformUnsupported(
            "LiveRrBackend exchange is Linux-only".to_string(),
        ))
    }

    #[cfg(target_os = "linux")]
    fn exchange_qcmd(&mut self, cmd: &str) -> RspResult<String> {
        let mut collected = String::new();
        let mut reply = self.exchange(&encode_qcmd(cmd))?;
        while let Some(hex_chunk) = reply.strip_prefix('O') {
            let decoded = decode_qcmd_hex_output(hex_chunk)?;
            collected.push_str(&decoded);
            reply = self.read_next_packet()?;
        }
        if reply != "OK" && !reply.is_empty() && collected.is_empty() {
            collected.push_str(&decode_qcmd_hex_output(&reply)?);
        }
        Ok(collected)
    }

    #[cfg(target_os = "linux")]
    fn read_next_packet(&mut self) -> RspResult<String> {
        use std::io::{Read, Write};

        let mut raw = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            let n = self.stream.read(&mut byte)?;
            if n == 0 {
                return Err(RspError::Transport("EOF from rr RSP server".to_string()));
            }
            let ch = byte[0];
            if ch == b'+' || ch == b'-' {
                continue;
            }
            raw.push(ch);
            if raw.len() >= 4 && raw[raw.len() - 3] == b'#' {
                break;
            }
        }
        if !self.no_ack_mode {
            self.stream.write_all(b"+")?;
            self.stream.flush()?;
        }
        let frame = String::from_utf8_lossy(&raw).into_owned();
        crate::codec::decode_packet(&frame)
    }
}

impl ReplayBackend for LiveRrBackend {
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            backend_name: "live_rr".to_string(),
            max_hw_watchpoints: MAX_HW_WATCHPOINTS,
            supports_reverse_continue: true,
            supports_rr_qcmd: true,
            is_live_linux_rr: true,
        }
    }

    fn current_coord(&self) -> ExecCoord {
        ExecCoord {
            rr_event: self.current_event,
            rr_ticks: self.current_ticks,
            tid: 1,
            ip: 0,
            watched_addr: 0,
            watch_len: 0,
            before_bytes: Vec::new(),
            after_bytes: Vec::new(),
        }
    }

    fn set_write_watchpoint(&mut self, spec: WatchpointSpec) -> RspResult<()> {
        if self.active_watchpoints.len() >= MAX_HW_WATCHPOINTS {
            return Err(RspError::WatchpointLimitExceeded {
                attempted: self.active_watchpoints.len() + 1,
                max: MAX_HW_WATCHPOINTS,
            });
        }
        let reply = self.exchange(&format_z2_set(spec.addr, spec.len))?;
        if reply != "OK" {
            return Err(RspError::Transport(format!("Z2 rejected: {reply}")));
        }
        self.active_watchpoints.push(spec);
        Ok(())
    }

    fn clear_write_watchpoint(&mut self, spec: WatchpointSpec) -> RspResult<()> {
        let reply = self.exchange(&format_z2_clear(spec.addr, spec.len))?;
        self.active_watchpoints.retain(|w| w != &spec);
        if reply != "OK" {
            return Err(RspError::Transport(format!("z2 rejected: {reply}")));
        }
        Ok(())
    }

    fn reverse_continue(&mut self) -> RspResult<StopReason> {
        let reply = self.exchange("vCont;bc")?;
        Ok(StopReason::parse_rsp(&reply))
    }

    fn query_when(&mut self) -> RspResult<u64> {
        #[cfg(target_os = "linux")]
        {
            let text = self.exchange_qcmd("when")?;
            let ev = parse_rr_when_event(&text)?;
            self.current_event = ev;
            Ok(ev)
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(RspError::PlatformUnsupported(
                "qRcmd when requires live Linux rr".to_string(),
            ))
        }
    }

    fn query_when_ticks(&mut self) -> RspResult<u64> {
        #[cfg(target_os = "linux")]
        {
            let text = self.exchange_qcmd("when-ticks")?;
            let ticks = parse_rr_when_ticks(&text)?;
            self.current_ticks = ticks;
            Ok(ticks)
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(RspError::PlatformUnsupported(
                "qRcmd when-ticks requires live Linux rr".to_string(),
            ))
        }
    }

    fn read_memory(&mut self, addr: u64, len: usize) -> RspResult<Vec<u8>> {
        let reply = self.exchange(&format!("m{addr:x},{len:x}"))?;
        if reply.starts_with('E') {
            return Err(RspError::Transport(format!(
                "memory read error at 0x{addr:x}: {reply}"
            )));
        }
        let bytes = hex::decode(reply)
            .map_err(|e| RspError::InvalidPacket(format!("bad memory hex: {e}")))?;
        Ok(bytes)
    }

    fn read_registers(&mut self) -> RspResult<BTreeMap<String, u64>> {
        let reply = self.exchange("g")?;
        let raw = hex::decode(reply)
            .map_err(|e| RspError::InvalidPacket(format!("bad register hex: {e}")))?;
        // x86-64 GDB register ordering prefix.
        let names = [
            "rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11",
            "r12", "r13", "r14", "r15", "rip",
        ];
        let mut map = BTreeMap::new();
        for (idx, name) in names.iter().enumerate() {
            let start = idx * 8;
            if start + 8 <= raw.len() {
                let mut arr = [0u8; 8];
                arr.copy_from_slice(&raw[start..start + 8]);
                map.insert((*name).to_string(), u64::from_le_bytes(arr));
            }
        }
        Ok(map)
    }

    fn send_raw_packet(&mut self, payload: &str) -> RspResult<String> {
        self.exchange(payload)
    }

    fn wire_log(&self) -> &[WirePacketRecord] {
        &self.wire_log
    }

    fn active_watchpoints(&self) -> &[WatchpointSpec] {
        &self.active_watchpoints
    }

    fn address_space(&self) -> &dyn AddressSpaceReader {
        &self.fallback_space
    }
}
