// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import test from "node:test";
import * as asyncApi from "bigip-control";
import * as syncApi from "bigip-control/sync";

const fixtures = process.env.BIGIP_FIXTURES ?? new URL("../../../../fixtures/", import.meta.url);
const fixture = file => JSON.parse(readFileSync(fixtures instanceof URL ? new URL("tls/" + file, fixtures)
  : resolve(fixtures, "tls", file), "utf8"));
const digest = text => createHash("sha256").update(text).digest("hex");
// The handoff records contain serials and observation times. Other proof inputs are synthetic.
const leaf = serial => ({ serial, sha256: digest(serial) });
const verificationName = "checkout.fixture.example";
const trustRevision = digest("fixture trust policy");
const revision = stage => stage.coverage.inventory_revision.replace(/^scope-v1:/, "");
const pathOf = ({ device_id, virtual_server, selector }) => ({
  member: device_id,
  listener: virtual_server,
  selector: selector === "no-sni" ? "default-profile" : selector,
  selectorObject: selector === "irule" ? "/Common/fixture" : undefined,
  serverName: selector === "no-sni" ? undefined : verificationName,
});

function scenario(record, stage, epoch = 0n) {
  const scopeRevision = revision(stage);
  const generation = record.replacement_serial;
  const time = value => BigInt(value) + epoch;
  const request = {
    generation, scopeRevision: revision(record.held), expectedLeaf: leaf(generation),
    evidenceNotBefore: time(Math.min(...record.held.proofs.map(row => row.observed_at))),
    leafExpiresAt: time(Math.max(...record.verified.proofs.map(row => row.observed_at)) + 1),
    maxEvidenceAge: 120n,
    required: record.initial_selectors.map(target => ({
      path: pathOf(target), selectorDigest: digest(target.selector), verificationName, trustRevision,
    })),
  };
  const proofs = stage.proofs.map(row => ({
    generation, scopeRevision, path: pathOf(row.selector), servingMember: row.selector.device_id,
    observedAt: time(row.observed_at), freshHandshake: true, leaf: leaf(row.served_serial),
    selectorDigest: digest(row.selector.selector), chainVerified: true, trustRevision, verifiedName: verificationName,
  }));
  const selections = stage.proofs.map((row, i) => ({
    path: proofs[i].path, observedAt: proofs[i].observedAt, selectorDigest: proofs[i].selectorDigest,
    leaf: leaf(row.configured_serial),
  }));
  return [request, { scopeRevision, complete: true, selections }, proofs,
    time(Math.max(...stage.proofs.map(row => row.observed_at)))];
}

let skip = false;
try {
  asyncApi.FixtureDevice.withPool("/P/x", [["/P/y:80", 1]]);
} catch (error) {
  if (process.env.BIGIP_NATIVE_REQUIRED === "1") throw error;
  skip = `no native module: ${error.message}`;
}

for (const [mode, api] of [["async", asyncApi], ["sync", syncApi]]) {
  for (const [names, size] of [["fleet-renewal-evidence.json", 4], ["fleet-default-sni-evidence.json", 6]]) {
    test(`${mode} native fleet verification replays ${size} physical paths`, { skip }, () => {
      const record = fixture(names);
      assert.equal(record.one_recovered_order, true);
      const held = api.verifyTLSRollout(...scenario(record, record.held));
      assert.equal(held.complete, false);
      assert.deepEqual(held.scopeHolds, []);
      assert.equal(held.selections.length, size);
      const mismatch = held.selections.filter(row => row.status !== "verified");
      assert.deepEqual(mismatch.map(row => [row.path.member, row.path.selector, row.status]),
        [["lab2", "irule", "wrong-served-leaf"]]);

      const [request, inventory, proofs, now] = scenario(record, record.verified, 1n << 54n);
      const verified = api.verifyTLSRollout(request, inventory, proofs, now);
      assert.equal(verified.complete, true);
      assert.equal(verified.evaluatedAt, now);
      assert.equal(verified.reviewedScopeRevision, revision(record.verified));
      assert.equal(verified.observedScopeRevision, revision(record.verified));
      assert.ok(verified.selections.every(row => row.status === "verified"));
      const defaults = verified.selections.filter(row => row.path.selector === "default-profile");
      assert.equal(defaults.length, size - 4);
      assert.ok(defaults.every(row => row.path.serverName === null));
      assert.ok(verified.selections.every(row => Object.isFrozen(row) && Object.isFrozen(row.path)));
      assert.ok(Object.isFrozen(verified) && Object.isFrozen(verified.scopeHolds) && Object.isFrozen(verified.selections));

      const firstMember = request.required[0].path.member;
      request.required[0].path.member = "other";
      assert.equal(verified.selections[0].path.member, firstMember);
    });
  }

  test(`${mode} native fleet verification preserves holds and rejects malformed evidence`, { skip }, () => {
    const record = fixture("fleet-default-sni-evidence.json");
    const [request, inventory, proofs, now] = scenario(record, record.verified);
    const held = api.verifyTLSRollout(request, { ...inventory, complete: false },
      proofs.filter(proof => proof.path.selector !== "default-profile"), now);
    assert.deepEqual(held.scopeHolds, ["incomplete-inventory"]);
    assert.equal(held.selections.filter(row => row.status === "missing-handshake").length, 2);

    const original = request.required[0].path;
    const policy = { ...original, selector: "ltm-policy", selectorObject: "/Common/policy" };
    request.required[0].path = policy;
    for (const row of inventory.selections.concat(proofs)) {
      if (row.path.member === original.member && row.path.listener === original.listener &&
        row.path.selector === original.selector) row.path = policy;
    }
    const policyResult = api.verifyTLSRollout(request, inventory, proofs, now);
    assert.ok(policyResult.complete);
    assert.equal(policyResult.selections[0].path.selector, "ltm-policy");
    assert.equal(policyResult.selections[0].path.selectorObject, "/Common/policy");

    const badHash = { ...request, expectedLeaf: { ...request.expectedLeaf, sha256: "wrong" } };
    assert.throws(() => api.verifyTLSRollout(badHash, inventory, proofs, now), api.InvalidError);
    for (const invalid of [Number(now), -1n, 1n << 64n]) {
      assert.throws(() => api.verifyTLSRollout(request, inventory, proofs, invalid), RangeError);
    }
    assert.throws(() => api.verifyTLSRollout({ ...request, generation: "order\0other" }, inventory, proofs, now),
      TypeError);
    assert.throws(() => api.verifyTLSRollout(request, { ...inventory, complete: 1 }, proofs, now), TypeError);
    assert.throws(() => api.verifyTLSRollout(request, inventory, [{ ...proofs[0], observedAt: 1 }], now), RangeError);

    const readError = new Error("proof retrieval failed");
    const getter = { get generation() { throw readError; } };
    assert.throws(() => api.verifyTLSRollout(getter, inventory, proofs, now), error => error === readError);
  });
}
