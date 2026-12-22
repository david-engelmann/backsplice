pub mod engine;
pub mod error;

pub use engine::{
    FixtureAuditResult, SliceQuery, SuiteFixtureManifest, UnifiedStack, audit_fixture_suite,
    diff_run_files, inspect_transcript_event, list_fixture_manifests, slice_backward,
    slice_transcript_file, stitch_event_stack,
};
pub use error::{SliceError, SliceResult};

#[cfg(test)]
mod tests {
    use super::*;
    use backsplice_core::{ExecCoord, SnapshotAddressSpace};
    use backsplice_rsp::{
        RecordedFrameHint, RecordedOperandDep, RecordedWriteEvent, ReplayBackend, ReplayTranscript,
        TranscriptReplayBackend,
    };

    #[test]
    fn multihop_slice_with_five_operand_watchpoints_multiplexes_under_four() {
        let mk = |ev: u64, addr: u64, sym: &str, deps: Vec<RecordedOperandDep>, root: bool| {
            RecordedWriteEvent {
                coord: ExecCoord {
                    rr_event: ev,
                    rr_ticks: ev * 100,
                    tid: 9,
                    ip: 0x400000 + ev,
                    watched_addr: addr,
                    watch_len: 8,
                    before_bytes: 0u64.to_le_bytes().to_vec(),
                    after_bytes: ev.to_le_bytes().to_vec(),
                },
                registers: Default::default(),
                symbol: sym.to_string(),
                file: "m.c".to_string(),
                line: ev as u32,
                runtime_kind: "c_cpp".to_string(),
                value_before: "0".to_string(),
                value_after: ev.to_string(),
                is_divergence_root: root,
                operand_deps: deps,
                native_frames: vec![RecordedFrameHint {
                    runtime_kind: "c_cpp".to_string(),
                    symbol: sym.to_string(),
                    file: "m.c".to_string(),
                    line: ev as u32,
                    module: "libm.so".to_string(),
                    cfa: 0x7fff_1000,
                    ip: 0x400000 + ev,
                }],
                python_context: None,
                dwarf_object_path: None,
            }
        };

        // Target depends on 5 distinct source addresses -> must multiplex <= 4 per pass!
        let sink_deps: Vec<_> = (0..5)
            .map(|i| RecordedOperandDep {
                addr: 0x3000 + i * 8,
                len: 8,
                reason: format!("operand_{i}"),
                edge_kind: "dataflow".to_string(),
            })
            .collect();

        let mut events = vec![mk(100, 0x2000, "sink_write", sink_deps, false)];
        for i in 0..5u64 {
            events.push(mk(50 + i * 5, 0x3000 + i * 8, "src_write", vec![], i == 0));
        }
        let transcript = ReplayTranscript {
            trace_id: "fanout5".to_string(),
            description: "5-operand fanout".to_string(),
            initial_event: 120,
            initial_ticks: 12000,
            initial_tid: 9,
            initial_ip: 0x400100,
            initial_registers: Default::default(),
            target_addr: 0x2000,
            target_len: 8,
            events,
            memory: SnapshotAddressSpace::default(),
            expected_root_event: Some(50),
            expected_filtered_shims: None,
        };

        let mut backend = TranscriptReplayBackend::new(transcript).unwrap();
        let query = SliceQuery {
            target_addr: 0x2000,
            target_len: 8,
            max_depth: 8,
            max_nodes: 32,
        };
        let dag = slice_backward(&mut backend, &query, "fanout5").unwrap();
        assert_eq!(dag.nodes.len(), 6);
        assert!(dag.max_concurrent_watchpoints <= 4);
        assert!(dag.watchpoint_passes >= 2);
        assert!(!dag.hit_replay_begin);
        assert_eq!(dag.divergence_roots()[0].coord.rr_event, 50);
        let sink = dag.nodes.iter().find(|n| n.coord.rr_event == 100).unwrap();
        assert_eq!(sink.parent_ids.len(), 5);
    }

    #[test]
    fn inv03_slice_terminates_cleanly_on_replaylog_begin() {
        let transcript = ReplayTranscript {
            trace_id: "replay_begin".to_string(),
            description: "unwritten operand hits T05replaylog:begin;".to_string(),
            initial_event: 50,
            initial_ticks: 500,
            initial_tid: 7,
            initial_ip: 0x400050,
            initial_registers: Default::default(),
            target_addr: 0x2000,
            target_len: 8,
            events: vec![RecordedWriteEvent {
                coord: ExecCoord {
                    rr_event: 40,
                    rr_ticks: 400,
                    tid: 7,
                    ip: 0x400040,
                    watched_addr: 0x2000,
                    watch_len: 8,
                    before_bytes: 0u64.to_le_bytes().to_vec(),
                    after_bytes: 1u64.to_le_bytes().to_vec(),
                },
                registers: Default::default(),
                symbol: "init_sink".to_string(),
                file: "s.c".to_string(),
                line: 10,
                runtime_kind: "c_cpp".to_string(),
                value_before: "0".to_string(),
                value_after: "1".to_string(),
                is_divergence_root: true,
                operand_deps: vec![RecordedOperandDep {
                    addr: 0x9999_0000,
                    len: 8,
                    reason: "unwritten pre-log slot".to_string(),
                    edge_kind: "dataflow".to_string(),
                }],
                native_frames: vec![],
                python_context: None,
                dwarf_object_path: None,
            }],
            memory: SnapshotAddressSpace::default(),
            expected_root_event: Some(40),
            expected_filtered_shims: None,
        };
        let mut backend = TranscriptReplayBackend::new(transcript).unwrap();
        let dag = slice_backward(
            &mut backend,
            &SliceQuery {
                target_addr: 0x2000,
                target_len: 8,
                max_depth: 8,
                max_nodes: 16,
            },
            "replay_begin",
        )
        .unwrap();
        assert!(dag.hit_replay_begin);
        assert_eq!(dag.nodes.len(), 1);
        assert!(backend.active_watchpoints().is_empty());
    }
}
