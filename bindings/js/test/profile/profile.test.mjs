// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { RuleTiming, disassemble, replay } from "../../index.mjs";

const root = new URL("../../../../", import.meta.url);

test("saved timing preserves full-width, zero and missing counters", () => {
  const document = readFileSync(new URL("fixtures/profiler/rule-timing.json", root), "utf8");
  const timing = RuleTiming.parse("/Common/checkout", document);
  assert.equal(timing.path, "/Common/checkout");
  assert.equal(timing.generation, 12n);
  assert.equal(timing.warning, null);
  assert.deepEqual(timing.events, [{
    event: "HTTP_REQUEST", priority: 500n, executions: 9007199254740993n,
    failures: 0n, aborts: null, minCycles: 0n, avgCycles: 18n, maxCycles: 41n,
  }]);
  assert.throws(() => RuleTiming.parse("/Common/another-rule", document), { code: "bigip.protocol.invalid-request" });
});

test("native profiler counters and bytecode navigation", () => {
  const raw = readFileSync(new URL("fixtures/profiler/opcode-probe.jsonl", root), "utf8");
  const bytecode = JSON.parse(raw.split("\n")[0]);
  const bytes = text => Buffer.from(text, "hex");
  const disassembly = disassemble({
    code: bytes(bytecode.code_hex), source: bytes(bytecode.source_hex), commandCount: bytecode.command_count,
    commandMap: bytes(bytecode.command_map_hex), commandMapOffsets: bytecode.command_map_offsets,
    literals: bytecode.literal_hex?.map(bytes),
  });
  const first = disassembly.instructions[0];
  assert.equal(disassembly.instructionAt(first.pc), first);
  const records = readFileSync(new URL("fixtures/profiler/branch-trace.txt", root), "utf8");
  const result = replay({
    virtualPath: "/Common/checkout_vs",
    rule: "/Common/checkout_branch", event: "HTTP_REQUEST", records,
  });
  assert.equal(typeof result.opcodeStacks[0].count, "bigint");
  assert.equal(typeof result.frames[0].firstRawTime, "bigint");
});
