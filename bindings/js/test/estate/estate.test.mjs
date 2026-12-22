// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { ArchiveDriver, Connection, Estate, EstateFixture, EstateObjectId, planRelease } from "../../index.mjs";

const root = new URL("../../../../", import.meta.url);
const fixture = path => JSON.parse(readFileSync(new URL(path, root), "utf8"));

function manifest(topology) {
  return {
    ...topology, sites: topology.sites.map(({ name, listener, dns_member: dnsMember }) => ({ name, listener, dnsMember })),
  };
}

test("fixture deployment, compensation, and application traffic stay typed", () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const topology = manifest(scenario.manifest);
  const estate = new EstateFixture(topology, { observed: scenario.observed });
  const finalStep = estate.preview().at(-1);
  assert.ok(finalStep.id instanceof EstateObjectId);
  assert.equal(finalStep.id.kind, "gtm/wideip/a");
  assert.equal(finalStep.id.path.name, "checkout.example.net");
  assert.equal(finalStep.requires[0].path.folder.path, "/Common");
  assert.deepEqual(JSON.parse(JSON.stringify(finalStep.id)), topology.publication);
  assert.equal(estate.check().ready, true);
  const deployed = estate.deploy();
  assert.equal(deployed.mode, "complete");
  assert.ok(deployed.observed.every(({ id }) => id.path.partition === id.partition));

  const rejected = new EstateFixture(topology, { observed: scenario.observed, reject: topology.publication });
  const result = rejected.rehearse();
  assert.equal(result.mode, "rolled_back");
  assert.ok(result.writes.some(write => write.restoring && write.object.path.name === "checkout"));
  assert.deepEqual(result.pending, []);

  const canary = fixture("fixtures/estate/checkout-two-site-release.json");
  const plan = planRelease({
    topology: manifest(canary.topology), ingress: canary.ingress, rollout: canary.rollout,
    blueRevision: canary.blue_revision, greenRevision: canary.green_revision,
  });
  const east = plan.stages[0].allocations.get("east");
  assert.equal(east.ingress.path.name, "checkout");
  assert.equal(east.after.at(-1).basisPoints, 500);
  assert.equal(east.after.at(-1).target.path.name, "checkout-green");
  assert.equal(plan.stages.at(-1).promotion, true);
});

test("estate results retain DNS identities whose names are not qualified paths", () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const topology = manifest(scenario.manifest);
  const name = "checkout.example.net";
  topology.objects.at(-1).id.name = name;
  topology.publication.name = name;
  const { id } = new EstateFixture(topology).preview().at(-1);
  assert.equal(id.name, name);
  assert.equal(id.path, null);
  assert.equal(Object.isFrozen(id), true);
});

test("a connected estate reads each device, and never writes", async () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const topology = manifest(scenario.manifest);
  const archive = new ArchiveDriver(Connection.file(fileURLToPath(new URL("fixtures/checkout.scf", root))));
  const drivers = Object.fromEntries(Object.keys(topology.authorities).map(authority => [authority, archive]));
  const estate = new Estate(topology, drivers);
  const result = await estate.check();
  assert.equal(result.ready, false);
  assert.ok(result.blockers.some(({ id }) => id?.path?.name === "checkout.example.net"));
  assert.equal(estate.deploy, undefined);
  const reason = new Error("the program does not wait");
  await assert.rejects(estate.check({ signal: AbortSignal.abort(reason) }), error => error === reason);
});

test("a connected preview has the diagnostic of each failed read", async () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const archive = new ArchiveDriver(Connection.file(fileURLToPath(new URL("fixtures/estate/checkout.scf", root))));
  const { diagnostics } = await new Estate(manifest(scenario.manifest), { east: archive }).preview();
  assert.equal(diagnostics.length, 3);
  for (const diagnostic of diagnostics) {
    assert.ok(diagnostic.id instanceof EstateObjectId);
    assert.equal(diagnostic.code, "bigip.read.failed");
    assert.equal(diagnostic.classification, "unsupported");
    assert.equal(diagnostic.delivery, "not-sent");
  }
});
