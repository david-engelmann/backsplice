export type RuntimeKind =
  | "python"
  | "rust_pyo3"
  | "arrow_capsule"
  | "c_cpp"
  | "nanobind"
  | "unknown";

export interface ExecCoord {
  rr_event: number;
  rr_ticks: number;
  tid: number;
  ip: number;
  watched_addr: number;
  watch_len: number;
  before_bytes: string;
  after_bytes: string;
}

export interface PythonLocalVar {
  name: string;
  type_name: string;
  repr: string;
  raw_stackref_hex: string;
  slot_kind: string;
}

export interface CausalNode {
  node_id: number;
  parent_ids: number[];
  coord: ExecCoord;
  runtime_kind: RuntimeKind;
  symbol: string;
  file: string;
  line: number;
  value_before: string;
  value_after: string;
  is_divergence_root: boolean;
  python_locals?: PythonLocalVar[];
  filtered_shim_frames?: number;
}

export interface CausalEdge {
  from_id: number;
  to_id: number;
  kind: string;
  reason: string;
  coord: ExecCoord;
}

export interface CausalProvenanceDag {
  schema_version: string;
  target_summary: string;
  nodes: CausalNode[];
  edges: CausalEdge[];
  hit_replay_begin: boolean;
  watchpoint_passes: number;
  max_concurrent_watchpoints: number;
}

export interface LandmarkAlignment {
  seq_pass: number | null;
  seq_fail: number | null;
  name: string;
  status: string;
}

export interface DivergenceReport {
  pass_run_id: string;
  fail_run_id: string;
  pass_label: string;
  fail_label: string;
  diverged: boolean;
  divergence_class: string;
  earliest_landmark: string;
  earliest_slot: string;
  pass_value: string;
  fail_value: string;
  aligned_prefix_len: number;
  alignments: LandmarkAlignment[];
  dag: CausalProvenanceDag;
}

export interface FixtureBundleEntry {
  id: string;
  title: string;
  bug_class: string;
  mode: "slice" | "diff";
  description: string;
  dag: CausalProvenanceDag;
  diff?: DivergenceReport;
}

export const RUNTIME_COLORS: Record<RuntimeKind, string> = {
  python: "#14b8a6",
  rust_pyo3: "#f97316",
  arrow_capsule: "#6366f1",
  c_cpp: "#10b981",
  nanobind: "#ec4899",
  unknown: "#94a3b8"
};

export const RUNTIME_LABELS: Record<RuntimeKind, string> = {
  python: "Python",
  rust_pyo3: "Rust / PyO3",
  arrow_capsule: "Arrow Capsule",
  c_cpp: "C / C++",
  nanobind: "nanobind",
  unknown: "Unknown"
};
