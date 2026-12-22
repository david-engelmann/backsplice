use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{CoreError, CoreResult};

pub const CAUSAL_DAG_SCHEMA_NAME: &str = "backsplice.causal_dag.v1";

mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&hex::encode(bytes))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        let stripped = s.strip_prefix("0x").unwrap_or(&s);
        hex::decode(stripped).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecCoord {
    pub rr_event: u64,
    pub rr_ticks: u64,
    pub tid: u32,
    pub ip: u64,
    pub watched_addr: u64,
    pub watch_len: u32,
    #[serde(with = "hex_bytes")]
    pub before_bytes: Vec<u8>,
    #[serde(with = "hex_bytes")]
    pub after_bytes: Vec<u8>,
}

impl ExecCoord {
    pub fn validate(&self) -> CoreResult<()> {
        if self.rr_event == 0 && self.rr_ticks == 0 {
            return Err(CoreError::InvalidDag(
                "execution coordinate missing both rr_event and rr_ticks".to_string(),
            ));
        }
        if self.tid == 0 {
            return Err(CoreError::InvalidDag(format!(
                "execution coordinate at event {} has zero tid",
                self.rr_event
            )));
        }
        if self.ip == 0 {
            return Err(CoreError::InvalidDag(format!(
                "execution coordinate at event {} has zero ip",
                self.rr_event
            )));
        }
        if self.watched_addr != 0 && self.watch_len == 0 {
            return Err(CoreError::InvalidDag(format!(
                "execution coordinate at event {} watches 0x{:x} with zero length",
                self.rr_event, self.watched_addr
            )));
        }
        if !self.before_bytes.is_empty() && self.before_bytes.len() != self.watch_len as usize {
            return Err(CoreError::InvalidDag(format!(
                "event {} before_bytes len {} != watch_len {}",
                self.rr_event,
                self.before_bytes.len(),
                self.watch_len
            )));
        }
        if !self.after_bytes.is_empty() && self.after_bytes.len() != self.watch_len as usize {
            return Err(CoreError::InvalidDag(format!(
                "event {} after_bytes len {} != watch_len {}",
                self.rr_event,
                self.after_bytes.len(),
                self.watch_len
            )));
        }
        Ok(())
    }

    pub fn format_before_hex(&self) -> String {
        if self.before_bytes.is_empty() {
            String::new()
        } else {
            format!("0x{}", hex::encode(&self.before_bytes))
        }
    }

    pub fn format_after_hex(&self) -> String {
        if self.after_bytes.is_empty() {
            String::new()
        } else {
            format!("0x{}", hex::encode(&self.after_bytes))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeKind {
    Python,
    RustPyo3,
    ArrowCapsule,
    CCpp,
    Nanobind,
    Unknown,
}

impl RuntimeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Python => "python",
            Self::RustPyo3 => "rust_pyo3",
            Self::ArrowCapsule => "arrow_capsule",
            Self::CCpp => "c_cpp",
            Self::Nanobind => "nanobind",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse_label(s: &str) -> Self {
        match s {
            "python" | "cpython" => Self::Python,
            "rust_pyo3" | "pyo3" | "rust" => Self::RustPyo3,
            "arrow_capsule" | "arrow" | "pycapsule" => Self::ArrowCapsule,
            "c_cpp" | "c" | "cpp" | "c++" => Self::CCpp,
            "nanobind" | "pybind11" => Self::Nanobind,
            _ => Self::Unknown,
        }
    }
}

impl std::fmt::Display for RuntimeKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Dataflow,
    AddressDep,
    ControlDep,
    FfiBoundary,
    PythonBinding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonLocalVar {
    pub name: String,
    pub type_name: String,
    pub repr: String,
    pub raw_stackref_hex: String,
    pub slot_kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CausalNode {
    pub node_id: u32,
    pub parent_ids: Vec<u32>,
    pub coord: ExecCoord,
    pub runtime_kind: RuntimeKind,
    pub symbol: String,
    pub file: String,
    pub line: u32,
    pub value_before: String,
    pub value_after: String,
    pub is_divergence_root: bool,
    #[serde(default)]
    pub python_locals: Vec<PythonLocalVar>,
    #[serde(default)]
    pub filtered_shim_frames: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CausalEdge {
    pub from_id: u32,
    pub to_id: u32,
    pub kind: EdgeKind,
    pub reason: String,
    pub coord: ExecCoord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CausalProvenanceDag {
    pub schema_version: String,
    pub target_summary: String,
    pub nodes: Vec<CausalNode>,
    pub edges: Vec<CausalEdge>,
    #[serde(default)]
    pub hit_replay_begin: bool,
    #[serde(default)]
    pub watchpoint_passes: u32,
    #[serde(default)]
    pub max_concurrent_watchpoints: u32,
}

impl CausalProvenanceDag {
    pub fn new(target_summary: impl Into<String>) -> Self {
        Self {
            schema_version: CAUSAL_DAG_SCHEMA_NAME.to_string(),
            target_summary: target_summary.into(),
            nodes: Vec::new(),
            edges: Vec::new(),
            hit_replay_begin: false,
            watchpoint_passes: 0,
            max_concurrent_watchpoints: 0,
        }
    }

    /// Validates all INV-01 grounding invariants, edge consistency, and acyclicity.
    pub fn validate(&self) -> CoreResult<()> {
        if self.schema_version != CAUSAL_DAG_SCHEMA_NAME {
            return Err(CoreError::InvalidDag(format!(
                "unexpected schema_version '{}', expected '{}'",
                self.schema_version, CAUSAL_DAG_SCHEMA_NAME
            )));
        }

        let mut node_map: BTreeMap<u32, &CausalNode> = BTreeMap::new();
        for node in &self.nodes {
            node.coord.validate()?;
            if node_map.insert(node.node_id, node).is_some() {
                return Err(CoreError::InvalidDag(format!(
                    "duplicate node_id {}",
                    node.node_id
                )));
            }
        }

        for node in &self.nodes {
            let mut seen_parents = BTreeSet::new();
            for &pid in &node.parent_ids {
                if pid == node.node_id {
                    return Err(CoreError::InvalidDag(format!(
                        "node {} lists itself as a parent",
                        node.node_id
                    )));
                }
                if !node_map.contains_key(&pid) {
                    return Err(CoreError::InvalidDag(format!(
                        "node {} references missing parent node {}",
                        node.node_id, pid
                    )));
                }
                if !seen_parents.insert(pid) {
                    return Err(CoreError::InvalidDag(format!(
                        "node {} lists duplicate parent node {}",
                        node.node_id, pid
                    )));
                }
            }
        }

        for edge in &self.edges {
            edge.coord.validate()?;
            if edge.from_id == edge.to_id {
                return Err(CoreError::InvalidDag(format!(
                    "self-loop edge on node {}",
                    edge.from_id
                )));
            }
            if !node_map.contains_key(&edge.from_id) || !node_map.contains_key(&edge.to_id) {
                return Err(CoreError::InvalidDag(format!(
                    "edge {} -> {} references missing node",
                    edge.from_id, edge.to_id
                )));
            }
        }

        // Check acyclicity via topological sort on parent -> child edges.
        let _ = self.topological_order()?;
        Ok(())
    }

    pub fn topological_order(&self) -> CoreResult<Vec<u32>> {
        let mut indegree: BTreeMap<u32, usize> = BTreeMap::new();
        let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for node in &self.nodes {
            indegree.entry(node.node_id).or_insert(0);
            children.entry(node.node_id).or_default();
        }
        let mut unique_edges: BTreeSet<(u32, u32)> = BTreeSet::new();
        for node in &self.nodes {
            for &pid in &node.parent_ids {
                if unique_edges.insert((pid, node.node_id)) {
                    children.entry(pid).or_default().push(node.node_id);
                    *indegree.entry(node.node_id).or_insert(0) += 1;
                }
            }
        }
        for edge in &self.edges {
            if unique_edges.insert((edge.from_id, edge.to_id)) {
                children.entry(edge.from_id).or_default().push(edge.to_id);
                *indegree.entry(edge.to_id).or_insert(0) += 1;
            }
        }

        let mut queue: VecDeque<u32> = indegree
            .iter()
            .filter_map(|(&id, &deg)| if deg == 0 { Some(id) } else { None })
            .collect();
        let mut order = Vec::with_capacity(self.nodes.len());
        while let Some(u) = queue.pop_front() {
            order.push(u);
            if let Some(nexts) = children.get(&u) {
                for &v in nexts {
                    if let Some(deg) = indegree.get_mut(&v) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push_back(v);
                        }
                    }
                }
            }
        }
        if order.len() != self.nodes.len() {
            return Err(CoreError::InvalidDag(
                "cycle detected in causal provenance DAG".to_string(),
            ));
        }
        Ok(order)
    }

    pub fn divergence_roots(&self) -> Vec<&CausalNode> {
        self.nodes.iter().filter(|n| n.is_divergence_root).collect()
    }

    pub fn sha256_digest(&self) -> CoreResult<String> {
        let canonical = serde_json::to_vec(self)?;
        let digest = Sha256::digest(&canonical);
        Ok(hex::encode(digest))
    }

    pub fn to_mermaid(&self) -> String {
        let mut out = String::from("flowchart TD\n");
        for node in &self.nodes {
            let safe_sym = node.symbol.replace('"', "'");
            let safe_file = node.file.replace('"', "'");
            let badge = if node.is_divergence_root {
                " [DIVERGENCE ROOT]"
            } else {
                ""
            };
            out.push_str(&format!(
                "  n{}[\"{} ({})\\n{}:{}\\nev={} ticks={}{}\"]\n",
                node.node_id,
                safe_sym,
                node.runtime_kind.as_str(),
                safe_file,
                node.line,
                node.coord.rr_event,
                node.coord.rr_ticks,
                badge
            ));
        }
        let mut seen = BTreeSet::new();
        for edge in &self.edges {
            if seen.insert((edge.from_id, edge.to_id)) {
                let label = edge.reason.replace('"', "'");
                out.push_str(&format!(
                    "  n{} -->|\"{}\"| n{}\n",
                    edge.from_id, label, edge.to_id
                ));
            }
        }
        for node in &self.nodes {
            for &pid in &node.parent_ids {
                if seen.insert((pid, node.node_id)) {
                    out.push_str(&format!("  n{} --> n{}\n", pid, node.node_id));
                }
            }
        }
        out
    }

    pub fn to_dot(&self) -> String {
        let mut out = String::from("digraph backsplice_causal_dag {\n  rankdir=TB;\n");
        for node in &self.nodes {
            let safe_sym = node.symbol.replace('"', "'");
            let color = match node.runtime_kind {
                RuntimeKind::Python => "#14b8a6",
                RuntimeKind::RustPyo3 => "#f97316",
                RuntimeKind::ArrowCapsule => "#6366f1",
                RuntimeKind::CCpp => "#10b981",
                RuntimeKind::Nanobind => "#ec4899",
                RuntimeKind::Unknown => "#94a3b8",
            };
            let penwidth = if node.is_divergence_root { 3 } else { 1 };
            out.push_str(&format!(
                "  n{} [label=\"{}\\n{}:{}\\nev={}\", shape=box, color=\"{}\", penwidth={}];\n",
                node.node_id, safe_sym, node.file, node.line, node.coord.rr_event, color, penwidth
            ));
        }
        for edge in &self.edges {
            let label = edge.reason.replace('"', "'");
            out.push_str(&format!(
                "  n{} -> n{} [label=\"{}\"];\n",
                edge.from_id, edge.to_id, label
            ));
        }
        out.push_str("}\n");
        out
    }
}
