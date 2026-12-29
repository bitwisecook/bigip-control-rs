// SPDX-License-Identifier: MIT

// Show what each driver can do. A browser has no driver for a live device, so this list is for information.

import { driverCapabilities } from "bigip-control-wasm/browser";

// The list comes with the package, so it needs no WebAssembly module.
const output = document.createElement("pre");
output.textContent = JSON.stringify(driverCapabilities, null, 2);
document.body.append(output);
