// SPDX-License-Identifier: MIT

import init, { invoke } from "bigip-control-wasm";
import { Endpoint, MonitorPolicy, useModule } from "bigip-control-wasm/browser";

await init();
useModule(invoke);
const policy = MonitorPolicy.parse("min 1 of { /Common/Checkout/tcp /Common/https }");
console.log(policy.mode, policy.minimum, policy.monitors[0].folder.path);
const destination = Endpoint.parse("/Common/App/[2001:db8::1%0]:any");
console.log(destination.address, destination.routeDomain, destination.port);
