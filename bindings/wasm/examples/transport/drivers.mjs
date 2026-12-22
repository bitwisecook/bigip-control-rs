// SPDX-License-Identifier: MIT

import { driverCapabilities } from "bigip-control-wasm/browser";

const output = document.createElement("pre");
output.textContent = JSON.stringify(driverCapabilities, null, 2);
document.body.append(output);
