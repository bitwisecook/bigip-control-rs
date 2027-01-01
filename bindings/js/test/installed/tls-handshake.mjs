// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:net";

const [mode, endpoint, caPem, unrelated] = process.argv.slice(2);
assert.ok(mode === "async" || mode === "sync");
assert.equal(process.env.PATH, "");
const api = mode === "sync" ? await import("bigip-control/sync") : await import("bigip-control");
if (mode === "async") {
  const transport = await import("bigip-control/transport");
  assert.equal(transport.probeTLSHandshake, api.probeTLSHandshake);
}
const call = async (target, options) => {
  const result = api.probeTLSHandshake(target, options);
  assert.equal(result instanceof Promise, mode === "async");
  return result;
};
const options = { verificationName: "localhost", sni: "send", caPem, timeoutMs: 3000 };
const before = BigInt(Date.now()) * 1_000_000n;
const named = await call(endpoint, options);
const fallback = await call(endpoint, { ...options, sni: "omit" });
const after = (BigInt(Date.now()) + 1n) * 1_000_000n;
assert.equal(named.sni, "send");
assert.equal(fallback.sni, "omit");
for (const observed of [named, fallback]) {
  assert.ok(Object.isFrozen(observed));
  assert.equal(observed.endpoint, endpoint);
  assert.equal(observed.verifiedName, "localhost");
  assert.equal(typeof observed.startedAtUnixNs, "bigint");
  assert.ok(observed.startedAtUnixNs >= before && observed.startedAtUnixNs <= after);
  assert.equal(observed.trustRootsSHA256.length, 32);
  assert.ok(observed.leafDER.length > 0);
}
assert.deepEqual(named.trustRootsSHA256, fallback.trustRootsSHA256);
assert.deepEqual(named.leafDER, fallback.leafDER);
assert.notEqual(named.leafDER, fallback.leafDER);

const trustFailure = error => error instanceof api.IntegrityError && error.code === "bigip.transport.certificate";
await assert.rejects(call(endpoint, { ...options, sni: "omit", verificationName: "wrong.example" }), trustFailure);
await assert.rejects(call(endpoint, { ...options, sni: "omit", caPem: unrelated }), trustFailure);
await assert.rejects(call("localhost:443", options), api.InvalidError);
await assert.rejects(call(endpoint, { ...options, timeoutMs: 0 }), api.InvalidRangeError);
await assert.rejects(call(endpoint, { ...options, sni: "other" }), api.InvalidError);
await assert.rejects(call(endpoint, { ...options, verificationName: "localhost\0other" }), api.InvalidError);
await assert.rejects(call(endpoint, { ...options, caPem: "" }), api.InvalidError);

if (mode === "async") {
  const sockets = new Set();
  const server = createServer(socket => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  let ticked = false;
  const timer = setTimeout(() => { ticked = true; }, 10);
  try {
    await assert.rejects(call(`127.0.0.1:${server.address().port}`, { ...options, timeoutMs: 120 }),
      error => error instanceof api.DeadlineError && error.code === "bigip.tls.probe-timeout");
    assert.ok(ticked, "the native async probe must leave the event loop responsive");
  } finally {
    clearTimeout(timer);
    for (const socket of sockets) socket.destroy();
    await new Promise((resolve, reject) => server.close(error => error ? reject(error) : resolve()));
  }
}

// The private test server verifies these independently against its actual certificate and root.
process.stdout.write(named.trustRootsSHA256);
process.stdout.write(named.leafDER);
