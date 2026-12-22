# Theoretical Model & Honest Boundaries

## 1. Execution Coordinates and Grounded Provenance (`INV-01`)

A deterministic replay trace defines a totally ordered sequence of retired instruction points. Each observed state mutation in `backsplice` is indexed by an execution coordinate:

$$c = (\text{rr\_event}, \text{rr\_ticks}, \text{tid}, \text{ip}, a, \ell, b_{\text{pre}}, b_{\text{post}})$$

where $a$ is the watched virtual address, $\ell$ is the byte width, and $b_{\text{pre}}, b_{\text{post}} \in \{0, \dots, 255\}^{\ell}$ are the pre- and post-write memory contents read directly from tracee state.

A `CausalProvenanceDag` $G = (V, E)$ is **well-grounded** iff:
1. Every $v \in V$ and $e \in E$ carries a valid coordinate $c$ with $(\text{rr\_event} > 0 \lor \text{rr\_ticks} > 0)$, $\text{tid} > 0$, $\text{ip} > 0$, and consistent byte lengths when $a \neq 0$.
2. Every edge $(u, v) \in E$ connects existing nodes with $u \neq v$.
3. $G$ is acyclic (verified via Kahn's topological sort).

Because nodes are emitted strictly in response to hardware watchpoint stops (or recorded transcript stops mirroring RSP wire semantics), the slicer never synthesizes speculative dependency nodes.

## 2. DR0-DR3 Watchpoint Multiplexing Bound (`INV-03`)

Let $W$ be the set of active watched source memory intervals discovered for a frontier node, with $|W| = K$. An x86-64 CPU provides $R = 4$ hardware data-breakpoint registers (`DR0..DR3`).

To find the most recent write prior to ceiling event $e_{\max}$ across all $K$ intervals without missing any interval:
- Partition $W$ into $P = \lceil K / 4 \rceil$ disjoint batches $B_1, \dots, B_P$ with $|B_i| \le 4$.
- Each pass arms at most 4 `Z2` write-watchpoints, executes `vCont;bc`, unconditionally clears all armed slots via `z2`, and records the stop coordinate.
- When a watchpoint triggers at event $e^* < e_{\max}$, all unhit intervals remain queued so subsequent passes continue cleanly until either every dependency is resolved or `T05replaylog:begin;` is reached.

## 3. Twin-Trace Landmark Alignment & Earliest Divergence (`INV-04`)

Given a passing execution trace $T_p$ and a failing execution trace $T_f$ decomposed into ordered FFI landmarks $L_0, L_1, \dots$:

$$L_i = (\text{seq}, \text{name}, \text{runtime}, \text{digest}, [w_{i,0}, w_{i,1}, \dots, w_{i,m_i-1}])$$

`align_and_bisect(T_p, T_f)` scans aligned landmarks in execution order:
1. If landmark names diverge at index $i$, report `LandmarkOrderDivergence` at $(L_i^p, L_i^f)$.
2. Otherwise, scan paired state writes $(w_{i,j}^p, w_{i,j}^f)$ in chronological order and emit the **first** index $(i^*, j^*)$ where `after_bytes`, `slot_name`, or formatted value differs (or where write counts diverge: `ExtraWrite` / `MissingWrite`).
3. Mark that unique node with `is_divergence_root = true`, retain the matching prefix as causal context, and classify special signatures (`NanIntroduced`, `BatchAccumulationDrift` when `batch_size` differs on reduction/scan/accumulator slots).

In `bug05_batch_float_divergence`, IEEE-754 FP32 non-associativity produces:
- `B=1` (pairwise): `(1e8 + (-1e8)) + 1.0 = 1.0`
- `B=37` (sequential): `(1e8 + 1.0) + (-1e8) = 0.0`

Downstream `logits_out` also diverges (`2.0` vs `0.0`), but `align_and_bisect` stops at the earliest write `accum_sum` (`rr_event = 142`).

## 4. Honest Limitations

1. **Explicit vs. implicit flows:** Pure write-watchpoint backward slicing tracks explicit data/address dependencies and recorded operand edges. Implicit control-flow dependencies (e.g., an untaken branch that skipped a write) require either control-flow landmark comparison (`diff-runs`) or static PDG augmentation.
2. **GPU/accelerator kernels:** `rr` records CPU user-space execution on Linux x86-64. CUDA/Triton device memory writes are outside x86 `DR0..DR3` visibility; GPU validation runs and H100/A10 comparisons remain pending Databricks validation.
3. **Host PMU requirements:** Live `rr` capture requires Linux x86-64 (or compatible AMD/Intel PMU virtualization). On Apple Silicon macOS hosts, `backsplice` operates in deterministic transcript-replay mode (`TranscriptReplayBackend`).
4. **DWARF optimization gaps:** Heavily optimized (`-O3`) binaries may emit `DW_OP_implicit_value` or optimized-out variables with no watchable memory address; `backsplice-dwarf` surfaces those honestly as `ResolvedLocation::Value` / `Empty` rather than guessing an address.
5. **Agent token-cost study:** The comparative agent fix-rate and token-burn benchmark against interactive `gdb`/`pdb` loops requires live Linux `rr` recordings across real LLM agent runs and is not claimed as measured in `v0.1.0`.
