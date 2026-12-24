pub mod arrow_schema;
pub mod dag;
pub mod diff;
pub mod error;
pub mod memory;

pub use arrow_schema::{
    causal_dag_arrow_schema, dag_to_ipc_stream_bytes, dag_to_record_batch, read_ipc_file,
    read_ipc_stream_bytes, record_batch_to_dag, write_ipc_file, write_ipc_stream,
};
pub use dag::{
    CAUSAL_DAG_SCHEMA_NAME, CausalEdge, CausalNode, CausalProvenanceDag, EdgeKind, ExecCoord,
    PythonLocalVar, RuntimeKind,
};
pub use diff::{
    DivergenceClass, DivergenceReport, FfiLandmark, LandmarkAlignment, RunTrace, StateWrite,
    align_and_bisect,
};
pub use error::{CoreError, CoreResult};
pub use memory::{
    AddressSpaceReader, MemoryMapping, SnapshotAddressSpace, SnapshotRegion, SymbolEntry,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_coord(ev: u64, ticks: u64, addr: u64, before: &[u8], after: &[u8]) -> ExecCoord {
        ExecCoord {
            rr_event: ev,
            rr_ticks: ticks,
            tid: 1001,
            ip: 0x5555_5555_1200 + ev,
            watched_addr: addr,
            watch_len: before.len() as u32,
            before_bytes: before.to_vec(),
            after_bytes: after.to_vec(),
        }
    }

    #[test]
    fn inv01_dag_rejects_ungrounded_exec_coord() {
        let mut dag = CausalProvenanceDag::new("bad-coord");
        dag.nodes.push(CausalNode {
            node_id: 1,
            parent_ids: vec![],
            coord: ExecCoord {
                rr_event: 0,
                rr_ticks: 0,
                tid: 1001,
                ip: 0x1000,
                watched_addr: 0x2000,
                watch_len: 8,
                before_bytes: vec![0; 8],
                after_bytes: vec![1; 8],
            },
            runtime_kind: RuntimeKind::CCpp,
            symbol: "kernel".to_string(),
            file: "kernel.c".to_string(),
            line: 10,
            value_before: "0".to_string(),
            value_after: "1".to_string(),
            is_divergence_root: false,
            python_locals: vec![],
            filtered_shim_frames: 0,
        });
        assert!(dag.validate().is_err());
    }

    #[test]
    fn inv01_dag_rejects_cycles_and_missing_parents() {
        let mut dag = CausalProvenanceDag::new("cycle");
        let c1 = sample_coord(10, 100, 0x2000, &[0; 4], &[1; 4]);
        let c2 = sample_coord(12, 120, 0x2004, &[1; 4], &[2; 4]);
        dag.nodes.push(CausalNode {
            node_id: 1,
            parent_ids: vec![2],
            coord: c1,
            runtime_kind: RuntimeKind::Python,
            symbol: "a".to_string(),
            file: "a.py".to_string(),
            line: 1,
            value_before: "0".to_string(),
            value_after: "1".to_string(),
            is_divergence_root: false,
            python_locals: vec![],
            filtered_shim_frames: 0,
        });
        dag.nodes.push(CausalNode {
            node_id: 2,
            parent_ids: vec![1],
            coord: c2,
            runtime_kind: RuntimeKind::RustPyo3,
            symbol: "b".to_string(),
            file: "b.rs".to_string(),
            line: 2,
            value_before: "1".to_string(),
            value_after: "2".to_string(),
            is_divergence_root: false,
            python_locals: vec![],
            filtered_shim_frames: 0,
        });
        assert!(dag.validate().is_err());
    }

    #[test]
    fn arrow_schema_and_ipc_stream_roundtrip() {
        let mut dag = CausalProvenanceDag::new("roundtrip");
        let c1 = sample_coord(
            10,
            500,
            0x7fff_0010,
            &0.0f64.to_le_bytes(),
            &1.5f64.to_le_bytes(),
        );
        let c2 = sample_coord(
            20,
            900,
            0x7fff_0018,
            &1.5f64.to_le_bytes(),
            &f64::NAN.to_le_bytes(),
        );
        dag.nodes.push(CausalNode {
            node_id: 1,
            parent_ids: vec![],
            coord: c1.clone(),
            runtime_kind: RuntimeKind::Python,
            symbol: "run_batch".to_string(),
            file: "driver.py".to_string(),
            line: 42,
            value_before: "0.0".to_string(),
            value_after: "1.5".to_string(),
            is_divergence_root: true,
            python_locals: vec![],
            filtered_shim_frames: 2,
        });
        dag.nodes.push(CausalNode {
            node_id: 2,
            parent_ids: vec![1],
            coord: c2.clone(),
            runtime_kind: RuntimeKind::CCpp,
            symbol: "accum_kernel".to_string(),
            file: "kernel.c".to_string(),
            line: 88,
            value_before: "1.5".to_string(),
            value_after: "NaN".to_string(),
            is_divergence_root: false,
            python_locals: vec![],
            filtered_shim_frames: 0,
        });
        dag.edges.push(CausalEdge {
            from_id: 1,
            to_id: 2,
            kind: EdgeKind::Dataflow,
            reason: "input buffer".to_string(),
            coord: c2,
        });
        dag.validate().unwrap();

        let bytes = dag_to_ipc_stream_bytes(&dag).unwrap();
        let batch = read_ipc_stream_bytes(&bytes).unwrap();
        assert_eq!(batch.num_rows(), 2);
        assert_eq!(batch.num_columns(), 12);
        let restored = record_batch_to_dag(&batch, "roundtrip").unwrap();
        assert_eq!(restored.nodes.len(), 2);
        assert_eq!(restored.nodes[1].parent_ids, vec![1]);
        assert!(restored.nodes[0].is_divergence_root);
        assert_eq!(restored.nodes[1].runtime_kind, RuntimeKind::CCpp);
    }

    #[test]
    fn inv04_align_and_bisect_isolates_earliest_write() {
        let make_write = |slot: &str, ev: u64, val: &str, bytes: &[u8]| StateWrite {
            slot_name: slot.to_string(),
            coord: sample_coord(ev, ev * 10, 0x3000 + ev, &[0; 8], bytes),
            file: "kernel.c".to_string(),
            line: 30,
            symbol: "reduce_tile".to_string(),
            runtime_kind: RuntimeKind::CCpp,
            value_before: "0.0".to_string(),
            value_after: val.to_string(),
            depends_on_slots: vec![],
        };
        let pass = RunTrace {
            run_id: "pass-b1".to_string(),
            label: "B=1".to_string(),
            batch_size: Some(1),
            outcome: "pass".to_string(),
            landmarks: vec![
                FfiLandmark {
                    seq: 0,
                    name: "enter_ffi".to_string(),
                    runtime_kind: RuntimeKind::RustPyo3,
                    symbol: "py_reduce".to_string(),
                    file: "lib.rs".to_string(),
                    line: 10,
                    args_digest: "abc".to_string(),
                    coord: sample_coord(5, 50, 0x3000, &[0; 8], &[0; 8]),
                    writes: vec![make_write("init_acc", 6, "1.0", &1.0f64.to_le_bytes())],
                },
                FfiLandmark {
                    seq: 1,
                    name: "reduce_loop".to_string(),
                    runtime_kind: RuntimeKind::CCpp,
                    symbol: "reduce_tile".to_string(),
                    file: "kernel.c".to_string(),
                    line: 30,
                    args_digest: "def".to_string(),
                    coord: sample_coord(10, 100, 0x3000, &[0; 8], &[0; 8]),
                    writes: vec![
                        make_write("accum_sum", 11, "1.0000000", &1.0f64.to_le_bytes()),
                        make_write("final_out", 12, "1.0000000", &1.0f64.to_le_bytes()),
                    ],
                },
            ],
        };
        let fail = RunTrace {
            run_id: "fail-b37".to_string(),
            label: "B=37".to_string(),
            batch_size: Some(37),
            outcome: "fail".to_string(),
            landmarks: vec![
                pass.landmarks[0].clone(),
                FfiLandmark {
                    seq: 1,
                    name: "reduce_loop".to_string(),
                    runtime_kind: RuntimeKind::CCpp,
                    symbol: "reduce_tile".to_string(),
                    file: "kernel.c".to_string(),
                    line: 30,
                    args_digest: "def".to_string(),
                    coord: sample_coord(10, 100, 0x3000, &[0; 8], &[0; 8]),
                    writes: vec![
                        make_write("accum_sum", 11, "1.0000001", &1.0000001f64.to_le_bytes()),
                        make_write("final_out", 12, "1.0000009", &1.0000009f64.to_le_bytes()),
                    ],
                },
            ],
        };
        let report = align_and_bisect(&pass, &fail);
        assert!(report.diverged);
        assert_eq!(report.earliest_slot, "accum_sum");
        assert_eq!(
            report.divergence_class,
            DivergenceClass::BatchAccumulationDrift
        );
        assert_eq!(report.dag.divergence_roots().len(), 1);
        report.dag.validate().unwrap();
    }

    #[test]
    fn inv04_randomized_twin_trace_bisection_100_cases() {
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next_u64 = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let make_write = |slot: &str, ev: u64, val_u64: u64| StateWrite {
            slot_name: slot.to_string(),
            coord: sample_coord(
                ev,
                ev * 100,
                0x4000 + ev * 8,
                &0u64.to_le_bytes(),
                &val_u64.to_le_bytes(),
            ),
            file: "kernel.c".to_string(),
            line: 20 + (ev as u32 % 80),
            symbol: "step_kernel".to_string(),
            runtime_kind: RuntimeKind::CCpp,
            value_before: "0".to_string(),
            value_after: val_u64.to_string(),
            depends_on_slots: vec![],
        };

        for case_idx in 0..100u64 {
            let prefix_len = 1 + (next_u64() % 12) as usize;
            let suffix_len = (next_u64() % 5) as usize;
            let total_landmarks = prefix_len + 1 + suffix_len;
            let div_lm_idx = prefix_len;
            let slots_at_div = 2 + (next_u64() % 5) as usize;
            let div_slot_idx = (next_u64() as usize) % slots_at_div;
            let expected_slot = format!("slot_{div_lm_idx}_{div_slot_idx}");

            let mut pass_lms = Vec::with_capacity(total_landmarks);
            let mut fail_lms = Vec::with_capacity(total_landmarks);
            let mut ev_cursor = 10u64 + case_idx * 100;

            for lm_idx in 0..total_landmarks {
                let name = format!("lm_{lm_idx}");
                let base_ev = ev_cursor;
                ev_cursor += 1;

                let mut p_writes = Vec::new();
                let mut f_writes = Vec::new();
                let n_slots = if lm_idx == div_lm_idx {
                    slots_at_div
                } else {
                    1 + (next_u64() % 3) as usize
                };

                for s_idx in 0..n_slots {
                    let s_name = format!("slot_{lm_idx}_{s_idx}");
                    let w_ev = ev_cursor;
                    ev_cursor += 1;
                    let base_val = (next_u64() % 10_000) + 1;
                    p_writes.push(make_write(&s_name, w_ev, base_val));
                    let fail_val = if lm_idx == div_lm_idx && s_idx >= div_slot_idx {
                        base_val + 1 + (next_u64() % 9)
                    } else if lm_idx > div_lm_idx {
                        base_val + 100
                    } else {
                        base_val
                    };
                    f_writes.push(make_write(&s_name, w_ev, fail_val));
                }

                let lm_coord = sample_coord(base_ev, base_ev * 100, 0x3000, &[0; 8], &[0; 8]);
                pass_lms.push(FfiLandmark {
                    seq: lm_idx as u32,
                    name: name.clone(),
                    runtime_kind: RuntimeKind::CCpp,
                    symbol: "step_kernel".to_string(),
                    file: "kernel.c".to_string(),
                    line: 10 + lm_idx as u32,
                    args_digest: format!("digest_{lm_idx}"),
                    coord: lm_coord.clone(),
                    writes: p_writes,
                });
                fail_lms.push(FfiLandmark {
                    seq: lm_idx as u32,
                    name,
                    runtime_kind: RuntimeKind::CCpp,
                    symbol: "step_kernel".to_string(),
                    file: "kernel.c".to_string(),
                    line: 10 + lm_idx as u32,
                    args_digest: format!("digest_{lm_idx}"),
                    coord: lm_coord,
                    writes: f_writes,
                });
            }

            let pass = RunTrace {
                run_id: format!("pass-{case_idx}"),
                label: "B=1".to_string(),
                batch_size: Some(1),
                outcome: "pass".to_string(),
                landmarks: pass_lms,
            };
            let fail = RunTrace {
                run_id: format!("fail-{case_idx}"),
                label: "B=37".to_string(),
                batch_size: Some(37),
                outcome: "fail".to_string(),
                landmarks: fail_lms,
            };
            let report = align_and_bisect(&pass, &fail);
            assert!(
                report.diverged,
                "case {case_idx} failed to detect divergence"
            );
            assert_eq!(
                report.earliest_slot, expected_slot,
                "case {case_idx} picked wrong earliest slot"
            );
            assert_eq!(
                report.dag.divergence_roots().len(),
                1,
                "case {case_idx} must emit exactly 1 root"
            );
            report.dag.validate().unwrap();
        }
    }
}
