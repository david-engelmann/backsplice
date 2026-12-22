import { useMemo } from "react";
import { CausalProvenanceDag, CausalNode, RUNTIME_COLORS, RUNTIME_LABELS } from "../types";

export interface NodeLayout {
  node: CausalNode;
  x: number;
  y: number;
  layer: number;
}

export function computeLayeredLayout(dag: CausalProvenanceDag): {
  layouts: NodeLayout[];
  width: number;
  height: number;
} {
  const byId = new Map<number, CausalNode>();
  for (const n of dag.nodes) {
    byId.set(n.node_id, n);
  }

  const memo = new Map<number, number>();
  const visiting = new Set<number>();

  function depthOf(id: number): number {
    if (memo.has(id)) return memo.get(id)!;
    if (visiting.has(id)) return 0;
    visiting.add(id);
    const node = byId.get(id);
    let d = 0;
    if (node && node.parent_ids.length > 0) {
      d = 1 + Math.max(...node.parent_ids.map((pid) => depthOf(pid)));
    }
    visiting.delete(id);
    memo.set(id, d);
    return d;
  }

  const layers = new Map<number, CausalNode[]>();
  for (const n of dag.nodes) {
    const l = depthOf(n.node_id);
    const arr = layers.get(l) ?? [];
    arr.push(n);
    layers.set(l, arr);
  }

  const nodeW = 248;
  const nodeH = 92;
  const gapX = 56;
  const gapY = 66;
  const padX = 48;
  const padY = 44;

  const sortedLayerKeys = [...layers.keys()].sort((a, b) => a - b);
  let maxCols = 1;
  for (const k of sortedLayerKeys) {
    maxCols = Math.max(maxCols, (layers.get(k) ?? []).length);
  }

  const totalW = Math.max(760, padX * 2 + maxCols * nodeW + (maxCols - 1) * gapX);
  const totalH = Math.max(
    420,
    padY * 2 + sortedLayerKeys.length * nodeH + Math.max(0, sortedLayerKeys.length - 1) * gapY
  );

  const layouts: NodeLayout[] = [];
  for (const k of sortedLayerKeys) {
    const row = (layers.get(k) ?? []).slice().sort((a, b) => a.coord.rr_event - b.coord.rr_event);
    const rowW = row.length * nodeW + (row.length - 1) * gapX;
    const startX = (totalW - rowW) / 2;
    row.forEach((node, idx) => {
      layouts.push({
        node,
        x: startX + idx * (nodeW + gapX),
        y: padY + k * (nodeH + gapY),
        layer: k
      });
    });
  }

  return { layouts, width: totalW, height: totalH };
}

interface DagCanvasProps {
  dag: CausalProvenanceDag;
  selectedNodeId: number | null;
  onSelect: (id: number) => void;
  zoom: number;
  activeRuntimeFilter: string;
}

export function DagCanvas({
  dag,
  selectedNodeId,
  onSelect,
  zoom,
  activeRuntimeFilter
}: DagCanvasProps) {
  const { layouts, width, height } = useMemo(() => computeLayeredLayout(dag), [dag]);
  const posById = useMemo(() => {
    const map = new Map<number, NodeLayout>();
    for (const l of layouts) map.set(l.node.node_id, l);
    return map;
  }, [layouts]);

  const edgePairs = useMemo(() => {
    const seen = new Set<string>();
    const out: { from: number; to: number; reason: string; kind: string }[] = [];
    for (const e of dag.edges) {
      const k = `${e.from_id}->${e.to_id}`;
      if (!seen.has(k)) {
        seen.add(k);
        out.push({ from: e.from_id, to: e.to_id, reason: e.reason, kind: e.kind });
      }
    }
    for (const n of dag.nodes) {
      for (const pid of n.parent_ids) {
        const k = `${pid}->${n.node_id}`;
        if (!seen.has(k)) {
          seen.add(k);
          out.push({ from: pid, to: n.node_id, reason: "", kind: "dataflow" });
        }
      }
    }
    return out;
  }, [dag]);

  const nodeW = 248;
  const nodeH = 92;

  return (
    <div className="dag-scroll">
      <svg
        className="dag-svg"
        viewBox={`0 0 ${width} ${height}`}
        style={{ width: `${width * zoom}px`, height: `${height * zoom}px` }}
        role="img"
        aria-label={`Causal provenance DAG with ${dag.nodes.length} nodes`}
      >
        <defs>
          <marker
            id="arrow-head"
            viewBox="0 0 10 10"
            refX="9"
            refY="5"
            markerWidth="7"
            markerHeight="7"
            orient="auto-start-reverse"
          >
            <path d="M 0 0 L 10 5 L 0 10 z" fill="#64748b" />
          </marker>
          <filter id="root-glow" x="-30%" y="-30%" width="160%" height="160%">
            <feDropShadow dx="0" dy="0" stdDeviation="6" floodColor="#f59e0b" floodOpacity="0.45" />
          </filter>
        </defs>

        {edgePairs.map((edge) => {
          const from = posById.get(edge.from);
          const to = posById.get(edge.to);
          if (!from || !to) return null;
          const x1 = from.x + nodeW / 2;
          const y1 = from.y + nodeH;
          const x2 = to.x + nodeW / 2;
          const y2 = to.y;
          const midY = (y1 + y2) / 2;
          const path = `M ${x1} ${y1} C ${x1} ${midY}, ${x2} ${midY}, ${x2} ${y2 - 2}`;
          const labelX = (x1 + x2) / 2;
          const labelY = midY - 4;
          return (
            <g key={`${edge.from}-${edge.to}`}>
              <path
                d={path}
                fill="none"
                stroke="#475569"
                strokeWidth="1.75"
                markerEnd="url(#arrow-head)"
              />
              {edge.reason && edgePairs.length <= 8 && (
                <text x={labelX} y={labelY} textAnchor="middle" className="edge-label">
                  {edge.reason.length > 48 ? edge.reason.slice(0, 47) + "..." : edge.reason}
                </text>
              )}
            </g>
          );
        })}

        {layouts.map((item) => {
          const { node, x, y } = item;
          const color = RUNTIME_COLORS[node.runtime_kind] ?? "#94a3b8";
          const isSelected = node.node_id === selectedNodeId;
          const dimmed =
            activeRuntimeFilter !== "all" && node.runtime_kind !== activeRuntimeFilter;
          const stroke = node.is_divergence_root
            ? "#f59e0b"
            : isSelected
              ? "#e2e8f0"
              : color;
          return (
            <g
              key={node.node_id}
              className="dag-node"
              transform={`translate(${x}, ${y})`}
              opacity={dimmed ? 0.25 : 1}
              filter={node.is_divergence_root ? "url(#root-glow)" : undefined}
              onClick={() => onSelect(node.node_id)}
              style={{ cursor: "pointer" }}
            >
              <rect
                width={nodeW}
                height={nodeH}
                rx="10"
                fill={isSelected ? "#1b2636" : "#111824"}
                stroke={stroke}
                strokeWidth={node.is_divergence_root || isSelected ? 2.5 : 1.5}
              />
              <rect x="0" y="0" width="6" height={nodeH} rx="3" fill={color} />
              <text x="16" y="21" className="node-runtime" fill={color}>
                {RUNTIME_LABELS[node.runtime_kind]}
              </text>
              <text x={nodeW - 12} y="21" textAnchor="end" className="node-ev">
                ev={node.coord.rr_event}
              </text>
              <text x="16" y="43" className="node-sym">
                {node.symbol.length > 26 ? node.symbol.slice(0, 25) + "..." : node.symbol}
              </text>
              <text x="16" y="61" className="node-file">
                {node.file.split("/").slice(-1)[0]}:{node.line}
              </text>
              <text x="16" y="80" className="node-val">
                {node.value_before} {"->"} {node.value_after}
              </text>
              {node.is_divergence_root && (
                <g transform={`translate(${nodeW - 70}, -11)`}>
                  <rect width="64" height="19" rx="9" fill="#f59e0b" />
                  <text x="32" y="13" textAnchor="middle" className="root-badge">
                    ROOT
                  </text>
                </g>
              )}
            </g>
          );
        })}
      </svg>
    </div>
  );
}
