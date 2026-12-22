use std::collections::BTreeMap;

use backsplice_core::AddressSpaceReader;
use gimli::{Encoding, EndianSlice, EvaluationResult, Expression, Location, Piece, Value};
use serde::{Deserialize, Serialize};

use crate::classify::{lookup_reg_value, x86_64_reg_name};
use crate::error::{DwarfError, DwarfResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OperandAccess {
    Register {
        reg_num: u16,
        reg_name: String,
        value: u64,
    },
    Memory {
        addr: u64,
        size: u8,
        value: u64,
    },
    FrameBase {
        addr: u64,
    },
    CallFrameCfa {
        addr: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResolvedLocation {
    Address { addr: u64 },
    Register { reg_num: u16, reg_name: String },
    Value { value: u64 },
    Empty,
    Composite { pieces: usize },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvaluatedExpression {
    pub location: ResolvedLocation,
    pub accesses: Vec<OperandAccess>,
}

pub fn evaluate_dwarf_expression(
    expr: Expression<EndianSlice<'_, gimli::RunTimeEndian>>,
    encoding: Encoding,
    regs: &BTreeMap<String, u64>,
    mem: &dyn AddressSpaceReader,
    frame_base: Option<u64>,
    cfa: Option<u64>,
) -> DwarfResult<EvaluatedExpression> {
    let mut eval = expr.evaluation(encoding);
    let mut accesses = Vec::new();
    let mut result = eval.evaluate()?;
    let mut steps = 0usize;

    loop {
        steps += 1;
        if steps > 128 {
            return Err(DwarfError::Evaluation(
                "DWARF expression exceeded 128 evaluation steps".to_string(),
            ));
        }
        match result {
            EvaluationResult::Complete => break,
            EvaluationResult::RequiresRegister { register, .. } => {
                let val = lookup_reg_value(regs, register.0).ok_or_else(|| {
                    DwarfError::Evaluation(format!("missing register DWARF({})", register.0))
                })?;
                let reg_name = x86_64_reg_name(register.0)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("reg{}", register.0));
                accesses.push(OperandAccess::Register {
                    reg_num: register.0,
                    reg_name,
                    value: val,
                });
                result = eval.resume_with_register(Value::Generic(val))?;
            }
            EvaluationResult::RequiresMemory { address, size, .. } => {
                let read_len = usize::from(size.max(1));
                let bytes = mem.read_bytes(address, read_len)?;
                let mut padded = [0u8; 8];
                let copy_len = read_len.min(8);
                padded[..copy_len].copy_from_slice(&bytes[..copy_len]);
                let val = u64::from_le_bytes(padded);
                accesses.push(OperandAccess::Memory {
                    addr: address,
                    size,
                    value: val,
                });
                result = eval.resume_with_memory(Value::Generic(val))?;
            }
            EvaluationResult::RequiresFrameBase => {
                let fb = frame_base.ok_or_else(|| {
                    DwarfError::Evaluation("expression requires DW_AT_frame_base".to_string())
                })?;
                accesses.push(OperandAccess::FrameBase { addr: fb });
                result = eval.resume_with_frame_base(fb)?;
            }
            EvaluationResult::RequiresCallFrameCfa => {
                let cfa_addr = cfa.ok_or_else(|| {
                    DwarfError::Evaluation("expression requires call frame CFA".to_string())
                })?;
                accesses.push(OperandAccess::CallFrameCfa { addr: cfa_addr });
                result = eval.resume_with_call_frame_cfa(cfa_addr)?;
            }
            other => {
                return Err(DwarfError::Evaluation(format!(
                    "unsupported evaluation request: {other:?}"
                )));
            }
        }
    }

    let pieces: Vec<Piece<_>> = eval.result();
    let location = match pieces.as_slice() {
        [] => ResolvedLocation::Empty,
        [piece] => match piece.location {
            Location::Address { address } => ResolvedLocation::Address { addr: address },
            Location::Register { register } => ResolvedLocation::Register {
                reg_num: register.0,
                reg_name: x86_64_reg_name(register.0)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("reg{}", register.0)),
            },
            Location::Value { value } => ResolvedLocation::Value {
                value: value.to_u64(u64::MAX).unwrap_or(0),
            },
            Location::Empty => ResolvedLocation::Empty,
            _ => ResolvedLocation::Composite { pieces: 1 },
        },
        many => ResolvedLocation::Composite { pieces: many.len() },
    };

    Ok(EvaluatedExpression { location, accesses })
}
