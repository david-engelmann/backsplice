# Engineering & Causal Provenance Contract — `backsplice`

License: Apache-2.0

## Hard Invariants
1. **INV-01 (Instruction-Exact Replay Provenance):** Every node and edge in `CausalProvenanceDag` is grounded in a recorded execution coordinate (`rr_event`, `rr_ticks`, `tid`, `ip`, `watched_addr`, `before_bytes`, `after_bytes`) with zero heuristic guessing.
2. **INV-02 (Cross-Runtime Managed/Native Stitching):** Frame unwinding seamlessly stitches DWARF v5 native frames (`gimli 0.34` across Rust `PyO3`, C, and C++ `nanobind`/`pybind11`/Arrow extensions) with out-of-process CPython 3.12..3.14 and free-threaded `3.14t` `_PyInterpreterFrame` chains via dynamic `_Py_DebugOffsets`, `_PyStackRef` tag decoding (`Py_INT_TAG = 3`, `free_threaded` tag masks), and dual `FRAME_OWNED_BY_INTERPRETER` / `FRAME_OWNED_BY_CSTACK` shim filtering.
3. **INV-03 (Hardware Watchpoint Multiplexing & Replay Start Safety):** Backward slicing multiplexes at most 4 concurrent x86 DR0..DR3 `Z2` write-watchpoints per `vCont;bc` pass, clears watchpoints on stop, and terminates cleanly on `T05replaylog:begin;`.
4. **INV-04 (Twin-Trace Divergence Bisection):** `backsplice diff-runs` aligns FFI landmarks across passing and failing recordings to isolate the earliest root state write where execution diverged.
5. **INV-05 (Cross-Platform Deterministic CI):** Transport and tracee memory access abstract over `ReplayBackend` and `AddressSpaceReader` so recorded RSP + memory-snapshot fixtures pass `cargo test --workspace` on both macOS and Linux without privileged PMU access.
