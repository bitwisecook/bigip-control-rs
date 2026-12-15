// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl, rule, path] = process.argv.slice(2);
const { initSync, invoke } = await import(moduleUrl);
const { createBrowserClient } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

const timing = createBrowserClient(invoke).parseRuleTiming(rule, readFileSync(path, "utf8"));
const [row] = timing.events;
assert.equal(timing.generation, 12n);
assert.equal(row.executions, 9007199254740993n);
assert.equal(row.minCycles, 0n);
assert.equal(row.aborts, null);
console.log(row.event, ...[row.executions, row.minCycles, row.aborts].map(value => value?.toString() ?? "-"));
