// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";

const [mode, endpoint, roots, otherRoots, rootsSHA, leafSHA] = process.argv.slice(2);
assert.ok(mode === "async" || mode === "sync");
assert.equal(process.env.PATH, "");
const api = mode === "async" ? await import("bigip-control") : await import("bigip-control/sync");
const now = BigInt(Date.now()) * 1_000_000n;
const target = {
  endpoint, verificationName: "localhost", vantage: "fixture-agent", scopeRevision: "tls-fixture-v1",
  sni: "send", timeoutMs: 2000,
};
const selection = {
  target, trustRootsSHA256: rootsSHA, leafSHA256: leafSHA,
  notBeforeUnixNs: now, notAfterUnixNs: now + 30_000_000_000n,
};
const captured = [];
for (const sni of ["send", "omit"]) {
  const review = api.reviewTLSHandshake({ ...selection, target: { ...target, sni } });
  const result = api.captureTLSHandshake(review, roots);
  assert.equal(result instanceof Promise, mode === "async");
  const receipt = await result;
  assert.deepEqual(receipt.target, review.target);
  assert.equal(receipt.peer, endpoint);
  assert.ok(receipt.local.startsWith("127.0.0.1:"));
  assert.equal(receipt.trustRootsSHA256, rootsSHA);
  assert.equal(receipt.leafSHA256, leafSHA);
  assert.ok(Object.isFrozen(receipt.target));
  captured.push({ review, receipt });
}
const refused = async (review, pem) =>
  assert.rejects(async () => api.captureTLSHandshake(review, pem), error => error.code === "bigip.tls.probe-evidence");

// The CA mismatch must leave the fixture's handshake count unchanged.
await refused(captured[0].review, otherRoots);
await refused(api.reviewTLSHandshake({ ...selection, notBeforeUnixNs: 0n, notAfterUnixNs: 0n }), roots);
// A wrong pin is checked after the completed handshake, with zero application bytes.
await refused(api.reviewTLSHandshake({ ...selection, leafSHA256: "00".repeat(32) }), roots);

if (process.env.BIGIP_TEST_TLS_RECEIPTS) {
  writeFileSync(process.env.BIGIP_TEST_TLS_RECEIPTS, JSON.stringify(captured), { flag: "wx" });
}
console.log(JSON.stringify(captured.map(({ receipt }) => receipt)));
