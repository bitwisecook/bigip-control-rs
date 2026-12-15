// SPDX-License-Identifier: MIT

import init, { invoke } from "@tcl-lsp/bigip-wasm";
import { createBrowserClient } from "@tcl-lsp/bigip-wasm/browser";

await init();
const client = createBrowserClient(invoke);
const policy = client.monitorPolicy("/Common/tcp");
console.log(policy.monitors[0].name);
const destination = client.endpoint("/Common/App/[2001:db8::1%0]:any");
console.log(destination.address, destination.routeDomain, destination.port);
