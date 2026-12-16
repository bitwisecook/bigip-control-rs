// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Decodes the bytecode of a handler into instructions, source ranges and
//! control flow.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops,
    sync::LazyLock,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tcl_compiler::cfg_layout::assign_lanes;

use super::Counter;

const MAX_CODE: usize = 16_384;

const COMMAND_OUTSIDE_CODE: BytecodeError = BytecodeError::Invalid("a command is outside the code");
const COMMAND_OUTSIDE_SOURCE: BytecodeError =
    BytecodeError::Invalid("a command is outside the source");
const JUMP_WITHOUT_TARGET: BytecodeError =
    BytecodeError::Invalid("a jump does not go to an instruction");

static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../catalogue/tmm-opcodes.json"))
        .expect("the opcode catalogue in this package is valid")
});

#[derive(Deserialize)]
struct Catalogue {
    build: String,
    instructions: Vec<Opcode>,
}

#[derive(Deserialize)]
struct Opcode {
    #[serde(rename = "opcode")]
    byte: u8,
    mnemonic: String,
    operands: Vec<OperandKind>,
}

/// One handler as a capture records it.
#[derive(Deserialize)]
pub(crate) struct Record {
    code_hex: String,
    source_hex: String,
    command_count: usize,
    #[serde(default)]
    literal_hex: Option<Vec<String>>,
    command_map_hex: String,
    command_map_offsets: [usize; 4],
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum OperandKind {
    Int1,
    Int4,
    Uint1,
    Uint4,
}

#[derive(Debug, Serialize)]
pub(crate) struct Operand {
    kind: OperandKind,
    value: i64,
}

impl OperandKind {
    fn read(self, bytes: &mut &[u8]) -> Option<Operand> {
        let value = match self {
            Self::Int1 => i8::from_be_bytes(take(bytes)?).into(),
            Self::Uint1 => u8::from_be_bytes(take(bytes)?).into(),
            Self::Int4 => i32::from_be_bytes(take(bytes)?).into(),
            Self::Uint4 => u32::from_be_bytes(take(bytes)?).into(),
        };
        Some(Operand { kind: self, value })
    }
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = bytes.split_first_chunk()?;
    *bytes = rest;
    Some(*head)
}

/// The reason that a bytecode record is not usable.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BytecodeError {
    #[error("invalid bytecode record")]
    Json(#[from] serde_json::Error),
    /// The catalogue is for one build. The code can come from a different one.
    #[error("invalid bytecode or command map: unknown opcode {byte:#04x} at pc {pc}")]
    UnknownOpcode { pc: usize, byte: u8 },
    #[error("invalid bytecode or command map: {0}")]
    Invalid(&'static str),
}

#[derive(Debug, Serialize)]
pub struct Disassembly {
    pub build: &'static str,
    pub handler_source: String,
    pub handler_source_sha256: String,
    literal_hex: Option<Vec<String>>,
    instructions: Vec<InstructionRow>,
    control_flow: ControlFlow,
}

#[derive(Debug, Serialize)]
struct ControlFlow {
    blocks: Vec<BasicBlock>,
    edges: Vec<FlowEdge>,
}

#[derive(Debug, Serialize)]
struct BasicBlock {
    #[serde(rename = "start_pc")]
    start: usize,
    #[serde(rename = "end_pc")]
    end: usize,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum EdgeKind {
    Taken,
    Fallthrough,
    Goto,
}

#[derive(Debug, Serialize)]
struct FlowEdge {
    from_pc: usize,
    to_pc: usize,
    kind: EdgeKind,
    lane: usize,
}

#[derive(Debug, Serialize)]
struct InstructionRow {
    pc: usize,
    opcode: u8,
    mnemonic: &'static str,
    operand_hex: String,
    operands: Vec<Operand>,
    literal_index: Option<usize>,
    target_pc: Option<usize>,
    fallthrough_pc: Option<usize>,
    source: Option<SourceRange>,
    executions: Option<Counter>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct SourceRange {
    start_byte: usize,
    end_byte: usize,
    pub(crate) start_line: usize,
    end_line: usize,
}

#[derive(Clone, Copy)]
pub(crate) enum Control {
    Next,
    Done,
    Jump(usize),
    Branch(usize),
    /// A trace does not show where the execution continues.
    Unsupported,
}

pub(crate) struct Instruction {
    pub(crate) opcode: u8,
    pub(crate) mnemonic: &'static str,
    pub(crate) operand_hex: String,
    pub(crate) operands: Vec<Operand>,
    pub(crate) literal_index: Option<usize>,
    pub(crate) next: usize,
    pub(crate) source: Option<SourceRange>,
    pub(crate) control: Control,
}

/// The instructions of a handler by their position in the code.
pub(crate) type Code = BTreeMap<usize, Instruction>;

pub(crate) struct Handler {
    source: String,
    literal_hex: Option<Vec<String>>,
    pub(crate) code: Code,
}

/// Decodes a handler from BIG-IP 21.1.0.1. No trace is necessary.
///
/// # Errors
/// Returns an error if the record is malformed or contains an unknown
/// instruction.
pub fn disassemble(bytecode: &str) -> Result<Disassembly, BytecodeError> {
    Ok(Handler::decode(serde_json::from_str(bytecode)?)?.disassembly(None))
}

/// Decodes a bytecode record that is already a JSON value.
///
/// # Errors
/// Returns an error if a field is missing or an instruction is unknown.
pub fn disassemble_value(value: serde_json::Value) -> Result<Disassembly, BytecodeError> {
    Ok(Handler::decode(serde_json::from_value(value)?)?.disassembly(None))
}

impl Handler {
    pub(crate) fn decode(record: Record) -> Result<Self, BytecodeError> {
        let source = from_hex(&record.source_hex, "the source is not hexadecimal")?;
        let source = String::from_utf8(source)
            .map_err(|_| BytecodeError::Invalid("the source is not UTF-8"))?;
        Ok(Self {
            code: decode(&record, &source)?,
            source,
            literal_hex: record.literal_hex,
        })
    }

    /// Gives the number of executions of each instruction, if a trace has them.
    pub(crate) fn disassembly(self, executions: Option<&BTreeMap<usize, u64>>) -> Disassembly {
        Disassembly {
            build: &CATALOGUE.build,
            handler_source_sha256: hex::encode(Sha256::digest(&self.source)),
            handler_source: self.source,
            literal_hex: self.literal_hex,
            control_flow: control_flow(&self.code),
            instructions: instruction_rows(self.code, executions),
        }
    }
}

fn from_hex(text: &str, problem: &'static str) -> Result<Vec<u8>, BytecodeError> {
    hex::decode(text).map_err(|_| BytecodeError::Invalid(problem))
}

fn control_flow(code: &Code) -> ControlFlow {
    let mut starts = BTreeSet::from([0]);
    for inst in code.values() {
        match inst.control {
            Control::Jump(to) | Control::Branch(to) => {
                starts.insert(to);
            }
            _ => {}
        }
        if !matches!(inst.control, Control::Next) && code.contains_key(&inst.next) {
            starts.insert(inst.next);
        }
    }
    let starts: Vec<_> = starts.into_iter().collect();
    let mut blocks = Vec::new();
    let mut edges = Vec::new();
    for (index, &start_pc) in starts.iter().enumerate() {
        let next_block = starts.get(index + 1).copied();
        let (&end_pc, last) = code
            .range(start_pc..next_block.unwrap_or(usize::MAX))
            .next_back()
            .expect("block starts at a decoded instruction");
        blocks.push(BasicBlock {
            start: start_pc,
            end: end_pc,
        });
        let mut edge = |to_pc, kind| {
            edges.push(FlowEdge {
                from_pc: start_pc,
                to_pc,
                kind,
                lane: 0,
            });
        };
        match last.control {
            Control::Branch(to) => {
                edge(to, EdgeKind::Taken);
                if let Some(next) = next_block {
                    edge(next, EdgeKind::Fallthrough);
                }
            }
            Control::Jump(to) => edge(to, EdgeKind::Goto),
            Control::Next => {
                if let Some(next) = next_block {
                    edge(next, EdgeKind::Goto);
                }
            }
            Control::Done | Control::Unsupported => {}
        }
    }
    let spans: Vec<_> = edges
        .iter()
        .map(|edge| {
            (
                starts.binary_search(&edge.from_pc).unwrap(),
                starts.binary_search(&edge.to_pc).unwrap(),
            )
        })
        .collect();
    for (edge, lane) in edges.iter_mut().zip(assign_lanes(&spans)) {
        edge.lane = lane;
    }
    ControlFlow { blocks, edges }
}

fn instruction_rows(code: Code, executions: Option<&BTreeMap<usize, u64>>) -> Vec<InstructionRow> {
    code.into_iter()
        .map(|(pc, inst)| InstructionRow {
            pc,
            opcode: inst.opcode,
            mnemonic: inst.mnemonic,
            operand_hex: inst.operand_hex,
            operands: inst.operands,
            literal_index: inst.literal_index,
            target_pc: match inst.control {
                Control::Branch(to) | Control::Jump(to) => Some(to),
                _ => None,
            },
            fallthrough_pc: matches!(inst.control, Control::Branch(_)).then_some(inst.next),
            source: inst.source,
            executions: executions.map(|counts| Counter(counts.get(&pc).copied().unwrap_or(0))),
        })
        .collect()
}

fn decode(record: &Record, source: &str) -> Result<Code, BytecodeError> {
    let bytes = from_hex(&record.code_hex, "the code is not hexadecimal")?;
    if bytes.is_empty() {
        return Err(BytecodeError::Invalid("the code is empty"));
    }
    if bytes.len() > MAX_CODE || record.command_count > MAX_CODE {
        return Err(BytecodeError::Invalid("the handler is too large"));
    }
    let commands = command_map(record, source, bytes.len())?;
    let mut code = Code::new();
    let mut rest = bytes.as_slice();
    while let Some([byte]) = take(&mut rest) {
        let operand_start = bytes.len() - rest.len();
        let pc = operand_start - 1;
        let opcode = CATALOGUE
            .instructions
            .iter()
            .find(|opcode| opcode.byte == byte)
            .ok_or(BytecodeError::UnknownOpcode { pc, byte })?;
        let operands = opcode
            .operands
            .iter()
            .map(|kind| kind.read(&mut rest))
            .collect::<Option<Vec<_>>>()
            .ok_or(BytecodeError::Invalid("the last instruction is incomplete"))?;
        let next = bytes.len() - rest.len();
        let control = match opcode.mnemonic.as_str() {
            "done" => Control::Done,
            "jump1" | "jump4" => Control::Jump(target(pc, &operands)?),
            "jumpTrue1" | "jumpTrue4" | "jumpFalse1" | "jumpFalse4" => {
                Control::Branch(target(pc, &operands)?)
            }
            "break" | "continue" | "foreach_start4" | "foreach_step4" | "beginCatch4"
            | "endCatch" | "evalStk" | "exprStk" => Control::Unsupported,
            _ => Control::Next,
        };
        let literal_index = matches!(opcode.mnemonic.as_str(), "push1" | "push4")
            .then(|| literal(record, &operands))
            .transpose()?;
        code.insert(
            pc,
            Instruction {
                opcode: byte,
                mnemonic: &opcode.mnemonic,
                operand_hex: hex::encode(&bytes[operand_start..next]),
                operands,
                literal_index,
                next,
                source: innermost(&commands, pc),
                control,
            },
        );
    }
    if code.values().any(|inst| match inst.control {
        Control::Jump(to) | Control::Branch(to) => !code.contains_key(&to),
        _ => false,
    }) {
        return Err(JUMP_WITHOUT_TARGET);
    }
    if commands
        .iter()
        .any(|command| !code.contains_key(&command.code.start))
    {
        return Err(BytecodeError::Invalid(
            "a command does not start at an instruction",
        ));
    }
    Ok(code)
}

fn target(pc: usize, operands: &[Operand]) -> Result<usize, BytecodeError> {
    operands
        .first()
        .and_then(|offset| pc.checked_add_signed(offset.value.try_into().ok()?))
        .ok_or(JUMP_WITHOUT_TARGET)
}

fn literal(record: &Record, operands: &[Operand]) -> Result<usize, BytecodeError> {
    operands
        .first()
        .and_then(|index| usize::try_from(index.value).ok())
        .filter(|&index| {
            record
                .literal_hex
                .as_ref()
                .is_none_or(|literals| index < literals.len())
        })
        .ok_or(BytecodeError::Invalid(
            "an instruction uses a literal that the record does not have",
        ))
}

/// A command of the source, and the part of the code that executes it.
struct Command {
    code: ops::Range<usize>,
    source: SourceRange,
}

/// A command can contain other commands. The smallest one is the most exact.
fn innermost(commands: &[Command], pc: usize) -> Option<SourceRange> {
    commands
        .iter()
        .filter(|command| command.code.contains(&pc))
        .min_by_key(|command| {
            (
                command.code.len(),
                command.source.end_byte - command.source.start_byte,
            )
        })
        .map(|command| command.source)
}

fn command_map(
    record: &Record,
    source: &str,
    code_size: usize,
) -> Result<Vec<Command>, BytecodeError> {
    let data = from_hex(
        &record.command_map_hex,
        "the command map is not hexadecimal",
    )?;
    let [code_starts, code_sizes, source_starts, source_sizes] = record.command_map_offsets;
    if code_starts != 0 {
        return Err(BytecodeError::Invalid(
            "the command map does not start at offset zero",
        ));
    }
    let values = |range: ops::Range<usize>, short: fn(u8) -> i32| {
        let bytes = data.get(range).ok_or(BytecodeError::Invalid(
            "an offset of the command map is out of order or out of range",
        ))?;
        command_values(bytes, short, record.command_count)
    };
    let code_steps = values(code_starts..code_sizes, i32::from)?;
    let code_sizes = values(code_sizes..source_starts, i32::from)?;
    // Commands are in the order of the code, so the source position can go back.
    let source_steps = values(source_starts..source_sizes, |byte| {
        byte.cast_signed().into()
    })?;
    let source_sizes = values(source_sizes..data.len(), i32::from)?;

    let newlines: Vec<_> = source
        .match_indices('\n')
        .map(|(offset, _)| offset)
        .collect();
    let line_at = |byte| newlines.partition_point(|newline| *newline < byte) + 1;
    let after = |start: usize, size: i32| start.checked_add(size.try_into().ok()?);
    let mut pc = 0_usize;
    let mut offset = 0_usize;
    let mut commands = Vec::new();
    let code = code_steps.into_iter().zip(code_sizes);
    let text = source_steps.into_iter().zip(source_sizes);
    for ((code_step, code_length), (source_step, source_length)) in code.zip(text) {
        pc = after(pc, code_step).ok_or(COMMAND_OUTSIDE_CODE)?;
        let end = after(pc, code_length)
            .filter(|&end| end <= code_size)
            .ok_or(COMMAND_OUTSIDE_CODE)?;
        offset = offset
            .checked_add_signed(source_step as isize)
            .ok_or(COMMAND_OUTSIDE_SOURCE)?;
        let source_end = after(offset, source_length)
            .filter(|&end| source.get(offset..end).is_some())
            .ok_or(COMMAND_OUTSIDE_SOURCE)?;
        commands.push(Command {
            code: pc..end,
            source: SourceRange {
                start_byte: offset,
                end_byte: source_end,
                start_line: line_at(offset),
                end_line: line_at(source_end.saturating_sub(1).max(offset)),
            },
        });
    }
    Ok(commands)
}

/// Reads one value for each command. A value is one byte, or the byte 255 and
/// then four bytes.
fn command_values(
    mut bytes: &[u8],
    short: fn(u8) -> i32,
    count: usize,
) -> Result<Vec<i32>, BytecodeError> {
    let mut values = Vec::new();
    while let Some([head]) = take(&mut bytes) {
        values.push(if head == u8::MAX {
            i32::from_be_bytes(take(&mut bytes).ok_or(BytecodeError::Invalid(
                "a value in the command map is incomplete",
            ))?)
        } else {
            short(head)
        });
    }
    if values.len() != count {
        return Err(BytecodeError::Invalid(
            "the command map does not agree with the command count",
        ));
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn catalogue_sizes_agree_with_the_operands() {
        let catalogue: Value =
            serde_json::from_str(include_str!("../../../catalogue/tmm-opcodes.json")).unwrap();
        let rows = catalogue["instructions"].as_array().unwrap();
        assert_eq!(rows.len(), CATALOGUE.instructions.len());
        for (row, opcode) in rows.iter().zip(&CATALOGUE.instructions) {
            let bytes = [0; 16];
            let mut rest = bytes.as_slice();
            for kind in &opcode.operands {
                kind.read(&mut rest).unwrap();
            }
            assert_eq!(
                row["size"],
                1 + bytes.len() - rest.len(),
                "{}",
                opcode.mnemonic
            );
        }
    }

    #[test]
    fn an_error_says_what_is_wrong() {
        let problem = |field: &str, value: Value| {
            let mut record = json!({
                "code_hex": "010000",
                "source_hex": "61",
                "command_count": 1,
                "literal_hex": ["61"],
                "command_map_hex": "00030001",
                "command_map_offsets": [0, 1, 2, 3],
            });
            assert!(disassemble_value(record.clone()).is_ok());
            record[field] = value;
            disassemble_value(record).unwrap_err().to_string()
        };
        for (field, value, reason) in [
            ("code_hex", json!("0x"), "the code is not hexadecimal"),
            ("code_hex", json!(""), "the code is empty"),
            ("code_hex", json!("0100ff"), "unknown opcode 0xff at pc 2"),
            (
                "code_hex",
                json!("000001"),
                "the last instruction is incomplete",
            ),
            (
                "code_hex",
                json!("227f00"),
                "a jump does not go to an instruction",
            ),
            ("literal_hex", json!([]), "a literal"),
            ("command_count", json!(2), "the command count"),
            ("command_map_offsets", json!([0, 1, 2, 9]), "out of range"),
            (
                "command_map_hex",
                json!("00040001"),
                "a command is outside the code",
            ),
            (
                "command_map_hex",
                json!("00030002"),
                "a command is outside the source",
            ),
            (
                "command_map_hex",
                json!("01020001"),
                "a command does not start at an instruction",
            ),
        ] {
            let problem = problem(field, value);
            assert!(problem.contains(reason), "{problem}");
        }
    }
}
