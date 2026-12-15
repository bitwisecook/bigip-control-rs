// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl, format, path] = process.argv.slice(2);
const { initSync, invoke, ArchiveReader } = await import(moduleUrl);
const { createBrowserClient } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

assert.throws(() => new ArchiveReader(new Uint8Array(), "unknown"), /expected scf, ucs or qkview/);
assert.throws(() => new ArchiveReader(Uint8Array.of(255), "scf"), /UTF-8/);
const encryptedHeader = new TextEncoder().encode("-----BEGIN PGP MESSAGE-----");
assert.throws(() => new ArchiveReader(encryptedHeader, "ucs"), /decrypted UCS/);
const client = createBrowserClient(invoke);
assert.deepEqual(client.driverCapabilities, {
  archive: "read-only", rest: "native-host-required", tmsh: "native-host-required",
});
assert.equal(Object.isFrozen(client.driverCapabilities), true);
assert.equal("rest" in client, false);
assert.equal("ssh" in client, false);
assert.equal("tmsh" in client, false);
assert.throws(() => client.estate({}, { drivers: {} }), /offline fixture/);

const bytes = readFileSync(path);
const reader = new ArchiveReader(bytes, format);
bytes.fill(0);
try {
  const snapshot = client.archive(reader);
  assert.throws(() => snapshot.route("/mgmt/tm/ltm/virtual"), /direct REST/);
  const emptyPool = snapshot.pool("/Tenant/App/empty");
  assert.deepEqual(emptyPool.members, []);
  assert.deepEqual(emptyPool.configuredEndpoints, []);
  const unavailablePool = snapshot.pool("/Tenant/App/unavailable");
  assert.equal(unavailablePool.observe("member_endpoints").observation.state, "unknown");
  const virtual = snapshot.virtualServer("/Tenant/App/checkout");
  const virtualReadback = virtual.readConfiguration();
  assert.ok(virtualReadback.revision.startsWith("archive:"));
  assert.equal(Object.isFrozen(virtualReadback.rules), true);
  console.log(String(virtualReadback.destination));
  const { pool, rules: [rule] } = virtualReadback;
  console.log(String(pool.path));
  console.log(String(rule.path));
  console.log(rule.source);
  console.log(String(pool.configuredEndpoints[0]));
  const configuration = pool.readConfiguration();
  assert.ok(configuration.revision.startsWith("archive:"));
  assert.equal(configuration.members[0].parent, pool);
  assert.deepEqual(configuration.monitorPolicy.monitors.map(String), ["/Tenant/App/check"]);
  assert.throws(() => unavailablePool.readConfiguration(), /cannot establish configuration/);
  const [member] = configuration.members;
  console.log(member.name);
  console.log(String(member.endpoint));
  console.log(configuration.monitorPolicy.mode);
  const [monitor] = pool.monitors;
  console.log(monitor.type);
  const timing = monitor.readTiming();
  assert.ok(timing.revision.startsWith("archive:"));
  console.log(timing.interval);
  console.log(timing.timeout);
  const wideIp = snapshot.wideIp("/Tenant/App/checkout.example.test");
  const [dnsPool] = wideIp.pools;
  console.log(String(dnsPool.path));
  console.log(wideIp.recordType);
  console.log(dnsPool.recordType);
  console.log(...dnsPool.memberNames);
  console.log(snapshot.virtualServer("/Tenant/App/without-rules").observe("rule_paths").observation.state);
} finally {
  reader.free();
}
