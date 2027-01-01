// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { createHash, X509Certificate } from "node:crypto";
import { readFileSync } from "node:fs";

const [entry, browser, fixture, nativeReceipts] = process.argv.slice(2);
assert.equal(process.env.PATH, "");
const { initSync, invoke } = await import(entry);
const { importTLSHandshakeEvidence, readHostedTLSHandshake, reviewTLSHandshake, useModule } = await import(browser);
initSync({ module: readFileSync(new URL("./index_bg.wasm", entry)) });
useModule(invoke);

const leaf = new X509Certificate(readFileSync(fixture)).raw;
const digest = value => createHash("sha256").update(value).digest("hex");
const leafSHA256 = digest(leaf);
const trustRootsSHA256 = "11".repeat(32);
const target = {
  endpoint: "127.0.0.1:8443", verificationName: "localhost", vantage: "fixture-agent",
  scopeRevision: "tls-fixture-v1", sni: "omit", timeoutMs: 2000,
};
const approved = reviewTLSHandshake({
  target, trustRootsSHA256, leafSHA256, notBeforeUnixNs: 10n, notAfterUnixNs: 20n,
});
const captured = {
  target, trustRootsSHA256, leafSHA256, leafDER: leaf.toString("hex"),
  startedAtUnixNs: "15", local: "127.0.0.1:51000", peer: target.endpoint,
};
const cases = nativeReceipts ? JSON.parse(readFileSync(nativeReceipts, "utf8"))
  : [{ review: approved, receipt: captured }];

for (const { review, receipt } of cases) {
  const saved = importTLSHandshakeEvidence(review, receipt);
  let reads = 0;
  const hosted = await readHostedTLSHandshake(review, async selection => {
    reads++;
    assert.deepEqual(selection, review);
    assert.ok(Object.isFrozen(selection.target));
    return receipt;
  });
  assert.equal(reads, 1);
  assert.equal(hosted.peer, review.target.endpoint);
  assert.equal(hosted.target.sni, review.target.sni);
  assert.equal(hosted.target.scopeRevision, review.target.scopeRevision);
  assert.equal(Buffer.from(hosted.trustRootsSHA256).toString("hex"), review.trustRootsSHA256);
  assert.equal(digest(hosted.leafDER), review.leafSHA256);
  assert.equal(hosted.startedAtUnixNs, saved.startedAtUnixNs);
  assert.equal(Buffer.from(hosted.leafSHA256).toString("hex"), review.leafSHA256);

  const changed = [
    r => { r.target.vantage = "other-agent"; },
    r => { r.target.scopeRevision = "new"; },
    r => { r.target.verificationName = "other.example"; },
    r => { r.target.sni = r.target.sni === "send" ? "omit" : "send"; },
    r => { r.target.timeoutMs++; },
    r => { r.peer = "127.0.0.1:1"; },
    r => { r.local = "0.0.0.0:0"; },
    r => { r.startedAtUnixNs = (BigInt(review.notAfterUnixNs) + 1n).toString(); },
    r => { r.trustRootsSHA256 = "22".repeat(32); },
    r => { r.leafSHA256 = "00".repeat(32); },
    r => { r.leafDER += "00"; r.leafSHA256 = digest(Buffer.from(r.leafDER, "hex")); },
  ];
  for (const change of changed) {
    const bad = structuredClone(receipt);
    change(bad);
    assert.throws(() => importTLSHandshakeEvidence(review, bad));
  }
  assert.throws(() => importTLSHandshakeEvidence({ ...review, leafSHA256: "00".repeat(32) }, receipt),
    error => error.code === "bigip.tls.probe-evidence");
}
const { review, receipt } = cases[0];
let reads = 0;
const read = async () => { reads++; return receipt; };
await assert.rejects(readHostedTLSHandshake({ ...review, notAfterUnixNs: "0" }, read));
await assert.rejects(readHostedTLSHandshake({ ...review, target: { ...review.target, endpoint: "0.0.0.0:0" } }, read));
const reason = new Error("cancelled");
await assert.rejects(readHostedTLSHandshake(review, read, AbortSignal.abort(reason)), error => error === reason);
assert.equal(reads, 0);
const stop = new AbortController();
await assert.rejects(readHostedTLSHandshake(review, async () => {
  reads++;
  stop.abort(reason);
  return receipt;
}, stop.signal), error => error === reason);
assert.equal(reads, 1);
console.log(nativeReceipts ? "Native TLS receipts admitted by installed Wasm" : "Portable TLS handshake evidence checks passed");
