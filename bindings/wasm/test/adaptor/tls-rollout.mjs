// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { resolve } from "node:path";
import { scenario } from "../../../js/test/adaptor/tls-rollout.fixture.mjs";

const [entry, browserEntry, fixtureRoot] = process.argv.slice(2);
const wasm = await import(entry);
const browser = await import(browserEntry);
assert.equal("probeTLSHandshake" in browser, false);
const wasmFile = new URL("index_bg.wasm", entry);
wasm.initSync({ module: readFileSync(fileURLToPath(wasmFile)) });

let calls = 0;
browser.useModule(request => {
  const { operation } = JSON.parse(request);
  assert.equal(operation, "tls_verify_rollout");
  calls++;
  return wasm.invoke(request);
});

function fixture(file) {
  return JSON.parse(readFileSync(resolve(fixtureRoot, "tls", file), "utf8"));
}

for (const [file, count] of [["fleet-renewal-evidence.json", 4], ["fleet-default-sni-evidence.json", 6]]) {
  const record = fixture(file);
  assert.equal(record.one_recovered_order, true);
  const held = browser.verifyTLSRollout(...scenario(record, record.held));
  assert.equal(held.complete, false);
  assert.deepEqual(held.scopeHolds, []);
  assert.equal(held.selections.length, count);
  assert.deepEqual(held.selections.filter(row => row.status !== "verified").map(row => [
    row.path.member, row.path.selector, row.status,
  ]), [["lab2", "irule", "wrong-served-leaf"]]);

  const [request, inventory, proofs, now] = scenario(record, record.verified, 1n << 63n);
  const report = browser.verifyTLSRollout(request, inventory, proofs, now);
  assert.equal(report.complete, true);
  assert.equal(report.evaluatedAt, now);
  assert.equal(report.reviewedScopeRevision, request.scopeRevision);
  assert.equal(report.observedScopeRevision, inventory.scopeRevision);
  assert.ok(report.selections.every(row => row.status === "verified" && Object.isFrozen(row) && Object.isFrozen(row.path)));
  const defaults = report.selections.filter(row => row.path.selector === "default-profile");
  assert.equal(defaults.length, count - 4);
  assert.ok(defaults.every(row => row.path.serverName === null));
  assert.ok(Object.isFrozen(report) && Object.isFrozen(report.selections) && Object.isFrozen(report.scopeHolds));

  const maximum = (1n << 64n) - 1n;
  const expired = browser.verifyTLSRollout(request, inventory, proofs, maximum);
  assert.equal(expired.evaluatedAt, maximum);
  assert.ok(expired.scopeHolds.includes("outside-validity"));
}

const record = fixture("fleet-default-sni-evidence.json");
const [request, inventory, proofs, now] = scenario(record, record.verified);
const partial = browser.verifyTLSRollout(request, { ...inventory, complete: false },
  proofs.filter(row => row.path.selector !== "default-profile"), now);
assert.deepEqual(partial.scopeHolds, ["incomplete-inventory"]);
assert.equal(partial.selections.filter(row => row.status === "missing-handshake").length, 2);

const badHash = { ...request, expectedLeaf: { ...request.expectedLeaf, sha256: "wrong" } };
assert.throws(() => browser.verifyTLSRollout(badHash, inventory, proofs, now), browser.InvalidError);
assert.throws(() => browser.verifyTLSRollout({ ...request, generation: "order\0other" }, inventory, proofs, now), browser.InvalidError);
assert.throws(() => browser.verifyTLSRollout(request, { ...inventory, complete: 1 }, proofs, now), browser.InvalidError);
const before = calls;
for (const invalid of [Number(now), -1n, 1n << 64n]) {
  assert.throws(() => browser.verifyTLSRollout(request, inventory, proofs, invalid), browser.InvalidRangeError);
}
assert.throws(() => browser.verifyTLSRollout(request, inventory, [{ ...proofs[0], observedAt: 1 }], now),
  browser.InvalidRangeError);
assert.equal(calls, before);

const raw = JSON.parse(wasm.invoke(JSON.stringify({
  version: 1,
  operation: "tls_verify_rollout",
  input: {
    request: {
      ...request, evidenceNotBefore: request.evidenceNotBefore.toString(),
      leafExpiresAt: request.leafExpiresAt.toString(), maxEvidenceAge: request.maxEvidenceAge.toString(),
    },
    inventory: { ...inventory, selections: [] },
    proofs: [],
    now: Number(now),
  },
})));
assert.equal(raw.error.class, "invalid");
assert.ok(!("result" in raw));
console.log("Wasm fleet TLS: both Offsite records, unsigned time and input errors passed");
