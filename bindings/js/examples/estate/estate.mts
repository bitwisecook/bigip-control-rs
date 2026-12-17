// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { createClient, type DesiredManifest, type Manifest, type ObjectId, type Observation } from "../../index.mjs";

interface Fixture {
  manifest: Manifest;
  observed: Array<{ id: ObjectId; observation: Observation }>;
}

const [path, mode] = process.argv.slice(2);
if (!path || !["deploy", "rollback"].includes(mode)) {
  throw new Error("usage: typescript_estate.mts CHECKOUT_FIXTURE.json deploy|rollback");
}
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

const client = createClient(); // bigip-control-bridge on PATH
const estate = client.estate(manifest, {
  observed: fixture.observed,
  reject: mode === "rollback" ? manifest.publication : undefined,
});
for (const step of estate.preview().steps) {
  if (step.action === "blocked") throw new Error(`${step.id.name}: ${step.reason}`);
}
const check = estate.check();
if (!check.ready) throw new Error(check.blockers.map(item => item.reason).join("\n"));
const result = mode === "rollback" ? estate.rehearse() : estate.deploy();
console.log(result.mode);
for (const write of result.writes) {
  console.log(write.restoring ? "restore" : "apply", write.object.authority, write.object.path?.toString() ?? write.object.name, write.applied);
}
