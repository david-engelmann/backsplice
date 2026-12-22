use serde::{Deserialize, Serialize};

use crate::error::{CPythonError, CPythonResult};

pub const PY_DEBUG_COOKIE: [u8; 8] = *b"xdebugpy";
pub const PY_VERSION_3_12: u32 = 0x030c_0000;
pub const PY_VERSION_3_13: u32 = 0x030d_0000;
pub const PY_VERSION_3_14: u32 = 0x030e_0000;

/// Portable mirror of CPython 3.13/3.14/3.14t `_Py_DebugOffsets`
/// (verified against CPython 3.14.3 `Include/internal/pycore_debug_offsets.h`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PyDebugOffsets {
    pub version: u64,
    pub free_threaded: bool,
    // thread_state offsets
    pub tstate_current_frame: u64,
    // interpreter_frame offsets
    pub frame_size: u64,
    pub frame_previous: u64,
    pub frame_executable: u64,
    pub frame_instr_ptr: u64,
    pub frame_localsplus: u64,
    pub frame_owner: u64,
    // code_object offsets
    pub code_filename: u64,
    pub code_name: u64,
    pub code_qualname: u64,
    pub code_firstlineno: u64,
    pub code_argcount: u64,
    pub code_localsplusnames: u64,
    // pyobject / type_object offsets
    pub obj_ob_type: u64,
    pub type_tp_name: u64,
    // container / scalar offsets
    pub tuple_ob_item: u64,
    pub tuple_ob_size: u64,
    pub list_ob_item: u64,
    pub list_ob_size: u64,
    pub float_ob_fval: u64,
    pub long_lv_tag: u64,
    pub long_ob_digit: u64,
    pub bytes_ob_size: u64,
    pub bytes_ob_sval: u64,
    pub unicode_state: u64,
    pub unicode_length: u64,
    pub unicode_ascii_size: u64,
    pub source: String,
}

/// Serialized compact binary header layout matching CPython 3.14 `_Py_DebugOffsets`
/// (379-line `pycore_debug_offsets.h`).
///
/// Exact field byte offsets from `&debug_offsets` (each field is `uint64_t` after `cookie[8]`):
/// - 0x00: `cookie[8]` ("xdebugpy")
/// - 0x08: version
/// - 0x10: free_threaded
/// - 0x18: runtime_state (3 * u64 = 24 bytes)
/// - 0x30: interpreter_state (16 * u64 = 128 bytes)
/// - 0xb0: thread_state (9 * u64 = 72 bytes) -> current_frame at +32 = 0xd0
/// - 0xf8: interpreter_frame (8 * u64 = 64 bytes) -> size, previous, executable, instr_ptr, localsplus, owner, stackpointer, tlbc_index
/// - 0x138: code_object (11 * u64 = 88 bytes) -> size, filename, name, qualname, linetable, firstlineno, argcount, localsplusnames, localspluskinds, co_code_adaptive, co_tlbc
/// - 0x190: pyobject (2 * u64 = 16 bytes) -> size, ob_type
/// - 0x1a0: type_object (4 * u64 = 32 bytes) -> size, tp_name, tp_repr, tp_flags
/// - 0x1c0: tuple_object (3 * u64 = 24 bytes) -> size, ob_item, ob_size
/// - 0x1d8: list_object (3 * u64 = 24 bytes) -> size, ob_item, ob_size
/// - 0x1f0: set_object (4 * u64 = 32 bytes)
/// - 0x210: dict_object (3 * u64 = 24 bytes)
/// - 0x228: float_object (2 * u64 = 16 bytes) -> size, ob_fval
/// - 0x238: long_object (3 * u64 = 24 bytes) -> size, lv_tag, ob_digit
/// - 0x250: bytes_object (3 * u64 = 24 bytes) -> size, ob_size, ob_sval
/// - 0x268: unicode_object (4 * u64 = 32 bytes) -> size, state, length, asciiobject_size
pub const PY314_DEBUG_OFFSETS_MIN_BYTES: usize = 0x288;

fn read_u64_at(buf: &[u8], off: usize) -> CPythonResult<u64> {
    if off + 8 > buf.len() {
        return Err(CPythonError::TruncatedDebugOffsets {
            expected: off + 8,
            actual: buf.len(),
        });
    }
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&buf[off..off + 8]);
    Ok(u64::from_le_bytes(arr))
}

fn write_u64_at(buf: &mut [u8], off: usize, val: u64) {
    buf[off..off + 8].copy_from_slice(&val.to_le_bytes());
}

impl PyDebugOffsets {
    pub fn python_version_hex(&self) -> u32 {
        self.version as u32
    }

    pub fn fallback_3_12() -> Self {
        Self {
            version: PY_VERSION_3_12 as u64,
            free_threaded: false,
            tstate_current_frame: 0x38,
            frame_size: 0x50,
            frame_previous: 0x08,
            frame_executable: 0x00, // f_code in 3.12
            frame_instr_ptr: 0x38,  // prev_instr in 3.12
            frame_localsplus: 0x48,
            frame_owner: 0x46,
            code_filename: 0x70,
            code_name: 0x78,
            code_qualname: 0x80,
            code_firstlineno: 0x44,
            code_argcount: 0x20,
            code_localsplusnames: 0x60,
            obj_ob_type: 0x08,
            type_tp_name: 0x18,
            tuple_ob_item: 0x18,
            tuple_ob_size: 0x10,
            list_ob_item: 0x18,
            list_ob_size: 0x10,
            float_ob_fval: 0x10,
            long_lv_tag: 0x10,
            long_ob_digit: 0x18,
            bytes_ob_size: 0x10,
            bytes_ob_sval: 0x20,
            unicode_state: 0x20,
            unicode_length: 0x10,
            unicode_ascii_size: 0x30,
            source: "fallback_cpython_3_12".to_string(),
        }
    }

    /// Standard synthetic layout matching CPython 3.14 / 3.14t field offsets.
    pub fn reference_3_14(free_threaded: bool) -> Self {
        let obj_header = if free_threaded { 16 } else { 0 };
        Self {
            version: PY_VERSION_3_14 as u64,
            free_threaded,
            tstate_current_frame: 0x38,
            frame_size: if free_threaded { 0x60 } else { 0x58 },
            frame_previous: 0x08,
            frame_executable: 0x00,
            frame_instr_ptr: 0x38,
            frame_localsplus: if free_threaded { 0x50 } else { 0x48 },
            frame_owner: if free_threaded { 0x4a } else { 0x46 },
            code_filename: 0x70 + obj_header,
            code_name: 0x78 + obj_header,
            code_qualname: 0x80 + obj_header,
            code_firstlineno: 0x44 + obj_header,
            code_argcount: 0x20 + obj_header,
            code_localsplusnames: 0x60 + obj_header,
            obj_ob_type: 0x08,
            type_tp_name: 0x18,
            tuple_ob_item: 0x18,
            tuple_ob_size: 0x10,
            list_ob_item: 0x18,
            list_ob_size: 0x10,
            float_ob_fval: 0x10,
            long_lv_tag: 0x10,
            long_ob_digit: 0x18,
            bytes_ob_size: 0x10,
            bytes_ob_sval: 0x20,
            unicode_state: 0x20,
            unicode_length: 0x10,
            unicode_ascii_size: 0x30,
            source: if free_threaded {
                "reference_cpython_3_14t".to_string()
            } else {
                "reference_cpython_3_14".to_string()
            },
        }
    }

    pub fn parse_from_bytes(buf: &[u8]) -> CPythonResult<Self> {
        if buf.len() < 24 {
            return Err(CPythonError::TruncatedDebugOffsets {
                expected: 24,
                actual: buf.len(),
            });
        }
        if buf[..8] != PY_DEBUG_COOKIE {
            return Err(CPythonError::InvalidDebugCookie);
        }
        let version = read_u64_at(buf, 0x08)?;
        let free_threaded = read_u64_at(buf, 0x10)? != 0;

        if buf.len() < PY314_DEBUG_OFFSETS_MIN_BYTES {
            return Err(CPythonError::TruncatedDebugOffsets {
                expected: PY314_DEBUG_OFFSETS_MIN_BYTES,
                actual: buf.len(),
            });
        }

        Ok(Self {
            version,
            free_threaded,
            tstate_current_frame: read_u64_at(buf, 0xd0)?,
            frame_size: read_u64_at(buf, 0xf8)?,
            frame_previous: read_u64_at(buf, 0x100)?,
            frame_executable: read_u64_at(buf, 0x108)?,
            frame_instr_ptr: read_u64_at(buf, 0x110)?,
            frame_localsplus: read_u64_at(buf, 0x118)?,
            frame_owner: read_u64_at(buf, 0x120)?,
            code_filename: read_u64_at(buf, 0x140)?,
            code_name: read_u64_at(buf, 0x148)?,
            code_qualname: read_u64_at(buf, 0x150)?,
            code_firstlineno: read_u64_at(buf, 0x160)?,
            code_argcount: read_u64_at(buf, 0x168)?,
            code_localsplusnames: read_u64_at(buf, 0x170)?,
            obj_ob_type: read_u64_at(buf, 0x198)?,
            type_tp_name: read_u64_at(buf, 0x1a8)?,
            tuple_ob_item: read_u64_at(buf, 0x1c8)?,
            tuple_ob_size: read_u64_at(buf, 0x1d0)?,
            list_ob_item: read_u64_at(buf, 0x1e0)?,
            list_ob_size: read_u64_at(buf, 0x1e8)?,
            float_ob_fval: read_u64_at(buf, 0x230)?,
            long_lv_tag: read_u64_at(buf, 0x240)?,
            long_ob_digit: read_u64_at(buf, 0x248)?,
            bytes_ob_size: read_u64_at(buf, 0x258)?,
            bytes_ob_sval: read_u64_at(buf, 0x260)?,
            unicode_state: read_u64_at(buf, 0x270)?,
            unicode_length: read_u64_at(buf, 0x278)?,
            unicode_ascii_size: read_u64_at(buf, 0x280)?,
            source: "dynamic_py_debug_offsets".to_string(),
        })
    }

    pub fn encode_to_bytes(&self) -> Vec<u8> {
        let mut buf = vec![0u8; PY314_DEBUG_OFFSETS_MIN_BYTES];
        buf[..8].copy_from_slice(&PY_DEBUG_COOKIE);
        write_u64_at(&mut buf, 0x08, self.version);
        write_u64_at(&mut buf, 0x10, if self.free_threaded { 1 } else { 0 });
        write_u64_at(&mut buf, 0xd0, self.tstate_current_frame);
        write_u64_at(&mut buf, 0xf8, self.frame_size);
        write_u64_at(&mut buf, 0x100, self.frame_previous);
        write_u64_at(&mut buf, 0x108, self.frame_executable);
        write_u64_at(&mut buf, 0x110, self.frame_instr_ptr);
        write_u64_at(&mut buf, 0x118, self.frame_localsplus);
        write_u64_at(&mut buf, 0x120, self.frame_owner);
        write_u64_at(&mut buf, 0x140, self.code_filename);
        write_u64_at(&mut buf, 0x148, self.code_name);
        write_u64_at(&mut buf, 0x150, self.code_qualname);
        write_u64_at(&mut buf, 0x160, self.code_firstlineno);
        write_u64_at(&mut buf, 0x168, self.code_argcount);
        write_u64_at(&mut buf, 0x170, self.code_localsplusnames);
        write_u64_at(&mut buf, 0x198, self.obj_ob_type);
        write_u64_at(&mut buf, 0x1a8, self.type_tp_name);
        write_u64_at(&mut buf, 0x1c8, self.tuple_ob_item);
        write_u64_at(&mut buf, 0x1d0, self.tuple_ob_size);
        write_u64_at(&mut buf, 0x1e0, self.list_ob_item);
        write_u64_at(&mut buf, 0x1e8, self.list_ob_size);
        write_u64_at(&mut buf, 0x230, self.float_ob_fval);
        write_u64_at(&mut buf, 0x240, self.long_lv_tag);
        write_u64_at(&mut buf, 0x248, self.long_ob_digit);
        write_u64_at(&mut buf, 0x258, self.bytes_ob_size);
        write_u64_at(&mut buf, 0x260, self.bytes_ob_sval);
        write_u64_at(&mut buf, 0x270, self.unicode_state);
        write_u64_at(&mut buf, 0x278, self.unicode_length);
        write_u64_at(&mut buf, 0x280, self.unicode_ascii_size);
        buf
    }
}
