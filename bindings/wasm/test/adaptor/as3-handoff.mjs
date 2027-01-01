// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, nativeUrl, exportedDraft] = process.argv.slice(2);
const { initSync, NativeAdaptor, NativeDrivers, NativeFixture, useBrowserClock } = await import(moduleUrl);
const { Adaptor, Connection, FixtureDevice, RestDriver } = await import(nativeUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });
useBrowserClock();

const authority = "site";
const tenant = "Shop";
const path = "/mgmt/shared/appsvcs/declare/Shop";
const declaration = { class: "ADC", schemaVersion: "3.50.0", Shop: {
  class: "Tenant",
  App: { class: "Application", template: "generic",
    web: { class: "Pool", members: [{ servicePort: 443, serverAddresses: ["192.0.2.11"] }] } },
} };

function browserDraft() {
  const fixture = NativeFixture.withPool("/Shop/App/web", "[]");
  const drivers = new NativeDrivers();
  drivers.addFixture(authority, fixture);
  const adaptor = NativeAdaptor.open(drivers);
  const device = adaptor.device(authority);
  try {
    const draft = device.as3Workload(JSON.stringify(declaration), tenant, "payments", "shop-review");
    try {
      assert.equal(draft.run, undefined);
      assert.equal(fixture.commits, 0);
      return draft.stored();
    } finally {
      draft.free();
    }
  } finally {
    device.free();
    adaptor.free();
    drivers.free();
    fixture.free();
  }
}

const lab = FixtureDevice.withPool("/Shop/App/web", []);
const reply = (status, document) => ({
  status, headers: { "content-type": "application/json" }, body: JSON.stringify(document),
});
const requests = [];
let fixtureFailure;
const dispatch = request => {
  const { method, target } = request;
  requests.push([method, target]);
  if (method === "POST") {
    assert.equal(target, path);
    const submitted = JSON.parse(new TextDecoder().decode(request.body));
    assert.equal(submitted.action, "dry-run");
    assert.deepEqual(submitted.declaration.Shop, {
      ...declaration.Shop, controls: { class: "Controls", traceResponse: true },
    });
    return reply(200, {
      results: [{ code: 200, message: "success", dryRun: true, tenant }],
      traces: { ShopDiff: [{ kind: "N", path: ["/Shop/App/web"], command: "ltm pool" }] },
    });
  }
  assert.equal(method, "GET", target);
  if (target === "/mgmt/shared/appsvcs/info") {
    return reply(200, { version: "3.56.0", release: "10", schemaCurrent: "3.56.0", schemaMinimum: "3.0.0" });
  }
  if (target === path + "?showHash=true") {
    return reply(404, { code: 404, message: "declaration in specified path not found" });
  }
  if (target === "/mgmt/tm/auth/partition/Shop") {
    return reply(404, { code: 404, message: "01020036:3: The requested folder (/Shop) was not found." });
  }
  return lab.send(request);
};

const stored = exportedDraft ? readFileSync(exportedDraft, "utf8") : browserDraft();
const portable = JSON.parse(stored);
assert.equal(portable.authority, authority);
assert.equal(portable.owner, "payments");
assert.equal(portable.edits.length, 1);
assert.deepEqual(portable.edits[0].key, { kind: "sys/as3-tenant", name: "/Shop", parent: null });
const driver = new RestDriver(Connection.exchange(request => {
  try {
    return dispatch(request);
  } catch (error) {
    fixtureFailure = error;
    throw error;
  }
}));
const adaptor = Adaptor.open({ [authority]: driver, other: driver });
try {
  const initialReads = requests.length;
  assert.throws(() => adaptor.device("other").restore(stored), { code: "bigip.preview.stored" });
  const tampered = { ...portable, digest: "" };
  const device = adaptor.device(authority);
  assert.throws(() => device.restore(tampered), { code: "bigip.preview.digest" });
  const draft = device.restore(stored);
  try {
    assert.equal(requests.length, initialReads);
    assert.equal(draft.requestId, "shop-review");
    assert.equal(draft.run, null);
    try {
      draft.compare();
    } catch (error) {
      throw fixtureFailure ?? error;
    }
    assert.deepEqual(requests.filter(([method]) => method === "POST"), [["POST", path]]);
    assert.equal(draft.run, null);
    const [unit] = draft.preview().units;
    assert.equal(unit.key.name, "/Shop");
    assert.deepEqual(unit.footprint, ["/Shop", "/Shop/App/web"]);
    const [operation] = unit.operations;
    assert.deepEqual(JSON.parse(operation.change.set.text).review.changes, [
      { effect: "create", kind: "ltm pool", path: "/Shop/App/web", properties: [] },
    ]);
    assert.equal(lab.commits, 0);
    assert.equal(lab.writes, 0);
  } finally {
    draft.close();
  }
} finally {
  adaptor.close();
}
console.log("Browser AS3 draft restored and compared by the native SDK without admission");
