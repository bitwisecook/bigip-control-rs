// SPDX-License-Identifier: MIT

import init, { invoke } from "bigip-control-wasm";
import { Declaration, createBrowserClient } from "bigip-control-wasm/browser";

const shop = description => new Declaration("/Common/shop", [{
  kind: "tm:ltm:pool",
  properties: { name: "web", description, members: [{ name: "192.0.2.10:80" }] },
}]);

await init();
const client = createBrowserClient(invoke);
const plan = client.planDeclared({ previous: shop("before"), desired: shop("after") });
const output = document.createElement("pre");
output.textContent = [
  `${plan.action} ${plan.application}`,
  ...plan.changes.map(({ kind, name, action, properties }) => `${action} ${kind} ${name} ${properties}`),
].join("\n");
document.body.append(output);
