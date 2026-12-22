// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl] = process.argv.slice(2);
const { initSync, invoke } = await import(moduleUrl);
const { BindingError, Declaration, useModule } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

useModule(invoke);
const shop = (properties, application = "/Common/shop") =>
  new Declaration(application, [{ kind: "tm:ltm:pool", properties: { name: "web", ...properties } }]);
const plan = Declaration.plan({ previous: shop({ description: "before" }), desired: shop({ description: "after" }) });
assert.equal(plan.action, "replace");
assert.equal(String(plan.application), "/Common/shop");
assert.deepEqual(plan.changes, [{ kind: "tm:ltm:pool", name: "web", action: "update", properties: ["description"] }]);
assert.equal(Declaration.plan({ previous: plan.desired, desired: plan.previous }).action, "replace");
assert.equal(Declaration.plan({ desired: shop({}) }).action, "create");
assert.equal(Declaration.plan({ previous: shop({}) }).action, "delete");
for (const pair of [{}, { previous: shop({}), desired: shop({}, "/Common/other") }, { desired: shop({ password: "x" }) }]) {
  assert.throws(() => Declaration.plan(pair), error =>
    error instanceof BindingError && error.code === "bigip.protocol.invalid-request");
}
assert.throws(() => Declaration.plan({}), error => error.detail.reason === "no_declaration");
const observed = { kind: "tm:ltm:pool", properties: { fullPath: "/Common/shop/web", description: "other" } };
const { application, comparison } = shop({ description: "after" }).compare(
  { name: "/Common/shop", partition: "Common", resources: [observed] });
assert.equal(String(application.resources[0].path), "/Common/shop/web");
assert.equal(comparison.unconfirmed[0].doubt, "different");
// A browser has no connection to a device, so the module does not have this operation.
const refused = JSON.parse(invoke(JSON.stringify({ version: 1, operation: "declared_applications", input: {} })));
assert.ok(refused.error);
console.log("Browser WebAssembly planned an application of the Declarative API offline");
