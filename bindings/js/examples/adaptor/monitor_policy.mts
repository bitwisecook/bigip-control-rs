// SPDX-License-Identifier: MIT

import { MonitorPolicy } from "../../index.mjs";

const expression = process.argv[2] ?? "min 1 of { /Common/Checkout/tcp /Common/https }";
const policy: MonitorPolicy = MonitorPolicy.parse(expression);
console.log(policy.mode, policy.minimum);
for (const monitor of policy.monitors) {
  console.log(monitor.partition, monitor.folder.path, monitor.name);
}
