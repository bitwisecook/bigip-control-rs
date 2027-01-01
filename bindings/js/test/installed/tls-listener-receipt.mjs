// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";

const [mode, endpoint, roots, rootsSHA, leafSHA, authority, caFile] = process.argv.slice(2);
assert.ok(mode === "async" || mode === "sync");
assert.equal(process.env.PATH, "");
const api = mode === "async" ? await import("bigip-control") : await import("bigip-control/sync");
const driverFor = options => new api.TmshDriver(
  api.Connection.shellOverRest(api.Connection.https(authority, "reader", options)),
);
const driver = driverFor({ caFile });
const providers = { credentials: () => "fixture" };
const now = BigInt(Date.now()) * 1_000_000n;
const handshake = {
  target: { endpoint, verificationName: "localhost", vantage: "fixture-agent", scopeRevision: "listener-v1",
    sni: "send", timeoutMs: 3000 },
  trustRootsSHA256: rootsSHA, leafSHA256: leafSHA,
  notBeforeUnixNs: now, notAfterUnixNs: now + 30_000_000_000n,
};
const expected = { member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3" };
const listener = { virtualServer: "/Common/listener", virtualAddress: "/Common/addr" };
const owner = { group: "/Common/floating", local: "/Common/local", members: ["/Common/local", "/Common/peer"] };
const selection = { handshake: api.reviewTLSHandshake(handshake), expected, listener, routeDomain: 7 };
const local = api.reviewTLSListener(selection);
const floating = api.reviewTLSListener({
  ...selection,
  handshake: api.reviewTLSHandshake({ ...handshake, target: { ...handshake.target, sni: "omit" } }),
  listener: { ...listener, owner },
});
const captured = [];
for (const review of [local, floating]) {
  const operation = driver.captureTLSListener(review, roots, providers);
  assert.equal(operation instanceof Promise, mode === "async");
  const receipt = await operation;
  assert.equal(receipt.handshake.peer, endpoint);
  assert.equal(receipt.handshake.leafSHA256, leafSHA);
  assert.equal(receipt.handshake.target.sni, review.handshake.target.sni);
  assert.deepEqual(receipt.listener, review.listener);
  assert.deepEqual(receipt.sample.device, expected);
  assert.equal(receipt.sample.result.match, "unique");
  assert.match(receipt.sample.query.client, /^127\.0\.0\.1%7:\d+$/);
  assert.ok(Object.isFrozen(receipt.sample.result));
  captured.push({ review, receipt });
}
const refused = async (target, review, code) =>
  assert.rejects(async () => target.captureTLSListener(review, roots, providers), error => error.code === code);
await refused(driver, local, "bigip.connection.evidence");
await refused(driver, { ...local, handshake: { ...local.handshake, leafSHA256: "00".repeat(32) } },
  "bigip.tls.probe-evidence");
await refused(driver, { ...local, handshake: { ...local.handshake, trustRootsSHA256: "11".repeat(32) } },
  "bigip.tls.probe-evidence");
await refused(driverFor({ verifyTls: false }), local, "bigip.connection.carrier");
if (mode === "async") {
  const reason = new Error("cancelled");
  await assert.rejects(driver.captureTLSListener(local, roots, { ...providers, signal: AbortSignal.abort(reason) }),
    error => error === reason);
}
if (process.env.BIGIP_TEST_TLS_LISTENER_RECEIPTS) {
  writeFileSync(process.env.BIGIP_TEST_TLS_LISTENER_RECEIPTS, JSON.stringify(captured), { flag: "wx" });
}
console.log("TLS listener attribution verified");
