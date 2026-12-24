// SPDX-License-Identifier: MIT

// Show the encoded path and query of an iControl REST request in a web page. The page sends no request.

import init, { invoke } from "bigip-control-wasm";
import { Route, useModule } from "bigip-control-wasm/browser";

// Start the WebAssembly module, and give it to the classes. Do this one time for each page.
await init();
useModule(invoke);

// Fill the template with the names of a pool and of its member. The library encodes them for the URL.
const target = Route.requestTarget(
  "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
  ["/Common/app/pool", "/Common/2001:db8::1%7.443"],
  { name: "a & b", $select: "fullPath,generation" },
);

// Show the result in the page.
const output = document.createElement("pre");
output.textContent = target;
document.body.append(output);
