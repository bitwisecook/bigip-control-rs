// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl] = process.argv.slice(2);
const { initSync, NativeAdaptor, NativeDrivers, NativeFixture, useBrowserClock } = await import(moduleUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });
useBrowserClock();

const tenant = {
  class: "Tenant",
  App: { class: "Application", web: {
    class: "Pool", members: [{ servicePort: 443, serverAddresses: ["192.0.2.11"] }],
  } },
};
const document = { class: "ADC", schemaVersion: "3.50.0", Shop: tenant, Other: tenant };
const json = JSON.stringify(document);
const fixture = NativeFixture.withPool("/Shop/App/web", "[]");
const drivers = new NativeDrivers();
drivers.addFixture("site", fixture);
const adaptor = NativeAdaptor.open(drivers);
const device = adaptor.device("site");
const checkError = (callback, code) => assert.throws(callback, error =>
  typeof error === "string" && JSON.parse(error).code === code);

try {
  const draft = device.as3Workload(json, "Shop", "payments", "shop-review");
  try {
    assert.equal(draft.requestId, "shop-review");
    assert.equal(draft.run, undefined);
    const stored = JSON.parse(draft.stored());
    assert.equal(stored.authority, "site");
    assert.equal(stored.owner, "payments");
    const [edit] = stored.edits;
    assert.equal(stored.edits.length, 1);
    assert.deepEqual(edit.key, { kind: "sys/as3-tenant", name: "/Shop", parent: null });
    assert.equal(edit.op, "set");
    const payload = JSON.stringify(edit.value);
    assert.match(payload, /servicePort/);
    assert.doesNotMatch(payload, /Other/);
    const preview = JSON.parse(draft.preview());
    assert.equal(preview.ready, false);
    assert.throws(() => draft.submit(), error => {
      assert.equal(typeof error, "string");
      const record = JSON.parse(error);
      assert.equal(record.code, "bigip.rest.400");
      return true;
    });
    assert.equal(draft.run, undefined);

    const restored = device.restore(draft.stored());
    try {
      assert.equal(restored.requestId, "shop-review");
      assert.equal(restored.run, undefined);
      assert.deepEqual(JSON.parse(restored.stored()).edits, stored.edits);
    } finally {
      restored.free();
    }
  } finally {
    draft.free();
  }

  checkError(() => device.as3Workload("{", "Shop", "payments"), "bigip.wasm.argument");
  checkError(() => device.as3Workload(json, "Missing", "payments"), "bigip.preview.path");
  checkError(() => device.as3Workload(json, "Shop", " "), "bigip.preview.path");
  const sync = { class: "AS3", syncToGroup: "/Common/pair", declaration: document };
  checkError(() => device.as3Workload(JSON.stringify(sync), "Shop", "payments"), "bigip.preview.path");
  assert.equal(fixture.commits, 0);
} finally {
  device.free();
  adaptor.free();
  drivers.free();
  fixture.free();
}
console.log("Browser WebAssembly drafted one AS3 tenant without admission");
