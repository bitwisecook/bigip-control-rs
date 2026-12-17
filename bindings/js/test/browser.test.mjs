// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { SecretToken } from "../index.mjs";

const probe = new SecretToken("checkout-probe");

test("the browser surface unwraps results and rejects a connected estate before invoking WASM", async () => {
  const exported = await import("../browser.mjs");
  const { createBrowserClient, BrowserBindingError } = exported;
  assert.deepEqual(Object.keys(exported).filter(name => /Resolver|Agent|Value|resolve/.test(name)), []);
  const calls = [];
  const browser = createBrowserClient(request => {
    calls.push(JSON.parse(request));
    if (calls.at(-1).input === "bad") {
      return JSON.stringify({ version: 1, error: { code: "invalid_request", message: "bad monitor" } });
    }
    return JSON.stringify({ version: 1, result: { mode: "all_of", monitors: ["/Common/tcp"] } });
  });
  assert.deepEqual(browser.driverCapabilities, {
    archive: "read-only", rest: "native-host-required", tmsh: "native-host-required",
  });
  assert.equal(Object.isFrozen(browser.driverCapabilities), true);
  assert.equal(browser.monitorPolicy("/Common/tcp").monitors[0].name, "tcp");
  assert.throws(() => browser.monitorPolicy("bad"), error => error instanceof BrowserBindingError && error.code === "invalid_request");
  assert.throws(() => browser.estate({}, { drivers: { east: {} } }), TypeError);
  assert.throws(() => browser.archive({}).rule("/Common/checkout").sampleTiming(), /requires direct REST/);
  assert.throws(() => browser.archive({}).sampleConnections(443), /requires direct REST/);
  assert.throws(() => browser.archive({}).declaredApplications(), /requires direct REST/);
  await assert.rejects(browser.archive({}).writeSecret("ltm monitor http", "/Common/probe", "password", probe), TypeError);
  assert.equal(calls.length, 2);
  assert.equal(browser.adaptor, undefined);
});

test("the browser client reads an archive through its reader", async () => {
  const { createBrowserClient } = await import("../browser.mjs");
  const requests = [];
  const reader = {
    observe(text) {
      requests.push(JSON.parse(text));
      return JSON.stringify({ observation: { state: "unknown" } });
    },
  };
  const invoke = () => JSON.stringify({ version: 1, error: { code: "unsupported", message: "no bridge here" } });
  const snapshot = createBrowserClient(invoke).archive(reader);
  const pool = snapshot.pool("/Tenant/App/web");
  assert.deepEqual(pool.observe("members"), { observation: { state: "unknown" } });
  assert.deepEqual(requests[0].fields, ["members"]);
});
