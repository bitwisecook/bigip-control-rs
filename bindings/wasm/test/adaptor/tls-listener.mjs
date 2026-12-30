// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { createHash, X509Certificate } from "node:crypto";
import { readFileSync } from "node:fs";

const [entry, browser, fixture, nativeReceipts] = process.argv.slice(2);
assert.equal(process.env.PATH, "");
const { initSync, invoke } = await import(entry);
const { importTLSListenerEvidence, readHostedTLSListener, reviewTLSHandshake, reviewTLSListener, useModule } =
  await import(browser);
initSync({ module: readFileSync(new URL("./index_bg.wasm", entry)) });
useModule(invoke);

const leaf = new X509Certificate(readFileSync(fixture)).raw;
const digest = createHash("sha256").update(leaf).digest("hex");
const trustRootsSHA256 = "11".repeat(32);
const target = {
  endpoint: "[2001:db8::2]:443", verificationName: "localhost", vantage: "fixture-agent",
  scopeRevision: "listener-v1", sni: "omit", timeoutMs: 2000,
};
const expected = { member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3" };
const review = reviewTLSListener({
  handshake: reviewTLSHandshake({
    target, trustRootsSHA256, leafSHA256: digest, notBeforeUnixNs: 10n, notAfterUnixNs: 20n,
  }),
  expected, routeDomain: 7,
  listener: { virtualServer: "/Common/listener", virtualAddress: "/Common/addr" },
});
const tuple = { client: "[2001:db8::1%7]:51000", listener: "[2001:db8::2%7]:443" };
const receipt = {
  handshake: {
    target, trustRootsSHA256, leafSHA256: digest, leafDER: leaf.toString("hex"),
    startedAtUnixNs: "12", local: "[2001:db8::1]:51000", peer: target.endpoint,
  },
  listener: review.listener,
  routeDomain: 7,
  sample: {
    device: expected, query: tuple, observed_at_unix_ns: "15",
    result: { match: "unique", count: 1, connection: {
      client_side: tuple, translated_source: null, origin: "198.51.100.20:8443",
    } },
  },
};
const evidence = nativeReceipts ? JSON.parse(readFileSync(nativeReceipts, "utf8")) : [{ review, receipt }];
for (const { review, receipt } of evidence) {
  const saved = importTLSListenerEvidence(review, receipt);
  let reads = 0;
  const observed = await readHostedTLSListener(review, async approved => {
    reads++;
    assert.deepEqual(approved, review);
    assert.ok(Object.isFrozen(approved.listener));
    return receipt;
  });
  assert.equal(reads, 1);
  assert.equal(observed.handshake.peer, review.handshake.target.endpoint);
  assert.deepEqual(observed.sample.device, expected);
  assert.deepEqual(observed.listener, review.listener);
  assert.equal(observed.routeDomain, 7);
  assert.equal(observed.sample.query.listener.routeDomain, 7);
  assert.equal(observed.sample.result.match, "unique");
  assert.ok(observed.sample.query.client.equals(saved.sample.query.client));

  for (const change of [
    r => { r.handshake.peer = "127.0.0.1:1"; },
    r => { r.handshake.local = "[2001:db8::1]:51001"; },
    r => { r.routeDomain++; },
    r => { r.listener.virtualAddress = "/Common/other"; },
    r => { r.listener.owner = { group: "/Common/floating", local: "/Common/local", members: ["/Common/local"] }; },
    r => { r.sample.device.member = "baseMac:02:00:00:00:00:02"; },
    r => { r.sample.observed_at_unix_ns = (BigInt(r.handshake.startedAtUnixNs) - 1n).toString(); },
    r => { r.sample.observed_at_unix_ns = (BigInt(review.handshake.notAfterUnixNs) + 1n).toString(); },
    r => { r.sample.result = { match: "ambiguous", count: 2 }; },
    r => { r.sample.query.client = "[2001:db8::1%8]:51000"; },
  ]) {
    const changed = structuredClone(receipt);
    change(changed);
    assert.throws(() => importTLSListenerEvidence(review, changed));
  }
}
let reads = 0;
const read = async () => { reads++; return receipt; };
await assert.rejects(readHostedTLSListener({ ...review, listener: { ...review.listener, virtualAddress: "short" } }, read));
const reason = new Error("cancelled");
await assert.rejects(readHostedTLSListener(review, read, AbortSignal.abort(reason)), error => error === reason);
assert.equal(reads, 0);
console.log(nativeReceipts ? "Native same-socket listener receipts admitted by installed Wasm" : "Portable same-socket TLS listener checks passed");
