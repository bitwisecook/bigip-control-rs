// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { createClient, type RuleTiming } from "../js/index.mjs";

const [rule, path] = process.argv.slice(2);
if (!rule || !path) throw new Error("usage: typescript_timing.mts RULE STATS.json");

const timing: RuleTiming = createClient().parseRuleTiming(rule, readFileSync(path, "utf8"));
for (const { event, executions, minCycles, aborts } of timing.events) {
  const counters = [executions, minCycles, aborts];
  console.log(event, ...counters.map(value => value?.toString(10) ?? "-"));
}
