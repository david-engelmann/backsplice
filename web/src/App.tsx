import { useRef, useState } from "react";
import fixturesData from "./data/fixtures.json";
import { DagCanvas } from "./components/DagCanvas";
import {
  CausalProvenanceDag,
  FixtureBundleEntry,
  RUNTIME_COLORS,
  RUNTIME_LABELS,
  RuntimeKind
} from "./types";

const FIXTURES = fixturesData as FixtureBundleEntry[];

export function App() {
  const [fixtures, setFixtures] = useState<FixtureBundleEntry[]>(FIXTURES);
  const [activeId, setActiveId] = useState<string>(FIXTURES[0]?.id ?? "");
  const [viewMode, setViewMode] = useState<"dag" | "diff">("dag");
  const [zoom, setZoom] = useState<number>(1.0);
  const [runtimeFilter, setRuntimeFilter] = useState<string>("all");
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const active = fixtures.find((f) => f.id === activeId) ?? fixtures[0];
  const rootNode =
    active?.dag.nodes.find((n) => n.is_divergence_root) ?? active?.dag.nodes[0] ?? null;
  const [selectedNodeId, setSelectedNodeId] = useState<number | null>(
    rootNode?.node_id ?? null
  );

  const selectedNode =
    active?.dag.nodes.find((n) => n.node_id === selectedNodeId) ?? rootNode;

  function selectFixture(entry: FixtureBundleEntry) {
    setActiveId(entry.id);
    const root = entry.dag.nodes.find((n) => n.is_divergence_root) ?? entry.dag.nodes[0];
    setSelectedNodeId(root?.node_id ?? null);
    setViewMode(entry.mode === "diff" ? "diff" : "dag");
    setRuntimeFilter("all");
  }

  function handleUploadJson(file: File) {
    file.text().then((text) => {
      const parsed = JSON.parse(text) as CausalProvenanceDag;
      if (!parsed.nodes || !Array.isArray(parsed.nodes)) {
        return;
      }
      const entry: FixtureBundleEntry = {
        id: `upload_${Date.now()}`,
        title: file.name,
        bug_class: "uploaded",
        mode: "slice",
        description: parsed.target_summary ?? "Uploaded CausalProvenanceDag JSON",
        dag: parsed
      };
      setFixtures((prev) => [entry, ...prev]);
      selectFixture(entry);
    });
  }

  function exportMermaid() {
    if (!active) return;
    const lines = ["flowchart TD"];
    for (const n of active.dag.nodes) {
      lines.push(`  n${n.node_id}["${n.symbol} (${n.runtime_kind}) ev=${n.coord.rr_event}"]`);
    }
    for (const e of active.dag.edges) {
      lines.push(`  n${e.from_id} -->|"${e.reason}"| n${e.to_id}`);
    }
    const blob = new Blob([lines.join("\n") + "\n"], { type: "text/plain" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${active.id}.mmd`;
    a.click();
    URL.revokeObjectURL(url);
  }

  const runtimeKindsPresent: RuntimeKind[] = active
    ? ([...new Set(active.dag.nodes.map((n) => n.runtime_kind))] as RuntimeKind[])
    : [];

  return (
    <div className="app-shell">
      <header className="topbar">
        <div className="brand">
          <div className="brand-mark">BS</div>
          <h1>backsplice</h1>
          <span className="pill">v0.1.0</span>
          <span className="pill pill-teal">backsplice.causal_dag.v1</span>
        </div>
        <div className="topbar-meta">
          <span className="pill">
            DR0-DR3 max={active?.dag.max_concurrent_watchpoints ?? 0}/4
          </span>
          <span className="pill">passes={active?.dag.watchpoint_passes ?? 0}</span>
          {active?.dag.hit_replay_begin && (
            <span className="pill pill-amber">T05replaylog:begin</span>
          )}
          <input
            ref={fileInputRef}
            type="file"
            accept=".json"
            style={{ display: "none" }}
            onChange={(ev) => {
              const f = ev.target.files?.[0];
              if (f) handleUploadJson(f);
            }}
          />
          <button className="btn" onClick={() => fileInputRef.current?.click()}>
            Load DAG JSON
          </button>
          <button className="btn" onClick={exportMermaid}>
            Export Mermaid
          </button>
        </div>
      </header>

      <div className="workspace">
        <aside className="sidebar">
          <h2>Native Bug Suite (5)</h2>
          {fixtures.map((f) => (
            <button
              key={f.id}
              className={`fixture-card ${f.id === active?.id ? "active" : ""}`}
              onClick={() => selectFixture(f)}
            >
              <div className="fixture-title">{f.title}</div>
              <div className="fixture-sub">
                <span>{f.bug_class}</span>
                <span>{f.mode === "diff" ? "diff-runs" : `${f.dag.nodes.length} nodes`}</span>
              </div>
            </button>
          ))}
          <div className="section-card" style={{ marginTop: 14, fontSize: 12, color: "var(--muted)" }}>
            Recorded transcript fixtures generated from real CPython 3.14 / 3.14t layouts.
            Live hardware <code>rr</code> replay requires Linux x86 PMU.
          </div>
        </aside>

        <main className="center-pane">
          <div className="toolbar">
            <div className="btn-group">
              <button
                className={`btn ${viewMode === "dag" ? "active" : ""}`}
                onClick={() => setViewMode("dag")}
              >
                Provenance DAG
              </button>
              {active?.diff && (
                <button
                  className={`btn ${viewMode === "diff" ? "active" : ""}`}
                  onClick={() => setViewMode("diff")}
                >
                  Twin-Trace Diff ({active.diff.pass_label} vs {active.diff.fail_label})
                </button>
              )}
              <button
                className={`btn ${runtimeFilter === "all" ? "active" : ""}`}
                onClick={() => setRuntimeFilter("all")}
              >
                All
              </button>
              {runtimeKindsPresent.map((rk) => (
                <button
                  key={rk}
                  className={`btn ${runtimeFilter === rk ? "active" : ""}`}
                  onClick={() => setRuntimeFilter(rk)}
                  style={{ borderColor: runtimeFilter === rk ? RUNTIME_COLORS[rk] : undefined }}
                >
                  {RUNTIME_LABELS[rk]}
                </button>
              ))}
            </div>
            <div className="btn-group">
              <button className="btn" onClick={() => setZoom((z) => Math.max(0.6, z - 0.15))}>
                -
              </button>
              <span className="pill">{Math.round(zoom * 100)}%</span>
              <button className="btn" onClick={() => setZoom((z) => Math.min(1.6, z + 0.15))}>
                +
              </button>
              <button className="btn" onClick={() => setZoom(1.0)}>
                Fit
              </button>
            </div>
          </div>

          {viewMode === "diff" && active?.diff ? (
            <div className="diff-wrap">
              <div className="diff-banner">
                <strong>Earliest Divergence Root:</strong>{" "}
                <code>{active.diff.earliest_landmark}</code> ::{" "}
                <code>{active.diff.earliest_slot}</code> ({active.diff.divergence_class})
                <div style={{ marginTop: 6, fontFamily: "var(--mono)", fontSize: 12 }}>
                  {active.diff.pass_label}: <strong>{active.diff.pass_value}</strong>{" "}
                  {" | "}
                  {active.diff.fail_label}: <strong>{active.diff.fail_value}</strong>
                  {" | "}
                  aligned prefix: {active.diff.aligned_prefix_len} landmarks
                </div>
              </div>
              <div className="section-card">
                <table className="diff-table">
                  <thead>
                    <tr>
                      <th>Pass Seq</th>
                      <th>Fail Seq</th>
                      <th>FFI Landmark</th>
                      <th>Status</th>
                    </tr>
                  </thead>
                  <tbody>
                    {active.diff.alignments.map((a, idx) => (
                      <tr key={idx}>
                        <td>{a.seq_pass ?? "-"}</td>
                        <td>{a.seq_fail ?? "-"}</td>
                        <td>{a.name}</td>
                        <td
                          style={{
                            color: a.status === "aligned" ? "#10b981" : "#fbbf24"
                          }}
                        >
                          {a.status}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              <DagCanvas
                dag={active.dag}
                selectedNodeId={selectedNode?.node_id ?? null}
                onSelect={setSelectedNodeId}
                zoom={zoom}
                activeRuntimeFilter={runtimeFilter}
              />
            </div>
          ) : active ? (
            <DagCanvas
              dag={active.dag}
              selectedNodeId={selectedNode?.node_id ?? null}
              onSelect={setSelectedNodeId}
              zoom={zoom}
              activeRuntimeFilter={runtimeFilter}
            />
          ) : null}
        </main>

        <aside className="inspector">
          <h2>Execution Coordinate Inspector</h2>
          {selectedNode ? (
            <>
              <div className="section-card">
                <div style={{ fontWeight: 700, fontFamily: "var(--mono)", marginBottom: 6 }}>
                  {selectedNode.symbol}
                </div>
                <div className="kv-grid">
                  <span className="kv-key">runtime</span>
                  <span className="kv-val">{RUNTIME_LABELS[selectedNode.runtime_kind]}</span>
                  <span className="kv-key">rr_event</span>
                  <span className="kv-val">{selectedNode.coord.rr_event}</span>
                  <span className="kv-key">rr_ticks</span>
                  <span className="kv-val">{selectedNode.coord.rr_ticks}</span>
                  <span className="kv-key">tid</span>
                  <span className="kv-val">{selectedNode.coord.tid}</span>
                  <span className="kv-key">ip</span>
                  <span className="kv-val">0x{selectedNode.coord.ip.toString(16)}</span>
                  <span className="kv-key">watched_addr</span>
                  <span className="kv-val">
                    0x{selectedNode.coord.watched_addr.toString(16)} ({selectedNode.coord.watch_len}B)
                  </span>
                  <span className="kv-key">before</span>
                  <span className="kv-val">
                    {selectedNode.value_before} (0x{selectedNode.coord.before_bytes})
                  </span>
                  <span className="kv-key">after</span>
                  <span className="kv-val">
                    {selectedNode.value_after} (0x{selectedNode.coord.after_bytes})
                  </span>
                  <span className="kv-key">location</span>
                  <span className="kv-val">
                    {selectedNode.file}:{selectedNode.line}
                  </span>
                  <span className="kv-key">filtered_shims</span>
                  <span className="kv-val">
                    {selectedNode.filtered_shim_frames ?? 0} (owners 3 &amp; 4)
                  </span>
                </div>
              </div>

              {selectedNode.python_locals && selectedNode.python_locals.length > 0 && (
                <div className="section-card">
                  <h2>CPython localsplus (_PyStackRef)</h2>
                  {selectedNode.python_locals.map((loc) => (
                    <div className="local-row" key={loc.name}>
                      <div>
                        <strong>{loc.name}</strong>: {loc.type_name} = {loc.repr}
                      </div>
                      <div style={{ color: "var(--muted)" }}>
                        {loc.slot_kind} ({loc.raw_stackref_hex})
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </>
          ) : (
            <div className="section-card">Select a node to inspect its execution coordinate.</div>
          )}
        </aside>
      </div>
    </div>
  );
}
