// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";

const [mode, endpoint, caPem, unrelated] = process.argv.slice(2);
assert.ok(mode === "async" || mode === "sync");
assert.equal(process.env.PATH, "");
const api = mode === "sync" ? await import("bigip-control/sync") : await import("bigip-control");
if (mode === "async") {
  const adaptor = await import("bigip-control/adaptor");
  assert.equal(api.observeTLSServing, adaptor.observeTLSServing);
  assert.equal(api.tlsServingTrustRevision, adaptor.tlsServingTrustRevision);
}

const trust = api.tlsServingTrustRevision(caPem);
const scope = "1".repeat(64), digest = "2".repeat(64);
const now = () => BigInt(Math.floor(Date.now() / 1000));
const start = now();
const named = { member: "lab2", listener: "/Common/shop", selector: "irule",
  selectorObject: "/Common/choose", serverName: "localhost" };
const fallback = { member: "lab2", listener: "/Common/shop", selector: "default-profile" };
const paths = [named, fallback];
const wrong = { serial: "2", sha256: "0".repeat(64) };
const rollout = {
  generation: "order-1", scopeRevision: scope, expectedLeaf: wrong,
  evidenceNotBefore: start, leafExpiresAt: start + 60n, maxEvidenceAge: 60n,
  required: paths.map(path => ({ path, selectorDigest: digest, verificationName: "localhost", trustRevision: trust })),
};
const options = { endpoint, caPem, timeoutMs: 3000 };
const call = async (path, attribute, requestOptions = options) => {
  const result = api.observeTLSServing(rollout, path, requestOptions, attribute);
  assert.equal(result instanceof Promise, mode === "async");
  return result;
};
let retained;
const receipts = [];
for (const path of paths) {
  const attribute = connection => {
    retained = connection;
    assert.equal(connection.handshake.sni, path.serverName ? "send" : "omit");
    assert.equal(connection.handshake.verifiedName, "localhost");
    assert.notEqual(connection.local.port, connection.peer.port);
    const evidence = { member: path.member, selectorDigest: digest };
    if (mode === "async") {
      return connection.remainingMs().then(remaining => {
        assert.ok(remaining > 0);
        return evidence;
      });
    }
    assert.ok(connection.remainingMs() > 0);
    return evidence;
  };
  const receipt = await call(path, attribute);
  assert.deepEqual(receipt.path, { selectorObject: null, serverName: null, ...path });
  assert.equal(receipt.servingMember, path.member);
  assert.equal(receipt.trustRevision, trust);
  assert.equal(receipt.verifiedName, "localhost");
  assert.ok(receipt.chainVerified && receipt.freshHandshake);
  assert.equal(receipt.leaf.serial, "2");
  assert.equal(typeof receipt.observedAt, "bigint");
  assert.ok(receipt.observedAt >= start && receipt.observedAt <= now());
  assert.ok(Object.isFrozen(receipt) && Object.isFrozen(receipt.path) && Object.isFrozen(receipt.leaf));
  await assert.rejects(async () => retained.remainingMs(), api.InvalidError);
  receipts.push(receipt);
}
const leaf = receipts[0].leaf;
const verify = (expectedLeaf, proofs) => {
  const observedAt = now();
  const inventory = { scopeRevision: scope, complete: true, selections: paths.map(path =>
    ({ path, observedAt, selectorDigest: digest, leaf: expectedLeaf })) };
  return api.verifyTLSRollout({ ...rollout, expectedLeaf }, inventory, proofs, observedAt);
};
assert.deepEqual(verify(wrong, receipts).selections.map(row => row.status), ["wrong-served-leaf", "wrong-served-leaf"]);
assert.ok(verify(leaf, receipts).complete);
const unknown = await call(named, () => ({}));
assert.equal(unknown.servingMember, null);
assert.equal(unknown.selectorDigest, null);
assert.equal(verify(leaf, [unknown, receipts[1]]).selections[0].status, "unverified-member");

const rejection = new Error("attribution refused");
await assert.rejects(call(fallback, () => {
  if (mode === "async") return Promise.reject(rejection);
  throw rejection;
}), error => error === rejection);
const unexpected = () => assert.fail("verification failed before the callback");
await assert.rejects(call(fallback, unexpected, { ...options, caPem: unrelated }),
  error => error instanceof api.IntegrityError && error.code === "bigip.transport.certificate");
await assert.rejects(call({ ...named, member: "lab3" }, unexpected), api.InvalidError);
await assert.rejects(call(named, unexpected, { ...options, timeoutMs: 0 }), api.InvalidRangeError);

console.log(trust);
console.log(leaf.sha256);
