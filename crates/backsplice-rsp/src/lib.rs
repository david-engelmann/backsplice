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
}
