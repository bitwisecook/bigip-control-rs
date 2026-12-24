// SPDX-License-Identifier: MIT

// Show the processor cycles of each event of an iRule, from a saved answer of iControl REST.
//
// The program reads a file. It does not connect to a device.
//
//     node timing.mts /Common/checkout stats.json

import { readFileSync } from "node:fs";
import { RuleTiming } from "bigip-control";

const [rule, path] = process.argv.slice(2);
if (!rule || !path) throw new Error("usage: timing.mts RULE STATS.json");

// Give the text of the file to the library. Do not use JSON.parse first, because it loses digits of large counters.
const timing = RuleTiming.parse(rule, readFileSync(path, "utf8"));

// Each row is one event, such as HTTP_REQUEST. A counter is a bigint.
// It is null if the answer does not have it, and the program then shows "-".
for (const row of timing.events) {
  const counters = [row.executions, row.minCycles, row.aborts];
  console.log(row.event, ...counters.map(value => value?.toString() ?? "-"));
}
