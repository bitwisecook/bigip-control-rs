// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { RuleTiming } from "../../index.mjs";

const [rule, path] = process.argv.slice(2);
if (!rule || !path) throw new Error("usage: timing.mts RULE STATS.json");

const timing: RuleTiming = RuleTiming.parse(rule, readFileSync(path, "utf8"));
for (const row of timing.events) {
  const counters = [row.executions, row.minCycles, row.aborts];
  console.log(row.event, ...counters.map(value => value?.toString(10) ?? "-"));
}
