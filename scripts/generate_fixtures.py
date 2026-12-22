#!/usr/bin/env python3
"""Deterministic fixture generator for backsplice fixtures/native-bug-suite/.

Produces realistic recorded rr RSP transcripts, CPython 3.14 / 3.14t memory
snapshots (matching pycore_debug_offsets.h and pycore_stackref.h layouts),
and twin-trace B=1 vs B=37 divergence fixtures.
"""

from __future__ import annotations

import json
import struct
from pathlib import Path

SUITE_DIR = Path(__file__).resolve().parent.parent / "fixtures" / "native-bug-suite"

PY_DEBUG_COOKIE = b"xdebugpy"
PY_VERSION_3_14 = 0x030E_0000
PY_INT_TAG = 3

FRAME_OWNED_BY_THREAD = 0
FRAME_OWNED_BY_INTERPRETER = 3
FRAME_OWNED_BY_CSTACK = 4


def ref_314_offsets(free_threaded: bool) -> dict[str, int]:
    obj_hdr = 16 if free_threaded else 0
    return {
        "version": PY_VERSION_3_14,
        "free_threaded": 1 if free_threaded else 0,
        "tstate_current_frame": 0x38,
        "frame_size": 0x60 if free_threaded else 0x58,
        "frame_previous": 0x08,
        "frame_executable": 0x00,
        "frame_instr_ptr": 0x38,
        "frame_localsplus": 0x50 if free_threaded else 0x48,
        "frame_owner": 0x4A if free_threaded else 0x46,
        "code_filename": 0x70 + obj_hdr,
        "code_name": 0x78 + obj_hdr,
        "code_qualname": 0x80 + obj_hdr,
        "code_firstlineno": 0x44 + obj_hdr,
        "code_argcount": 0x20 + obj_hdr,
        "code_localsplusnames": 0x60 + obj_hdr,
        "obj_ob_type": 0x08,
        "type_tp_name": 0x18,
        "tuple_ob_item": 0x18,
        "tuple_ob_size": 0x10,
        "list_ob_item": 0x18,
        "list_ob_size": 0x10,
        "float_ob_fval": 0x10,
        "long_lv_tag": 0x10,
        "long_ob_digit": 0x18,
        "bytes_ob_size": 0x10,
        "bytes_ob_sval": 0x20,
        "unicode_state": 0x20,
        "unicode_length": 0x10,
        "unicode_ascii_size": 0x30,
    }


def encode_debug_offsets(off: dict[str, int]) -> bytes:
    buf = bytearray(0x288)
    buf[0:8] = PY_DEBUG_COOKIE
    mapping = [
        (0x08, "version"),
        (0x10, "free_threaded"),
        (0xD0, "tstate_current_frame"),
        (0xF8, "frame_size"),
        (0x100, "frame_previous"),
        (0x108, "frame_executable"),
        (0x110, "frame_instr_ptr"),
        (0x118, "frame_localsplus"),
        (0x120, "frame_owner"),
        (0x140, "code_filename"),
        (0x148, "code_name"),
        (0x150, "code_qualname"),
        (0x160, "code_firstlineno"),
        (0x168, "code_argcount"),
        (0x170, "code_localsplusnames"),
        (0x198, "obj_ob_type"),
        (0x1A8, "type_tp_name"),
        (0x1C8, "tuple_ob_item"),
        (0x1D0, "tuple_ob_size"),
        (0x1E0, "list_ob_item"),
        (0x1E8, "list_ob_size"),
        (0x230, "float_ob_fval"),
        (0x240, "long_lv_tag"),
        (0x248, "long_ob_digit"),
        (0x258, "bytes_ob_size"),
        (0x260, "bytes_ob_sval"),
        (0x270, "unicode_state"),
        (0x278, "unicode_length"),
        (0x280, "unicode_ascii_size"),
    ]
    for pos, key in mapping:
        struct.pack_into("<Q", buf, pos, off[key])
    return bytes(buf)


def tag_int(v: int) -> int:
    return ((v & ((1 << 62) - 1)) << 2) | PY_INT_TAG


def make_region(addr: int, data: bytes) -> dict[str, object]:
    return {"base_addr": addr, "data_hex": data.hex()}


def make_py_snapshot(
    *,
    free_threaded: bool,
    filename: str,
    func_name: str,
    qualname: str,
    firstlineno: int,
    locals_spec: list[tuple[str, str, object]],
    base: int = 0x6100_0000,
) -> tuple[list[dict[str, object]], int, int]:
    """Builds a real CPython 3.14 / 3.14t memory snapshot with BOTH shim frames."""
    off = ref_314_offsets(free_threaded)
    regions: list[dict[str, object]] = []

    runtime_addr = base
    regions.append(make_region(runtime_addr, encode_debug_offsets(off)))

    def mk_unicode(addr: int, text: str) -> None:
        raw = text.encode("ascii")
        buf = bytearray(off["unicode_ascii_size"] + len(raw) + 1)
        struct.pack_into("<q", buf, off["unicode_length"], len(raw))
        struct.pack_into("<I", buf, off["unicode_state"], (1 << 6) | (1 << 5))
        buf[off["unicode_ascii_size"] : off["unicode_ascii_size"] + len(raw)] = raw
        regions.append(make_region(addr, bytes(buf)))

    def mk_type(t_addr: int, n_addr: int, name: str) -> None:
        regions.append(make_region(n_addr, name.encode("ascii") + b"\x00"))
        buf = bytearray(off["type_tp_name"] + 8)
        struct.pack_into("<Q", buf, off["type_tp_name"], n_addr)
        regions.append(make_region(t_addr, bytes(buf)))

    float_type = base + 0x1000
    str_type = base + 0x1080
    capsule_type = base + 0x1100
    mk_type(float_type, base + 0x1200, "float")
    mk_type(str_type, base + 0x1220, "str")
    mk_type(capsule_type, base + 0x1240, "PyCapsule")

    filename_addr = base + 0x2000
    func_addr = base + 0x2100
    qual_addr = base + 0x2200
    mk_unicode(filename_addr, filename)
    mk_unicode(func_addr, func_name)
    mk_unicode(qual_addr, qualname)

    name_addrs: list[int] = []
    local_slots: list[int] = []
    cursor = base + 0x2400
    obj_cursor = base + 0x3000

    for lname, lkind, lval in locals_spec:
        mk_unicode(cursor, lname)
        name_addrs.append(cursor)
        cursor += 0x100
        if lkind == "tagged_int":
            local_slots.append(tag_int(int(lval)))
        elif lkind == "float":
            fbuf = bytearray(off["float_ob_fval"] + 8)
            struct.pack_into("<Q", fbuf, off["obj_ob_type"], float_type)
            struct.pack_into("<d", fbuf, off["float_ob_fval"], float(lval))
            regions.append(make_region(obj_cursor, bytes(fbuf)))
            tag = 1 if free_threaded else 0
            local_slots.append(obj_cursor | tag)
            obj_cursor += 0x80
        elif lkind == "str":
            raw = str(lval).encode("ascii")
            sbuf = bytearray(off["unicode_ascii_size"] + len(raw) + 1)
            struct.pack_into("<Q", sbuf, off["obj_ob_type"], str_type)
            struct.pack_into("<q", sbuf, off["unicode_length"], len(raw))
            struct.pack_into("<I", sbuf, off["unicode_state"], (1 << 6) | (1 << 5))
            sbuf[off["unicode_ascii_size"] : off["unicode_ascii_size"] + len(raw)] = raw
            regions.append(make_region(obj_cursor, bytes(sbuf)))
            local_slots.append(obj_cursor | 1)
            obj_cursor += 0x100
        elif lkind == "capsule":
            cbuf = bytearray(0x20)
            struct.pack_into("<Q", cbuf, off["obj_ob_type"], capsule_type)
            regions.append(make_region(obj_cursor, bytes(cbuf)))
            local_slots.append(obj_cursor)
            obj_cursor += 0x80
        else:
            local_slots.append(0)

    tuple_addr = base + 0x4000
    tbuf = bytearray(off["tuple_ob_item"] + 8 * len(name_addrs))
    struct.pack_into("<q", tbuf, off["tuple_ob_size"], len(name_addrs))
    for idx, na in enumerate(name_addrs):
        struct.pack_into("<Q", tbuf, off["tuple_ob_item"] + 8 * idx, na)
    regions.append(make_region(tuple_addr, bytes(tbuf)))

    code_addr = base + 0x4800
    cbuf = bytearray(0xC0)
    struct.pack_into("<Q", cbuf, off["code_filename"], filename_addr)
    struct.pack_into("<Q", cbuf, off["code_name"], func_addr)
    struct.pack_into("<Q", cbuf, off["code_qualname"], qual_addr)
    struct.pack_into("<I", cbuf, off["code_firstlineno"], firstlineno)
    struct.pack_into("<Q", cbuf, off["code_localsplusnames"], tuple_addr)
    regions.append(make_region(code_addr, bytes(cbuf)))

    frame_real = base + 0x5000
    rbuf = bytearray(off["frame_localsplus"] + 8 * len(local_slots))
    exec_tag = 1 if free_threaded else 0
    struct.pack_into("<Q", rbuf, off["frame_executable"], code_addr | exec_tag)
    rbuf[off["frame_owner"]] = FRAME_OWNED_BY_THREAD
    for idx, slot_bits in enumerate(local_slots):
        struct.pack_into("<Q", rbuf, off["frame_localsplus"] + 8 * idx, slot_bits)
    regions.append(make_region(frame_real, bytes(rbuf)))

    frame_interp_shim = base + 0x5200
    ibuf = bytearray(0x60)
    struct.pack_into("<Q", ibuf, off["frame_previous"], frame_real)
    ibuf[off["frame_owner"]] = FRAME_OWNED_BY_INTERPRETER
    regions.append(make_region(frame_interp_shim, bytes(ibuf)))

    frame_cstack_shim = base + 0x5400
    sbuf = bytearray(0x60)
    struct.pack_into("<Q", sbuf, off["frame_previous"], frame_interp_shim)
    sbuf[off["frame_owner"]] = FRAME_OWNED_BY_CSTACK
    regions.append(make_region(frame_cstack_shim, bytes(sbuf)))

    tstate_addr = base + 0x5600
    tsbuf = bytearray(0x60)
    struct.pack_into("<Q", tsbuf, off["tstate_current_frame"], frame_cstack_shim)
    regions.append(make_region(tstate_addr, bytes(tsbuf)))

    return regions, runtime_addr, tstate_addr


def hex_f64(val: float) -> str:
    return struct.pack("<d", val).hex()


def hex_u64(val: int) -> str:
    return struct.pack("<Q", val).hex()


def hex_i64(val: int) -> str:
    return struct.pack("<q", val).hex()


def write_json(path: Path, obj: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(obj, indent=2) + "\n", encoding="utf-8")


def gen_bug01() -> None:
    d = SUITE_DIR / "bug01_silent_nan"
    regions, rt, ts = make_py_snapshot(
        free_threaded=False,
        filename="fixtures/native-bug-suite/bug01_silent_nan/repro.py",
        func_name="train_step",
        qualname="train_step",
        firstlineno=18,
        locals_spec=[("batch_size", "tagged_int", 32), ("eps", "float", 0.0)],
    )
    trace = {
        "trace_id": "bug01_silent_nan",
        "description": "Silent NaN injected across Python -> PyO3 -> C division by zero (eps=0.0)",
        "initial_event": 410,
        "initial_ticks": 84200,
        "initial_tid": 1042,
        "initial_ip": 0x5555_5556_1040,
        "initial_registers": {"rip": 0x5555_5556_1040, "rsp": 0x7FFF_EE00},
        "target_addr": 0x7FFF_1000_0000,
        "target_len": 8,
        "expected_root_event": 302,
        "expected_filtered_shims": 2,
        "memory": {
            "regions": regions,
            "mappings": [
                {
                    "start": 0x6100_0000,
                    "end": 0x6101_0000,
                    "perms": "r--p",
                    "file_offset": 0,
                    "path": "/usr/lib/x86_64-linux-gnu/libpython3.14.so.1.0",
                }
            ],
            "symbols": [],
        },
        "events": [
            {
                "coord": {
                    "rr_event": 302,
                    "rr_ticks": 71020,
                    "tid": 1042,
                    "ip": 0x5555_5555_8120,
                    "watched_addr": 0x7FFF_1000_0020,
                    "watch_len": 8,
                    "before_bytes": hex_f64(1e-6),
                    "after_bytes": hex_f64(0.0),
                },
                "symbol": "train_step",
                "file": "fixtures/native-bug-suite/bug01_silent_nan/repro.py",
                "line": 24,
                "runtime_kind": "python",
                "value_before": "1e-6",
                "value_after": "0.0",
                "is_divergence_root": True,
                "operand_deps": [],
                "native_frames": [],
                "python_context": {
                    "libpython_name": "/usr/lib/x86_64-linux-gnu/libpython3.14.so.1.0",
                    "runtime_addr": rt,
                    "thread_state_addr": ts,
                    "python_version_hex": PY_VERSION_3_14,
                    "free_threaded": False,
                },
            },
            {
                "coord": {
                    "rr_event": 355,
                    "rr_ticks": 77410,
                    "tid": 1042,
                    "ip": 0x7FFF_F701_2210,
                    "watched_addr": 0x7FFF_1000_0010,
                    "watch_len": 8,
                    "before_bytes": hex_f64(1.0),
                    "after_bytes": hex_f64(0.0),
                },
                "symbol": "pyo3_marshal_norm_config",
                "file": "crates/ext/src/norm.rs",
                "line": 47,
                "runtime_kind": "rust_pyo3",
                "value_before": "1.0",
                "value_after": "0.0",
                "is_divergence_root": False,
                "operand_deps": [
                    {
                        "addr": 0x7FFF_1000_0020,
                        "len": 8,
                        "reason": "PyFloat eps extracted from localsplus",
                        "edge_kind": "python_binding",
                    }
                ],
                "native_frames": [
                    {
                        "runtime_kind": "rust_pyo3",
                        "symbol": "pyo3_marshal_norm_config",
                        "file": "crates/ext/src/norm.rs",
                        "line": 47,
                        "module": "libnorm_ext.so",
                    }
                ],
                "python_context": {
                    "libpython_name": "/usr/lib/x86_64-linux-gnu/libpython3.14.so.1.0",
                    "runtime_addr": rt,
                    "thread_state_addr": ts,
                    "python_version_hex": PY_VERSION_3_14,
                    "free_threaded": False,
                },
            },
            {
                "coord": {
                    "rr_event": 398,
                    "rr_ticks": 83044,
                    "tid": 1042,
                    "ip": 0x7FFF_F710_0418,
                    "watched_addr": 0x7FFF_1000_0000,
                    "watch_len": 8,
                    "before_bytes": hex_f64(0.5),
                    "after_bytes": hex_f64(float("nan")),
                },
                "symbol": "accum_norm_kernel",
                "file": "fixtures/native-bug-suite/bug01_silent_nan/kernel.c",
                "line": 14,
                "runtime_kind": "c_cpp",
                "value_before": "0.5",
                "value_after": "NaN",
                "is_divergence_root": False,
                "operand_deps": [
                    {
                        "addr": 0x7FFF_1000_0010,
                        "len": 8,
                        "reason": "denom = sum + eps (0.0)",
                        "edge_kind": "dataflow",
                    }
                ],
                "native_frames": [
                    {
                        "runtime_kind": "c_cpp",
                        "symbol": "accum_norm_kernel",
                        "file": "fixtures/native-bug-suite/bug01_silent_nan/kernel.c",
                        "line": 14,
                        "module": "libbug01.so",
                    }
                ],
            },
        ],
    }
    write_json(d / "trace.json", trace)
    write_json(
        d / "manifest.json",
        {
            "id": "bug01_silent_nan",
            "title": "Silent NaN across Python -> PyO3 -> C",
            "bug_class": "silent_nan",
            "mode": "slice",
            "description": "Zero epsilon configured in Python propagates through PyO3 into C normalization kernel producing NaN.",
            "transcript": "trace.json",
            "expected_root_event": 302,
            "expected_filtered_shims": 2,
        },
    )


def gen_bug02() -> None:
    d = SUITE_DIR / "bug02_pycapsule_uaf"
    regions, rt, ts = make_py_snapshot(
        free_threaded=False,
        filename="fixtures/native-bug-suite/bug02_pycapsule_uaf/repro.py",
        func_name="export_and_consume",
        qualname="export_and_consume",
        firstlineno=12,
        locals_spec=[("cap", "capsule", None), ("rows", "tagged_int", 64)],
    )
    trace = {
        "trace_id": "bug02_pycapsule_uaf",
        "description": "Arrow C-Data PyCapsule released while nanobind consumer retains raw buffer pointer",
        "initial_event": 520,
        "initial_ticks": 99400,
        "initial_tid": 1188,
        "initial_ip": 0x7FFF_F800_1120,
        "target_addr": 0x7FFF_2000_0000,
        "target_len": 8,
        "expected_root_event": 440,
        "expected_filtered_shims": 2,
        "memory": {"regions": regions, "mappings": [], "symbols": []},
        "events": [
            {
                "coord": {
                    "rr_event": 440,
                    "rr_ticks": 91012,
                    "tid": 1188,
                    "ip": 0x7FFF_F720_0810,
                    "watched_addr": 0x7FFF_2000_0030,
                    "watch_len": 8,
                    "before_bytes": hex_u64(0x5555_9000_1000),
                    "after_bytes": hex_u64(0),
                },
                "symbol": "arrow_array_release_capsule",
                "file": "crates/ext/src/capsule.rs",
                "line": 63,
                "runtime_kind": "arrow_capsule",
                "value_before": "0x555590001000",
                "value_after": "0x0 (freed)",
                "is_divergence_root": True,
                "operand_deps": [],
                "python_context": {
                    "libpython_name": "/usr/lib/x86_64-linux-gnu/libpython3.14.so.1.0",
                    "runtime_addr": rt,
                    "thread_state_addr": ts,
                    "python_version_hex": PY_VERSION_3_14,
                    "free_threaded": False,
                },
            },
            {
                "coord": {
                    "rr_event": 489,
                    "rr_ticks": 95880,
                    "tid": 1188,
                    "ip": 0x7FFF_F730_0220,
                    "watched_addr": 0x7FFF_2000_0010,
                    "watch_len": 8,
                    "before_bytes": hex_u64(0x0000_0000_0000_0001),
                    "after_bytes": hex_u64(0xDEAD_BEEF_DEAD_BEEF),
                },
                "symbol": "slab_reuse_poison",
                "file": "fixtures/native-bug-suite/bug02_pycapsule_uaf/capsule_uaf.c",
                "line": 29,
                "runtime_kind": "c_cpp",
                "value_before": "0x1",
                "value_after": "0xdeadbeefdeadbeef",
                "is_divergence_root": False,
                "operand_deps": [
                    {
                        "addr": 0x7FFF_2000_0030,
                        "len": 8,
                        "reason": "freed ArrowArray.buffers[1] owner pointer",
                        "edge_kind": "address_dep",
                    }
                ],
            },
            {
                "coord": {
                    "rr_event": 512,
                    "rr_ticks": 98900,
                    "tid": 1188,
                    "ip": 0x7FFF_F800_1120,
                    "watched_addr": 0x7FFF_2000_0000,
                    "watch_len": 8,
                    "before_bytes": hex_u64(0),
                    "after_bytes": hex_u64(0xDEAD_BEEF_DEAD_BEEF),
                },
                "symbol": "nb_consume_arrow_view",
                "file": "cpp/nb_view.cpp",
                "line": 51,
                "runtime_kind": "nanobind",
                "value_before": "0x0",
                "value_after": "0xdeadbeefdeadbeef",
                "is_divergence_root": False,
                "operand_deps": [
                    {
                        "addr": 0x7FFF_2000_0010,
                        "len": 8,
                        "reason": "dangling raw buffer read after capsule drop",
                        "edge_kind": "dataflow",
                    }
                ],
            },
        ],
    }
    write_json(d / "trace.json", trace)
    write_json(
        d / "manifest.json",
        {
            "id": "bug02_pycapsule_uaf",
            "title": "Arrow PyCapsule use-after-free",
            "bug_class": "pycapsule_uaf",
            "mode": "slice",
            "description": "Arrow C-Data PyCapsule releases backing buffer while nanobind C++ view still dereferences raw pointer.",
            "transcript": "trace.json",
            "expected_root_event": 440,
            "expected_filtered_shims": 2,
        },
    )


def gen_bug03() -> None:
    d = SUITE_DIR / "bug03_gil_atomic_race"
    regions, rt, ts = make_py_snapshot(
        free_threaded=True,
        filename="fixtures/native-bug-suite/bug03_gil_atomic_race/repro.py",
        func_name="spawn_workers",
        qualname="spawn_workers",
        firstlineno=16,
        locals_spec=[("n_iters", "tagged_int", 50000), ("mode", "str", "nogil_314t")],
    )
    trace = {
        "trace_id": "bug03_gil_atomic_race",
        "description": "Detached-GIL / free-threaded 3.14t shared counter lost update race",
        "initial_event": 710,
        "initial_ticks": 152000,
        "initial_tid": 2001,
        "initial_ip": 0x7FFF_F900_0440,
        "target_addr": 0x7FFF_3000_0040,
        "target_len": 8,
        "expected_root_event": 640,
        "expected_filtered_shims": 2,
        "memory": {
            "regions": regions,
            "mappings": [
                {
                    "start": 0x6100_0000,
                    "end": 0x6101_0000,
                    "perms": "r--p",
                    "file_offset": 0,
                    "path": "/usr/lib/x86_64-linux-gnu/libpython3.14t.so.1.0",
                }
            ],
            "symbols": [],
        },
        "events": [
            {
                "coord": {
                    "rr_event": 640,
                    "rr_ticks": 141110,
                    "tid": 2002,
                    "ip": 0x7FFF_F900_0210,
                    "watched_addr": 0x7FFF_3000_0048,
                    "watch_len": 8,
                    "before_bytes": hex_u64(999),
                    "after_bytes": hex_u64(1000),
                },
                "symbol": "worker_non_atomic_inc",
                "file": "fixtures/native-bug-suite/bug03_gil_atomic_race/gil_race.c",
                "line": 22,
                "runtime_kind": "c_cpp",
                "value_before": "999",
                "value_after": "1000 (stale overwrite)",
                "is_divergence_root": True,
                "operand_deps": [],
                "python_context": {
                    "libpython_name": "/usr/lib/x86_64-linux-gnu/libpython3.14t.so.1.0",
                    "runtime_addr": rt,
                    "thread_state_addr": ts,
                    "python_version_hex": PY_VERSION_3_14,
                    "free_threaded": True,
                },
            },
            {
                "coord": {
                    "rr_event": 688,
                    "rr_ticks": 149870,
                    "tid": 2001,
                    "ip": 0x7FFF_F900_0218,
                    "watched_addr": 0x7FFF_3000_0040,
                    "watch_len": 8,
                    "before_bytes": hex_u64(1001),
                    "after_bytes": hex_u64(1000),
                },
                "symbol": "worker_non_atomic_inc",
                "file": "fixtures/native-bug-suite/bug03_gil_atomic_race/gil_race.c",
                "line": 25,
                "runtime_kind": "c_cpp",
                "value_before": "1001",
                "value_after": "1000 (lost update)",
                "is_divergence_root": False,
                "operand_deps": [
                    {
                        "addr": 0x7FFF_3000_0048,
                        "len": 8,
                        "reason": "racing shared counter shadow slot from tid 2002",
                        "edge_kind": "dataflow",
                    }
                ],
                "python_context": {
                    "libpython_name": "/usr/lib/x86_64-linux-gnu/libpython3.14t.so.1.0",
                    "runtime_addr": rt,
                    "thread_state_addr": ts,
                    "python_version_hex": PY_VERSION_3_14,
                    "free_threaded": True,
                },
            },
        ],
    }
    write_json(d / "trace.json", trace)
    write_json(
        d / "manifest.json",
        {
            "id": "bug03_gil_atomic_race",
            "title": "Detached-GIL shared-atomic race (3.14t)",
            "bug_class": "gil_atomic_race",
            "mode": "slice",
            "description": "Free-threaded CPython 3.14t workers mutate shared counter without atomics causing lost updates.",
            "transcript": "trace.json",
            "expected_root_event": 640,
            "expected_filtered_shims": 2,
        },
    )


def gen_bug04() -> None:
    d = SUITE_DIR / "bug04_stride_panic"
    regions, rt, ts = make_py_snapshot(
        free_threaded=False,
        filename="fixtures/native-bug-suite/bug04_stride_panic/repro.py",
        func_name="compute_strides",
        qualname="compute_strides",
        firstlineno=10,
        locals_spec=[("stride", "tagged_int", -8), ("cols", "tagged_int", 16)],
    )
    # 5 operand dependencies at the Rust check frame force DR0..DR3 watchpoint multiplexing (>= 2 passes).
    deps = [
        {"addr": 0x7FFF_4000_0010, "len": 8, "reason": "stride_bytes (negative)", "edge_kind": "python_binding"},
        {"addr": 0x7FFF_4000_0018, "len": 8, "reason": "row_count", "edge_kind": "dataflow"},
        {"addr": 0x7FFF_4000_0020, "len": 8, "reason": "col_count", "edge_kind": "dataflow"},
        {"addr": 0x7FFF_4000_0028, "len": 8, "reason": "elem_width", "edge_kind": "dataflow"},
        {"addr": 0x7FFF_4000_0030, "len": 8, "reason": "buffer_cap", "edge_kind": "dataflow"},
    ]
    events = [
        {
            "coord": {
                "rr_event": 810,
                "rr_ticks": 180010,
                "tid": 3010,
                "ip": 0x5555_5557_1010,
                "watched_addr": 0x7FFF_4000_0010,
                "watch_len": 8,
                "before_bytes": hex_i64(64),
                "after_bytes": hex_i64(-8),
            },
            "symbol": "compute_strides",
            "file": "fixtures/native-bug-suite/bug04_stride_panic/repro.py",
            "line": 14,
            "runtime_kind": "python",
            "value_before": "64",
            "value_after": "-8",
            "is_divergence_root": True,
            "operand_deps": [],
            "python_context": {
                "libpython_name": "/usr/lib/x86_64-linux-gnu/libpython3.14.so.1.0",
                "runtime_addr": rt,
                "thread_state_addr": ts,
                "python_version_hex": PY_VERSION_3_14,
                "free_threaded": False,
            },
        },
        {
            "coord": {
                "rr_event": 820,
                "rr_ticks": 180500,
                "tid": 3010,
                "ip": 0x5555_5557_1100,
                "watched_addr": 0x7FFF_4000_0018,
                "watch_len": 8,
                "before_bytes": hex_i64(0),
                "after_bytes": hex_i64(4),
            },
            "symbol": "pack_shape",
            "file": "crates/ext/src/stride.rs",
            "line": 19,
            "runtime_kind": "rust_pyo3",
            "value_before": "0",
            "value_after": "4",
            "is_divergence_root": False,
            "operand_deps": [],
        },
        {
            "coord": {
                "rr_event": 825,
                "rr_ticks": 180750,
                "tid": 3010,
                "ip": 0x5555_5557_1120,
                "watched_addr": 0x7FFF_4000_0020,
                "watch_len": 8,
                "before_bytes": hex_i64(0),
                "after_bytes": hex_i64(16),
            },
            "symbol": "pack_shape",
            "file": "crates/ext/src/stride.rs",
            "line": 20,
            "runtime_kind": "rust_pyo3",
            "value_before": "0",
            "value_after": "16",
            "is_divergence_root": False,
            "operand_deps": [],
        },
        {
            "coord": {
                "rr_event": 830,
                "rr_ticks": 180900,
                "tid": 3010,
                "ip": 0x5555_5557_1140,
                "watched_addr": 0x7FFF_4000_0028,
                "watch_len": 8,
                "before_bytes": hex_i64(0),
                "after_bytes": hex_i64(8),
            },
            "symbol": "pack_shape",
            "file": "crates/ext/src/stride.rs",
            "line": 21,
            "runtime_kind": "rust_pyo3",
            "value_before": "0",
            "value_after": "8",
            "is_divergence_root": False,
            "operand_deps": [],
        },
        {
            "coord": {
                "rr_event": 835,
                "rr_ticks": 181100,
                "tid": 3010,
                "ip": 0x5555_5557_1160,
                "watched_addr": 0x7FFF_4000_0030,
                "watch_len": 8,
                "before_bytes": hex_i64(0),
                "after_bytes": hex_i64(512),
            },
            "symbol": "pack_shape",
            "file": "crates/ext/src/stride.rs",
            "line": 22,
            "runtime_kind": "rust_pyo3",
            "value_before": "0",
            "value_after": "512",
            "is_divergence_root": False,
            "operand_deps": [],
        },
        {
            "coord": {
                "rr_event": 860,
                "rr_ticks": 184220,
                "tid": 3010,
                "ip": 0x5555_5557_1400,
                "watched_addr": 0x7FFF_4000_0000,
                "watch_len": 8,
                "before_bytes": hex_i64(0),
                "after_bytes": hex_i64(-1),
            },
            "symbol": "validate_and_copy_slice",
            "file": "fixtures/native-bug-suite/bug04_stride_panic/stride_check.c",
            "line": 17,
            "runtime_kind": "c_cpp",
            "value_before": "0 (ok)",
            "value_after": "-1 (panic: negative stride)",
            "is_divergence_root": False,
            "operand_deps": deps,
        },
    ]
    trace = {
        "trace_id": "bug04_stride_panic",
        "description": "Python-originated negative stride panics in Rust/C bounds check (5 operands -> DR0..DR3 multiplexing)",
        "initial_event": 900,
        "initial_ticks": 190000,
        "initial_tid": 3010,
        "initial_ip": 0x5555_5557_1400,
        "target_addr": 0x7FFF_4000_0000,
        "target_len": 8,
        "expected_root_event": 810,
        "expected_filtered_shims": 2,
        "memory": {"regions": regions, "mappings": [], "symbols": []},
        "events": events,
    }
    write_json(d / "trace.json", trace)
    write_json(
        d / "manifest.json",
        {
            "id": "bug04_stride_panic",
            "title": "Python-originated stride panic (5-operand multiplex)",
            "bug_class": "stride_panic",
            "mode": "slice",
            "description": "Negative byte stride from Python tagged int crosses PyO3 and triggers a native bounds panic; exercises DR0..DR3 multiplexing across 5 operands.",
            "transcript": "trace.json",
            "expected_root_event": 810,
            "expected_filtered_shims": 2,
        },
    )


def gen_bug05() -> None:
    d = SUITE_DIR / "bug05_batch_float_divergence"

    def f32_hex(v: float) -> str:
        return struct.pack("<f", v).hex()

    # Real IEEE-754 FP32 non-associative accumulation drift:
    # Sequential: ((1e8 + 1.0) - 1e8) = 0.0
    # Reordered/pairwise: (1e8 - 1e8) + 1.0 = 1.0
    a = struct.unpack("<f", struct.pack("<f", 1.0e8))[0]
    b = struct.unpack("<f", struct.pack("<f", 1.0))[0]
    c = struct.unpack("<f", struct.pack("<f", -1.0e8))[0]
    seq_val = struct.unpack("<f", struct.pack("<f", struct.unpack("<f", struct.pack("<f", a + b))[0] + c))[0]
    tree_val = struct.unpack("<f", struct.pack("<f", struct.unpack("<f", struct.pack("<f", a + c))[0] + b))[0]

    def mk_coord(ev: int, ticks: int, addr: int, before: float, after: float) -> dict[str, object]:
        return {
            "rr_event": ev,
            "rr_ticks": ticks,
            "tid": 4001,
            "ip": 0x7FFF_FA00_0100 + ev,
            "watched_addr": addr,
            "watch_len": 4,
            "before_bytes": f32_hex(before),
            "after_bytes": f32_hex(after),
        }

    common_lm0 = {
        "seq": 0,
        "name": "py_forward_entry",
        "runtime_kind": "python",
        "symbol": "forward_batch",
        "file": "fixtures/native-bug-suite/bug05_batch_float_divergence/repro.py",
        "line": 14,
        "args_digest": "sha256:9f2a4c11",
        "coord": mk_coord(100, 10000, 0x7FFF_5000_0000, 0.0, 1.0),
        "writes": [
            {
                "slot_name": "seed_token",
                "coord": mk_coord(101, 10120, 0x7FFF_5000_0000, 0.0, 1.0),
                "file": "fixtures/native-bug-suite/bug05_batch_float_divergence/repro.py",
                "line": 16,
                "symbol": "forward_batch",
                "runtime_kind": "python",
                "value_before": "0.0",
                "value_after": "1.0",
            }
        ],
    }
    common_lm1 = {
        "seq": 1,
        "name": "arrow_export_inputs",
        "runtime_kind": "arrow_capsule",
        "symbol": "export__arrow_c_stream__",
        "file": "crates/backsplice-py/src/lib.rs",
        "line": 42,
        "args_digest": "sha256:d41b7702",
        "coord": mk_coord(120, 12400, 0x7FFF_5000_0010, 0.0, a),
        "writes": [
            {
                "slot_name": "input_lane0",
                "coord": mk_coord(121, 12480, 0x7FFF_5000_0010, 0.0, a),
                "file": "crates/ext/src/arrow_bridge.rs",
                "line": 31,
                "symbol": "arrow_export_inputs",
                "runtime_kind": "arrow_capsule",
                "value_before": "0.0",
                "value_after": f"{a:.1f}",
            }
        ],
    }

    pass_trace = {
        "run_id": "run-pass-b1",
        "label": "B=1",
        "batch_size": 1,
        "outcome": "pass",
        "landmarks": [
            common_lm0,
            common_lm1,
            {
                "seq": 2,
                "name": "ssm_scan_reduce",
                "runtime_kind": "c_cpp",
                "symbol": "reduce_batch_fp32",
                "file": "fixtures/native-bug-suite/bug05_batch_float_divergence/batch_div.c",
                "line": 18,
                "args_digest": "sha256:aa10bb20",
                "coord": mk_coord(140, 15000, 0x7FFF_5000_0020, 0.0, tree_val),
                "writes": [
                    {
                        "slot_name": "accum_sum",
                        "coord": mk_coord(142, 15210, 0x7FFF_5000_0020, 0.0, tree_val),
                        "file": "fixtures/native-bug-suite/bug05_batch_float_divergence/batch_div.c",
                        "line": 22,
                        "symbol": "reduce_batch_fp32",
                        "runtime_kind": "c_cpp",
                        "value_before": "0.0",
                        "value_after": f"{tree_val:.1f}",
                    },
                    {
                        "slot_name": "logits_out",
                        "coord": mk_coord(148, 15800, 0x7FFF_5000_0024, 0.0, tree_val * 2.0),
                        "file": "fixtures/native-bug-suite/bug05_batch_float_divergence/batch_div.c",
                        "line": 27,
                        "symbol": "epilogue_scale",
                        "runtime_kind": "c_cpp",
                        "value_before": "0.0",
                        "value_after": f"{tree_val * 2.0:.1f}",
                    },
                ],
            },
        ],
    }

    fail_trace = {
        "run_id": "run-fail-b37",
        "label": "B=37",
        "batch_size": 37,
        "outcome": "fail",
        "landmarks": [
            common_lm0,
            common_lm1,
            {
                "seq": 2,
                "name": "ssm_scan_reduce",
                "runtime_kind": "c_cpp",
                "symbol": "reduce_batch_fp32",
                "file": "fixtures/native-bug-suite/bug05_batch_float_divergence/batch_div.c",
                "line": 18,
                "args_digest": "sha256:aa10bb20",
                "coord": mk_coord(140, 15000, 0x7FFF_5000_0020, 0.0, seq_val),
                "writes": [
                    {
                        "slot_name": "accum_sum",
                        "coord": mk_coord(142, 15210, 0x7FFF_5000_0020, 0.0, seq_val),
                        "file": "fixtures/native-bug-suite/bug05_batch_float_divergence/batch_div.c",
                        "line": 22,
                        "symbol": "reduce_batch_fp32",
                        "runtime_kind": "c_cpp",
                        "value_before": "0.0",
                        "value_after": f"{seq_val:.1f}",
                    },
                    {
                        "slot_name": "logits_out",
                        "coord": mk_coord(148, 15800, 0x7FFF_5000_0024, 0.0, seq_val * 2.0),
                        "file": "fixtures/native-bug-suite/bug05_batch_float_divergence/batch_div.c",
                        "line": 27,
                        "symbol": "epilogue_scale",
                        "runtime_kind": "c_cpp",
                        "value_before": "0.0",
                        "value_after": f"{seq_val * 2.0:.1f}",
                    },
                ],
            },
        ],
    }

    write_json(d / "pass.json", pass_trace)
    write_json(d / "fail.json", fail_trace)
    write_json(
        d / "manifest.json",
        {
            "id": "bug05_batch_float_divergence",
            "title": "Batch-dependent FP32 accumulation divergence (B=1 vs B=37)",
            "bug_class": "batch_float_divergence",
            "mode": "diff",
            "description": "Twin-trace bisection isolates earliest root FP32 reduction write where B=1 (pairwise) and B=37 (sequential) diverge.",
            "pass_trace": "pass.json",
            "fail_trace": "fail.json",
            "expected_root_event": 142,
            "expected_root_slot": "accum_sum",
        },
    )


def main() -> None:
    gen_bug01()
    gen_bug02()
    gen_bug03()
    gen_bug04()
    gen_bug05()
    print(f"Generated 5 fixtures in {SUITE_DIR}")


if __name__ == "__main__":
    main()
