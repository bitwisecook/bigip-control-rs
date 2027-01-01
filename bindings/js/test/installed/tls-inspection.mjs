// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";
import { Endpoint } from "bigip-control/model";

const [mode, endpoint, caPem, otherCA, admin, caFile] = process.argv.slice(2);
assert.ok(mode === "async" || mode === "sync");
assert.equal(process.env.PATH, "");
const api = mode === "async" ? await import("bigip-control") : await import("bigip-control/sync");
const options = { verificationName: "localhost", sni: "send", caPem, timeoutMs: 5000 };
const defaults = { ...options, sni: "omit" };
const driver = new api.TmshDriver(api.Connection.shellOverRest(api.Connection.https(admin, "reader", { caFile })));
const member = { member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3" };
const credentials = (_authority, account) => {
  assert.equal(account, "reader");
  return "fixture";
};

const head = new TextEncoder().encode("HEAD /inspect HTTP/1.1\r\nHost: localhost\r\n\r\n");
let outer, inner;
function queryFor(conn) {
  assert.equal(conn.handshake.endpoint, endpoint);
  assert.equal(conn.handshake.sni, "send");
  assert.ok(conn.handshake.leafDER.length > 0);
  assert.equal(conn.local.scopeId, 0);
  assert.equal(conn.peer.scopeId, 0);
  assert.equal(`${conn.peer.ip}:${conn.peer.port}`, endpoint);
  return {
    client: Endpoint.parse(`${conn.local.ip}%0:${conn.local.port}`),
    listener: Endpoint.parse(`${conn.peer.ip}%0:${conn.peer.port}`),
  };
}
function inspectSample(sample, query) {
  assert.equal(sample.result.match, "unique");
  assert.ok(sample.query.client.equals(query.client));
  assert.ok(sample.query.listener.equals(query.listener));
  assert.ok(sample.result.connection.origin.equals(Endpoint.parse("198.51.100.20:8443")));
  return sample.result.connection;
}
function append(response, chunk) {
  assert.ok(chunk.length > 0, "HTTP response ended before the headers");
  assert.ok(response.length + chunk.length <= 4096);
  return response + Buffer.from(chunk).toString("ascii");
}
const syncInspect = conn => {
  outer = conn;
  const query = queryFor(conn);
  const nested = api.inspectTLSHandshake(endpoint, defaults, connection => {
    inner = connection;
    assert.notEqual(connection.local.port, conn.local.port);
    assert.ok(connection.remainingMs() > 0);
    return 17;
  });
  assert.equal(nested.result, 17);
  assert.throws(() => inner.flush(), api.InvalidError);
  assert.throws(() => conn.read(0), api.InvalidError);
  for (let offset = 0; offset < head.length;) {
    const count = conn.write(head.subarray(offset));
    assert.ok(count > 0);
    offset += count;
  }
  conn.flush();
  let response = "";
  while (!response.includes("\r\n\r\n")) response = append(response, conn.read(4096 - response.length));
  assert.match(response, /^HTTP\/1\.1 204 /);
  return inspectSample(driver.exactTCPConnection(member, query, { credentials, timeout: conn.remainingMs() }), query);
};
const asyncInspect = async conn => {
  outer = conn;
  const query = queryFor(conn);
  const nested = await api.inspectTLSHandshake(endpoint, defaults, async connection => {
    inner = connection;
    assert.notEqual(connection.local.port, conn.local.port);
    assert.ok(await connection.remainingMs() > 0);
    await sleep(1);
    return 17;
  });
  assert.equal(nested.result, 17);
  await assert.rejects(inner.flush(), api.InvalidError);
  await assert.rejects(conn.read(0), api.InvalidError);
  for (let offset = 0; offset < head.length;) {
    const writing = conn.write(head.subarray(offset));
    assert.ok(writing instanceof Promise);
    const count = await writing;
    assert.ok(count > 0);
    offset += count;
  }
  await conn.flush();
  let response = "";
  while (!response.includes("\r\n\r\n")) response = append(response, await conn.read(4096 - response.length));
  assert.match(response, /^HTTP\/1\.1 204 /);
  return inspectSample(await driver.exactTCPConnection(member, query, {
    credentials, signal: AbortSignal.timeout(await conn.remainingMs()),
  }), query);
};

const inspection = api.inspectTLSHandshake(endpoint, options, mode === "sync" ? syncInspect : asyncInspect);
assert.equal(inspection instanceof Promise, mode === "async");
const observed = await inspection;
assert.deepEqual(observed.handshake, outer.handshake);
assert.ok(observed.result.origin);
assert.ok(Object.isFrozen(observed) && Object.isFrozen(outer.local));
const refuses = async (call, expected) => {
  if (mode === "async") await assert.rejects(call, expected);
  else assert.throws(call, expected);
};
await refuses(() => outer.remainingMs(), api.InvalidError);
const unexpected = () => assert.fail("TLS admission refused before entering the callback");
await refuses(() => api.inspectTLSHandshake(endpoint, { ...options, verificationName: "wrong.example" }, unexpected),
  api.IntegrityError);
await refuses(() => api.inspectTLSHandshake(endpoint, { ...defaults, caPem: otherCA }, unexpected), api.IntegrityError);
const stop = new Error("inspection was refused by the application");
await refuses(() => api.inspectTLSHandshake(endpoint, defaults, () => { throw stop; }), error => error === stop);
let expired;
const late = conn => {
  expired = conn;
  if (mode === "async") return new Promise(() => {});
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 650);
};
await refuses(() => api.inspectTLSHandshake(endpoint, { ...options, timeoutMs: 500 }, late), api.DeadlineError);
assert.ok(expired);
await refuses(() => expired.remainingMs(), api.InvalidError);
await refuses(() => api.inspectTLSHandshake(endpoint, options, null), api.InvalidError);
console.log("TLS inspection verified");
