use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use backsplice_core::{
    CausalEdge, CausalNode, CausalProvenanceDag, DivergenceReport, EdgeKind, PythonLocalVar,
    RunTrace, RuntimeKind, align_and_bisect,
};
use backsplice_cpython::{DecodedPythonFrame, match_libpython_binary, walk_python_frames};
use backsplice_dwarf::{DwarfImage, NativeFrame, classify_runtime};
use backsplice_rsp::{
    MAX_HW_WATCHPOINTS, RecordedWriteEvent, ReplayBackend, StopReason, TranscriptReplayBackend,
    WatchpointMultiplexer, WatchpointSpec,
};
use serde::{Deserialize, Serialize};

use crate::error::{SliceError, SliceResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SliceQuery {
    pub target_addr: u64,
    pub target_len: u32,
    pub max_depth: u32,
    pub max_nodes: usize,
}

impl Default for SliceQuery {
    fn default() -> Self {
        Self {
            target_addr: 0,
            target_len: 8,
            max_depth: 32,
            max_nodes: 256,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnifiedStack {
    pub native_frames: Vec<NativeFrame>,
    pub python_frames: Vec<DecodedPythonFrame>,
    pub filtered_shim_frames: u32,
    pub python_version_hex: Option<u32>,
    pub free_threaded: Option<bool>,
    pub offsets_source: Option<String>,
}

#[derive(Debug, Clone)]
struct WorkItem {
    spec: WatchpointSpec,
    consumer_id: Option<u32>,
    ceiling_event: u64,
    reason: String,
    edge_kind: EdgeKind,
    depth: u32,
}

fn parse_edge_kind(label: &str) -> EdgeKind {
    match label {
        "address_dep" => EdgeKind::AddressDep,
        "control_dep" => EdgeKind::ControlDep,
        "ffi_boundary" => EdgeKind::FfiBoundary,
        "python_binding" => EdgeKind::PythonBinding,
        _ => EdgeKind::Dataflow,
    }
}

pub fn stitch_event_stack(
    backend: &dyn ReplayBackend,
    ev: &RecordedWriteEvent,
) -> SliceResult<UnifiedStack> {
    let mut native_frames = Vec::new();
    if let Some(obj_path) = &ev.dwarf_object_path
        && Path::new(obj_path).exists()
        && let Ok(img) = DwarfImage::from_file(Path::new(obj_path))
        && let Ok(frames) = img.unwind_frames(&ev.registers, backend.address_space(), 32)
    {
        native_frames = frames;
    }

    if native_frames.is_empty() {
        for (idx, hint) in ev.native_frames.iter().enumerate() {
            let rt = if hint.runtime_kind.is_empty() {
                classify_runtime(&hint.symbol, &hint.module, &hint.file)
            } else {
                RuntimeKind::parse_label(&hint.runtime_kind)
            };
            native_frames.push(NativeFrame {
                index: idx,
                ip: if hint.ip != 0 { hint.ip } else { ev.coord.ip },
                cfa: hint.cfa,
                symbol: hint.symbol.clone(),
                file: hint.file.clone(),
                line: hint.line,
                runtime_kind: rt,
                module: hint.module.clone(),
            });
        }
    }

    let mut python_frames = Vec::new();
    let mut filtered_shim_frames = 0u32;
    let mut python_version_hex = None;
    let mut free_threaded = None;
    let mut offsets_source = None;

    if let Some(py_ctx) = &ev.python_context
        && match_libpython_binary(&py_ctx.libpython_name).is_some()
    {
        let walk = walk_python_frames(
            backend.address_space(),
            py_ctx.runtime_addr,
            py_ctx.thread_state_addr,
            py_ctx.python_version_hex as u32,
            64,
        )?;
        filtered_shim_frames = walk.filtered_shim_frames;
        python_version_hex = Some(walk.python_version_hex);
        free_threaded = Some(walk.free_threaded);
        offsets_source = Some(walk.offsets_source);
        python_frames = walk.frames;
    }

    Ok(UnifiedStack {
        native_frames,
        python_frames,
        filtered_shim_frames,
        python_version_hex,
        free_threaded,
        offsets_source,
    })
}

fn collect_python_locals(stack: &UnifiedStack) -> Vec<PythonLocalVar> {
    let mut out = Vec::new();
    for frame in &stack.python_frames {
        for var in &frame.locals {
            out.push(var.clone());
        }
    }
    out
}

pub fn slice_backward(
    backend: &mut dyn ReplayBackend,
    query: &SliceQuery,
    summary: impl Into<String>,
) -> SliceResult<CausalProvenanceDag> {
    if query.target_addr == 0 || query.target_len == 0 {
        return Err(SliceError::InvalidQuery(
            "target_addr and target_len must be non-zero".to_string(),
        ));
    }

    let mut dag = CausalProvenanceDag::new(summary);
    let mut mux = WatchpointMultiplexer::new();
    let mut worklist: Vec<WorkItem> = vec![WorkItem {
        spec: WatchpointSpec::new(query.target_addr, query.target_len),
        consumer_id: None,
        ceiling_event: u64::MAX,
        reason: "slice target".to_string(),
        edge_kind: EdgeKind::Dataflow,
        depth: 0,
    }];
    let mut visited_events: BTreeSet<(u64, u64)> = BTreeSet::new();
    let mut node_by_event: BTreeMap<(u64, u64), u32> = BTreeMap::new();
    let mut next_node_id = 1u32;
    let mut pending_edges: Vec<(u32, u32, EdgeKind, String, backsplice_core::ExecCoord)> =
        Vec::new();

    while !worklist.is_empty() && dag.nodes.len() < query.max_nodes {
        // Select the highest ceiling_event so sibling operands sharing a consumer
        // are always re-checked from that consumer's event (never skipped behind
        // an earlier hit from a previous DR0..DR3 batch).
        let batch_ceiling = worklist
            .iter()
            .map(|item| item.ceiling_event)
            .max()
            .unwrap_or(u64::MAX);

        let mut batch_items: Vec<WorkItem> = Vec::new();
        let mut batch_specs: Vec<WatchpointSpec> = Vec::new();
        let mut remaining: Vec<WorkItem> = Vec::new();

        for item in worklist.drain(..) {
            if item.ceiling_event == batch_ceiling
                && batch_specs.len() < MAX_HW_WATCHPOINTS
                && !batch_specs.contains(&item.spec)
            {
                batch_specs.push(item.spec);
                batch_items.push(item);
            } else {
                remaining.push(item);
            }
        }
        worklist = remaining;

        if batch_specs.is_empty() {
            break;
        }

        if batch_ceiling != u64::MAX {
            backend.seek_event_ceiling(batch_ceiling);
        }

        let outcome = mux.run_pass(backend, &batch_specs)?;
        match outcome.stop {
            StopReason::ReplayLogBegin => {
                dag.hit_replay_begin = true;
                // This batch reached replaylog:begin with no earlier write;
                // continue only if other independent ceiling groups remain.
                continue;
            }
            StopReason::WriteWatchpoint { addr, .. } => {
                let matched_event = backend.last_matched_event().cloned();
                let ev = match matched_event {
                    Some(e) => e,
                    None => {
                        let coord = backend.current_coord();
                        RecordedWriteEvent {
                            coord,
                            registers: backend.read_registers().unwrap_or_default(),
                            symbol: format!("0x{:x}", backend.current_coord().ip),
                            file: String::new(),
                            line: 0,
                            runtime_kind: "unknown".to_string(),
                            value_before: String::new(),
                            value_after: String::new(),
                            is_divergence_root: false,
                            operand_deps: Vec::new(),
                            native_frames: Vec::new(),
                            python_context: None,
                            dwarf_object_path: None,
                        }
                    }
                };

                let ev_key = (ev.coord.rr_event, ev.coord.watched_addr);
                let mut hit_consumer_items = Vec::new();
                let mut unhit_items = Vec::new();
                for item in batch_items {
                    if item.spec.overlaps(addr, ev.coord.watch_len.max(1)) {
                        hit_consumer_items.push(item);
                    } else {
                        unhit_items.push(item);
                    }
                }
                // Only resolve items in the same batch_ceiling whose spec overlaps the hit.
                let mut still_remaining = Vec::new();
                for item in worklist.drain(..) {
                    if item.ceiling_event == batch_ceiling
                        && item.spec.overlaps(addr, ev.coord.watch_len.max(1))
                    {
                        hit_consumer_items.push(item);
                    } else {
                        still_remaining.push(item);
                    }
                }
                still_remaining.extend(unhit_items);
                worklist = still_remaining;

                let node_id = if let Some(&existing) = node_by_event.get(&ev_key) {
                    existing
                } else {
                    let stack = stitch_event_stack(backend, &ev)?;
                    let py_locals = collect_python_locals(&stack);
                    let rt = if !ev.runtime_kind.is_empty() {
                        RuntimeKind::parse_label(&ev.runtime_kind)
                    } else if let Some(first) = stack.native_frames.first() {
                        first.runtime_kind
                    } else if !stack.python_frames.is_empty() {
                        RuntimeKind::Python
                    } else {
                        RuntimeKind::Unknown
                    };

                    let sym = if !ev.symbol.is_empty() {
                        ev.symbol.clone()
                    } else if let Some(f) = stack.native_frames.first() {
                        f.symbol.clone()
                    } else if let Some(pf) = stack.python_frames.first() {
                        pf.name.clone()
                    } else {
                        format!("0x{:x}", ev.coord.ip)
                    };

                    let (file, line) = if !ev.file.is_empty() {
                        (ev.file.clone(), ev.line)
                    } else if let Some(f) = stack.native_frames.first() {
                        (f.file.clone(), f.line)
                    } else if let Some(pf) = stack.python_frames.first() {
                        (pf.filename.clone(), pf.firstlineno)
                    } else {
                        (String::new(), 0)
                    };

                    let nid = next_node_id;
                    next_node_id += 1;
                    node_by_event.insert(ev_key, nid);
                    dag.nodes.push(CausalNode {
                        node_id: nid,
                        parent_ids: Vec::new(),
                        coord: ev.coord.clone(),
                        runtime_kind: rt,
                        symbol: sym,
                        file,
                        line,
                        value_before: if !ev.value_before.is_empty() {
                            ev.value_before.clone()
                        } else {
                            ev.coord.format_before_hex()
                        },
                        value_after: if !ev.value_after.is_empty() {
                            ev.value_after.clone()
                        } else {
                            ev.coord.format_after_hex()
                        },
                        is_divergence_root: ev.is_divergence_root,
                        python_locals: py_locals,
                        filtered_shim_frames: stack.filtered_shim_frames,
                    });
                    nid
                };

                let mut max_hit_depth = 0u32;
                for item in hit_consumer_items {
                    if item.depth > max_hit_depth {
                        max_hit_depth = item.depth;
                    }
                    if let Some(cid) = item.consumer_id
                        && cid != node_id
                    {
                        pending_edges.push((
                            node_id,
                            cid,
                            item.edge_kind,
                            item.reason,
                            ev.coord.clone(),
                        ));
                    }
                }

                if visited_events.insert(ev_key) && max_hit_depth < query.max_depth {
                    for dep in &ev.operand_deps {
                        if dep.addr != 0 && dep.len > 0 {
                            worklist.push(WorkItem {
                                spec: WatchpointSpec::new(dep.addr, dep.len),
                                consumer_id: Some(node_id),
                                ceiling_event: ev.coord.rr_event,
                                reason: dep.reason.clone(),
                                edge_kind: parse_edge_kind(&dep.edge_kind),
                                depth: max_hit_depth + 1,
                            });
                        }
                    }
                }
            }
            _ => break,
        }
    }

    // Wire parent_ids and CausalEdge entries without duplicates.
    let mut node_index: BTreeMap<u32, usize> = BTreeMap::new();
    for (idx, n) in dag.nodes.iter().enumerate() {
        node_index.insert(n.node_id, idx);
    }
    let mut seen_edges: BTreeSet<(u32, u32)> = BTreeSet::new();
    for (from_id, to_id, kind, reason, coord) in pending_edges {
        if seen_edges.insert((from_id, to_id)) {
            if let Some(&idx) = node_index.get(&to_id)
                && !dag.nodes[idx].parent_ids.contains(&from_id)
            {
                dag.nodes[idx].parent_ids.push(from_id);
            }
            dag.edges.push(CausalEdge {
                from_id,
                to_id,
                kind,
                reason,
                coord,
            });
        }
    }

    // Sort nodes chronologically (earliest event first) for readable provenance DAG.
    dag.nodes.sort_by_key(|n| (n.coord.rr_event, n.node_id));
    dag.watchpoint_passes = mux.total_passes();
    dag.max_concurrent_watchpoints = mux.max_observed_concurrent();

    // Verify all INV-01 invariants before returning.
    dag.validate()?;
    Ok(dag)
}

pub fn slice_transcript_file(
    path: &Path,
    target_addr: Option<u64>,
    target_len: Option<u32>,
    max_depth: u32,
) -> SliceResult<CausalProvenanceDag> {
    let mut backend = TranscriptReplayBackend::from_file(path)?;
    let addr = target_addr.unwrap_or(backend.transcript().target_addr);
    let len = target_len.unwrap_or(backend.transcript().target_len);
    let summary = format!(
        "{}: {}",
        backend.transcript().trace_id,
        backend.transcript().description
    );
    let query = SliceQuery {
        target_addr: addr,
        target_len: len,
        max_depth,
        max_nodes: 256,
    };
    slice_backward(&mut backend, &query, summary)
}

pub fn inspect_transcript_event(
    path: &Path,
    event_filter: Option<u64>,
) -> SliceResult<Vec<(u64, String, UnifiedStack)>> {
    let backend = TranscriptReplayBackend::from_file(path)?;
    let mut results = Vec::new();
    for ev in &backend.transcript().events {
        if let Some(target_ev) = event_filter
            && ev.coord.rr_event != target_ev
        {
            continue;
        }
        let stack = stitch_event_stack(&backend, ev)?;
        results.push((ev.coord.rr_event, ev.symbol.clone(), stack));
    }
    Ok(results)
}

pub fn diff_run_files(pass_path: &Path, fail_path: &Path) -> SliceResult<DivergenceReport> {
    let pass_raw = std::fs::read_to_string(pass_path)?;
    let fail_raw = std::fs::read_to_string(fail_path)?;
    let pass_trace: RunTrace = serde_json::from_str(&pass_raw)?;
    let fail_trace: RunTrace = serde_json::from_str(&fail_raw)?;
    let report = align_and_bisect(&pass_trace, &fail_trace);
    report.dag.validate()?;
    Ok(report)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiteFixtureManifest {
    pub id: String,
    pub title: String,
    pub bug_class: String,
    pub mode: String,
    pub description: String,
    #[serde(default)]
    pub transcript: Option<String>,
    #[serde(default)]
    pub pass_trace: Option<String>,
    #[serde(default)]
    pub fail_trace: Option<String>,
    #[serde(default)]
    pub expected_root_event: Option<u64>,
    #[serde(default)]
    pub expected_root_slot: Option<String>,
    #[serde(default)]
    pub expected_filtered_shims: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixtureAuditResult {
    pub id: String,
    pub title: String,
    pub mode: String,
    pub passed: bool,
    pub nodes: usize,
    pub watchpoint_passes: u32,
    pub max_concurrent_watchpoints: u32,
    pub filtered_shim_frames: u32,
    pub root_event: Option<u64>,
    pub root_slot: Option<String>,
    pub detail: String,
}

pub fn list_fixture_manifests(
    suite_dir: &Path,
) -> SliceResult<Vec<(String, SuiteFixtureManifest)>> {
    let mut out = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(suite_dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let manifest_path = entry.path().join("manifest.json");
        if manifest_path.exists() {
            let raw = std::fs::read_to_string(&manifest_path)?;
            let manifest: SuiteFixtureManifest = serde_json::from_str(&raw)?;
            out.push((entry.path().display().to_string(), manifest));
        }
    }
    Ok(out)
}

pub fn audit_fixture_suite(suite_dir: &Path) -> SliceResult<Vec<FixtureAuditResult>> {
    let manifests = list_fixture_manifests(suite_dir)?;
    let mut results = Vec::new();
    for (dir_str, manifest) in manifests {
        let dir = Path::new(&dir_str);
        match manifest.mode.as_str() {
            "slice" => {
                let rel = manifest.transcript.as_deref().unwrap_or("trace.json");
                let dag = slice_transcript_file(&dir.join(rel), None, None, 32)?;
                let root_ev = dag.divergence_roots().first().map(|n| n.coord.rr_event);
                let total_shims: u32 = dag
                    .nodes
                    .iter()
                    .map(|n| n.filtered_shim_frames)
                    .max()
                    .unwrap_or(0);
                let ev_ok = manifest.expected_root_event.is_none()
                    || root_ev == manifest.expected_root_event;
                let shims_ok = manifest.expected_filtered_shims.is_none()
                    || total_shims >= manifest.expected_filtered_shims.unwrap_or(0);
                let wp_ok = dag.max_concurrent_watchpoints <= MAX_HW_WATCHPOINTS as u32;
                let passed = ev_ok && shims_ok && wp_ok && !dag.nodes.is_empty();
                results.push(FixtureAuditResult {
                    id: manifest.id,
                    title: manifest.title,
                    mode: manifest.mode,
                    passed,
                    nodes: dag.nodes.len(),
                    watchpoint_passes: dag.watchpoint_passes,
                    max_concurrent_watchpoints: dag.max_concurrent_watchpoints,
                    filtered_shim_frames: total_shims,
                    root_event: root_ev,
                    root_slot: None,
                    detail: format!(
                        "root_ev={root_ev:?} expected={:?} shims={total_shims} max_wp={}",
                        manifest.expected_root_event, dag.max_concurrent_watchpoints
                    ),
                });
            }
            "diff" => {
                let p_rel = manifest.pass_trace.as_deref().unwrap_or("pass.json");
                let f_rel = manifest.fail_trace.as_deref().unwrap_or("fail.json");
                let report = diff_run_files(&dir.join(p_rel), &dir.join(f_rel))?;
                let root_ev = report.fail_coord.as_ref().map(|c| c.rr_event);
                let slot_ok = manifest.expected_root_slot.is_none()
                    || manifest.expected_root_slot.as_deref()
                        == Some(report.earliest_slot.as_str());
                let ev_ok = manifest.expected_root_event.is_none()
                    || root_ev == manifest.expected_root_event;
                let passed = report.diverged && slot_ok && ev_ok;
                results.push(FixtureAuditResult {
                    id: manifest.id,
                    title: manifest.title,
                    mode: manifest.mode,
                    passed,
                    nodes: report.dag.nodes.len(),
                    watchpoint_passes: 0,
                    max_concurrent_watchpoints: 0,
                    filtered_shim_frames: 0,
                    root_event: root_ev,
                    root_slot: Some(report.earliest_slot.clone()),
                    detail: format!(
                        "class={:?} slot={} pass={} fail={}",
                        report.divergence_class,
                        report.earliest_slot,
                        report.pass_value,
                        report.fail_value
                    ),
                });
            }
            other => {
                results.push(FixtureAuditResult {
                    id: manifest.id,
                    title: manifest.title,
                    mode: other.to_string(),
                    passed: false,
                    nodes: 0,
                    watchpoint_passes: 0,
                    max_concurrent_watchpoints: 0,
                    filtered_shim_frames: 0,
                    root_event: None,
                    root_slot: None,
                    detail: format!("unknown fixture mode '{other}'"),
                });
            }
        }
    }
    Ok(results)
}
