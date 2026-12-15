# SPDX-License-Identifier: MIT

import json
from pathlib import Path
import unittest

from f5orchestrator import profile

FIXTURES = Path(__file__).resolve().parents[3] / "fixtures/profiler"


class ProfileTests(unittest.TestCase):
    def test_instruction_source_ranges_are_python_objects(self):
        line = (FIXTURES / "opcode-probe.jsonl").read_text().splitlines()[0]
        record = json.loads(line)
        bytecode = profile.BytecodeRecord(**{
            key: record[key] for key in profile.BytecodeRecord.__dataclass_fields__ if key in record
        })
        result = profile.disassemble(bytecode)
        self.assertTrue(result.instructions)
        self.assertTrue(any(row.source is not None for row in result.instructions))
        self.assertIsInstance(result.instructions[0].pc, int)
        self.assertIsInstance(result.control_flow.blocks, tuple)

        decoded = profile.disassemble(profile.Bytecode(
            code=bytes.fromhex(bytecode.code_hex), source=bytes.fromhex(bytecode.source_hex),
            command_count=bytecode.command_count, command_map=bytes.fromhex(bytecode.command_map_hex),
            command_map_offsets=tuple(bytecode.command_map_offsets),
            literals=tuple(bytes.fromhex(value) for value in bytecode.literal_hex)
            if bytecode.literal_hex is not None else None,
        ))
        self.assertEqual(decoded, result)
        self.assertIs(decoded.instruction_at(decoded.instructions[0].pc), decoded.instructions[0])

    def test_stack_counts_use_native_integers(self):
        captured = profile.Capture(
            "/Common/__tcl_lsp_probe_fu21_s1_vs_b",
            "/Common/__tcl_lsp_probe_fu21_s1_branch",
            "HTTP_REQUEST",
            (FIXTURES / "branch-trace.txt").read_text(),
        )
        result = profile.replay(captured)
        self.assertTrue(result.opcode_stacks)
        self.assertIsInstance(result.opcode_stacks[0].count, int)
        self.assertIsInstance(result.frames[0].first_raw_time, int)
