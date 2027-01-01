// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";

test("the browser package gives each request to the WebAssembly module, and exposes only its scoped REST driver", async () => {
  const exported = await import("../dist/browser.mjs");
  const { BigipError, MonitorPolicy, driverCapabilities, useModule } = exported;
  assert.equal("probeTLSHandshake" in exported, false);
  assert.equal("inspectTLSHandshake" in exported, false);
  assert.equal(typeof exported.verifyTLSRollout, "function");
  assert.equal(typeof exported.BrowserRestDriver, "function");
  // The TCP helpers only review and verify captured evidence or call a supplied host.
  // BrowserRestDriver remains the only exported device driver.
  assert.deepEqual(Object.keys(exported).filter(name =>
    /Resolver|Agent|SecretValue|resolve|Driver|Adaptor|Connection/.test(name)).sort(), [
    "BrowserRestDriver", "importTCPConnectionEvidence", "readHostedTCPConnection", "reviewTCPConnection",
  ]);
  assert.throws(() => MonitorPolicy.parse("/Common/tcp"), { code: "bigip.call.no-native" });
  assert.throws(() => useModule({}), TypeError);

  const calls = [];
  useModule(request => {
    calls.push(JSON.parse(request));
    if (calls.at(-1).input === "bad") {
      return JSON.stringify({ version: 1, error: {
        code: "bigip.protocol.invalid-request", class: "invalid", message: "bad monitor",
      } });
    }
    return JSON.stringify({ version: 1, result: { mode: "all_of", monitors: ["/Common/tcp"] } });
  });
  assert.deepEqual(driverCapabilities, {
    archive: "read-only", rest: "native-host-required", projectedInventory: "host-exchange", tmsh: "native-host-required",
    connectionLookup: "read-only", persistenceCount: "read-only",
    inventory: "read-only",
  });
  assert.equal(Object.isFrozen(driverCapabilities), true);
  assert.equal(MonitorPolicy.parse("/Common/tcp").monitors[0].name, "tcp");
  assert.throws(() => MonitorPolicy.parse("bad"), error => error instanceof BigipError &&
    error.code === "bigip.protocol.invalid-request" && error.class === "invalid");
  assert.deepEqual(calls.map(({ operation }) => operation), ["monitor_policy", "monitor_policy"]);
});

test("a view of the module becomes a view of the package", async () => {
  const { loadedView, objectKey } = await import("../dist/browser.mjs");
  const key = { kind: "ltm/pool", name: "/Tenant/App/web" };
  const member = {
    key: { kind: "ltm/pool/members", name: "a:80" }, source: "archive", presence: "present", revision: null,
    fields: { ratio: { state: "known", value: { type: "integer", value: "9007199254740993" } } }, parts: [],
  };
  const pool = { key, source: "archive", presence: "present", revision: "7",
    fields: { monitor: { state: "unset" }, other: { state: "opaque", raw: "text" } }, parts: [["a:80", member]],
    blocks: [["rules", [{ ...member, key: { kind: "ltm/pool/rules", name: "0" } }]]] };
  const view = loadedView({ document: () => JSON.stringify({ authority: "site", objects: [pool] }) });
  const found = view.observation(objectKey(key));
  assert.equal(found.revision, 7n);
  assert.equal(found.parts.get("a:80").key.equals(objectKey(key).part("ltm/pool/members", "a:80")), true);
  const partKey = objectKey(key).part("ltm/pool/members", "a:80");
  assert.equal(view.observation(partKey), found.parts.get("a:80"));
  assert.equal(found.blocks.get("rules")[0].key.equals(objectKey(key).part("ltm/pool/rules", "0")), true);
  assert.equal(found.field("monitor").state, "unset");
  assert.equal(found.field("other").text, "text");
  assert.equal(found.parts.get("a:80").field("ratio").value.value, 9007199254740993n);
});
