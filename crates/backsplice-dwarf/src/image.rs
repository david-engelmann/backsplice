use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;

use backsplice_core::{AddressSpaceReader, RuntimeKind};
use gimli::{
    AttributeValue, BaseAddresses, CfaRule, DebuggingInformationEntry, Dwarf, EhFrame, EndianSlice,
    Expression, Reader, Register, RegisterRule, RunTimeEndian, SectionId, UnwindContext,
    UnwindSection,
};
use object::{Object, ObjectSection, ObjectSymbol};
use serde::{Deserialize, Serialize};

use crate::classify::{classify_runtime, demangle_symbol, lookup_reg_value};
use crate::error::DwarfResult;
use crate::eval::{EvaluatedExpression, ResolvedLocation, evaluate_dwarf_expression};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLocation {
    pub symbol: String,
    pub demangled_symbol: String,
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub runtime_kind: RuntimeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeFrame {
    pub index: usize,
    pub ip: u64,
    pub cfa: u64,
    pub symbol: String,
    pub file: String,
    pub line: u32,
    pub runtime_kind: RuntimeKind,
    pub module: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalOperandBinding {
    pub name: String,
    pub evaluated: EvaluatedExpression,
    pub watched_addr: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct DwarfImage {
    bytes: Vec<u8>,
    module_path: String,
    endian: RunTimeEndian,
}

impl DwarfImage {
    pub fn from_bytes(bytes: Vec<u8>, module_path: impl Into<String>) -> DwarfResult<Self> {
        let obj = object::File::parse(bytes.as_slice())?;
        let endian = if obj.is_little_endian() {
            RunTimeEndian::Little
        } else {
            RunTimeEndian::Big
        };
        Ok(Self {
            bytes,
            module_path: module_path.into(),
            endian,
        })
    }

    pub fn from_file(path: &Path) -> DwarfResult<Self> {
        let bytes = std::fs::read(path)?;
        Self::from_bytes(bytes, path.display().to_string())
    }

    pub fn module_path(&self) -> &str {
        &self.module_path
    }

    fn load_section<'a>(obj: &'a object::File<'a>, id: SectionId) -> Cow<'a, [u8]> {
        obj.section_by_name(id.name())
            .and_then(|s| s.uncompressed_data().ok())
            .unwrap_or(Cow::Borrowed(&[]))
    }

    fn find_symbol_name<'a>(obj: &'a object::File<'a>, addr: u64) -> Option<String> {
        let mut best: Option<(u64, String)> = None;
        for sym in obj.symbols() {
            let start = sym.address();
            if start == 0 || addr < start {
                continue;
            }
            let size = sym.size();
            let in_range = if size > 0 {
                addr < start.saturating_add(size)
            } else {
                addr.saturating_sub(start) < 0x10000
            };
            if in_range
                && let Ok(name) = sym.name()
                && !name.is_empty()
            {
                match &best {
                    Some((prev_start, _)) if *prev_start >= start => {}
                    _ => best = Some((start, name.to_string())),
                }
            }
        }
        best.map(|(_, name)| name)
    }

    fn with_dwarf<T>(
        &self,
        f: impl FnOnce(&object::File<'_>, &Dwarf<EndianSlice<'_, RunTimeEndian>>) -> DwarfResult<T>,
    ) -> DwarfResult<T> {
        let obj = object::File::parse(self.bytes.as_slice())?;
        let sections = gimli::DwarfSections::load(|id: SectionId| {
            Ok::<Cow<'_, [u8]>, gimli::Error>(Self::load_section(&obj, id))
        })?;
        let dwarf = sections.borrow(|section| EndianSlice::new(section, self.endian));
        f(&obj, &dwarf)
    }

    pub fn lookup_location(&self, addr: u64) -> DwarfResult<SourceLocation> {
        self.with_dwarf(|obj, dwarf| {
            let raw_sym = Self::find_symbol_name(obj, addr).unwrap_or_default();
            let demangled = demangle_symbol(&raw_sym);
            let mut file = String::new();
            let mut line = 0u32;
            let mut column = 0u32;

            let mut units = dwarf.units();
            'outer: while let Some(header) = units.next()? {
                let unit = match dwarf.unit(header) {
                    Ok(u) => u,
                    Err(_) => continue,
                };
                if let Some(program) = unit.line_program.clone() {
                    let mut rows = program.rows();
                    let mut prev_file = String::new();
                    let mut prev_line = 0u32;
                    let mut prev_col = 0u32;
                    let mut prev_addr: Option<u64> = None;

                    while let Some((hdr, row)) = rows.next_row()? {
                        let row_addr = row.address();
                        if row.end_sequence() {
                            if let Some(pa) = prev_addr
                                && addr >= pa
                                && addr < row_addr
                            {
                                file = prev_file;
                                line = prev_line;
                                column = prev_col;
                                break 'outer;
                            }
                            prev_addr = None;
                            continue;
                        }
                        if let Some(pa) = prev_addr
                            && addr >= pa
                            && addr < row_addr
                        {
                            file = prev_file;
                            line = prev_line;
                            column = prev_col;
                            break 'outer;
                        }
                        if addr == row_addr {
                            file = row
                                .file(hdr)
                                .and_then(|fe| dwarf.attr_string(&unit, fe.path_name()).ok())
                                .and_then(|s| s.to_string().ok().map(|r| r.to_owned()))
                                .unwrap_or_default();
                            line = row.line().map(|l| l.get() as u32).unwrap_or(0);
                            column = match row.column() {
                                gimli::ColumnType::LeftEdge => 0,
                                gimli::ColumnType::Column(c) => c.get() as u32,
                            };
                            break 'outer;
                        }
                        prev_addr = Some(row_addr);
                        prev_file = row
                            .file(hdr)
                            .and_then(|fe| dwarf.attr_string(&unit, fe.path_name()).ok())
                            .and_then(|s| s.to_string().ok().map(|r| r.to_owned()))
                            .unwrap_or_default();
                        prev_line = row.line().map(|l| l.get() as u32).unwrap_or(0);
                        prev_col = match row.column() {
                            gimli::ColumnType::LeftEdge => 0,
                            gimli::ColumnType::Column(c) => c.get() as u32,
                        };
                    }
                }
            }

            let runtime_kind = classify_runtime(&demangled, &self.module_path, &file);
            Ok(SourceLocation {
                symbol: raw_sym,
                demangled_symbol: demangled,
                file,
                line,
                column,
                runtime_kind,
            })
        })
    }

    pub fn eval_locals_at(
        &self,
        pc: u64,
        regs: &BTreeMap<String, u64>,
        mem: &dyn AddressSpaceReader,
        cfa: Option<u64>,
    ) -> DwarfResult<Vec<LocalOperandBinding>> {
        self.with_dwarf(|_obj, dwarf| {
            let mut bindings = Vec::new();
            let mut units = dwarf.units();
            while let Some(header) = units.next()? {
                let unit = match dwarf.unit(header) {
                    Ok(u) => u,
                    Err(_) => continue,
                };
                let unit_ref = unit.unit_ref(dwarf);
                let mut entries = unit_ref.entries();
                let mut current_subprogram_matches = false;
                let mut current_frame_base: Option<u64> = cfa;

                while let Some(entry) = entries.next_dfs()? {
                    match entry.tag() {
                        gimli::DW_TAG_subprogram => {
                            current_subprogram_matches = entry_covers_pc(&unit_ref, entry, pc)?;
                            if current_subprogram_matches {
                                current_frame_base =
                                    eval_frame_base(&unit_ref, entry, pc, regs, mem, cfa).or(cfa);
                            }
                        }
                        gimli::DW_TAG_variable | gimli::DW_TAG_formal_parameter
                            if current_subprogram_matches =>
                        {
                            let name = entry
                                .attr_value(gimli::DW_AT_name)
                                .and_then(|v| dwarf.attr_string(&unit, v).ok())
                                .and_then(|s| s.to_string().ok().map(|r| r.to_owned()))
                                .unwrap_or_default();
                            if name.is_empty() {
                                continue;
                            }
                            if let Some(expr) = resolve_location_expr(&unit_ref, entry, pc)? {
                                let evaluated = evaluate_dwarf_expression(
                                    expr,
                                    unit.encoding(),
                                    regs,
                                    mem,
                                    current_frame_base,
                                    cfa,
                                )?;
                                let watched_addr = match evaluated.location {
                                    ResolvedLocation::Address { addr } => Some(addr),
                                    _ => None,
                                };
                                bindings.push(LocalOperandBinding {
                                    name,
                                    evaluated,
                                    watched_addr,
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }
            Ok(bindings)
        })
    }

    /// Unwinds x86-64 native frames using `.eh_frame` CFI rules via `gimli 0.34`.
    pub fn unwind_frames(
        &self,
        initial_regs: &BTreeMap<String, u64>,
        mem: &dyn AddressSpaceReader,
        max_depth: usize,
    ) -> DwarfResult<Vec<NativeFrame>> {
        let obj = object::File::parse(self.bytes.as_slice())?;
        let eh_data = obj
            .section_by_name(".eh_frame")
            .and_then(|s| s.uncompressed_data().ok())
            .unwrap_or(Cow::Borrowed(&[]));
        let eh_frame_addr = obj
            .section_by_name(".eh_frame")
            .map(|s| s.address())
            .unwrap_or(0);
        let text_addr = obj
            .section_by_name(".text")
            .map(|s| s.address())
            .unwrap_or(0);

        let eh_frame = EhFrame::new(eh_data.as_ref(), self.endian);
        let bases = BaseAddresses::default()
            .set_eh_frame(eh_frame_addr)
            .set_text(text_addr);
        let mut ctx = UnwindContext::new();
        let mut regs = initial_regs.clone();
        let mut frames = Vec::new();

        for idx in 0..max_depth {
            let ip = match regs.get("rip").copied() {
                Some(addr) if addr != 0 => addr,
                _ => break,
            };
            let lookup_ip = if idx == 0 { ip } else { ip.saturating_sub(1) };
            let loc = self.lookup_location(lookup_ip)?;

            let mut cfa = regs.get("rsp").copied().unwrap_or(0);
            let mut next_regs = regs.clone();
            let mut unwound = false;

            if !eh_data.is_empty()
                && let Ok(row) = eh_frame.unwind_info_for_address(
                    &bases,
                    &mut ctx,
                    lookup_ip,
                    EhFrame::cie_from_offset,
                )
            {
                cfa = match row.cfa() {
                    CfaRule::RegisterAndOffset { register, offset } => {
                        let base = lookup_reg_value(&regs, register.0).unwrap_or(0);
                        (base as i64).wrapping_add(*offset) as u64
                    }
                    CfaRule::Expression(_) => cfa,
                };
                // x86-64: rbp=6, rsp=7, rip=16
                next_regs.insert("rsp".to_string(), cfa);
                if let Some(RegisterRule::Offset(off)) = row.register(Register(6)) {
                    let slot = (cfa as i64).wrapping_add(off) as u64;
                    if let Ok(saved_rbp) = mem.read_u64_le(slot) {
                        next_regs.insert("rbp".to_string(), saved_rbp);
                    }
                }
                if let Some(RegisterRule::Offset(off)) = row.register(Register(16)) {
                    let slot = (cfa as i64).wrapping_add(off) as u64;
                    if let Ok(ret_ip) = mem.read_u64_le(slot) {
                        next_regs.insert("rip".to_string(), ret_ip);
                        unwound = ret_ip != 0 && ret_ip != ip;
                    }
                }
            }

            frames.push(NativeFrame {
                index: idx,
                ip,
                cfa,
                symbol: if loc.demangled_symbol.is_empty() {
                    format!("0x{ip:x}")
                } else {
                    loc.demangled_symbol
                },
                file: loc.file,
                line: loc.line,
                runtime_kind: loc.runtime_kind,
                module: self.module_path.clone(),
            });

            if !unwound {
                // Frame-pointer fallback (rbp chain) when CFI entry is absent.
                let rbp = regs.get("rbp").copied().unwrap_or(0);
                if rbp == 0 {
                    break;
                }
                let saved_rbp = match mem.read_u64_le(rbp) {
                    Ok(v) => v,
                    Err(_) => break,
                };
                let ret_ip = match mem.read_u64_le(rbp.saturating_add(8)) {
                    Ok(v) if v != 0 && v != ip => v,
                    _ => break,
                };
                next_regs.insert("rbp".to_string(), saved_rbp);
                next_regs.insert("rsp".to_string(), rbp.saturating_add(16));
                next_regs.insert("rip".to_string(), ret_ip);
            }
            regs = next_regs;
        }
        Ok(frames)
    }
}

fn entry_covers_pc<R: Reader>(
    unit: &gimli::UnitRef<'_, R>,
    entry: &DebuggingInformationEntry<R>,
    pc: u64,
) -> DwarfResult<bool> {
    let low = match entry.attr_value(gimli::DW_AT_low_pc) {
        Some(v) => unit.attr_address(v)?,
        None => None,
    };
    let Some(low_pc) = low else {
        return Ok(false);
    };
    let Some(high_val) = entry.attr_value(gimli::DW_AT_high_pc) else {
        return Ok(false);
    };
    let high_pc = match high_val {
        AttributeValue::Udata(size) => low_pc.saturating_add(size),
        AttributeValue::Data1(size) => low_pc.saturating_add(u64::from(size)),
        AttributeValue::Data2(size) => low_pc.saturating_add(u64::from(size)),
        AttributeValue::Data4(size) => low_pc.saturating_add(u64::from(size)),
        AttributeValue::Data8(size) => low_pc.saturating_add(size),
        other => unit.attr_address(other)?.unwrap_or(low_pc),
    };
    Ok(pc >= low_pc && pc < high_pc)
}

fn resolve_location_expr<'a>(
    unit: &gimli::UnitRef<'a, EndianSlice<'a, RunTimeEndian>>,
    entry: &DebuggingInformationEntry<EndianSlice<'a, RunTimeEndian>>,
    pc: u64,
) -> DwarfResult<Option<Expression<EndianSlice<'a, RunTimeEndian>>>> {
    let Some(attr) = entry.attr_value(gimli::DW_AT_location) else {
        return Ok(None);
    };
    if let Some(expr) = attr.exprloc_value() {
        return Ok(Some(expr));
    }
    if let Some(offset) = unit.attr_locations_offset(attr)? {
        let mut locs = unit.locations(offset)?;
        while let Some(loc) = locs.next()? {
            if pc >= loc.range.begin && pc < loc.range.end {
                return Ok(Some(loc.data));
            }
        }
    }
    Ok(None)
}

fn eval_frame_base<'a>(
    unit: &gimli::UnitRef<'a, EndianSlice<'a, RunTimeEndian>>,
    entry: &DebuggingInformationEntry<EndianSlice<'a, RunTimeEndian>>,
    pc: u64,
    regs: &BTreeMap<String, u64>,
    mem: &dyn AddressSpaceReader,
    cfa: Option<u64>,
) -> Option<u64> {
    let attr = entry.attr_value(gimli::DW_AT_frame_base)?;
    let expr = if let Some(e) = attr.exprloc_value() {
        e
    } else {
        let offset = unit.attr_locations_offset(attr).ok()??;
        let mut locs = unit.locations(offset).ok()?;
        let mut found = None;
        while let Ok(Some(loc)) = locs.next() {
            if pc >= loc.range.begin && pc < loc.range.end {
                found = Some(loc.data);
                break;
            }
        }
        found?
    };
    let ev = evaluate_dwarf_expression(expr, unit.encoding(), regs, mem, None, cfa).ok()?;
    match ev.location {
        ResolvedLocation::Address { addr } => Some(addr),
        ResolvedLocation::Value { value } => Some(value),
        ResolvedLocation::Register { reg_num, .. } => lookup_reg_value(regs, reg_num),
        _ => None,
    }
}
