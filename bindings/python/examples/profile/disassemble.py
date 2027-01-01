# SPDX-License-Identifier: MIT

"""Disassemble a saved iRule instruction stream and inspect control flow."""

from argparse import ArgumentParser
import json
from pathlib import Path

from bigip_control import profile


def inspect_record(row):
    # Make the record from the saved bytes. A profile of an iRule has one record for each event.
    record = profile.BytecodeRecord(
        code_hex=row["code_hex"], source_hex=row["source_hex"], command_count=row["command_count"],
        command_map_hex=row["command_map_hex"], command_map_offsets=tuple(row["command_map_offsets"]),
        literal_hex=tuple(row["literal_hex"]) if row.get("literal_hex") is not None else None,
    )
    binary = profile.Bytecode(
        code=bytes.fromhex(record.code_hex), source=bytes.fromhex(record.source_hex),
        command_count=record.command_count, command_map=bytes.fromhex(record.command_map_hex),
        command_map_offsets=record.command_map_offsets,
        literals=tuple(bytes.fromhex(value) for value in record.literal_hex) if record.literal_hex is not None else None,
    )
    # The record can have hexadecimal text or bytes. The result is the same.
    listing: profile.Disassembly = profile.disassemble(record)
    assert listing == profile.disassemble(binary)
    # The control flow has blocks of instructions, and the edges between them.
    flow: profile.ControlFlow = listing.control_flow
    print(f"Bytecode: {len(listing.instructions)} instructions, {len(flow.blocks)} blocks, {len(flow.edges)} edges")

    # Find the first instruction that has two ways to continue.
    conditional = (row for row in listing.instructions if row.target_pc is not None and row.fallthrough_pc is not None)
    branch: profile.Instruction | None = next(conditional, None)
    if branch is None:
        return
    target = listing.target(branch)
    assert target is not None and listing.instruction_at(target.pc) == target
    print(f"Branch: {branch.mnemonic} at {branch.pc}; target {target.pc}; fallthrough {branch.fallthrough_pc}")
    if branch.operands and branch.source is not None:
        # The instruction also has the lines of the iRule that it comes from.
        operand: profile.Operand = branch.operands[0]
        source: profile.SourceRange = branch.source
        print(f"Operand: {operand.kind} {operand.value}; source lines {source.start_line}-{source.end_line}")
    # Find the block of that instruction, and the edge that it takes when the condition is true.
    block: profile.BasicBlock = next(block for block in flow.blocks if block.start_pc <= branch.pc <= block.end_pc)
    edge: profile.FlowEdge = next(edge for edge in flow.edges if edge.from_pc == block.start_pc and edge.kind == "taken")
    print(f"Taken edge: {edge.from_pc} -> {edge.to_pc}")


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("record", type=Path, help="A JSON Lines file with the captured handler record")
    args = parser.parse_args()
    # Read only the first record of the file. This connects to no device.
    first = args.record.read_text(encoding="utf-8").splitlines()[0]
    inspect_record(json.loads(first))


if __name__ == "__main__":
    main()
