// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { ArchiveDriver, ProjectionError, createClient } from "../../index.mjs";

const bridge = process.env.BIGIP_TEST_BRIDGE;
const client = createClient({ executable: bridge });
const root = new URL("../../../../", import.meta.url);

test("native links expose named members, typed endpoints and unavailable fields", { skip: !bridge }, () => {
  const repository = new URL("fixtures/checkout.scf", root);
  const appliance = client.adaptor({ authority: "east", driver: new ArchiveDriver(fileURLToPath(repository)) });
  const listener = appliance.virtualServer("/Common/checkout");
  assert.equal(listener.folder.path, "/Common");
  assert.equal(listener.destination.ip, "2001:db8::10");
  assert.equal(listener.poolLink.parent, listener);
  assert.equal(listener.poolLink.target.path.name, "backend");
  const [member] = listener.pool.members;
  assert.equal(member.name, "/Common/192.0.2.20:8443");
  assert.equal(member.endpoint.port, 8443);
  assert.equal(appliance.resolve(listener.id).path.name, "checkout");
  assert.throws(() => appliance.virtualServer("/Common/missing").destination, ProjectionError);
  const ipv6 = client.endpoint("/Common/App/[2001:db8::1%0]:any");
  assert.equal(ipv6.routeDomain, 0);
  assert.equal(ipv6.port, 0);
  assert.equal(ipv6.portSpelling, "any");
});

test("monitor policies retain quorum thresholds and qualified object paths", { skip: !bridge }, () => {
  const policy = client.monitorPolicy("min 1 of { /Common/Checkout/tcp /Common/https }");
  assert.equal(policy.mode, "at_least");
  assert.equal(policy.minimum, 1);
  assert.deepEqual(policy.monitors.map(path => path.name), ["tcp", "https"]);
  assert.equal(policy.monitors[0].folder.path, "/Common/Checkout");
  assert.deepEqual(client.monitorPolicy("none").monitors, []);
  assert.throws(() => client.monitorPolicy("min 2 of { /Common/tcp }"), { code: "bigip.protocol.invalid-request" });
});
