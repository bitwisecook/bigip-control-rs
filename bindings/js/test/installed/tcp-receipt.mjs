// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { Endpoint } from "bigip-control/model";

const [mode, authority, caFile] = process.argv.slice(2);
assert.ok(mode === "async" || mode === "sync");
assert.equal(process.env.PATH, "");
const api = mode === "async" ? await import("bigip-control") : await import("bigip-control/sync");
const driver = new api.TmshDriver(api.Connection.shellOverRest(api.Connection.https(authority, "reader", { caFile })));
const providers = { credentials: () => "fixture" };
const expected = { member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3" };
const query = { client: Endpoint.parse("192.0.2.1%0:51000"), listener: Endpoint.parse("192.0.2.2%0:443") };
const owner = { group: "/Common/floating", local: "/Common/local", members: ["/Common/local", "/Common/peer"] };
const listener = { virtualServer: "/Common/listener", virtualAddress: "/Common/192.0.2.2" };
const start = BigInt(Date.now()) * 1_000_000n;
const review = scope => api.reviewTCPConnection({
  expected, query, scope, vantage: "fixture-agent", scopeRevision: "tcp-fixture-v1",
  notBeforeUnixNs: start, notAfterUnixNs: start + 30_000_000_000n,
});

const receive = async approved => {
  const pending = driver.captureTCPConnection(approved, providers);
  assert.equal(pending instanceof Promise, mode === "async");
  const receipt = await pending;
  assert.deepEqual(receipt.request, approved.request);
  assert.deepEqual(receipt.sample.device, expected);
  assert.ok(Object.isFrozen(receipt.sample.result));
  return { review: approved, receipt };
};
const unprotected = new api.TmshDriver(
  api.Connection.shellOverRest(api.Connection.https(authority, "reader", { verifyTls: false })),
);
await assert.rejects(async () => unprotected.captureTCPConnection(review({ kind: "exact" }), providers),
  error => error.code === "bigip.connection.carrier" && error.delivery === "not-sent");
const captured = [];
for (const scope of [
  { kind: "exact" },
  { kind: "owner", owner },
  { kind: "listener", listener },
  { kind: "listener", listener: { ...listener, owner } },
]) {
  captured.push(await receive(review(scope)));
}
assert.deepEqual(captured.map(({ receipt }) => receipt.sample.result.match),
  ["absent", "ambiguous", "unique", "unique"]);
assert.equal(captured[2].receipt.sample.result.connection.translated_source, null);
assert.equal(captured[3].receipt.sample.result.connection.translated_source, "198.51.100.10%0:62000");
await assert.rejects(receive(review({ kind: "listener", listener })), api.StaleError);
assert.throws(() => api.reviewTCPConnection({
  expected, query, scope: { kind: "owner", owner: { ...owner, members: [owner.local, owner.local] } },
  vantage: "fixture-agent", scopeRevision: "tcp-fixture-v1",
  notBeforeUnixNs: start, notAfterUnixNs: start + 30_000_000_000n,
}), api.InvalidError);
if (process.env.BIGIP_TEST_TCP_RECEIPTS) {
  writeFileSync(process.env.BIGIP_TEST_TCP_RECEIPTS, JSON.stringify(captured), { flag: "wx" });
}
console.log("TCP evidence verified");
