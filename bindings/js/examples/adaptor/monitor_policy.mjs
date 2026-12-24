// SPDX-License-Identifier: MIT

// Show the parts of a monitor rule: its mode, the minimum, and the full path of each monitor.
//
// The program reads the rule from its argument. It does not connect to a device.
//
//     node monitor_policy.mjs "min 1 of { /Common/tcp /Common/https }"

import { MonitorPolicy } from "bigip-control";

// A pool has its monitors as one text, in the form that tmsh shows. Parse that text.
// A text that is not a monitor rule gives an InvalidError.
const expression = process.argv[2] ?? "min 1 of { /Common/Checkout/tcp /Common/https }";
const policy = MonitorPolicy.parse(expression);

// The mode "at_least" needs a minimum: a member is up when this number of monitors succeeds.
// For the mode "all", the minimum is null.
console.log(policy.mode, policy.minimum);

// Each monitor has a full path. Show its partition, its folder and its name.
for (const monitor of policy.monitors) {
  console.log(monitor.partition, monitor.folder.path, monitor.name);
}
