// SPDX-License-Identifier: MIT

import init, { invoke } from "bigip-control-wasm";
import { Declaration, useModule } from "bigip-control-wasm/browser";

const shop = description => new Declaration("/Common/shop", [{
  kind: "tm:ltm:pool",
  properties: { name: "web", description, members: [{ name: "192.0.2.10:80" }] },
}]);

await init();
useModule(invoke);
const plan = Declaration.plan({ previous: shop("before"), desired: shop("after") });
const output = document.createElement("pre");
output.textContent = [
  `${plan.action} ${plan.application}`,
  ...plan.changes.map(({ kind, name, action, properties }) => `${action} ${kind} ${name} ${properties}`),
].join("\n");
document.body.append(output);
