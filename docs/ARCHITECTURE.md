# Architecture

`backsplice` separates deterministic replay transport, binary/DWARF decoding, out-of-process CPython inspection, and stateless backward slicing into eight focused Rust crates plus a Python extension (`PyO3 0.30.1` + `pyo3-arrow 0.21.0`), a `pytest` plugin, a stdio MCP server, and a React 19 provenance viewer.

## Workspace Crates

| Crate | Responsibility | Key Abstractions |
| :--- | :--- | :--- |
| `backsplice-core` | Provenance IR, Arrow IPC, memory traits, twin-trace bisection | `ExecCoord`, `CausalProvenanceDag`, `causal_dag_arrow_schema`, `AddressSpaceReader`, `SnapshotAddressSpace`, `align_and_bisect` |
| `backsplice-rsp` | GDB/rr RSP codec, DR0-DR3 watchpoint multiplexer, replay backends | `ReplayBackend`, `TranscriptReplayBackend`, `LiveRrBackend` (`#[cfg(target_os = "linux")]`), `WatchpointMultiplexer` (`MAX_HW_WATCHPOINTS = 4`) |
| `backsplice-dwarf` | ELF/Mach-O loading, DWARF v5 unwinding, `DW_OP_*` evaluation | `DwarfImage`, `evaluate_dwarf_expression`, `OperandAccess`, `classify_runtime`, `demangle_symbol` |
| `backsplice-cpython` | Out-of-process CPython `3.12..3.14` and `3.14t` stack/locals decoder | `match_libpython_binary`, `PyDebugOffsets`, `decode_stackref`, `is_filtered_shim_owner`, `walk_python_frames` |
| `backsplice-slice` | Stateless backward slicing engine and fixture-suite auditor | `slice_backward`, `stitch_event_stack`, `diff_run_files`, `audit_fixture_suite` |
| `backsplice-mcp` | Stateless JSON-RPC 2.0 stdio MCP server | `backsplice_slice`, `backsplice_diff_runs`, `backsplice_inspect_stack`, `backsplice_export_arrow`, `backsplice_list_fixtures` |
| `backsplice-py` | Native Python bindings & zero-copy Arrow C-Data `PyCapsule` export | `_backsplice` (`PyRecordBatch`, `audit_arrow_capsule`, `decode_stackref`, `match_libpython`) |
| `backsplice` (`backsplice-cli`) | Command-line interface | `slice`, `diff-runs`, `inspect`, `export`, `mcp`, `audit-suite`, `bench`, `check-libpython` |

## Cross-Runtime Query Flow

```mermaid
flowchart LR
    CLI["CLI / MCP / pytest"] --> SLICE["backsplice-slice"]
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
    IPC --> PANE["panegrid (cross-repo schema)"]
```

## Out-of-Process CPython 3.12..3.14t Stitching

1. **Binary Identification:** `match_libpython_binary` matches shared libraries (`libpython3.(1[2-9])t?.so` / `.dylib` with optional version suffixes) and static interpreter binaries (`python3.(1[2-9])t?`).
2. **Dynamic Offset Resolution:** On CPython 3.13+, `read_debug_offsets` reads `_PyRuntime.debug_offsets` at offset 0 of `_PyRuntimeState`, verifies the 8-byte `"xdebugpy"` cookie (`pycore_debug_offsets.h`), and extracts `version` and `free_threaded`. CPython 3.12 uses the built-in fallback table because 3.12 predates `_Py_DebugOffsets`.
3. **Shim Boundary Filtering:** While walking `PyThreadState.current_frame -> previous`, both `FRAME_OWNED_BY_INTERPRETER = 3` and `FRAME_OWNED_BY_CSTACK = 4` are filtered out and counted in `filtered_shim_frames`. On CPython 3.12/3.13, `owner == 3` corresponds to `FRAME_OWNED_BY_CSTACK`, so filtering `{3, 4}` handles all versions uniformly without leaking internal shim frames.
4. **`_PyStackRef` Slot Decoding:** On CPython 3.14+, `f_executable` and `localsplus` slots are decoded as:
   - `bits == 0` -> `Null`
   - `(bits & 3) == 3` -> `TaggedInt((bits as i64) >> 2)` (`Py_INT_TAG = 3`)
   - `free_threaded != 0` -> `bits & !1u64` (with `0` mapping to `Null`, covering `PyStackRef_NULL.bits == 1`)
   - standard 3.14 -> `bits & !3u64` (with `0` mapping to `Null`, covering `PyStackRef_NULL_BITS == 1`)
   On CPython 3.12/3.13, slots are decoded as raw `PyObject*` pointers.

## Hardware Watchpoint Multiplexing (`INV-03`)

x86-64 exposes four debug address registers (`DR0..DR3`). `WatchpointMultiplexer::run_pass`:
1. Refuses batches larger than `MAX_HW_WATCHPOINTS = 4` with `RspError::WatchpointLimitExceeded`.
2. Sends `Z2,<addr>,<len>` for up to 4 addresses (rolling back previously armed slots if any `Z2` fails).
3. Sends `vCont;bc` to reverse-continue until the earliest-prior write or `T05replaylog:begin;`.
4. Unconditionally sends `z2,<addr>,<len>` for every armed slot before returning, regardless of stop reason or error.
5. Queries `qRcmd` `"when"` and `"when-ticks"` to populate `ExecCoord` (skipped cleanly when stopped at `T05replaylog:begin;`).

## Arrow Contract (`backsplice.causal_dag.v1`)

All exporters (`backsplice-core`, `backsplice-py`, `backsplice-mcp`, `backsplice export`) emit the canonical 12-column schema defined in `CROSS_REPO_CONTRACTS.md`:

`(node_id: UInt32, parent_ids: List<UInt32>, rr_event: UInt64, rr_ticks: UInt64, runtime_kind: Utf8, symbol: Utf8, file: Utf8, line: UInt32, addr: UInt64, value_before: Utf8, value_after: Utf8, is_divergence_root: Boolean)`
