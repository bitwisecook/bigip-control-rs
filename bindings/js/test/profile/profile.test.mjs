// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createClient } from "../../index.mjs";

const bridge = process.env.BIGIP_TEST_BRIDGE;
const client = createClient({ executable: bridge });
const root = new URL("../../../../", import.meta.url);

test("saved timing preserves full-width, zero and missing counters", { skip: !bridge }, () => {
  const document = readFileSync(new URL("fixtures/profiler/rule-timing.json", root), "utf8");
  const timing = client.parseRuleTiming("/Common/checkout", document);
  assert.equal(timing.path, "/Common/checkout");
  assert.equal(timing.generation, 12n);
  assert.equal(timing.warning, null);
  assert.deepEqual(timing.events, [{
    event: "HTTP_REQUEST", priority: 500n, executions: 9007199254740993n,
    failures: 0n, aborts: null, minCycles: 0n, avgCycles: 18n, maxCycles: 41n,
  }]);
  assert.throws(() => client.parseRuleTiming("/Common/another-rule", document), { code: "bigip.protocol.invalid-request" });
});

test("native profiler counters and bytecode navigation", { skip: !bridge }, () => {
  const raw = readFileSync(new URL("fixtures/profiler/opcode-probe.jsonl", root), "utf8");
  const bytecode = JSON.parse(raw.split("\n")[0]);
  const bytes = text => Buffer.from(text, "hex");
  const disassembly = client.disassemble({
    code: bytes(bytecode.code_hex), source: bytes(bytecode.source_hex), commandCount: bytecode.command_count,
    commandMap: bytes(bytecode.command_map_hex), commandMapOffsets: bytecode.command_map_offsets,
    literals: bytecode.literal_hex?.map(bytes),
  });
  const first = disassembly.instructions[0];
  assert.equal(disassembly.instructionAt(first.pc), first);
  const records = readFileSync(new URL("fixtures/profiler/branch-trace.txt", root), "utf8");
  const replay = client.replay({
    virtualPath: "/Common/checkout_vs",
    rule: "/Common/checkout_branch", event: "HTTP_REQUEST", records,
  });
  assert.equal(typeof replay.opcodeStacks[0].count, "bigint");
  assert.equal(typeof replay.frames[0].firstRawTime, "bigint");
});
