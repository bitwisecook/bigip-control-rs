// SPDX-License-Identifier: MIT

import { createClient, type NativeMonitorPolicy } from "../js/index.mjs";

const client = createClient(); // bigip-control-bridge on PATH
const expression = process.argv[2] ?? "min 1 of { /Common/Checkout/tcp /Common/https }";
const policy: NativeMonitorPolicy = client.monitorPolicy(expression);
console.log(policy.mode, policy.minimum);
for (const monitor of policy.monitors) {
  console.log(monitor.partition, monitor.folder.path, monitor.name);
}
