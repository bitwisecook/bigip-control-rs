// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl] = process.argv.slice(2);
const { initSync, lookupConnections } = await import(moduleUrl);
const { BrowserRestDriver, driverCapabilities } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

const origin = "https://management.example:9443";
const identity = { member: "machineId:lab", version: "21.1.0.4", build: "0.0.5" };
const query = { endpoints: { client: { ip: "2001:db8::80", routeDomain: 7 }, origin: { port: 8443 } }, maxRows: 10 };
const version = "/mgmt/tm/sys/version";
const member = "/mgmt/tm/cm/device";
const table = "/mgmt/tm/sys/connection?options=cs-client-addr,2001:db8::80%257,ss-server-port,8443,all-properties";
const scope = [version, member, table, version, member];
const targets = () => calls.map(({ target }) => target);
const calls = [];
let scenario = "match";
const controller = new AbortController();
const reason = new Error("cancel during table read");
globalThis.fetch = async (target, options) => {
  assert.equal(target.origin, origin);
  assert.equal(options.method, "GET");
  assert.equal(options.body, undefined);
  assert.equal(options.headers.get("Accept"), "application/json");
  assert.equal(options.headers.get("X-F5-Auth-Token"), "example-token");
  assert.equal(options.credentials, "omit");
  assert.equal(options.redirect, "error");
  assert.equal(options.cache, "no-store");
  calls.push({ target: target.pathname + target.search });
  let body;
  let status = 200;
  switch (targets().at(-1)) {
    case version:
      body = JSON.stringify({ entries: { v: { nestedStats: { entries: {
        Version: { description: identity.version }, Build: { description: identity.build },
      } } } } });
      break;
    case member:
      body = JSON.stringify({ items: [{
        selfDevice: true, machineId: scenario === "changed" && calls.length === 5 ? "other" : "lab",
      }] });
      break;
    case table:
      if (scenario === "abort") controller.abort(reason);
      if (scenario === "rate-limit") status = 429;
      body = scenario === "oversized" ? " ".repeat(2 * 1024 * 1024 + 1) :
        `{"kind":"tm:sys:connection:connectionstats","selfLink":"${scenario === "foreign" ? "https://foreign.example" : origin}${table}",
        "entries":{"row":{"nestedStats":{"entries":{
          "csClientAddr":{"description":"2001:db8::80%7"},"csClientPort":{"value":4321},
          "csServerAddr":{"description":"192.0.2.9"},"csServerPort":{"value":443},
          "ssClientAddr":{"description":"192.0.2.10"},"ssClientPort":{"value":3210},
          "ssServerAddr":{"description":"198.51.100.10"},"ssServerPort":{"value":8443},
          "csBytesIn":{"value":18446744073709551615}
        }}}}}`;
      break;
    default: assert.fail(target.href);
  }
  const response = new Response(body, { status });
  Object.defineProperties(response, {
    url: { value: scenario === "wrong-url" ? "https://foreign.example/" : target.href },
    type: { value: "cors" },
  });
  return response;
};

const driver = new BrowserRestDriver(origin, identity, lookupConnections);
const options = { token: "example-token" };
const sample = await driver.lookupConnections(query, options);
assert.equal(driverCapabilities.connectionLookup, "read-only");
assert.deepEqual(targets(), scope);
assert.deepEqual(sample.device, identity);
assert.deepEqual(sample.query, query);
assert.equal(sample.connections[0].clientLeg.bytesReceived, 18446744073709551615n);
assert.equal(sample.connections[0].appliance.port, 3210);
assert.equal(sample.connections[0].origin.port, 8443);
assert.match(sample.warning, /cannot confirm/);
assert.ok(Math.abs(Date.now() - sample.readStartedAt.secondsSinceEpoch * 1000) < 10_000);

for (const [mode, code, count] of [
  ["changed", "bigip.device.identity-changed", 5],
  ["foreign", "bigip.rest.reply", 3],
  ["rate-limit", "bigip.rest.429", 3],
  ["wrong-url", "bigip.rest.reply", 1],
  ["oversized", "bigip.protocol.too-large", 3],
]) {
  calls.length = 0;
  scenario = mode;
  await assert.rejects(driver.lookupConnections(query, options), { code });
  assert.deepEqual(targets(), scope.slice(0, count));
}
calls.length = 0;
await assert.rejects(driver.lookupConnections({ ...query, maxRows: 0 }, options));
assert.equal(calls.length, 0);
scenario = "abort";
await assert.rejects(driver.lookupConnections(query, { ...options, signal: controller.signal }), error => error === reason);
assert.deepEqual(targets(), scope.slice(0, 3));
assert.throws(() => new BrowserRestDriver("http://management.example", identity, lookupConnections));
console.log("Browser WebAssembly verified scoped Fetch evidence, refusal and cancellation");
