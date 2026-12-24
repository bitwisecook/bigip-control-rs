// SPDX-License-Identifier: MIT

// Rehearse a deployment to more than one device, and show each write in its order.
//
// The program uses a fixture, which holds the devices in memory. It connects to no BIG-IP. The mode "rollback" makes
// the last write fail, so you can see how the library restores the objects.
//
//     node estate.mts checkout-rehearsal.json rollback

import { readFileSync } from "node:fs";
import {
  EstateFixture, type DesiredManifest, type Manifest, type ObjectId, type Observation,
} from "bigip-control";

/** The file of a rehearsal: the objects that you want, and the objects that the devices have now. */
interface Fixture {
  manifest: Manifest;
  observed: Array<{ id: ObjectId; observation: Observation }>;
}

const [path, mode] = process.argv.slice(2);
if (!path || !["deploy", "rollback"].includes(mode)) {
  throw new Error("usage: estate.mts CHECKOUT_FIXTURE.json deploy|rollback");
}

// Read the fixture. The manifest names the owner device of each object, and the object that publishes the service.
const fixture = JSON.parse(readFileSync(path, "utf8")) as Fixture;
const manifest: DesiredManifest = {
  ...fixture.manifest,
  objects: fixture.manifest.objects.map(object => {
    if (typeof object.desired !== "object" || object.desired === null || Array.isArray(object.desired)) {
      throw new Error(`object configuration required for ${object.id.name}`);
    }
    return { ...object, desired: object.desired };
  }),
  sites: fixture.manifest.sites.map(({ name, listener, dns_member: dnsMember }) => ({ name, listener, dnsMember })),
};

// Make the devices in memory. For a rollback, let the publication fail. It is the DNS object that sends clients to
// the new service.
const estate = new EstateFixture(manifest, {
  observed: fixture.observed,
  reject: mode === "rollback" ? manifest.publication : undefined,
});

// Preview the deployment. A step is blocked if its object belongs to another owner, or if it has another problem.
for (const step of estate.preview()) {
  if (step.action === "blocked") throw new Error(`${step.id.name}: ${step.reason}`);
}

// Make sure that each device is ready for its part. This is the last step before the writes.
const check = estate.check();
if (!check.ready) throw new Error(check.blockers.map(item => item.reason).join("\n"));

// Do the deployment. The library writes the objects of LTM first and publishes the service in DNS last.
// If a write fails, the library restores the earlier objects in the opposite order.
const result = mode === "rollback" ? estate.rehearse() : estate.deploy();

// Show the result, and then each write with its device. The last word tells if the device took the write.
console.log(result.mode);
for (const write of result.writes) {
  const { authority, path, name } = write.object;
  console.log(write.restoring ? "restore" : "apply", authority, path?.toString() ?? name, write.applied);
}
