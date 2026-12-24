// SPDX-License-Identifier: MIT

// Show the parts of a monitor rule and of a destination in a web page. There is no connection to a device.

import init, { invoke } from "bigip-control-wasm";
import { Endpoint, MonitorPolicy, useModule } from "bigip-control-wasm/browser";

// Start the WebAssembly module, and give it to the classes. Do this one time for each page.
await init();
useModule(invoke);

// Parse a monitor rule. Show its mode, its minimum and the folder of its first monitor.
const policy = MonitorPolicy.parse("min 1 of { /Common/Checkout/tcp /Common/https }");
console.log(policy.mode, policy.minimum, policy.monitors[0].folder.path);

// Parse a destination. The port "any" is the number 0.
const destination = Endpoint.parse("/Common/App/[2001:db8::1%0]:any");
console.log(destination.address, destination.routeDomain, destination.port);
