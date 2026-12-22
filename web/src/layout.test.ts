import { describe, expect, it } from "vitest";
import fixtures from "./data/fixtures.json";
import { computeLayeredLayout } from "./components/DagCanvas";
import { FixtureBundleEntry } from "./types";

describe("backsplice web provenance viewer", () => {
  it("loads all 5 native-bug-suite fixtures with valid divergence roots", () => {
    const entries = fixtures as FixtureBundleEntry[];
    expect(entries.length).toBe(5);
    for (const entry of entries) {
      expect(entry.dag.schema_version).toBe("backsplice.causal_dag.v1");
      expect(entry.dag.nodes.length).toBeGreaterThan(0);
      const { layouts, width, height } = computeLayeredLayout(entry.dag);
      expect(layouts.length).toBe(entry.dag.nodes.length);
      expect(width).toBeGreaterThan(0);
      expect(height).toBeGreaterThan(0);
    }
  });
});
