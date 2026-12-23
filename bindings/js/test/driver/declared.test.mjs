// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { Connection, Declaration, RestDriver } from "../../index.mjs";


const shop = (description, application = "/Common/shop", settings = {}) =>
  new Declaration(application, [{ kind: "tm:ltm:pool", properties: { name: "web", description } }], settings);

test("a declared plan shows its changes and can go back", () => {
  const plan = Declaration.plan({ previous: shop("before"), desired: shop("after") });
  assert.equal(plan.application.name, "shop");
  assert.equal(plan.action, "replace");
  assert.deepEqual(plan.changes, [{ kind: "tm:ltm:pool", name: "web", action: "update", properties: ["description"] }]);
  assert.equal(Declaration.plan({ previous: plan.desired, desired: plan.previous }).action, "replace");
  assert.equal(Declaration.plan({ desired: shop("after") }).action, "create");
  assert.equal(Declaration.plan({ previous: shop("after") }).action, "delete");
  assert.equal(Declaration.plan({ previous: shop("after"), desired: shop("after") }).action, "unchanged");
  for (const pair of [{}, { previous: shop("after"), desired: shop("after", "/Common/other") }]) {
    assert.throws(() => Declaration.plan(pair), { code: "bigip.protocol.invalid-request" });
  }
});

test("a saved response is compared with a declaration", () => {
  const properties = { fullPath: "/Common/shop/web", description: "other" };
  const response = { name: "/Common/shop", partition: "Common", resources: [{ kind: "tm:ltm:pool", properties }] };
  const { application, comparison } = shop("after").compare(response);
  assert.equal(application.resources[0].path.name, "web");
  assert.equal(comparison.unconfirmed[0].doubt, "different");
  assert.throws(() => shop("after", "/Common/other").compare(response), { code: "bigip.protocol.invalid-request" });
});

test("a rehearsal runs each action and gives each failure its fields", () => {
  for (const [previous, desired, action] of [
    [null, shop("after"), "create"], [shop("before"), shop("after"), "replace"],
    [shop("after"), shop("after"), "unchanged"], [shop("after"), null, "delete"],
  ]) {
    const applied = Declaration.plan({ previous, desired }).rehearse();
    assert.equal(applied.action, action);
    assert.ok(applied.comparison === null || applied.comparison.confirmed);
  }
  const plan = Declaration.plan({ previous: shop("before"), desired: shop("after") });
  const failure = options => {
    try { plan.rehearse(options); } catch (error) { return error.detail; }
    throw new Error("expected a failure");
  };
  const blocked = failure({ current: shop("other", "/Common/other") });
  assert.deepEqual([blocked.outcome, blocked.delivery, blocked.blockers[0].reason], ["blocked", "not-sent", "absent"]);
  assert.deepEqual(failure({ fault: "refuse" }), { outcome: "refused", application: "/Common/shop", delivery: "answered" });
  const lost = failure({ fault: "lose_response" });
  assert.deepEqual([lost.outcome, lost.delivery, lost.observed.resources.length], ["uncertain", "maybe-delivered", 2]);
});

test("an object can have other fields", () => {
  const rule = text => new Declaration("/Common/shop", [
    { kind: "tm:ltm:rule", properties: { name: "web" }, fromData: { text } },
  ]);
  assert.deepEqual(Declaration.plan({ previous: rule("a"), desired: rule("b") }).changes[0].properties, ["fromData"]);
});

test("a declaration that is not valid has its reason and fields", () => {
  const declare = (kind, properties) => ({ desired: new Declaration("/Common/shop", [{ kind, properties }]) });
  const web = { kind: "tm:ltm:pool", name: "web" };
  for (const [pair, detail] of [
    [{}, { reason: "no_declaration" }],
    [{ desired: new Declaration("/Common/shop", []) }, { reason: "no_resources", application: "/Common/shop" }],
    [declare("pool", { name: "web" }), { reason: "kind", kind: "pool" }],
    [declare(web.kind, { name: "web", generation: 1 }), { reason: "read_only", ...web, property: "generation" }],
  ]) {
    assert.throws(() => Declaration.plan(pair), error => {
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

test("a declared check reads the device and has typed blockers", async () => {
  const answers = {
    "/mgmt/tm/sys/version": { entries: { version: { nestedStats: { entries: {
      Version: { description: "21.1.0" }, Build: { description: "0.0.26" } } } } } },
    "/mgmt/tm/cm/device": { items: [{ selfDevice: true, machineId: "one" }] },
    "/mgmt/shared/declarative/app-service": [],
  };
  const requests = [];
  const rest = new RestDriver(Connection.exchange(({ method, target }) => {
    requests.push(method);
    const body = answers[target];
    return { status: body ? 200 : 404, headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body ?? { code: 404, message: "The requested object was not found." }) };
  }));
  const check = await rest.checkDeclared(Declaration.plan({ previous: shop("before"), desired: null }));
  assert.deepEqual([check.device.version, check.device.build, check.ready], ["21.1.0", "0.0.26", false]);
  assert.ok(check.blockers.some(({ reason, resource }) => reason === "absent" && resource === null));
  assert.equal(check.comparison, null);
  assert.ok(Object.isFrozen(check.blockers[0]));
  assert.ok(requests.every(method => method === "GET"));
  assert.equal((await rest.declaredApplication("/Common/shop")).application, null);
});
