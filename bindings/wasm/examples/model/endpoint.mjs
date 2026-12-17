// SPDX-License-Identifier: MIT

import init, { invoke } from "bigip-control-wasm";
import { createBrowserClient } from "bigip-control-wasm/browser";

await init();
const client = createBrowserClient(invoke);
const policy = client.monitorPolicy("min 1 of { /Common/Checkout/tcp /Common/https }");
console.log(policy.mode, policy.minimum, policy.monitors[0].folder.path);
const destination = client.endpoint("/Common/App/[2001:db8::1%0]:any");
console.log(destination.address, destination.routeDomain, destination.port);
