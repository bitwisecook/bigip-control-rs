// SPDX-License-Identifier: MIT

import init, { invoke } from "@tcl-lsp/bigip-wasm";
import { createBrowserClient } from "@tcl-lsp/bigip-wasm/browser";

await init();
const client = createBrowserClient(invoke);
const target = client.restRequestTarget(
  "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
  ["/Common/app/pool", "/Common/2001:db8::1%7.443"],
  { name: "a & b", $select: "fullPath,generation" },
);
const output = document.createElement("pre");
output.textContent = target;
document.body.append(output);
