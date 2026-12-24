# backsplice

**Stateless cross-runtime dynamic backward dataflow slicing and twin-trace divergence bisection across Python (`3.12..3.14t`), Rust (`PyO3`), Arrow C-Data `PyCapsule`, C, and C++.**

[![CI](https://github.com/david-engelmann/backsplice/actions/workflows/ci.yml/badge.svg)](https://github.com/david-engelmann/backsplice/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/backsplice.svg)](https://crates.io/crates/backsplice)
[![PyPI](https://img.shields.io/pypi/v/backsplice.svg)](https://pypi.org/project/backsplice/)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Version](https://img.shields.io/badge/version-0.1.1-f59e0b.svg)](CHANGELOG.md)
[![Live DAG Viewer](https://img.shields.io/badge/demo-GitHub%20Pages-14b8a6.svg)](https://david-engelmann.github.io/backsplice/)

---

## Why `backsplice`

Existing `rr` MCP bridges wrap stateful human `gdb` commands (`step`, `next`, `continue`) that pollute LLM context and derail reasoning, and they go blind the moment execution crosses the managed-to-native boundary into Rust (`PyO3`), Arrow C-Data `PyCapsule`, C, or C++ (`nanobind` / `pybind11`).

`backsplice` replaces interactive stepping with **one stateless query**:
1. **Cross-Runtime Dynamic Backward Slicing:** Multiplexes at most 4 concurrent x86 `DR0..DR3` `Z2` write-watchpoints per `vCont;bc` pass, evaluates DWARF v5 `DW_OP_*` operand lineage via `gimli 0.34`, and decodes out-of-process CPython `3.12..3.14` and free-threaded `3.14t` `_Py_DebugOffsets` / `_PyStackRef` `localsplus` slots while filtering both `FRAME_OWNED_BY_INTERPRETER = 3` and `FRAME_OWNED_BY_CSTACK = 4` shims.
2. **Twin-Trace Divergence Bisection (`backsplice diff-runs`):** Aligns FFI call landmarks across a passing trace (e.g., `B=1`) and a failing trace (e.g., `B=37`) to pinpoint the *earliest root causal write* where state diverged.
3. **Zero-Copy Arrow Provenance (`backsplice.causal_dag.v1`):** Exports grounded `CausalProvenanceDag` graphs via `PyO3 0.30.1` + `pyo3-arrow 0.21.0` `PyCapsule` and Arrow IPC directly into consumers such as `panegrid` and the React 19 viewer in [`web/`](web/).

---

## Architecture

```mermaid
flowchart LR
    CLI["CLI / MCP / pytest --backsplice-on-fail"] --> SLICE["backsplice-slice"]
    SLICE --> MUX["WatchpointMultiplexer (<= 4 Z2 / vCont;bc)"]
    MUX --> RSP["ReplayBackend (LiveRrBackend | TranscriptReplayBackend)"]
    RSP --> STOP["StopReply (T05 watch | T05replaylog:begin)"]
    STOP --> MEM["AddressSpaceReader"]
    MEM --> DWARF["backsplice-dwarf (gimli 0.34 / object 0.37)"]
    MEM --> CPY["backsplice-cpython (_Py_DebugOffsets / _PyStackRef)"]
    DWARF --> DAG["CausalProvenanceDag (INV-01)"]
    CPY --> DAG
    DAG --> IPC["backsplice.causal_dag.v1 (Arrow IPC / PyCapsule)"]
    IPC --> WEB["React 19 DAG UI (web/)"]
    IPC --> PANE["panegrid"]
```

---

## Provenance DAG Viewer (`web/`)

![backsplice Provenance DAG Viewer](https://raw.githubusercontent.com/david-engelmann/backsplice/main/docs/ui-preview.png)

### Twin-Trace Divergence Bisection (`B=1` vs `B=37`)

![backsplice Twin-Trace Diff Viewer](https://raw.githubusercontent.com/david-engelmann/backsplice/main/docs/ui-diff-preview.png)

Interactive React 19 + TypeScript viewer shipped in [`web/`](web/) and published on [GitHub Pages](https://david-engelmann.github.io/backsplice/):
- Inspects all five `fixtures/native-bug-suite/` DAGs exported directly from the `backsplice` CLI.
- Displays exact `ExecCoord` (`rr_event`, `rr_ticks`, `tid`, `ip`, `watched_addr`, pre/post hex bytes), decoded CPython `_PyStackRef` `localsplus` slots, and filtered shim counts.
- Supports deep-link URLs (`?fixture=bug05_batch_float_divergence&view=diff`), keyboard shortcuts (`1`–`5`), `Copy CLI`, runtime filtering, custom DAG JSON upload, and Mermaid export.

---

## Install

```bash
# Rust CLI & MCP server (crates.io)
cargo install backsplice

# Python package + PyO3/Arrow bindings + pytest plugin (PyPI; 3.12, 3.13, 3.14, free-threaded 3.14t)
pip install backsplice
# or: uv pip install backsplice
```

## Quickstart (Fresh Clone)

```bash
git clone https://github.com/david-engelmann/backsplice.git
cd backsplice
git config core.hooksPath .githooks

# Build Rust CLI + Python extension and install web dependencies
cargo build --bin backsplice
uv sync
pnpm --dir web install --frozen-lockfile

# Verify every invariant, test suite, and build gate
./scripts/verify_gate.sh

# Audit all 5 cross-FFI bugs in fixtures/native-bug-suite/
./target/debug/backsplice audit-suite --dir fixtures/native-bug-suite

# Run twin-trace divergence bisection (B=1 vs B=37 FP32 accumulation drift)
./target/debug/backsplice diff-runs \
  --pass fixtures/native-bug-suite/bug05_batch_float_divergence/pass.json \
  --fail fixtures/native-bug-suite/bug05_batch_float_divergence/fail.json \
  --format text

# Start the stateless stdio MCP server
./target/debug/backsplice mcp
```

Use the `pytest` plugin on failures:

```bash
.venv/bin/pytest --backsplice-on-fail \
  --backsplice-transcript fixtures/native-bug-suite/bug01_silent_nan/trace.json \
  --backsplice-out ./backsplice-artifacts
```

---

## CLI & MCP Reference

### CLI Subcommands (`backsplice`)

| Subcommand | Purpose |
| :--- | :--- |
| `slice --transcript <file> [--addr <hex>] [--format json\|text\|dot\|mermaid\|arrow]` | Run a stateless backward dataflow slice across Python, Rust, Arrow, C, and C++ |
| `diff-runs --pass <file> --fail <file> [--format json\|text\|dot\|mermaid\|arrow]` | Align FFI landmarks and pinpoint the earliest root causal write across twin runs |
| `inspect --transcript <file> [--event <n>] [--format json\|text]` | Unwind stitched DWARF v5 + CPython `3.12..3.14t` frames and `_PyStackRef` slots |
| `export --input <dag.json> --out <dag.arrow> [--stream]` | Convert a `CausalProvenanceDag` JSON file to `backsplice.causal_dag.v1` Arrow IPC |
| `mcp` | Launch the stateless stdio JSON-RPC 2.0 MCP server |
| `audit-suite --dir fixtures/native-bug-suite` | Verify all 5 cross-FFI bug fixtures against ground-truth roots and shim counts |
| `bench --dir fixtures/native-bug-suite [--iterations N] [--json]` | Measure local slicing, bisection, and Arrow IPC encoding latency |
| `check-libpython <path>` | Match shared/static CPython `3.12..3.19t` binary paths and free-threaded flags |

### MCP Tools (Stateless Stdio JSON-RPC 2.0)

| Tool | Description |
| :--- | :--- |
| `backsplice_slice` | Single-query cross-runtime dynamic backward dataflow slice over recorded transcripts |
| `backsplice_diff_runs` | Twin-trace causal divergence bisection (`pass_path` vs `fail_path`) |
| `backsplice_inspect_stack` | Unified DWARF v5 + CPython `3.12..3.14t` frame and `localsplus` inspector |
| `backsplice_export_arrow` | Export `backsplice.causal_dag.v1` Arrow IPC file or base64 stream |
| `backsplice_list_fixtures` | Enumerate cross-FFI bug fixtures in `fixtures/native-bug-suite/` |

---

## Feature & Validation Status

| Capability | Status | Notes |
| :--- | :--- | :--- |
| `CausalProvenanceDag` & `INV-01` grounding validation | Implemented & tested | `backsplice-core` rejects missing coords, bad byte lengths, cycles, and dangling parents |
| `backsplice.causal_dag.v1` Arrow IPC & `PyO3 0.30.1` + `pyo3-arrow 0.21.0` `PyCapsule` | Implemented & tested | Verified zero-copy roundtrip to `pyarrow` with exact schema match |
| DWARF v5 unwinding, `.debug_line`, `DW_OP_*` eval (`gimli 0.34`, `object 0.37`) | Implemented & tested | Verified against in-memory ELF64 DWARF v5 objects |
| Out-of-process CPython `3.12..3.14` & free-threaded `3.14t` decoding | Implemented & tested | Real CPython 3.14.3 headers verified (`"xdebugpy"`, `Py_INT_TAG = 3`, owners `3` & `4` filtered); `backsplice-py` declares `#[pymodule(gil_used = false)]` and passes all 11 pytest checks on `3.14.3+freethreaded` |
| DR0–DR3 `Z2`/`z2` watchpoint multiplexing (`<= 4`), `vCont;bc`, `T05replaylog:begin;`, `qRcmd` | Implemented & tested | Verified via `TranscriptReplayBackend` wire-log audit, 5-operand fanout, 100-graph randomized stress test, and Linux TCP loopback RSP test |
| Twin-trace divergence bisection (`backsplice diff-runs`) | Implemented & tested | Isolates earliest root write (`accum_sum`) on `B=1` vs `B=37` FP32 drift + 100-case randomized stress test |
| `fixtures/native-bug-suite/` (5 cross-FFI bugs) | Implemented & tested | 5/5 pass `backsplice audit-suite` and Python pytest checks |
| Stateless stdio MCP server & `pytest --backsplice-on-fail` | Implemented & tested | Zero stateful `gdb_step`/`next` tools |
| React 19 Provenance DAG UI (`web/`) | Implemented & tested | Built with Vite + Vitest; loads real CLI-exported DAGs |
| Live Linux `rr` RSP capture (`LiveRrBackend`) | Loopback-tested, **pending x86 Linux PMU validation** | `#[cfg(target_os = "linux")]` TCP client tested end-to-end against loopback RSP mock in Linux CI (`qRcmd`, `Z2`/`z2`, `vCont;bc`, `m`, `g`); real PMU capture remains pending x86-64 Linux host |
| Cross-repo live wheel unwind (`chronicle-impact`, `trammel`) | Local schema-matched tests | Self-contained Arrow C-Data capsule audits in `tests/test_pyo3_arrow.py`; Wave 2 wires live sibling wheels |
| H100 / A10 GPU validation & LLM agent token-cost study | **Pending Databricks / Linux `rr` validation** | No GPU or comparative agent token-burn numbers are fabricated or projected |

---

## Measured Local Benchmarks

Measured directly via `./target/release/backsplice bench --dir fixtures/native-bug-suite --iterations 1000 --json` (each iteration reads the JSON transcript from disk, executes the full backward slice or twin-trace bisection, validates `CausalProvenanceDag`, and encodes the `backsplice.causal_dag.v1` Arrow IPC stream).

**Hardware & Build:** Apple M3 Max (16 CPU cores, 128 GiB RAM), macOS 14.6, **`target/release/backsplice`** (6.1 MB optimized binary, 1,000 iterations per fixture), no NVIDIA GPU.

| Fixture | Mode | Nodes | Watchpoint Passes | Arrow IPC Stream (B) | Mean Latency (µs, release) |
| :--- | :--- | ---: | ---: | ---: | ---: |
| `bug01_silent_nan` | `slice` | 3 | 3 | 2,888 | 289.81 |
| `bug02_pycapsule_uaf` | `slice` | 3 | 3 | 2,952 | 290.21 |
| `bug03_gil_atomic_race` | `slice` | 2 | 2 | 2,888 | 251.60 |
| `bug04_stride_panic` | `slice` | 6 | 6 | 3,080 | 285.19 |
| `bug05_batch_float_divergence` | `diff` | 3 | 0 | 2,952 | 208.16 |

> GPU/Triton H100/A10 figures and live LLM agent pass@1 studies are **pending Databricks / live x86 Linux `rr` validation** and are intentionally omitted here.

### Deterministic Offline MCP vs. Scripted `gdb`/`rr` Comparison

Measured via `python3 scripts/eval_agent_efficiency.py --markdown` against the real `backsplice mcp` stdio binary on `fixtures/native-bug-suite/`. Estimated tokens use `ceil(bytes / 4)`. Because `backsplice` returns escaped JSON inside `content[0].text` with full `ExecCoord` hex bytes, `python_locals`, and `edges`, its single-response byte size is larger than a raw `gdb` summary, while collapsing **13–27 sequential interactive turns** into **1 stateless call** (**75.0%–88.5% less cumulative multi-turn context replay** under standard quadratic prefix re-sending $\sum_{t=1}^{K} \text{prefix}_t$).

| Fixture | Mode | MCP Calls | MCP Wire B (est. tok) | Scripted `gdb`/`rr` Cmds | Single-Pass `gdb` B | Multi-Turn Replay B (est. tok) | Replay Reduction | Root |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | :---: |
| `bug01_silent_nan` | `slice` | 1 | 4538 (1135) | 17 | 2417 | 21633 (5409) | 79.0% | yes |
| `bug02_pycapsule_uaf` | `slice` | 1 | 4225 (1057) | 15 | 2113 | 16872 (4218) | 75.0% | yes |
| `bug03_gil_atomic_race` | `slice` | 1 | 3484 (871) | 13 | 2045 | 14055 (3514) | 75.2% | yes |
| `bug04_stride_panic` | `slice` | 1 | 7571 (1893) | 27 | 3670 | 50693 (12674) | 85.1% | yes |
| `bug05_batch_float_divergence` | `diff` | 1 | 5333 (1334) | 26 | 3528 | 46494 (11624) | 88.5% | yes |

> This table is a **deterministic offline wire-payload comparison** over recorded fixtures — NOT a live LLM pass@1 benchmark.

---

## Documentation

- [CONTRACT.md](CONTRACT.md) — Hard invariants `INV-01` through `INV-05`
- [docs/INVARIANTS.md](docs/INVARIANTS.md) — Invariant-to-test verification matrix
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — Crate layout, RSP protocol, CPython & Arrow design
- [docs/THEORY.md](docs/THEORY.md) — Formal provenance model, multiplexing bound, and limitations
- [docs/REPRODUCIBILITY.md](docs/REPRODUCIBILITY.md) — Toolchain pins, fresh-clone commands, platform matrix
- [docs/DEVIATIONS.md](docs/DEVIATIONS.md) — Deliberate deviations and verification evidence
- [CONTRIBUTING.md](CONTRIBUTING.md) · [SECURITY.md](SECURITY.md) · [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) · [CHANGELOG.md](CHANGELOG.md)

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
