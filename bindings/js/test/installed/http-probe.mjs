// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { createSocket } from "node:dgram";
import { once } from "node:events";
import { createServer } from "node:net";

const [mode, endpoint, caPem] = process.argv.slice(2);
assert.ok(mode === "async" || mode === "sync");
assert.equal(process.env.PATH, "");
const api = mode === "sync" ? await import("bigip-control/sync") : await import("bigip-control");
if (mode === "async") {
  const transport = await import("bigip-control/transport");
  assert.equal(transport.observeHTTP, api.observeHTTP);
}
const call = async request => {
  const result = api.observeHTTP(request);
  assert.equal(result instanceof Promise, mode === "async");
  return result;
};
const request = {
  endpoint, authority: "localhost", resource: "/health?view=short", httpHost: "service.test",
  vantage: "fixture", scopeRevision: "scope-v1", trust: { mode: "tls", caPem }, timeoutMs: 3000,
};
const evidence = await call(request);
assert.ok(Object.isFrozen(evidence));
assert.ok(Object.isFrozen(evidence.verified));
assert.ok(Object.isFrozen(evidence.headers) && evidence.headers.every(Object.isFrozen));
assert.equal(evidence.endpoint, endpoint);
assert.equal(evidence.peer, endpoint);
assert.ok(evidence.local);
assert.equal(evidence.authority, request.authority);
assert.equal(evidence.resource, request.resource);
assert.equal(evidence.httpHost, request.httpHost);
assert.equal(evidence.vantage, "fixture");
assert.equal(evidence.scopeRevision, "scope-v1");
assert.equal(evidence.requestedProtocol, "HTTP/1.1");
assert.equal(evidence.observedProtocol, "HTTP/1.1");
assert.equal(evidence.method, "HEAD");
assert.equal(evidence.status, 302);
assert.ok(evidence.startedAtUnixNs > 0n && evidence.headersElapsedNs > 0n);
assert.ok(evidence.headers.some(([name, value]) => name === "server-timing" && value === "backend;dur=2"));
assert.ok(!evidence.headers.some(([name]) => name === "set-cookie" || name === "location"));
const trust = evidence.verified;
assert.equal(trust.name, "localhost");
assert.equal(trust.leafSHA256.length, 32);
assert.equal(trust.rootsSHA256.length, 32);
const receipt = JSON.parse(JSON.stringify(api.httpProbeReceipt(evidence)));
assert.equal(receipt.target.endpoint, endpoint);
assert.equal(receipt.target.scopeRevision, request.scopeRevision);
assert.equal(receipt.target.protocol, evidence.requestedProtocol);
assert.equal(receipt.observedProtocol, evidence.observedProtocol);
assert.equal(receipt.startedAtUnixNs, evidence.startedAtUnixNs.toString());
assert.equal(receipt.headersElapsedNs, evidence.headersElapsedNs.toString());
assert.equal(receipt.verified.leafSHA256, Buffer.from(trust.leafSHA256).toString("hex"));
assert.equal(receipt.verified.rootsSHA256, Buffer.from(trust.rootsSHA256).toString("hex"));
assert.deepEqual(receipt.headers, evidence.headers);

const wrong = new Uint8Array(trust.leafSHA256);
wrong[0] ^= 1;
const failed = call({ ...request, trust: { ...request.trust, leafSHA256: wrong } });
wrong.set(trust.leafSHA256);
await assert.rejects(failed, error => error instanceof api.IntegrityError && error.code === "bigip.http.probe-leaf");
await assert.rejects(call({ ...request, authority: "other.test" }),
  error => error instanceof api.IntegrityError && error.code === "bigip.http.probe-tls");
await assert.rejects(call({ ...request, protocol: "HTTP/2" }), api.InvalidError);
await assert.rejects(call({ ...request, resource: "//other.test" }), api.InvalidError);
await assert.rejects(call({ ...request, timeoutMs: 0 }), api.InvalidRangeError);
await assert.rejects(call({ ...request, trust: { mode: "plain", caPem } }), api.InvalidError);
await assert.rejects(call({ ...request, trust: { ...request.trust, leafSHA256: new Uint8Array(new SharedArrayBuffer(32)) } }), TypeError);
const detached = new Uint8Array(32);
structuredClone(detached.buffer, { transfer: [detached.buffer] });
await assert.rejects(call({ ...request, trust: { ...request.trust, leafSHA256: detached } }), TypeError);

if (mode === "async") {
  let accepted = 0;
  const server = createServer(socket => {
    accepted += 1;
    socket.destroy();
  });
  const udp = createSocket("udp4");
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address();
  udp.bind(port, "127.0.0.1");
  await once(udp, "listening");
  let ticked = false;
  const timer = setTimeout(() => { ticked = true; }, 10);
  try {
    await assert.rejects(call({
      ...request, endpoint: `127.0.0.1:${port}`, protocol: "HTTP/3", httpHost: "", timeoutMs: 150,
    }), error => error instanceof api.DeadlineError && error.code === "bigip.http.probe-deadline");
    assert.ok(ticked, "a native async probe must leave the event loop responsive");
    assert.equal(accepted, 0, "failed QUIC must not open TCP");
  } finally {
    clearTimeout(timer);
    await Promise.all([new Promise(resolve => udp.close(resolve)), new Promise(resolve => server.close(resolve))]);
  }
}
process.stdout.write(trust.leafSHA256);
process.stdout.write(trust.rootsSHA256);
