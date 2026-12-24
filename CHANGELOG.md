# Changelog

All notable changes to `backsplice` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.1] - 2026-12-24

### Fixed
- `backsplice-rsp` (`LiveRrBackend` on Linux): fixed `qRcmd` `"OK".strip_prefix('O')` termination bug, unified fragmented TCP RSP frame reading via `read_rsp_frame`, and recorded `rx` packets in `read_next_packet`.
- `scripts/verify_gate.sh`: ensured bare fresh clones build `backsplice` CLI (`cargo build --bin backsplice`), use `uv run --extra dev pytest` when `.venv` is absent, and install `web/node_modules` if missing.
- `backsplice-py`: marked `publish = false` (distributed via PyPI, not crates.io).

### Added
- True GIL-free free-threaded CPython `3.14t` module declaration (`#[pymodule(gil_used = false)]`) verified by `test_free_threaded_gil_stays_disabled` (`sys._is_gil_enabled() is False` after import and slicing).
- 8-wheel multi-Python PyPI release matrix (`3.12`, `3.13`, `3.14`, `3.14t` across `ubuntu-latest` and `macos-latest`) in `.github/workflows/release.yml`.
- Linux loopback TCP RSP end-to-end test (`inv03_live_rr_backend_tcp_loopback_end_to_end`).
- Randomized invariant stress suites: `inv03_randomized_multiplexer_stress_100_graphs` and `inv04_randomized_twin_trace_bisection_100_cases`.
- Extended DWARF v5 expression tests (`inv02_dwarf_v5_extended_dw_op_expressions`: `DW_OP_breg6`, `DW_OP_plus_uconst`, `DW_OP_stack_value`, `DW_OP_piece`, missing-register error).
- Runnable Rust examples: `crates/backsplice-slice/examples/backward_slice.rs` and `twin_trace_diff.rs`.
- Deterministic offline MCP vs. scripted interactive `gdb`/`rr` efficiency harness (`scripts/eval_agent_efficiency.py` + `tests/test_eval_harness.py`) and `CITATION.cff`.

## [0.1.0] - 2026-12-22

### Added
- Rust workspace (`edition = "2024"`, MSRV `1.88`, Apache-2.0) with 8 crates:
  - `backsplice-core`: `CausalProvenanceDag` IR with `ExecCoord` validation (`INV-01`), canonical `backsplice.causal_dag.v1` Apache Arrow schema & IPC file/stream codecs, `AddressSpaceReader` / `SnapshotAddressSpace`, and `align_and_bisect` twin-trace divergence engine (`INV-04`).
  - `backsplice-rsp`: GDB/rr Remote Serial Protocol codec, `WatchpointMultiplexer` enforcing at most 4 concurrent x86 DR0-DR3 `Z2` watchpoints per `vCont;bc` pass with unconditional `z2` clear and `T05replaylog:begin;` termination (`INV-03`), `qRcmd` `"when"` / `"when-ticks"`, cross-platform `TranscriptReplayBackend`, and Linux-only `LiveRrBackend` (`INV-05`).
  - `backsplice-dwarf`: ELF/Mach-O loader via `object = "0.37"` and DWARF v5 unwinding, line lookup, location-list resolution, and `DW_OP_*` evaluation via `gimli = "0.34"` (`INV-02`).
  - `backsplice-cpython`: `libpython3\.(1[2-9])t?\.so` / `.dylib` / static `python3.*` matcher, dynamic `_Py_DebugOffsets` parser (`"xdebugpy"` cookie) with CPython 3.12 fallback, `_PyStackRef` tag decoder (`Py_INT_TAG = 3`, standard 3.14 vs free-threaded `3.14t`), and dual `FRAME_OWNED_BY_INTERPRETER = 3` / `FRAME_OWNED_BY_CSTACK = 4` shim filtering (`INV-02`).
  - `backsplice-slice`: Stateless cross-runtime backward dataflow slicer and fixture-suite auditor.
  - `backsplice-mcp`: Stateless stdio MCP JSON-RPC 2.0 server (`backsplice_slice`, `backsplice_diff_runs`, `backsplice_inspect_stack`, `backsplice_export_arrow`, `backsplice_list_fixtures`).
  - `backsplice-py`: `pyo3 = "0.30.1"` + `pyo3-arrow = "0.21.0"` native module exporting zero-copy Arrow C-Data `PyCapsule` batches and capsule auditing.
  - `backsplice` CLI (`slice`, `diff-runs`, `inspect`, `export`, `mcp`, `audit-suite`, `bench`, `check-libpython`).
- `fixtures/native-bug-suite/` containing 5 cross-FFI bugs (`bug01_silent_nan`, `bug02_pycapsule_uaf`, `bug03_gil_atomic_race`, `bug04_stride_panic`, `bug05_batch_float_divergence`) with C sources, Python reproducers, and deterministic recorded RSP + CPython 3.14/3.14t memory snapshots.
- Python package with `pytest --backsplice-on-fail` plugin, zero-copy PyArrow roundtrip tests, and cross-repo Arrow contract capsule tests (`chronicle.twin_path.v1`, `trammel.step_trace.v1`).
- React 19 + TypeScript 5.8 + Vite interactive Provenance DAG viewer (`web/`) with twin-trace diff inspection, runtime filtering, DAG JSON upload, and Mermaid export.
- Documentation (`ARCHITECTURE.md`, `THEORY.md`, `INVARIANTS.md`, `REPRODUCIBILITY.md`, `DEVIATIONS.md`) and GitHub Actions CI, Pages, and release workflows.
