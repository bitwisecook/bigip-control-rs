// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { Endpoint, MonitorPolicy } from "../../index.mjs";

test("an endpoint keeps its route domain, its port spelling and its folder", () => {
  const endpoint = Endpoint.parse("/Common/App/[2001:db8::1%0]:any");
  assert.equal(endpoint.ip, "2001:db8::1");
  assert.equal(endpoint.routeDomain, 0);
  assert.equal(endpoint.port, 0);
  assert.equal(endpoint.portSpelling, "any");
  assert.equal(endpoint.folder.path, "/Common/App");
  assert.deepEqual(Endpoint.parseAll(["192.0.2.1:80", "192.0.2.2:443"]).map(({ port }) => port), [80, 443]);
  assert.throws(() => Endpoint.parse("not an endpoint"), { code: "bigip.protocol.invalid-request" });
});

test("monitor policies retain quorum thresholds and qualified object paths", () => {
  const policy = MonitorPolicy.parse("min 1 of { /Common/Checkout/tcp /Common/https }");
  assert.equal(policy.mode, "at_least");
  assert.equal(policy.minimum, 1);
  assert.deepEqual(policy.monitors.map(path => path.name), ["tcp", "https"]);
  assert.equal(policy.monitors[0].folder.path, "/Common/Checkout");
  assert.deepEqual(MonitorPolicy.parse("none").monitors, []);
  assert.throws(() => MonitorPolicy.parse("min 2 of { /Common/tcp }"), { code: "bigip.protocol.invalid-request" });
});
