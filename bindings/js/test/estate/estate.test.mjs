// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { ArchiveDriver, EstateObjectId, createClient } from "../../index.mjs";

const bridge = process.env.BIGIP_TEST_BRIDGE;
const client = createClient({ executable: bridge });
const root = new URL("../../../../", import.meta.url);
const fixture = path => JSON.parse(readFileSync(new URL(path, root), "utf8"));

function manifest(topology) {
  return {
    ...topology, sites: topology.sites.map(({ name, listener, dns_member: dnsMember }) => ({ name, listener, dnsMember })),
  };
}

test("fixture deployment, compensation, and application traffic stay typed", { skip: !bridge }, () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const topology = manifest(scenario.manifest);
  const estate = client.estate(topology, { observed: scenario.observed });
  const finalStep = estate.preview().steps.at(-1);
  assert.ok(finalStep.id instanceof EstateObjectId);
  assert.equal(finalStep.id.kind, "gtm/wideip/a");
  assert.equal(finalStep.id.path.name, "checkout.example.net");
  assert.equal(finalStep.requires[0].path.folder.path, "/Common");
  assert.deepEqual(JSON.parse(JSON.stringify(finalStep.id)), topology.publication);
  assert.equal(estate.check().ready, true);
  const deployed = estate.deploy();
  assert.equal(deployed.mode, "complete");
  assert.ok(deployed.observed.every(({ id }) => id.path.partition === id.partition));

  const rejected = client.estate(topology, { observed: scenario.observed, reject: topology.publication });
  const result = rejected.rehearse();
  assert.equal(result.mode, "rolled_back");
  assert.ok(result.writes.some(write => write.restoring && write.object.path.name === "checkout"));
  assert.deepEqual(result.pending, []);

  const canary = fixture("fixtures/estate/checkout-two-site-release.json");
  const plan = client.planRelease({
    topology: manifest(canary.topology), ingress: canary.ingress, rollout: canary.rollout,
    blueRevision: canary.blue_revision, greenRevision: canary.green_revision,
  });
  const east = plan.stages[0].allocations.get("east");
  assert.equal(east.ingress.path.name, "checkout");
  assert.equal(east.after.at(-1).basisPoints, 500);
  assert.equal(east.after.at(-1).target.path.name, "checkout-green");
  assert.equal(plan.stages.at(-1).promotion, true);
});

test("estate results retain DNS identities whose names are not qualified paths", { skip: !bridge }, () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const topology = manifest(scenario.manifest);
  const name = "checkout.example.net";
  topology.objects.at(-1).id.name = name;
  topology.publication.name = name;
  const { id } = client.estate(topology).preview().steps.at(-1);
  assert.equal(id.name, name);
  assert.equal(id.path, null);
  assert.equal(Object.isFrozen(id), true);
});

test("connected estate checks return typed blockers and preserve the write guard", { skip: !bridge }, () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const topology = manifest(scenario.manifest);
  const archive = new ArchiveDriver(fileURLToPath(new URL("fixtures/checkout.scf", root)));
  const drivers = Object.fromEntries(Object.keys(topology.authorities).map(authority => [authority, archive]));
  const estate = client.estate(topology, { drivers });
  const result = estate.check();
  assert.equal(result.ready, false);
  assert.ok(result.blockers.some(({ id }) => id?.path?.name === "checkout.example.net"));
  assert.throws(() => estate.deploy(), { code: "bigip.deploy.blocked" });
});

test("connected preview retains the shared read diagnostic", { skip: !bridge }, () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const archive = new ArchiveDriver(fileURLToPath(new URL("fixtures/estate/checkout.scf", root)));
  const { diagnostics } = client.estate(manifest(scenario.manifest), { drivers: { east: archive } }).preview();
  assert.equal(diagnostics.length, 3);
  for (const diagnostic of diagnostics) {
    assert.ok(diagnostic.id instanceof EstateObjectId);
    assert.equal(diagnostic.code, "bigip.read.failed");
    assert.equal(diagnostic.classification, "unsupported");
    assert.equal(diagnostic.delivery, "not-sent");
  }
});
