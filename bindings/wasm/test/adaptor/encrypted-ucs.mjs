// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";

const [browser] = process.argv.slice(2);
const { importEncryptedUCSReceipt, readHostedEncryptedUCS } = await import(browser);
const exactSize = 9_007_199_254_740_993n;
const review = {
  authority: "edge", requestId: "ucs-request-001", maxBytes: exactSize + 1n,
  request: {
    member: "machineId:edge", version: "21.1.0.4", build: "0.0.3", name: "reviewed.ucs",
    size: exactSize, sha256: "AB".repeat(32),
  },
};
const capture = {
  version: 1, authority: review.authority, requestId: review.requestId, name: review.request.name,
  receipt: { member: review.request.member, version: review.request.version, build: review.request.build,
    size: exactSize.toString(), sha256: review.request.sha256.toLowerCase() },
};
const evidence = importEncryptedUCSReceipt(review, JSON.parse(JSON.stringify(capture)));
assert.ok(Object.isFrozen(evidence));
assert.deepEqual(evidence, {
  authority: review.authority, requestId: review.requestId, name: review.request.name,
  ...capture.receipt, size: exactSize,
});

for (const changed of [{ version: 2 }, { name: "other.ucs" }, { requestId: "replay" }]) {
  assert.throws(() => importEncryptedUCSReceipt(review, { ...capture, ...changed }), TypeError);
}
assert.throws(() => importEncryptedUCSReceipt(review, { ...capture, authority: "other" }),
  { code: "bigip.device.identity-changed" });
for (const [changed, code] of [
  [{ member: "machineId:peer" }, "bigip.device.identity-changed"],
  [{ version: "21.1.0.5" }, "bigip.device.identity-changed"],
  [{ build: "0.0.4" }, "bigip.device.identity-changed"],
  [{ size: Number(exactSize) }, "bigip.file.range"],
  [{ size: `0${exactSize}` }, "bigip.file.range"],
  [{ sha256: "a".repeat(64) }, "bigip.file.digest"],
  [{ sha256: `${capture.receipt.sha256}\n` }, "bigip.file.digest"],
]) {
  assert.throws(() => importEncryptedUCSReceipt(review, { ...capture, receipt: { ...capture.receipt, ...changed } }),
    { code });
}

let reads = 0;
const host = async approved => {
  ++reads;
  assert.ok(Object.isFrozen(approved) && Object.isFrozen(approved.request));
  assert.equal(approved.maxBytes, review.maxBytes.toString());
  assert.equal(approved.request.size, exactSize.toString());
  assert.equal(approved.request.sha256, capture.receipt.sha256);
  assert.doesNotThrow(() => JSON.stringify(approved));
  return capture;
};
for (const bad of [
  { ...review, maxBytes: 27 },
  { ...review, maxBytes: 1n << 64n },
  { ...review, request: { ...review.request, size: Number(exactSize) } },
  { ...review, request: { ...review.request, name: "../reviewed.ucs" } },
  { ...review, request: { ...review.request, sha256: `${review.request.sha256}\n` } },
]) {
  await assert.rejects(readHostedEncryptedUCS(bad, host));
}
const stop = new AbortController();
const cancelled = new Error("caller cancelled");
stop.abort(cancelled);
await assert.rejects(readHostedEncryptedUCS(review, host, stop.signal), error => error === cancelled);
assert.equal(reads, 0);
const mutable = { ...review, request: { ...review.request } };
const pending = readHostedEncryptedUCS(mutable, host);
mutable.request.name = "other.ucs";
mutable.authority = "other";
assert.deepEqual(await pending, evidence);
assert.equal(reads, 1);

const started = Promise.withResolvers();
const late = Promise.withResolvers();
const active = new AbortController();
const rejected = readHostedEncryptedUCS(review, async (_, signal) => {
  assert.equal(signal, active.signal);
  started.resolve();
  return late.promise;
}, active.signal);
await started.promise;
active.abort(cancelled);
await assert.rejects(rejected, error => error === cancelled);
late.resolve(capture);
console.log("Browser encrypted UCS: exact hosted receipt, wide size, scope, digest and cancellation verified");
