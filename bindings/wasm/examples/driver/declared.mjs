// SPDX-License-Identifier: MIT

// Plan a change of an application of the Declarative API in a web page. There is no connection to a device.

import init, { invoke } from "bigip-control-wasm";
import { Declaration, useModule } from "bigip-control-wasm/browser";

// A declaration holds all the objects of one application. This one has a pool with one member.
const shop = description => new Declaration("/Common/shop", [{
  kind: "tm:ltm:pool",
  properties: { name: "web", description, members: [{ name: "192.0.2.10:80" }] },
}]);

// Start the WebAssembly module, and give it to the classes. Do this one time for each page.
await init();
useModule(invoke);

// Compare the application before and after the change.
const plan = Declaration.plan({ previous: shop("before"), desired: shop("after") });

// Show the action of the plan, and then each change with the names of its properties.
const output = document.createElement("pre");
output.textContent = [
  `${plan.action} ${plan.application}`,
  ...plan.changes.map(({ kind, name, action, properties }) => `${action} ${kind} ${name} ${properties}`),
].join("\n");
document.body.append(output);
