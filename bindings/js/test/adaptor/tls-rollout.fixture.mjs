// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

const digest = text => Array.from(new TextEncoder().encode(text).slice(0, 32),
  byte => byte.toString(16).padStart(2, "0")).join("").padEnd(64, "0");
// The handoff records contain serials and observation times. Other proof inputs are synthetic.
const leaf = serial => ({ serial, sha256: digest(serial) });
const verificationName = "checkout.fixture.example";
const trustRevision = digest("fixture trust policy");
export const revision = stage => stage.coverage.inventory_revision.replace(/^scope-v1:/, "");
const pathOf = ({ device_id, virtual_server, selector }) => ({
  member: device_id,
  listener: virtual_server,
  selector: selector === "no-sni" ? "default-profile" : selector,
  selectorObject: selector === "irule" ? "/Common/fixture" : undefined,
  serverName: selector === "no-sni" ? undefined : verificationName,
});

export function scenario(record, stage, epoch = 0n) {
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
