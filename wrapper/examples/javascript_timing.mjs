// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { createClient } from "../js/index.mjs";

const [rule, path] = process.argv.slice(2);
if (!rule || !path) throw new Error("usage: javascript_timing.mjs RULE STATS.json");

const timing = createClient().parseRuleTiming(rule, readFileSync(path, "utf8"));
for (const row of timing.events) {
  const counters = [row.executions, row.minCycles, row.aborts];
  console.log(row.event, ...counters.map(value => value?.toString(10) ?? "-"));
}
