// SPDX-License-Identifier: MIT

import {
  ArchiveDriver, createClient,
  type DesiredManifest, type Endpoint, type NativeMonitorPolicy, type ObjectLink, type Pool, type ReleasePlan,
} from "../index.mjs";

const client = createClient();
const parsedEndpoint: Endpoint = client.endpoint("/Common/App/[2001:db8::1%0]:any");
const routeDomain: number | null = parsedEndpoint.routeDomain;
void routeDomain;
const policy: NativeMonitorPolicy = client.monitorPolicy("min 1 of { /Common/tcp /Common/https }");
const monitorPath: string = policy.monitors[0].folder.path;
void monitorPath;
const adaptor = client.adaptor({ authority: "east", driver: new ArchiveDriver("checkout.scf") });
const virtual = adaptor.virtualServer("/Common/checkout");
const link: ObjectLink<Pool> | null = virtual.poolLink;
const address: Endpoint | null | undefined = link?.target.members[0]?.endpoint;

if (address) {
  const numericPort: number | null = address.port;
  void numericPort;
}

export function preview(manifest: DesiredManifest): string {
  return client.estate(manifest).preview().steps[0].action;
}

export function deploy(manifest: DesiredManifest): string | undefined {
  const estate = client.estate(manifest);
  const check = estate.check();
  if (!check.ready) return check.blockers[0]?.id?.path?.name;
  return estate.deploy().observed[0]?.id.path?.partition;
}

export function rehearse(manifest: DesiredManifest): boolean {
  const result = client.estate(manifest, { reject: manifest.publication }).rehearse();
  return result.writes.some(write => write.restoring && write.object.path?.partition === "Common");
}

export function rewire(manifest: DesiredManifest, blue: Pool, green: Pool): ReleasePlan {
  return client.planRelease({
    topology: manifest,
    blueRevision: "blue",
    greenRevision: "green",
    ingress: { east: { listener: virtual.id, blue: blue.id, green: green.id } },
    rollout: { strategy: "blue_green" },
  });
}
