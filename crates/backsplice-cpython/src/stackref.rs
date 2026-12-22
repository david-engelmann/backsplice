use serde::{Deserialize, Serialize};

use crate::offsets::PY_VERSION_3_14;

pub const PY_INT_TAG: u64 = 3;
pub const PY_TAG_REFCNT: u64 = 1;

pub const FRAME_OWNED_BY_THREAD: u8 = 0;
pub const FRAME_OWNED_BY_GENERATOR: u8 = 1;
pub const FRAME_OWNED_BY_FRAME_OBJECT: u8 = 2;
pub const FRAME_OWNED_BY_INTERPRETER: u8 = 3;
pub const FRAME_OWNED_BY_CSTACK: u8 = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DecodedStackRef {
    Null,
    TaggedInt { value: i64 },
    ObjectPtr { addr: u64, deferred: bool },
}

/// Decodes a CPython `_PyStackRef` slot on `f_executable` and `localsplus`.
///
/// Rules (verified against CPython 3.14.3 `pycore_stackref.h` and spec):
/// - On 3.14+ (`python_version_hex >= 0x030e0000`):
///   - `bits == 0` -> Null
///   - `(bits & 3) == 3` -> `Py_INT_TAG` inline signed integer `(bits as i64) >> 2`
///   - `free_threaded != 0` -> `bits & !1u64` (0 maps to Null, since `PyStackRef_NULL.bits == 1`)
///   - standard 3.14 -> `bits & !3u64` (0 maps to Null, since `PyStackRef_NULL_BITS == 1`)
/// - On 3.12 / 3.13: raw `PyObject*` pointer (`0` -> Null).
pub fn decode_stackref(bits: u64, free_threaded: bool, python_version_hex: u32) -> DecodedStackRef {
    if bits == 0 {
        return DecodedStackRef::Null;
    }
    if python_version_hex < PY_VERSION_3_14 {
        return DecodedStackRef::ObjectPtr {
            addr: bits,
            deferred: false,
        };
    }
    if (bits & PY_INT_TAG) == PY_INT_TAG {
        return DecodedStackRef::TaggedInt {
            value: (bits as i64) >> 2,
        };
    }
    let masked = if free_threaded {
        bits & !1u64
    } else {
        bits & !3u64
    };
    if masked == 0 {
        return DecodedStackRef::Null;
    }
    DecodedStackRef::ObjectPtr {
        addr: masked,
        deferred: (bits & PY_TAG_REFCNT) != 0,
    }
}

/// Encodes a tagged inline int for tests and fixture generators.
pub fn encode_tagged_int(val: i64) -> u64 {
    ((val as u64) << 2) | PY_INT_TAG
}

/// Returns true when an `_PyInterpreterFrame.owner` denotes a runtime shim
/// boundary that must be filtered out of user frames:
/// both `FRAME_OWNED_BY_INTERPRETER = 3` and `FRAME_OWNED_BY_CSTACK = 4`
/// (and note on 3.12/3.13 `FRAME_OWNED_BY_CSTACK = 3`).
pub fn is_filtered_shim_owner(owner: u8, _python_version_hex: u32) -> bool {
    matches!(owner, FRAME_OWNED_BY_INTERPRETER | FRAME_OWNED_BY_CSTACK)
}
