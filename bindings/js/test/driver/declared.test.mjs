// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { Declaration, ManagementClient, RestDriver, createClient } from "../../index.mjs";

const bridge = process.env.BIGIP_TEST_BRIDGE;
const client = createClient({ executable: bridge });

const shop = (description, application = "/Common/shop", settings = {}) =>
  new Declaration(application, [{ kind: "tm:ltm:pool", properties: { name: "web", description } }], settings);

test("a declared plan shows its changes and can go back", { skip: !bridge }, () => {
  const plan = client.planDeclared({ previous: shop("before"), desired: shop("after") });
  assert.equal(plan.application.name, "shop");
  assert.equal(plan.action, "replace");
  assert.deepEqual(plan.changes, [{ kind: "tm:ltm:pool", name: "web", action: "update", properties: ["description"] }]);
  assert.equal(client.planDeclared({ previous: plan.desired, desired: plan.previous }).action, "replace");
  assert.equal(client.planDeclared({ desired: shop("after") }).action, "create");
  assert.equal(client.planDeclared({ previous: shop("after") }).action, "delete");
  assert.equal(client.planDeclared({ previous: shop("after"), desired: shop("after") }).action, "unchanged");
  for (const pair of [{}, { previous: shop("after"), desired: shop("after", "/Common/other") }]) {
    assert.throws(() => client.planDeclared(pair), { code: "bigip.protocol.invalid-request" });
  }
});

test("a saved response is compared with a declaration", { skip: !bridge }, () => {
  const properties = { fullPath: "/Common/shop/web", description: "other" };
  const response = { name: "/Common/shop", partition: "Common", resources: [{ kind: "tm:ltm:pool", properties }] };
  const { application, comparison } = client.compareDeclared(shop("after"), response);
  assert.equal(application.resources[0].path.name, "web");
  assert.equal(comparison.unconfirmed[0].doubt, "different");
  assert.throws(() => client.compareDeclared(shop("after", "/Common/other"), response), { code: "bigip.protocol.invalid-request" });
});

test("a rehearsal runs each action and gives each failure its fields", { skip: !bridge }, () => {
  for (const [previous, desired, action] of [
    [null, shop("after"), "create"], [shop("before"), shop("after"), "replace"],
    [shop("after"), shop("after"), "unchanged"], [shop("after"), null, "delete"],
  ]) {
    const applied = client.rehearseDeclared(client.planDeclared({ previous, desired }));
    assert.equal(applied.action, action);
    assert.ok(applied.comparison === null || applied.comparison.confirmed);
  }
  const plan = client.planDeclared({ previous: shop("before"), desired: shop("after") });
  const failure = options => {
    try { client.rehearseDeclared(plan, options); } catch (error) { return error.detail; }
    throw new Error("expected a failure");
  };
  const blocked = failure({ current: shop("other", "/Common/other") });
  assert.deepEqual([blocked.outcome, blocked.delivery, blocked.blockers[0].reason], ["blocked", "NotSent", "absent"]);
  assert.deepEqual(failure({ fault: "refuse" }), { outcome: "refused", application: "/Common/shop", delivery: "Answered" });
  const lost = failure({ fault: "lose_response" });
  assert.deepEqual([lost.outcome, lost.delivery, lost.observed.resources.length], ["uncertain", "MaybeDelivered", 2]);
});

test("an object can have other fields", { skip: !bridge }, () => {
  const rule = text => new Declaration("/Common/shop", [
    { kind: "tm:ltm:rule", properties: { name: "web" }, fromData: { text } },
  ]);
  assert.deepEqual(client.planDeclared({ previous: rule("a"), desired: rule("b") }).changes[0].properties, ["fromData"]);
});

test("a declaration that is not valid has its reason and fields", { skip: !bridge }, () => {
  const declare = (kind, properties) => ({ desired: new Declaration("/Common/shop", [{ kind, properties }]) });
  const web = { kind: "tm:ltm:pool", name: "web" };
  for (const [pair, detail] of [
    [{}, { reason: "no_declaration" }],
    [{ desired: new Declaration("/Common/shop", []) }, { reason: "no_resources", application: "/Common/shop" }],
    [declare("pool", { name: "web" }), { reason: "kind", kind: "pool" }],
    [declare(web.kind, { name: "web", generation: 1 }), { reason: "read_only", ...web, property: "generation" }],
  ]) {
    assert.throws(() => client.planDeclared(pair), error => {
      assert.deepEqual(error.detail, detail);
      return true;
    });
  }
});

test("a declaration refuses a bad path and a setting that replaces a field", () => {
  for (const path of ["shop", "/shop", "/Common/app/shop"]) assert.throws(() => shop("after", path), TypeError);
  assert.throws(() => shop("after", "/Common/shop", { partition: "Other" }), TypeError);
  assert.deepEqual(Object.keys(shop("after", "/Common/shop", { example: true }).toJSON()),
    ["example", "name", "partition", "resources"]);
});

test("a declared check has typed blockers and a comparison", async () => {
  const { ManagementClient } = await import("../../client.mjs");
  const web = { kind: "tm:ltm:pool", name: "web" };
  const stub = new ManagementClient(() => ({
    device: { member: "machineId:one", version: "21.1.0", build: "0.0.26" }, ready: false,
    blockers: [{ reason: "missing_partition", partition: "Store", message: "no Store" },
      { reason: "missing_resource", resource: web, message: "no web" }],
    comparison: { missing: [], unexpected: [], unconfirmed: [{ ...web, property: "monitor", doubt: "not_reported" }], incomplete: true },
  }));
  const rest = stub.adaptor({ authority: "site", driver: new RestDriver({ host: "a", username: "b", password: "c" }) });
  const check = rest.checkDeclared({ previous: shop("before"), desired: null });
  assert.deepEqual(check.blockers.map(({ partition, resource }) => [partition, resource]), [["Store", null], [null, web]]);
  assert.equal(check.comparison.confirmed, false);
  assert.equal(check.comparison.incomplete, true);
  assert.ok(Object.isFrozen(check.comparison.unconfirmed[0]));
});
