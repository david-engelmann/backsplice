pub mod backend;
pub mod codec;
pub mod error;
pub mod multiplex;
pub mod types;

pub use backend::{LiveRrBackend, ReplayBackend, TranscriptReplayBackend};
pub use codec::{
    compute_checksum, decode_packet, decode_qcmd_hex_output, encode_packet, encode_qcmd,
    escape_bytes, format_z2_clear, format_z2_set, parse_rr_when_event, parse_rr_when_ticks,
    parse_stop_reply_thread, parse_stop_reply_watch_addr, unescape_and_expand,
};
pub use error::{RspError, RspResult};
pub use multiplex::{MultiplexPassOutcome, WatchpointMultiplexer};
pub use types::{
    BackendCapabilities, MAX_HW_WATCHPOINTS, RecordedFrameHint, RecordedOperandDep,
    RecordedPythonContext, RecordedWriteEvent, ReplayTranscript, StopReason, WatchpointSpec,
    WirePacketRecord,
};

#[cfg(test)]
mod tests {
    use super::*;
    use backsplice_core::{ExecCoord, SnapshotAddressSpace};

    #[test]
    fn rsp_codec_roundtrip_and_qcmd() {
        let pkt = encode_packet("vCont;bc");
        assert_eq!(decode_packet(&pkt).unwrap(), "vCont;bc");
        assert!(decode_packet("$vCont;bc#00").is_err());

        let q = encode_qcmd("when");
        assert_eq!(q, "qRcmd,7768656e");
        let reply = format!("O{}", hex::encode("Current event: 42\n"));
        assert_eq!(
            parse_rr_when_event(&decode_qcmd_hex_output(&reply).unwrap()).unwrap(),
            42
        );
        let t_reply = format!("O{}", hex::encode("Current tick: 987654\n"));
        assert_eq!(
            parse_rr_when_ticks(&decode_qcmd_hex_output(&t_reply).unwrap()).unwrap(),
            987654
        );
        // RLE expansion check: '0' repeated 4 times = 0*! (33-29=4)
        assert_eq!(unescape_and_expand("0*!").unwrap(), "00000");
    }

    #[test]
    fn inv03_multiplexer_enforces_max_4_and_clears_on_stop_and_replay_begin() {
        let transcript = ReplayTranscript {
            trace_id: "inv03".to_string(),
            description: "watchpoint multiplexing test".to_string(),
            initial_event: 50,
            initial_ticks: 5000,
            initial_tid: 77,
            initial_ip: 0x5555_0100,
            initial_registers: Default::default(),
            target_addr: 0x2000,
            target_len: 8,
            events: vec![RecordedWriteEvent {
                coord: ExecCoord {
                    rr_event: 40,
                    rr_ticks: 4123,
                    tid: 77,
                    ip: 0x5555_0080,
                    watched_addr: 0x2008,
                    watch_len: 8,
                    before_bytes: vec![0; 8],
                    after_bytes: vec![1; 8],
                },
                registers: Default::default(),
                symbol: "writer".to_string(),
                file: "w.c".to_string(),
                line: 12,
                runtime_kind: "c_cpp".to_string(),
                value_before: "0".to_string(),
                value_after: "1".to_string(),
                is_divergence_root: false,
                operand_deps: vec![],
                native_frames: vec![],
                python_context: None,
                dwarf_object_path: None,
            }],
            memory: SnapshotAddressSpace::default(),
            expected_root_event: Some(40),
            expected_filtered_shims: None,
        };

        let mut backend = TranscriptReplayBackend::new(transcript).unwrap();
        let mut mux = WatchpointMultiplexer::new();

        // Attempting 5 concurrent watchpoints must fail hard (INV-03).
        let five: Vec<_> = (0..5)
            .map(|i| WatchpointSpec::new(0x2000 + i * 8, 8))
            .collect();
        assert!(matches!(
            mux.run_pass(&mut backend, &five),
            Err(RspError::WatchpointLimitExceeded {
                attempted: 5,
                max: 4
            })
        ));
        assert!(backend.active_watchpoints().is_empty());

        // Split into batches of <= 4: first batch hits event 40, clears all z2.
        let batches = WatchpointMultiplexer::split_batches(&five);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].len(), 4);
        assert_eq!(batches[1].len(), 1);

        let out1 = mux.run_pass(&mut backend, &batches[0]).unwrap();
        assert!(matches!(
            out1.stop,
            StopReason::WriteWatchpoint { addr: 0x2008, .. }
        ));
        assert_eq!(out1.rr_event, Some(40));
        assert_eq!(out1.rr_ticks, Some(4123));
        assert_eq!(out1.cleared_count, 4);
        assert!(backend.active_watchpoints().is_empty());

        // Next pass with no earlier writes hits T05replaylog:begin; and still clears z2.
        let out2 = mux.run_pass(&mut backend, &batches[0]).unwrap();
        assert_eq!(out2.stop, StopReason::ReplayLogBegin);
        assert_eq!(out2.cleared_count, 4);
        assert!(backend.active_watchpoints().is_empty());
        assert_eq!(mux.max_observed_concurrent(), 4);

        // Verify wire packet invariants: every Z2 is cleared by z2 before next vCont;bc.
        let mut armed = 0usize;
        for rec in backend.wire_log() {
            if rec.direction == "tx" {
                if rec.payload.starts_with("Z2,") {
                    armed += 1;
                    assert!(armed <= 4);
                } else if rec.payload.starts_with("z2,") {
                    armed = armed.saturating_sub(1);
                }
            }
        }
        assert_eq!(armed, 0);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn live_rr_backend_reports_honest_unsupported_on_non_linux() {
        let err = LiveRrBackend::connect("127.0.0.1:12345").unwrap_err();
        assert!(matches!(err, RspError::PlatformUnsupported(_)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn inv03_live_rr_backend_tcp_loopback_end_to_end() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        fn read_client_packet(stream: &mut std::net::TcpStream) -> Option<String> {
            let mut raw = Vec::new();
            let mut in_frame = false;
            let mut b = [0u8; 1];
            loop {
                match stream.read(&mut b) {
                    Ok(0) | Err(_) => return None,
                    Ok(_) => {
                        if !in_frame {
                            if b[0] == b'$' {
                                in_frame = true;
                                raw.push(b[0]);
                            }
                            continue;
                        }
                        raw.push(b[0]);
                        if raw.len() >= 4 && raw[raw.len() - 3] == b'#' {
                            let s = String::from_utf8_lossy(&raw).into_owned();
                            return Some(decode_packet(&s).unwrap());
                        }
                    }
                }
            }
        }

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let when_pkt = encode_qcmd("when");
        let when_ticks_pkt = encode_qcmd("when-ticks");
        let mem_bytes = 0x0102_0304_0506_0708u64.to_le_bytes();
        let mut reg_bytes = vec![0u8; 17 * 8];
        reg_bytes[16 * 8..17 * 8].copy_from_slice(&0x5555_0080u64.to_le_bytes());

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut vcont_calls = 0usize;
            while let Some(cmd) = read_client_packet(&mut sock) {
                if cmd == "QStartNoAckMode" {
                    // Send ACK byte separately first to verify fragmented framing.
                    sock.write_all(b"+").unwrap();
                    sock.flush().unwrap();
                    let ok = encode_packet("OK");
                    sock.write_all(ok.as_bytes()).unwrap();
                    sock.flush().unwrap();
                } else if cmd.starts_with("Z2,") || cmd.starts_with("z2,") {
                    sock.write_all(encode_packet("OK").as_bytes()).unwrap();
                    sock.flush().unwrap();
                } else if cmd == "vCont;bc" {
                    vcont_calls += 1;
                    let reply = if vcont_calls == 1 {
                        "T05watch:2008;thread:p4d.4d;"
                    } else {
                        "T05replaylog:begin;thread:p4d.4d;"
                    };
                    sock.write_all(encode_packet(reply).as_bytes()).unwrap();
                    sock.flush().unwrap();
                } else if cmd == when_pkt {
                    let chunk = format!("O{}", hex::encode("Current event: 42\n"));
                    sock.write_all(encode_packet(&chunk).as_bytes()).unwrap();
                    sock.write_all(encode_packet("OK").as_bytes()).unwrap();
                    sock.flush().unwrap();
                } else if cmd == when_ticks_pkt {
                    let chunk = format!("O{}", hex::encode("Current tick: 987654\n"));
                    sock.write_all(encode_packet(&chunk).as_bytes()).unwrap();
                    sock.write_all(encode_packet("OK").as_bytes()).unwrap();
                    sock.flush().unwrap();
                } else if cmd == "m2008,8" {
                    sock.write_all(encode_packet(&hex::encode(mem_bytes)).as_bytes())
                        .unwrap();
                    sock.flush().unwrap();
                } else if cmd == "g" {
                    sock.write_all(encode_packet(&hex::encode(&reg_bytes)).as_bytes())
                        .unwrap();
                    sock.flush().unwrap();
                } else {
                    sock.write_all(encode_packet("").as_bytes()).unwrap();
                    sock.flush().unwrap();
                }
            }
        });

        let mut backend = LiveRrBackend::connect(addr.to_string()).unwrap();
        let mut mux = WatchpointMultiplexer::new();
        let wps = vec![
            WatchpointSpec::new(0x2000, 8),
            WatchpointSpec::new(0x2008, 8),
        ];

        let out1 = mux.run_pass(&mut backend, &wps).unwrap();
        assert!(matches!(
            out1.stop,
            StopReason::WriteWatchpoint { addr: 0x2008, .. }
        ));
        assert_eq!(out1.rr_event, Some(42));
        assert_eq!(out1.rr_ticks, Some(987654));
        assert_eq!(out1.cleared_count, 2);
        assert!(backend.active_watchpoints().is_empty());

        let got_mem = backend.read_memory(0x2008, 8).unwrap();
        assert_eq!(got_mem, mem_bytes);
        let regs = backend.read_registers().unwrap();
        assert_eq!(regs.get("rip").copied(), Some(0x5555_0080));

        let out2 = mux.run_pass(&mut backend, &wps).unwrap();
        assert_eq!(out2.stop, StopReason::ReplayLogBegin);
        assert_eq!(out2.cleared_count, 2);
        assert!(backend.active_watchpoints().is_empty());

        drop(backend);
        server.join().unwrap();
    }

    #[test]
    fn inv03_randomized_multiplexer_stress_100_graphs() {
        let mut state: u64 = 0xd1b5_4a32_d192_ed03;
        let mut next_u64 = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };

        for case_idx in 0..100u64 {
            let n_candidates = 5 + (next_u64() % 12) as usize;
            let candidates: Vec<_> = (0..n_candidates)
                .map(|i| WatchpointSpec::new(0x2000 + (i as u64) * 8, 8))
                .collect();
            let n_writes = (1 + (next_u64() % 6) as usize).min(n_candidates);

            let mut events = Vec::with_capacity(n_writes);
            let mut expected_hits = std::collections::BTreeSet::new();
            let mut used_indices = std::collections::BTreeSet::new();
            for w_idx in 0..n_writes {
                let mut pick = (next_u64() as usize) % n_candidates;
                while !used_indices.insert(pick) {
                    pick = (pick + 1) % n_candidates;
                }
                let addr = candidates[pick].addr;
                let ev_num = 10 + (w_idx as u64) * 10 + (next_u64() % 5);
                expected_hits.insert(ev_num);
                events.push(RecordedWriteEvent {
                    coord: ExecCoord {
                        rr_event: ev_num,
                        rr_ticks: ev_num * 100,
                        tid: 11,
                        ip: 0x5555_1000 + ev_num,
                        watched_addr: addr,
                        watch_len: 8,
                        before_bytes: vec![0; 8],
                        after_bytes: ev_num.to_le_bytes().to_vec(),
                    },
                    registers: Default::default(),
                    symbol: format!("writer_{w_idx}"),
                    file: "stress.c".to_string(),
                    line: 10 + w_idx as u32,
                    runtime_kind: "c_cpp".to_string(),
                    value_before: "0".to_string(),
                    value_after: ev_num.to_string(),
                    is_divergence_root: false,
                    operand_deps: vec![],
                    native_frames: vec![],
                    python_context: None,
                    dwarf_object_path: None,
                });
            }

            let initial_event = 200u64;
            let transcript = ReplayTranscript {
                trace_id: format!("stress-{case_idx}"),
                description: "randomized multiplexer stress".to_string(),
                initial_event,
                initial_ticks: initial_event * 100,
                initial_tid: 11,
                initial_ip: 0x5555_9000,
                initial_registers: Default::default(),
                target_addr: candidates[0].addr,
                target_len: 8,
                events,
                memory: SnapshotAddressSpace::default(),
                expected_root_event: None,
                expected_filtered_shims: None,
            };

            let mut backend = TranscriptReplayBackend::new(transcript).unwrap();
            let mut mux = WatchpointMultiplexer::new();
            let mut observed_hits = std::collections::BTreeSet::new();

            for batch in WatchpointMultiplexer::split_batches(&candidates) {
                assert!(batch.len() <= MAX_HW_WATCHPOINTS);
                backend.seek_event_ceiling(initial_event);
                loop {
                    let out = mux.run_pass(&mut backend, &batch).unwrap();
                    assert_eq!(out.cleared_count, batch.len());
                    assert!(backend.active_watchpoints().is_empty());
                    match out.stop {
                        StopReason::WriteWatchpoint { .. } => {
                            let ev = out.rr_event.unwrap();
                            observed_hits.insert(ev);
                        }
                        StopReason::ReplayLogBegin => break,
                        other => panic!("unexpected stop reason in stress test: {other:?}"),
                    }
                }
            }

            assert!(mux.max_observed_concurrent() <= MAX_HW_WATCHPOINTS as u32);
            assert_eq!(
                observed_hits, expected_hits,
                "case {case_idx} missed or duplicated write events"
            );

            let mut armed = 0usize;
            for rec in backend.wire_log() {
                if rec.direction == "tx" {
                    if rec.payload.starts_with("Z2,") {
                        armed += 1;
                        assert!(armed <= MAX_HW_WATCHPOINTS);
                    } else if rec.payload.starts_with("z2,") {
                        armed = armed.saturating_sub(1);
                    }
                }
            }
            assert_eq!(armed, 0, "case {case_idx} left Z2 watchpoint armed");
        }
    }
}
