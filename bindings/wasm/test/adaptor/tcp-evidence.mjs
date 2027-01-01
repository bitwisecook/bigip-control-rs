// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [entry, browser, nativeReceipts] = process.argv.slice(2);
assert.equal(process.env.PATH, "");
const { initSync, invoke } = await import(entry);
const { Endpoint, importTCPConnectionEvidence, readHostedTCPConnection, reviewTCPConnection, useModule } =
  await import(browser);
initSync({ module: readFileSync(new URL("./index_bg.wasm", entry)) });
useModule(invoke);

const expected = { member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3" };
const query = { client: Endpoint.parse("192.0.2.1%0:51000"), listener: Endpoint.parse("192.0.2.2%0:443") };
const owner = { group: "/Common/floating", local: "/Common/local", members: ["/Common/local", "/Common/peer"] };
const listener = { virtualServer: "/Common/listener", virtualAddress: "/Common/192.0.2.2" };
const selection = {
  vantage: "fixture-agent", scopeRevision: "tcp-fixture-v1", expected, query,
  notBeforeUnixNs: 10n, notAfterUnixNs: 20n,
};
const row = { client: "192.0.2.1:51000", listener: "192.0.2.2:443" };

const fixture = (scope, result) => {
  const review = reviewTCPConnection({ ...selection, scope });
  return { review, receipt: {
    vantage: review.vantage, scopeRevision: review.scopeRevision, request: review.request,
    sample: {
      device: expected, query: { client: "192.0.2.1%0:51000", listener: "192.0.2.2%0:443" },
      observed_at_unix_ns: "15", result,
    },
  } };
};
const evidence = nativeReceipts ? JSON.parse(readFileSync(nativeReceipts, "utf8")) : [
  fixture({ kind: "exact" }, { match: "absent", count: 0 }),
  fixture({ kind: "owner", owner }, { match: "ambiguous", count: 2 }),
  fixture({ kind: "listener", listener }, { match: "unique", count: 1, connection: {
    client_side: row, translated_source: null, origin: "198.51.100.20:8443",
  } }),
];
for (const { review, receipt } of evidence) {
  const saved = importTCPConnectionEvidence(review, receipt);
  let reads = 0;
  const hosted = await readHostedTCPConnection(review, async selection => {
    reads++;
    assert.ok(Object.isFrozen(selection.request));
    assert.deepEqual(selection, review);
    return receipt;
  });
  assert.equal(reads, 1);
  assert.equal(hosted.result.match, saved.result.match);
  assert.deepEqual(hosted.device, expected);
  assert.equal(hosted.vantage, review.vantage);
  assert.equal(hosted.scopeRevision, review.scopeRevision);
  assert.deepEqual(hosted.request, review.request);
  assert.ok(hosted.query.client.equals(query.client));
  assert.ok(Object.isFrozen(hosted.result));
}

const { review, receipt } = evidence[2];
const altered = [
  r => { r.vantage = "other-agent"; },
  r => { r.scopeRevision = "unknown"; },
  r => { r.request.scope = { kind: "exact" }; },
  r => { r.sample.device.member = "baseMac:02:00:00:00:00:02"; },
  r => { r.sample.device.build = "0.0.4"; },
  r => { r.sample.query.listener = "192.0.2.2%1:443"; },
  r => { r.sample.observed_at_unix_ns = (BigInt(review.notAfterUnixNs) + 1n).toString(); },
  r => { r.sample.result.count = 2; },
  r => { r.sample.result.connection.client_side.listener = "192.0.2.2%1:443"; },
  r => { r.sample.result.connection.origin = "0.0.0.0:0"; },
  r => { delete r.sample.result.connection.translated_source; },
];
for (const change of altered) {
  const changed = structuredClone(receipt);
  change(changed);
  assert.throws(() => importTCPConnectionEvidence(review, changed));
}
assert.throws(() => importTCPConnectionEvidence(review, { ...receipt, vantage: "wrong" }),
  error => error.code === "bigip.connection.evidence");
let calls = 0;
const read = async () => { calls++; return receipt; };
await assert.rejects(readHostedTCPConnection({ ...review, notAfterUnixNs: "0" }, read));
const reason = new Error("cancelled");
await assert.rejects(readHostedTCPConnection(review, read, AbortSignal.abort(reason)),
  error => error === reason);
assert.equal(calls, 0);
const stop = new AbortController();
await assert.rejects(readHostedTCPConnection(review, async () => {
  calls++;
  stop.abort(reason);
  return receipt;
}, stop.signal), error => error === reason);
assert.equal(calls, 1);
console.log(nativeReceipts ? "Native TCP receipt round trip verified" : "Portable TCP evidence checks passed");
