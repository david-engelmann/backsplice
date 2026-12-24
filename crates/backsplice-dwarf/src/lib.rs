pub mod classify;
pub mod error;
pub mod eval;
pub mod image;

pub use classify::{classify_runtime, demangle_symbol, lookup_reg_value, x86_64_reg_name};
pub use error::{DwarfError, DwarfResult};
pub use eval::{EvaluatedExpression, OperandAccess, ResolvedLocation, evaluate_dwarf_expression};
pub use image::{DwarfImage, LocalOperandBinding, NativeFrame, SourceLocation};

#[cfg(test)]
mod tests {
    use super::*;
    use backsplice_core::{RuntimeKind, SnapshotAddressSpace};
    use gimli::write::{
        Address, AttributeValue as WAttr, DwarfUnit, EndianVec, Expression as WExpr, LineProgram,
        LineString, Sections,
    };
    use gimli::{Encoding, Format, LittleEndian, Register};
    use object::write::{Object as WObject, SectionKind};
    use object::{Architecture, BinaryFormat, Endianness};
    use std::collections::BTreeMap;

    fn build_synthetic_dwarf_v5_elf() -> Vec<u8> {
        let encoding = Encoding {
            format: Format::Dwarf32,
            version: 5,
            address_size: 8,
        };
        let line_prog = LineProgram::new(
            encoding,
            gimli::LineEncoding::default(),
            LineString::String(b"/src".to_vec()),
            None,
            LineString::String(b"kernel.c".to_vec()),
            None,
        );
        let mut dwarf = DwarfUnit::new(encoding);
        dwarf.unit.line_program = line_prog;

        let dir_id = dwarf.unit.line_program.default_directory();
        let file_id = dwarf.unit.line_program.add_file(
            LineString::String(b"kernel.c".to_vec()),
            dir_id,
            None,
        );
        dwarf
            .unit
            .line_program
            .begin_sequence(Some(Address::Constant(0x401000)));
        dwarf.unit.line_program.row().file = file_id;
        dwarf.unit.line_program.row().line = 42;
        dwarf.unit.line_program.row().address_offset = 0;
        dwarf.unit.line_program.generate_row();
        dwarf.unit.line_program.row().line = 43;
        dwarf.unit.line_program.row().address_offset = 0x10;
        dwarf.unit.line_program.generate_row();
        dwarf.unit.line_program.end_sequence(0x40);

        let root = dwarf.unit.root();
        let sp = dwarf.unit.add(root, gimli::DW_TAG_subprogram);
        {
            let entry = dwarf.unit.get_mut(sp);
            entry.set(gimli::DW_AT_name, WAttr::String(b"accum_kernel".to_vec()));
            entry.set(
                gimli::DW_AT_low_pc,
                WAttr::Address(Address::Constant(0x401000)),
            );
            entry.set(gimli::DW_AT_high_pc, WAttr::Udata(0x40));
            let mut fb = WExpr::new();
            fb.op(gimli::DW_OP_call_frame_cfa);
            entry.set(gimli::DW_AT_frame_base, WAttr::Exprloc(fb));
        }

        // DW_TAG_variable `acc_ptr` located via DW_OP_fbreg(-16) then DW_OP_deref
        let var = dwarf.unit.add(sp, gimli::DW_TAG_variable);
        {
            let entry = dwarf.unit.get_mut(var);
            entry.set(gimli::DW_AT_name, WAttr::String(b"acc_ptr".to_vec()));
            let mut loc = WExpr::new();
            loc.op_fbreg(-16);
            loc.op(gimli::DW_OP_deref);
            entry.set(gimli::DW_AT_location, WAttr::Exprloc(loc));
        }

        // DW_TAG_formal_parameter `scale` located in rdi (reg 5)
        let param = dwarf.unit.add(sp, gimli::DW_TAG_formal_parameter);
        {
            let entry = dwarf.unit.get_mut(param);
            entry.set(gimli::DW_AT_name, WAttr::String(b"scale".to_vec()));
            let mut loc = WExpr::new();
            loc.op_reg(Register(5));
            entry.set(gimli::DW_AT_location, WAttr::Exprloc(loc));
        }

        let mut sections = Sections::new(EndianVec::new(LittleEndian));
        dwarf.write(&mut sections).unwrap();

        let mut obj = WObject::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
        let text = obj.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
        obj.append_section_data(text, &[0x90u8; 0x40], 16);
        let _ = sections.for_each(|id, data| -> gimli::write::Result<()> {
            let sid = obj.add_section(
                Vec::new(),
                id.name().as_bytes().to_vec(),
                SectionKind::Debug,
            );
            obj.append_section_data(sid, data.slice(), 1);
            Ok(())
        });

        let sym = object::write::Symbol {
            name: b"accum_kernel".to_vec(),
            value: 0x401000,
            size: 0x40,
            kind: object::SymbolKind::Text,
            scope: object::SymbolScope::Linkage,
            weak: false,
            section: object::write::SymbolSection::Section(text),
            flags: object::SymbolFlags::None,
        };
        obj.add_symbol(sym);
        obj.write().unwrap()
    }

    #[test]
    fn inv02_dwarf_v5_lookup_and_dw_op_eval() {
        let elf = build_synthetic_dwarf_v5_elf();
        let img = DwarfImage::from_bytes(elf, "libkernel.so").unwrap();
        let loc = img.lookup_location(0x401014).unwrap();
        assert_eq!(loc.file, "kernel.c");
        assert_eq!(loc.line, 43);
        assert_eq!(loc.symbol, "accum_kernel");
        assert_eq!(loc.runtime_kind, RuntimeKind::CCpp);

        // Provide frame memory where [cfa - 16] holds 0x7fff_4000.
        let cfa = 0x7fff_9000u64;
        let mut mem = SnapshotAddressSpace::default();
        mem.insert_bytes(cfa - 16, 0x7fff_4000u64.to_le_bytes().to_vec());
        let mut regs = BTreeMap::new();
        regs.insert("rdi".to_string(), 37u64);
        regs.insert("rsp".to_string(), cfa);

        let bindings = img
            .eval_locals_at(0x401014, &regs, &mem, Some(cfa))
            .unwrap();
        assert_eq!(bindings.len(), 2);
        let acc = bindings.iter().find(|b| b.name == "acc_ptr").unwrap();
        assert_eq!(
            acc.evaluated.location,
            ResolvedLocation::Address { addr: 0x7fff_4000 }
        );
        assert!(acc.evaluated.accesses.iter().any(|a| matches!(
            a,
            OperandAccess::Memory {
                addr: 0x7fff_8ff0,
                ..
            }
        )));
        let scale = bindings.iter().find(|b| b.name == "scale").unwrap();
        assert_eq!(
            scale.evaluated.location,
            ResolvedLocation::Register {
                reg_num: 5,
                reg_name: "rdi".to_string()
            }
        );
    }

    #[test]
    fn inv02_runtime_classification_and_demangling() {
        assert_eq!(
            classify_runtime("__pyfunction_step_trace", "trammel.so", "src/lib.rs"),
            RuntimeKind::RustPyo3
        );
        assert_eq!(
            classify_runtime("export__arrow_c_stream__", "mod.so", "lib.rs"),
            RuntimeKind::ArrowCapsule
        );
        assert_eq!(
            classify_runtime("nb_call_kernel", "nanobind_ext.so", "ext.cpp"),
            RuntimeKind::Nanobind
        );
        assert_eq!(
            classify_runtime("_PyEval_EvalFrameDefault", "libpython3.14t.so", "ceval.c"),
            RuntimeKind::Python
        );
        assert_eq!(
            classify_runtime("reduce_tile", "libkernel.so", "kernel.c"),
            RuntimeKind::CCpp
        );
    }

    #[test]
    fn inv02_dwarf_v5_extended_dw_op_expressions() {
        let encoding = Encoding {
            format: Format::Dwarf32,
            version: 5,
            address_size: 8,
        };
        let mem = SnapshotAddressSpace::default();
        let mut regs = BTreeMap::new();
        regs.insert("rbp".to_string(), 0x7fff_8000u64);
        regs.insert("rax".to_string(), 0x1111_2222u64);
        regs.insert("rdx".to_string(), 0x3333_4444u64);

        // 1. DW_OP_breg6(16) + DW_OP_plus_uconst(8) + DW_OP_stack_value -> Value(rbp + 24)
        let expr_bytes = [
            gimli::DW_OP_breg6.0,
            16, // SLEB128 +16
            gimli::DW_OP_plus_uconst.0,
            8, // ULEB128 8
            gimli::DW_OP_stack_value.0,
        ];
        let expr = gimli::Expression(gimli::EndianSlice::new(
            &expr_bytes,
            gimli::RunTimeEndian::Little,
        ));
        let evaluated = evaluate_dwarf_expression(expr, encoding, &regs, &mem, None, None).unwrap();
        assert_eq!(
            evaluated.location,
            ResolvedLocation::Value { value: 0x7fff_8018 }
        );
        assert!(evaluated.accesses.iter().any(|a| matches!(
            a,
            OperandAccess::Register {
                reg_num: 6,
                reg_name,
                value: 0x7fff_8000
            } if reg_name == "rbp"
        )));

        // 2. Composite 2-piece register location: rax (8B) + rdx (8B)
        let comp_bytes = [
            gimli::DW_OP_reg0.0,
            gimli::DW_OP_piece.0,
            8,
            gimli::DW_OP_reg1.0,
            gimli::DW_OP_piece.0,
            8,
        ];
        let comp_expr = gimli::Expression(gimli::EndianSlice::new(
            &comp_bytes,
            gimli::RunTimeEndian::Little,
        ));
        let comp_eval =
            evaluate_dwarf_expression(comp_expr, encoding, &regs, &mem, None, None).unwrap();
        assert_eq!(
            comp_eval.location,
            ResolvedLocation::Composite { pieces: 2 }
        );

        // 3. Missing register propagates explicit error (no guessing)
        let empty_regs = BTreeMap::new();
        let err_expr = gimli::Expression(gimli::EndianSlice::new(
            &expr_bytes,
            gimli::RunTimeEndian::Little,
        ));
        assert!(
            evaluate_dwarf_expression(err_expr, encoding, &empty_regs, &mem, None, None).is_err()
        );
    }
}
