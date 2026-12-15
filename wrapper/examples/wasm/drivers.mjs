// SPDX-License-Identifier: MIT

import init, { invoke } from "@tcl-lsp/bigip-wasm";
import { createBrowserClient } from "@tcl-lsp/bigip-wasm/browser";

await init();
const client = createBrowserClient(invoke);
const output = document.createElement("pre");
output.textContent = JSON.stringify(client.driverCapabilities, null, 2);
document.body.append(output);
