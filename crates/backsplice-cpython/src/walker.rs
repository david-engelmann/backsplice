use backsplice_core::{AddressSpaceReader, PythonLocalVar};
use serde::{Deserialize, Serialize};

use crate::error::CPythonResult;
use crate::offsets::{PY_VERSION_3_13, PY314_DEBUG_OFFSETS_MIN_BYTES, PyDebugOffsets};
use crate::stackref::{DecodedStackRef, decode_stackref, is_filtered_shim_owner};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecodedPythonFrame {
    pub frame_addr: u64,
    pub code_addr: u64,
    pub owner: u8,
    pub name: String,
    pub qualname: String,
    pub filename: String,
    pub firstlineno: u32,
    pub locals: Vec<PythonLocalVar>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonStackWalk {
    pub python_version_hex: u32,
    pub free_threaded: bool,
    pub offsets_source: String,
    pub frames: Vec<DecodedPythonFrame>,
    pub filtered_shim_frames: u32,
}

pub fn read_debug_offsets(
    mem: &dyn AddressSpaceReader,
    runtime_addr: u64,
    python_version_hex: u32,
) -> CPythonResult<PyDebugOffsets> {
    if python_version_hex < PY_VERSION_3_13 {
        return Ok(PyDebugOffsets::fallback_3_12());
    }
    let bytes = mem.read_bytes(runtime_addr, PY314_DEBUG_OFFSETS_MIN_BYTES)?;
    PyDebugOffsets::parse_from_bytes(&bytes)
}

fn read_type_name(
    mem: &dyn AddressSpaceReader,
    obj_addr: u64,
    offsets: &PyDebugOffsets,
) -> Option<String> {
    let type_ptr = mem.read_u64_le(obj_addr + offsets.obj_ob_type).ok()?;
    if type_ptr == 0 {
        return None;
    }
    let name_ptr = mem.read_u64_le(type_ptr + offsets.type_tp_name).ok()?;
    if name_ptr == 0 {
        return None;
    }
    mem.read_cstr(name_ptr, 64).ok()
}

fn read_py_unicode(
    mem: &dyn AddressSpaceReader,
    obj_addr: u64,
    offsets: &PyDebugOffsets,
) -> Option<String> {
    let length = mem.read_i64_le(obj_addr + offsets.unicode_length).ok()?;
    if !(0..=4096).contains(&length) {
        return None;
    }
    let state = mem.read_u32_le(obj_addr + offsets.unicode_state).ok()?;
    let is_ascii = (state & (1 << 6)) != 0;
    let is_compact = (state & (1 << 5)) != 0;
    if is_ascii || is_compact {
        let data_addr = obj_addr + offsets.unicode_ascii_size;
        let bytes = mem.read_bytes(data_addr, length as usize).ok()?;
        return Some(String::from_utf8_lossy(&bytes).into_owned());
    }
    None
}

fn read_py_tuple_strings(
    mem: &dyn AddressSpaceReader,
    tuple_addr: u64,
    offsets: &PyDebugOffsets,
) -> Vec<String> {
    let count = match mem.read_i64_le(tuple_addr + offsets.tuple_ob_size) {
        Ok(n) if (0..=128).contains(&n) => n as usize,
        _ => return Vec::new(),
    };
    let mut names = Vec::with_capacity(count);
    for i in 0..count {
        let item_ptr = match mem.read_u64_le(tuple_addr + offsets.tuple_ob_item + (i as u64) * 8) {
            Ok(p) if p != 0 => p,
            _ => break,
        };
        let s = read_py_unicode(mem, item_ptr, offsets).unwrap_or_else(|| format!("local_{i}"));
        names.push(s);
    }
    names
}

fn format_py_object_repr(
    mem: &dyn AddressSpaceReader,
    obj_addr: u64,
    offsets: &PyDebugOffsets,
) -> (String, String) {
    let type_name = read_type_name(mem, obj_addr, offsets).unwrap_or_else(|| "object".to_string());
    let repr = match type_name.as_str() {
        "str" => read_py_unicode(mem, obj_addr, offsets)
            .map(|s| format!("'{s}'"))
            .unwrap_or_else(|| format!("<str @ 0x{obj_addr:x}>")),
        "int" => {
            if let Ok(tag) = mem.read_u64_le(obj_addr + offsets.long_lv_tag) {
                let sign_bits = tag & 3;
                let digits = tag >> 3;
                if digits == 0 {
                    "0".to_string()
                } else if digits == 1 {
                    let mag = mem
                        .read_u32_le(obj_addr + offsets.long_ob_digit)
                        .unwrap_or(0) as i64;
                    if sign_bits == 2 {
                        format!("{}", -mag)
                    } else {
                        format!("{mag}")
                    }
                } else {
                    format!("<int digits={digits} @ 0x{obj_addr:x}>")
                }
            } else {
                format!("<int @ 0x{obj_addr:x}>")
            }
        }
        "float" => mem
            .read_f64_le(obj_addr + offsets.float_ob_fval)
            .map(|v| {
                if v.is_nan() {
                    "nan".to_string()
                } else {
                    format!("{v}")
                }
            })
            .unwrap_or_else(|_| format!("<float @ 0x{obj_addr:x}>")),
        "bool" => {
            let d = mem
                .read_u32_le(obj_addr + offsets.long_ob_digit)
                .unwrap_or(0);
            if d != 0 {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        "NoneType" => "None".to_string(),
        "bytes" => {
            if let Ok(len) = mem.read_i64_le(obj_addr + offsets.bytes_ob_size)
                && (0..=64).contains(&len)
                && let Ok(raw) = mem.read_bytes(obj_addr + offsets.bytes_ob_sval, len as usize)
            {
                format!("b'{}'", hex::encode(raw))
            } else {
                format!("<bytes @ 0x{obj_addr:x}>")
            }
        }
        "tuple" => {
            let n = mem
                .read_i64_le(obj_addr + offsets.tuple_ob_size)
                .unwrap_or(0);
            format!("<tuple len={n}>")
        }
        "list" => {
            let n = mem
                .read_i64_le(obj_addr + offsets.list_ob_size)
                .unwrap_or(0);
            format!("<list len={n}>")
        }
        "PyCapsule" => format!("<PyCapsule @ 0x{obj_addr:x}>"),
        other => format!("<{other} @ 0x{obj_addr:x}>"),
    };
    (type_name, repr)
}

/// Walks an out-of-process CPython 3.12..3.14 / 3.14t `_PyInterpreterFrame`
/// chain using dynamic `_Py_DebugOffsets`, `_PyStackRef` decoding, and dual
/// `FRAME_OWNED_BY_INTERPRETER = 3` / `FRAME_OWNED_BY_CSTACK = 4` filtering.
pub fn walk_python_frames(
    mem: &dyn AddressSpaceReader,
    runtime_addr: u64,
    thread_state_addr: u64,
    python_version_hint: u32,
    max_depth: usize,
) -> CPythonResult<PythonStackWalk> {
    let offsets = read_debug_offsets(mem, runtime_addr, python_version_hint)?;
    let version_hex = offsets.python_version_hex();
    let free_threaded = offsets.free_threaded;

    let mut frame_addr = mem.read_u64_le(thread_state_addr + offsets.tstate_current_frame)?;
    let mut frames = Vec::new();
    let mut filtered_shim_frames = 0u32;

    for _ in 0..max_depth {
        if frame_addr == 0 {
            break;
        }
        let owner = mem.read_u8(frame_addr + offsets.frame_owner)?;
        let previous = mem.read_u64_le(frame_addr + offsets.frame_previous)?;

        if is_filtered_shim_owner(owner, version_hex) {
            filtered_shim_frames += 1;
            frame_addr = previous;
            continue;
        }

        let exec_bits = mem.read_u64_le(frame_addr + offsets.frame_executable)?;
        let code_addr = match decode_stackref(exec_bits, free_threaded, version_hex) {
            DecodedStackRef::ObjectPtr { addr, .. } => addr,
            DecodedStackRef::Null | DecodedStackRef::TaggedInt { .. } => {
                frame_addr = previous;
                continue;
            }
        };

        let filename = mem
            .read_u64_le(code_addr + offsets.code_filename)
            .ok()
            .and_then(|p| read_py_unicode(mem, p, &offsets))
            .unwrap_or_default();
        let name = mem
            .read_u64_le(code_addr + offsets.code_name)
            .ok()
            .and_then(|p| read_py_unicode(mem, p, &offsets))
            .unwrap_or_else(|| format!("<code @ 0x{code_addr:x}>"));
        let qualname = mem
            .read_u64_le(code_addr + offsets.code_qualname)
            .ok()
            .and_then(|p| read_py_unicode(mem, p, &offsets))
            .unwrap_or_else(|| name.clone());
        let firstlineno = mem
            .read_u32_le(code_addr + offsets.code_firstlineno)
            .unwrap_or(0);
        let names_ptr = mem
            .read_u64_le(code_addr + offsets.code_localsplusnames)
            .unwrap_or(0);
        let local_names = if names_ptr != 0 {
            read_py_tuple_strings(mem, names_ptr, &offsets)
        } else {
            Vec::new()
        };

        let mut locals = Vec::with_capacity(local_names.len());
        for (slot_idx, var_name) in local_names.iter().enumerate() {
            let slot_addr = frame_addr + offsets.frame_localsplus + (slot_idx as u64) * 8;
            let raw_bits = match mem.read_u64_le(slot_addr) {
                Ok(b) => b,
                Err(_) => break,
            };
            match decode_stackref(raw_bits, free_threaded, version_hex) {
                DecodedStackRef::Null => locals.push(PythonLocalVar {
                    name: var_name.clone(),
                    type_name: "null".to_string(),
                    repr: "<unset>".to_string(),
                    raw_stackref_hex: format!("0x{raw_bits:x}"),
                    slot_kind: "null".to_string(),
                }),
                DecodedStackRef::TaggedInt { value } => locals.push(PythonLocalVar {
                    name: var_name.clone(),
                    type_name: "int".to_string(),
                    repr: format!("{value}"),
                    raw_stackref_hex: format!("0x{raw_bits:x}"),
                    slot_kind: "tagged_int".to_string(),
                }),
                DecodedStackRef::ObjectPtr { addr, deferred } => {
                    let (type_name, repr) = format_py_object_repr(mem, addr, &offsets);
                    locals.push(PythonLocalVar {
                        name: var_name.clone(),
                        type_name,
                        repr,
                        raw_stackref_hex: format!("0x{raw_bits:x}"),
                        slot_kind: if deferred {
                            "deferred_ptr".to_string()
                        } else {
                            "ptr".to_string()
                        },
                    });
                }
            }
        }

        frames.push(DecodedPythonFrame {
            frame_addr,
            code_addr,
            owner,
            name,
            qualname,
            filename,
            firstlineno,
            locals,
        });

        frame_addr = previous;
    }

    Ok(PythonStackWalk {
        python_version_hex: version_hex,
        free_threaded,
        offsets_source: offsets.source,
        frames,
        filtered_shim_frames,
    })
}
