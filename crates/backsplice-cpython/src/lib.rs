pub mod error;
pub mod matcher;
pub mod offsets;
pub mod stackref;
pub mod walker;

pub use error::{CPythonError, CPythonResult};
pub use matcher::{LibPythonMatch, match_libpython_binary};
pub use offsets::{
    PY_DEBUG_COOKIE, PY_VERSION_3_12, PY_VERSION_3_13, PY_VERSION_3_14,
    PY314_DEBUG_OFFSETS_MIN_BYTES, PyDebugOffsets,
};
pub use stackref::{
    DecodedStackRef, FRAME_OWNED_BY_CSTACK, FRAME_OWNED_BY_FRAME_OBJECT, FRAME_OWNED_BY_GENERATOR,
    FRAME_OWNED_BY_INTERPRETER, FRAME_OWNED_BY_THREAD, PY_INT_TAG, PY_TAG_REFCNT, decode_stackref,
    encode_tagged_int, is_filtered_shim_owner,
};
pub use walker::{DecodedPythonFrame, PythonStackWalk, read_debug_offsets, walk_python_frames};

#[cfg(test)]
mod tests {
    use super::*;
    use backsplice_core::SnapshotAddressSpace;

    fn write_ascii_pyunicode(
        mem: &mut SnapshotAddressSpace,
        addr: u64,
        s: &str,
        offsets: &PyDebugOffsets,
    ) {
        let size = (offsets.unicode_ascii_size as usize) + s.len() + 1;
        let mut buf = vec![0u8; size];
        buf[offsets.unicode_length as usize..offsets.unicode_length as usize + 8]
            .copy_from_slice(&(s.len() as i64).to_le_bytes());
        let state: u32 = (1 << 6) | (1 << 5); // ascii | compact
        buf[offsets.unicode_state as usize..offsets.unicode_state as usize + 4]
            .copy_from_slice(&state.to_le_bytes());
        let start = offsets.unicode_ascii_size as usize;
        buf[start..start + s.len()].copy_from_slice(s.as_bytes());
        mem.insert_bytes(addr, buf);
    }

    fn write_type(
        mem: &mut SnapshotAddressSpace,
        type_addr: u64,
        name_addr: u64,
        name: &str,
        offsets: &PyDebugOffsets,
    ) {
        let mut cstr = name.as_bytes().to_vec();
        cstr.push(0);
        mem.insert_bytes(name_addr, cstr);
        let mut tbuf = vec![0u8; (offsets.type_tp_name as usize) + 8];
        tbuf[offsets.type_tp_name as usize..offsets.type_tp_name as usize + 8]
            .copy_from_slice(&name_addr.to_le_bytes());
        mem.insert_bytes(type_addr, tbuf);
    }

    #[test]
    fn inv02_libpython_matcher_covers_shared_and_static_312_to_319t() {
        let m14t = match_libpython_binary("/usr/lib/x86_64-linux-gnu/libpython3.14t.so.1.0")
            .expect("must match 3.14t");
        assert_eq!(m14t.minor, 14);
        assert!(m14t.free_threaded);
        assert!(m14t.is_shared);

        let m12 = match_libpython_binary("/opt/lib/libpython3.12.so").unwrap();
        assert_eq!(m12.minor, 12);
        assert!(!m12.free_threaded);

        let mstat = match_libpython_binary("/usr/local/bin/python3.14t").unwrap();
        assert!(mstat.is_static);
        assert!(mstat.free_threaded);

        assert!(match_libpython_binary("/usr/lib/libpython3.11.so").is_none());
        assert!(match_libpython_binary("/usr/lib/libc.so.6").is_none());
    }

    #[test]
    fn inv02_stackref_tag_decoding_standard_and_free_threaded() {
        assert_eq!(
            decode_stackref(0, false, PY_VERSION_3_14),
            DecodedStackRef::Null
        );
        assert_eq!(
            decode_stackref(0, true, PY_VERSION_3_14),
            DecodedStackRef::Null
        );
        // PyStackRef_NULL_BITS == 1 masks to 0 -> Null
        assert_eq!(
            decode_stackref(1, false, PY_VERSION_3_14),
            DecodedStackRef::Null
        );
        assert_eq!(
            decode_stackref(1, true, PY_VERSION_3_14),
            DecodedStackRef::Null
        );

        // Tagged int (Py_INT_TAG = 3)
        let tagged = encode_tagged_int(37);
        assert_eq!(
            decode_stackref(tagged, false, PY_VERSION_3_14),
            DecodedStackRef::TaggedInt { value: 37 }
        );
        let neg = encode_tagged_int(-7);
        assert_eq!(
            decode_stackref(neg, true, PY_VERSION_3_14),
            DecodedStackRef::TaggedInt { value: -7 }
        );

        // Free-threaded masks !1u64; standard 3.14 masks !3u64
        assert_eq!(
            decode_stackref(0x1000_0001, true, PY_VERSION_3_14),
            DecodedStackRef::ObjectPtr {
                addr: 0x1000_0000,
                deferred: true
            }
        );
        assert_eq!(
            decode_stackref(0x1000_0002, false, PY_VERSION_3_14),
            DecodedStackRef::ObjectPtr {
                addr: 0x1000_0000,
                deferred: false
            }
        );
        assert_eq!(
            decode_stackref(0x1000_0002, true, PY_VERSION_3_14),
            DecodedStackRef::ObjectPtr {
                addr: 0x1000_0002,
                deferred: false
            }
        );

        // 3.12 passes raw pointers untouched
        assert_eq!(
            decode_stackref(0x1000_0003, false, PY_VERSION_3_12),
            DecodedStackRef::ObjectPtr {
                addr: 0x1000_0003,
                deferred: false
            }
        );
    }

    #[test]
    fn inv02_walk_filters_both_interpreter_and_cstack_shims_314t() {
        let offsets = PyDebugOffsets::reference_3_14(true);
        let mut mem = SnapshotAddressSpace::default();

        let runtime_addr = 0x5000_0000u64;
        mem.insert_bytes(runtime_addr, offsets.encode_to_bytes());

        // Types
        let float_type = 0x6000_1000u64;
        write_type(&mut mem, float_type, 0x6000_1100, "float", &offsets);

        // Strings & tuple for code object
        let filename_obj = 0x6000_2000u64;
        let name_obj = 0x6000_2100u64;
        let qual_obj = 0x6000_2200u64;
        let v0_obj = 0x6000_2300u64;
        let v1_obj = 0x6000_2400u64;
        write_ascii_pyunicode(&mut mem, filename_obj, "train.py", &offsets);
        write_ascii_pyunicode(&mut mem, name_obj, "step_batch", &offsets);
        write_ascii_pyunicode(&mut mem, qual_obj, "Trainer.step_batch", &offsets);
        write_ascii_pyunicode(&mut mem, v0_obj, "batch_size", &offsets);
        write_ascii_pyunicode(&mut mem, v1_obj, "loss", &offsets);

        let tuple_addr = 0x6000_3000u64;
        let mut tbuf = vec![0u8; (offsets.tuple_ob_item as usize) + 16];
        tbuf[offsets.tuple_ob_size as usize..offsets.tuple_ob_size as usize + 8]
            .copy_from_slice(&2i64.to_le_bytes());
        tbuf[offsets.tuple_ob_item as usize..offsets.tuple_ob_item as usize + 8]
            .copy_from_slice(&v0_obj.to_le_bytes());
        tbuf[offsets.tuple_ob_item as usize + 8..offsets.tuple_ob_item as usize + 16]
            .copy_from_slice(&v1_obj.to_le_bytes());
        mem.insert_bytes(tuple_addr, tbuf);

        // Float object for loss = NaN
        let loss_addr = 0x6000_4000u64;
        let mut fbuf = vec![0u8; (offsets.float_ob_fval as usize) + 8];
        fbuf[offsets.obj_ob_type as usize..offsets.obj_ob_type as usize + 8]
            .copy_from_slice(&float_type.to_le_bytes());
        fbuf[offsets.float_ob_fval as usize..offsets.float_ob_fval as usize + 8]
            .copy_from_slice(&f64::NAN.to_le_bytes());
        mem.insert_bytes(loss_addr, fbuf);

        // Code object
        let code_addr = 0x6000_5000u64;
        let mut cbuf = vec![0u8; 0xb0];
        cbuf[offsets.code_filename as usize..offsets.code_filename as usize + 8]
            .copy_from_slice(&filename_obj.to_le_bytes());
        cbuf[offsets.code_name as usize..offsets.code_name as usize + 8]
            .copy_from_slice(&name_obj.to_le_bytes());
        cbuf[offsets.code_qualname as usize..offsets.code_qualname as usize + 8]
            .copy_from_slice(&qual_obj.to_le_bytes());
        cbuf[offsets.code_firstlineno as usize..offsets.code_firstlineno as usize + 4]
            .copy_from_slice(&73u32.to_le_bytes());
        cbuf[offsets.code_localsplusnames as usize..offsets.code_localsplusnames as usize + 8]
            .copy_from_slice(&tuple_addr.to_le_bytes());
        mem.insert_bytes(code_addr, cbuf);

        // Frame chain: shim(CSTACK=4) -> shim(INTERPRETER=3) -> real(THREAD=0) -> null
        let frame_real = 0x7000_1000u64;
        let mut rbuf = vec![0u8; (offsets.frame_localsplus as usize) + 16];
        // f_executable tagged as deferred ptr in 3.14t
        rbuf[offsets.frame_executable as usize..offsets.frame_executable as usize + 8]
            .copy_from_slice(&(code_addr | 1).to_le_bytes());
        rbuf[offsets.frame_owner as usize] = FRAME_OWNED_BY_THREAD;
        // localsplus[0] = tagged int 37
        rbuf[offsets.frame_localsplus as usize..offsets.frame_localsplus as usize + 8]
            .copy_from_slice(&encode_tagged_int(37).to_le_bytes());
        // localsplus[1] = deferred ptr to NaN float
        rbuf[offsets.frame_localsplus as usize + 8..offsets.frame_localsplus as usize + 16]
            .copy_from_slice(&(loss_addr | 1).to_le_bytes());
        mem.insert_bytes(frame_real, rbuf);

        let frame_interp_shim = 0x7000_2000u64;
        let mut ibuf = vec![0u8; 0x60];
        ibuf[offsets.frame_previous as usize..offsets.frame_previous as usize + 8]
            .copy_from_slice(&frame_real.to_le_bytes());
        ibuf[offsets.frame_owner as usize] = FRAME_OWNED_BY_INTERPRETER;
        mem.insert_bytes(frame_interp_shim, ibuf);

        let frame_cstack_shim = 0x7000_3000u64;
        let mut sbuf = vec![0u8; 0x60];
        sbuf[offsets.frame_previous as usize..offsets.frame_previous as usize + 8]
            .copy_from_slice(&frame_interp_shim.to_le_bytes());
        sbuf[offsets.frame_owner as usize] = FRAME_OWNED_BY_CSTACK;
        mem.insert_bytes(frame_cstack_shim, sbuf);

        let tstate = 0x7000_4000u64;
        let mut tsbuf = vec![0u8; 0x60];
        tsbuf[offsets.tstate_current_frame as usize..offsets.tstate_current_frame as usize + 8]
            .copy_from_slice(&frame_cstack_shim.to_le_bytes());
        mem.insert_bytes(tstate, tsbuf);

        let walk = walk_python_frames(&mem, runtime_addr, tstate, PY_VERSION_3_14, 16).unwrap();
        assert!(walk.free_threaded);
        assert_eq!(walk.offsets_source, "dynamic_py_debug_offsets");
        assert_eq!(walk.filtered_shim_frames, 2);
        assert_eq!(walk.frames.len(), 1);
        let f = &walk.frames[0];
        assert_eq!(f.name, "step_batch");
        assert_eq!(f.filename, "train.py");
        assert_eq!(f.firstlineno, 73);
        assert_eq!(f.locals.len(), 2);
        assert_eq!(f.locals[0].name, "batch_size");
        assert_eq!(f.locals[0].repr, "37");
        assert_eq!(f.locals[0].slot_kind, "tagged_int");
        assert_eq!(f.locals[1].name, "loss");
        assert_eq!(f.locals[1].repr, "nan");
        assert_eq!(f.locals[1].slot_kind, "deferred_ptr");
    }

    #[test]
    fn inv02_bad_debug_cookie_rejected() {
        let mut bad = vec![0u8; PY314_DEBUG_OFFSETS_MIN_BYTES];
        bad[..8].copy_from_slice(b"notpydbg");
        assert!(matches!(
            PyDebugOffsets::parse_from_bytes(&bad),
            Err(CPythonError::InvalidDebugCookie)
        ));
    }
}
