use serde::{Deserialize, Serialize};

use crate::dag::{CausalEdge, CausalNode, CausalProvenanceDag, EdgeKind, ExecCoord, RuntimeKind};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateWrite {
    pub slot_name: String,
    pub coord: ExecCoord,
    pub file: String,
    pub line: u32,
    pub symbol: String,
    pub runtime_kind: RuntimeKind,
    pub value_before: String,
    pub value_after: String,
    #[serde(default)]
    pub depends_on_slots: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FfiLandmark {
    pub seq: u32,
    pub name: String,
    pub runtime_kind: RuntimeKind,
    pub symbol: String,
    pub file: String,
    pub line: u32,
    pub args_digest: String,
    pub coord: ExecCoord,
    #[serde(default)]
    pub writes: Vec<StateWrite>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunTrace {
    pub run_id: String,
    pub label: String,
    #[serde(default)]
    pub batch_size: Option<u32>,
    pub outcome: String,
    pub landmarks: Vec<FfiLandmark>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DivergenceClass {
    None,
    ValueMismatch,
    ExtraWrite,
    MissingWrite,
    LandmarkOrderDivergence,
    NanIntroduced,
    BatchAccumulationDrift,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LandmarkAlignment {
    pub seq_pass: Option<u32>,
    pub seq_fail: Option<u32>,
    pub name: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DivergenceReport {
    pub pass_run_id: String,
    pub fail_run_id: String,
    pub pass_label: String,
    pub fail_label: String,
    pub diverged: bool,
    pub divergence_class: DivergenceClass,
    pub earliest_landmark: String,
    pub earliest_slot: String,
    pub pass_value: String,
    pub fail_value: String,
    pub pass_coord: Option<ExecCoord>,
    pub fail_coord: Option<ExecCoord>,
    pub aligned_prefix_len: usize,
    pub alignments: Vec<LandmarkAlignment>,
    pub dag: CausalProvenanceDag,
}

fn contains_nan_marker(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.contains("nan")
}

fn classify_divergence(
    pass_run: &RunTrace,
    fail_run: &RunTrace,
    pass_val: &str,
    fail_val: &str,
    slot_name: &str,
) -> DivergenceClass {
    if contains_nan_marker(fail_val) && !contains_nan_marker(pass_val) {
        return DivergenceClass::NanIntroduced;
    }
    if pass_run.batch_size != fail_run.batch_size
        && (slot_name.contains("accum")
            || slot_name.contains("sum")
            || slot_name.contains("reduce")
            || slot_name.contains("scan")
            || slot_name.contains("logits")
            || slot_name.contains("out"))
    {
        return DivergenceClass::BatchAccumulationDrift;
    }
    DivergenceClass::ValueMismatch
}

/// Aligns FFI landmarks across passing and failing runs and isolates the
/// earliest root state write where execution diverged (INV-04).
pub fn align_and_bisect(pass_run: &RunTrace, fail_run: &RunTrace) -> DivergenceReport {
    let mut alignments = Vec::new();
    let mut aligned_prefix_len = 0usize;
    let common_len = std::cmp::min(pass_run.landmarks.len(), fail_run.landmarks.len());

    let mut dag = CausalProvenanceDag::new(format!(
        "diff-runs: {} ({}) vs {} ({})",
        pass_run.run_id, pass_run.label, fail_run.run_id, fail_run.label
    ));

    let mut prev_node_id: Option<u32> = None;
    let mut next_node_id = 1u32;

    for idx in 0..common_len {
        let p = &pass_run.landmarks[idx];
        let f = &fail_run.landmarks[idx];

        if p.name != f.name {
            alignments.push(LandmarkAlignment {
                seq_pass: Some(p.seq),
                seq_fail: Some(f.seq),
                name: format!("{} vs {}", p.name, f.name),
                status: "order_diverged".to_string(),
            });
            let nid = next_node_id;
            let parent_ids = prev_node_id.into_iter().collect();
            dag.nodes.push(CausalNode {
                node_id: nid,
                parent_ids,
                coord: f.coord.clone(),
                runtime_kind: f.runtime_kind,
                symbol: f.symbol.clone(),
                file: f.file.clone(),
                line: f.line,
                value_before: p.name.clone(),
                value_after: f.name.clone(),
                is_divergence_root: true,
                python_locals: Vec::new(),
                filtered_shim_frames: 0,
            });
            if let Some(pid) = prev_node_id {
                dag.edges.push(CausalEdge {
                    from_id: pid,
                    to_id: nid,
                    kind: EdgeKind::ControlDep,
                    reason: "landmark order diverged".to_string(),
                    coord: f.coord.clone(),
                });
            }
            return DivergenceReport {
                pass_run_id: pass_run.run_id.clone(),
                fail_run_id: fail_run.run_id.clone(),
                pass_label: pass_run.label.clone(),
                fail_label: fail_run.label.clone(),
                diverged: true,
                divergence_class: DivergenceClass::LandmarkOrderDivergence,
                earliest_landmark: f.name.clone(),
                earliest_slot: "<control_flow>".to_string(),
                pass_value: p.name.clone(),
                fail_value: f.name.clone(),
                pass_coord: Some(p.coord.clone()),
                fail_coord: Some(f.coord.clone()),
                aligned_prefix_len,
                alignments,
                dag,
            };
        }

        // Compare writes within the aligned landmark.
        let write_common = std::cmp::min(p.writes.len(), f.writes.len());
        for w_idx in 0..write_common {
            let pw = &p.writes[w_idx];
            let fw = &f.writes[w_idx];

            let bytes_differ = pw.coord.after_bytes != fw.coord.after_bytes;
            let slot_differs = pw.slot_name != fw.slot_name;
            let val_differs = pw.value_after != fw.value_after;

            let nid = next_node_id;
            next_node_id += 1;
            let parent_ids = prev_node_id.into_iter().collect();

            if bytes_differ || slot_differs || val_differs {
                alignments.push(LandmarkAlignment {
                    seq_pass: Some(p.seq),
                    seq_fail: Some(f.seq),
                    name: f.name.clone(),
                    status: format!("diverged_at:{}", fw.slot_name),
                });
                dag.nodes.push(CausalNode {
                    node_id: nid,
                    parent_ids,
                    coord: fw.coord.clone(),
                    runtime_kind: fw.runtime_kind,
                    symbol: fw.symbol.clone(),
                    file: fw.file.clone(),
                    line: fw.line,
                    value_before: pw.value_after.clone(),
                    value_after: fw.value_after.clone(),
                    is_divergence_root: true,
                    python_locals: Vec::new(),
                    filtered_shim_frames: 0,
                });
                if let Some(pid) = prev_node_id {
                    dag.edges.push(CausalEdge {
                        from_id: pid,
                        to_id: nid,
                        kind: EdgeKind::Dataflow,
                        reason: format!("earliest root write: {}", fw.slot_name),
                        coord: fw.coord.clone(),
                    });
                }
                let class = classify_divergence(
                    pass_run,
                    fail_run,
                    &pw.value_after,
                    &fw.value_after,
                    &fw.slot_name,
                );
                return DivergenceReport {
                    pass_run_id: pass_run.run_id.clone(),
                    fail_run_id: fail_run.run_id.clone(),
                    pass_label: pass_run.label.clone(),
                    fail_label: fail_run.label.clone(),
                    diverged: true,
                    divergence_class: class,
                    earliest_landmark: f.name.clone(),
                    earliest_slot: fw.slot_name.clone(),
                    pass_value: pw.value_after.clone(),
                    fail_value: fw.value_after.clone(),
                    pass_coord: Some(pw.coord.clone()),
                    fail_coord: Some(fw.coord.clone()),
                    aligned_prefix_len,
                    alignments,
                    dag,
                };
            }

            // Matching write: retain in prefix provenance chain.
            dag.nodes.push(CausalNode {
                node_id: nid,
                parent_ids,
                coord: fw.coord.clone(),
                runtime_kind: fw.runtime_kind,
                symbol: fw.symbol.clone(),
                file: fw.file.clone(),
                line: fw.line,
                value_before: fw.value_before.clone(),
                value_after: fw.value_after.clone(),
                is_divergence_root: false,
                python_locals: Vec::new(),
                filtered_shim_frames: 0,
            });
            if let Some(pid) = prev_node_id {
                dag.edges.push(CausalEdge {
                    from_id: pid,
                    to_id: nid,
                    kind: EdgeKind::FfiBoundary,
                    reason: format!("aligned: {}", fw.slot_name),
                    coord: fw.coord.clone(),
                });
            }
            prev_node_id = Some(nid);
        }

        if p.writes.len() != f.writes.len() {
            let is_extra = f.writes.len() > p.writes.len();
            let (class, slot, pval, fval, pcoord, fcoord, chosen_coord, sym, file, line, rt) =
                if is_extra {
                    let fw = &f.writes[write_common];
                    (
                        DivergenceClass::ExtraWrite,
                        fw.slot_name.clone(),
                        "<absent>".to_string(),
                        fw.value_after.clone(),
                        None,
                        Some(fw.coord.clone()),
                        fw.coord.clone(),
                        fw.symbol.clone(),
                        fw.file.clone(),
                        fw.line,
                        fw.runtime_kind,
                    )
                } else {
                    let pw = &p.writes[write_common];
                    (
                        DivergenceClass::MissingWrite,
                        pw.slot_name.clone(),
                        pw.value_after.clone(),
                        "<absent>".to_string(),
                        Some(pw.coord.clone()),
                        None,
                        pw.coord.clone(),
                        pw.symbol.clone(),
                        pw.file.clone(),
                        pw.line,
                        pw.runtime_kind,
                    )
                };
            alignments.push(LandmarkAlignment {
                seq_pass: Some(p.seq),
                seq_fail: Some(f.seq),
                name: f.name.clone(),
                status: format!("write_count_mismatch:{}", slot),
            });
            let nid = next_node_id;
            dag.nodes.push(CausalNode {
                node_id: nid,
                parent_ids: prev_node_id.into_iter().collect(),
                coord: chosen_coord.clone(),
                runtime_kind: rt,
                symbol: sym,
                file,
                line,
                value_before: pval.clone(),
                value_after: fval.clone(),
                is_divergence_root: true,
                python_locals: Vec::new(),
                filtered_shim_frames: 0,
            });
            if let Some(pid) = prev_node_id {
                dag.edges.push(CausalEdge {
                    from_id: pid,
                    to_id: nid,
                    kind: EdgeKind::Dataflow,
                    reason: format!("write count diverged at {}", slot),
                    coord: chosen_coord,
                });
            }
            return DivergenceReport {
                pass_run_id: pass_run.run_id.clone(),
                fail_run_id: fail_run.run_id.clone(),
                pass_label: pass_run.label.clone(),
                fail_label: fail_run.label.clone(),
                diverged: true,
                divergence_class: class,
                earliest_landmark: f.name.clone(),
                earliest_slot: slot,
                pass_value: pval,
                fail_value: fval,
                pass_coord: pcoord,
                fail_coord: fcoord,
                aligned_prefix_len,
                alignments,
                dag,
            };
        }

        // Record landmark node if it had no explicit writes so prefix stays visible.
        if p.writes.is_empty() {
            let nid = next_node_id;
            next_node_id += 1;
            dag.nodes.push(CausalNode {
                node_id: nid,
                parent_ids: prev_node_id.into_iter().collect(),
                coord: f.coord.clone(),
                runtime_kind: f.runtime_kind,
                symbol: f.symbol.clone(),
                file: f.file.clone(),
                line: f.line,
                value_before: p.args_digest.clone(),
                value_after: f.args_digest.clone(),
                is_divergence_root: false,
                python_locals: Vec::new(),
                filtered_shim_frames: 0,
            });
            if let Some(pid) = prev_node_id {
                dag.edges.push(CausalEdge {
                    from_id: pid,
                    to_id: nid,
                    kind: EdgeKind::FfiBoundary,
                    reason: format!("aligned landmark: {}", f.name),
                    coord: f.coord.clone(),
                });
            }
            prev_node_id = Some(nid);
        }

        alignments.push(LandmarkAlignment {
            seq_pass: Some(p.seq),
            seq_fail: Some(f.seq),
            name: f.name.clone(),
            status: "aligned".to_string(),
        });
        aligned_prefix_len += 1;
    }

    // Check trailing unmatched landmarks.
    if pass_run.landmarks.len() != fail_run.landmarks.len() {
        let is_extra = fail_run.landmarks.len() > pass_run.landmarks.len();
        let (class, name, sym, file, line, rt, pcoord, fcoord, chosen_coord, pval, fval) =
            if is_extra {
                let f = &fail_run.landmarks[common_len];
                (
                    DivergenceClass::ExtraWrite,
                    f.name.clone(),
                    f.symbol.clone(),
                    f.file.clone(),
                    f.line,
                    f.runtime_kind,
                    None,
                    Some(f.coord.clone()),
                    f.coord.clone(),
                    "<absent>".to_string(),
                    f.args_digest.clone(),
                )
            } else {
                let p = &pass_run.landmarks[common_len];
                (
                    DivergenceClass::MissingWrite,
                    p.name.clone(),
                    p.symbol.clone(),
                    p.file.clone(),
                    p.line,
                    p.runtime_kind,
                    Some(p.coord.clone()),
                    None,
                    p.coord.clone(),
                    p.args_digest.clone(),
                    "<absent>".to_string(),
                )
            };
        alignments.push(LandmarkAlignment {
            seq_pass: if is_extra {
                None
            } else {
                Some(pass_run.landmarks[common_len].seq)
            },
            seq_fail: if is_extra {
                Some(fail_run.landmarks[common_len].seq)
            } else {
                None
            },
            name: name.clone(),
            status: "trailing_mismatch".to_string(),
        });
        let nid = next_node_id;
        dag.nodes.push(CausalNode {
            node_id: nid,
            parent_ids: prev_node_id.into_iter().collect(),
            coord: chosen_coord.clone(),
            runtime_kind: rt,
            symbol: sym,
            file,
            line,
            value_before: pval.clone(),
            value_after: fval.clone(),
            is_divergence_root: true,
            python_locals: Vec::new(),
            filtered_shim_frames: 0,
        });
        if let Some(pid) = prev_node_id {
            dag.edges.push(CausalEdge {
                from_id: pid,
                to_id: nid,
                kind: EdgeKind::ControlDep,
                reason: "trailing landmark mismatch".to_string(),
                coord: chosen_coord,
            });
        }
        return DivergenceReport {
            pass_run_id: pass_run.run_id.clone(),
            fail_run_id: fail_run.run_id.clone(),
            pass_label: pass_run.label.clone(),
            fail_label: fail_run.label.clone(),
            diverged: true,
            divergence_class: class,
            earliest_landmark: name,
            earliest_slot: "<landmark>".to_string(),
            pass_value: pval,
            fail_value: fval,
            pass_coord: pcoord,
            fail_coord: fcoord,
            aligned_prefix_len,
            alignments,
            dag,
        };
    }

    DivergenceReport {
        pass_run_id: pass_run.run_id.clone(),
        fail_run_id: fail_run.run_id.clone(),
        pass_label: pass_run.label.clone(),
        fail_label: fail_run.label.clone(),
        diverged: false,
        divergence_class: DivergenceClass::None,
        earliest_landmark: String::new(),
        earliest_slot: String::new(),
        pass_value: String::new(),
        fail_value: String::new(),
        pass_coord: None,
        fail_coord: None,
        aligned_prefix_len,
        alignments,
        dag,
    }
}
