"""Cross-repo Arrow contract schema constructors for local FFI audit tests.

These match CROSS_REPO_CONTRACTS.md verbatim without importing sibling repos.
"""

from __future__ import annotations

import pyarrow as pa

BACKSPLICE_CAUSAL_DAG_V1 = pa.schema(
    [
        pa.field("node_id", pa.uint32(), nullable=False),
        pa.field("parent_ids", pa.list_(pa.field("item", pa.uint32(), nullable=False)), nullable=False),
        pa.field("rr_event", pa.uint64(), nullable=False),
        pa.field("rr_ticks", pa.uint64(), nullable=False),
        pa.field("runtime_kind", pa.utf8(), nullable=False),
        pa.field("symbol", pa.utf8(), nullable=False),
        pa.field("file", pa.utf8(), nullable=False),
        pa.field("line", pa.uint32(), nullable=False),
        pa.field("addr", pa.uint64(), nullable=False),
        pa.field("value_before", pa.utf8(), nullable=False),
        pa.field("value_after", pa.utf8(), nullable=False),
        pa.field("is_divergence_root", pa.bool_(), nullable=False),
    ]
)


def make_chronicle_twin_path_sample() -> pa.RecordBatch:
    schema = pa.schema(
        [
            pa.field("ts_event_ns", pa.timestamp("ns"), nullable=False),
            pa.field("arm_id", pa.uint8(), nullable=False),
            pa.field("mid_px_1e9", pa.int64(), nullable=False),
            pa.field("efficient_px_1e9", pa.int64(), nullable=False),
            pa.field("bid_depth_l1_l10", pa.list_(pa.int64(), 10), nullable=False),
            pa.field("ask_depth_l1_l10", pa.list_(pa.int64(), 10), nullable=False),
            pa.field("child_fill_qty", pa.int64(), nullable=False),
        ],
        metadata={"contract.schema": "chronicle.twin_path.v1"},
    )
    return pa.record_batch(
        [
            pa.array([1_700_000_000_000_000_000], type=pa.timestamp("ns")),
            pa.array([1], type=pa.uint8()),
            pa.array([100_000_000_000], type=pa.int64()),
            pa.array([99_990_000_000], type=pa.int64()),
            pa.FixedSizeListArray.from_arrays(pa.array([10] * 10, type=pa.int64()), 10),
            pa.FixedSizeListArray.from_arrays(pa.array([12] * 10, type=pa.int64()), 10),
            pa.array([50], type=pa.int64()),
        ],
        schema=schema,
    )


def make_trammel_step_trace_sample() -> pa.RecordBatch:
    schema = pa.schema(
        [
            pa.field("step_idx", pa.uint32(), nullable=False),
            pa.field("token_id", pa.uint32(), nullable=False),
            pa.field("token_bytes", pa.binary(), nullable=False),
            pa.field("allowed_vocab_count", pa.uint32(), nullable=False),
            pa.field("pruned_prob_mass", pa.float32(), nullable=False),
            pa.field("jump_forward_bytes", pa.uint32(), nullable=False),
            pa.field("mask_latency_ns", pa.uint64(), nullable=False),
        ],
        metadata={"contract.schema": "trammel.step_trace.v1"},
    )
    return pa.record_batch(
        [
            pa.array([0], type=pa.uint32()),
            pa.array([42], type=pa.uint32()),
            pa.array([b"{"], type=pa.binary()),
            pa.array([128], type=pa.uint32()),
            pa.array([0.875], type=pa.float32()),
            pa.array([1], type=pa.uint32()),
            pa.array([2100], type=pa.uint64()),
        ],
        schema=schema,
    )
