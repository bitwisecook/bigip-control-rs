// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { RestDriver, createClient } from "../../index.mjs";

const bridge = process.env.BIGIP_TEST_BRIDGE;
const client = createClient({ executable: bridge });

test("REST route refuses repeated query values before opening a connection", () => {
  const appliance = client.adaptor({
    authority: "east", driver: new RestDriver({ host: "invalid.example", username: "reader", password: "fixture" }),
  });
  const route = appliance.route("/mgmt/tm/ltm/virtual");
  assert.throws(() => route.get(new URLSearchParams("$top=1&$top=2")), TypeError);
  assert.throws(() => route.requestTarget(new URLSearchParams("$top=1&$top=2")), TypeError);
  if (bridge) {
    assert.equal(route.requestTarget(new URLSearchParams({ name: "a & b" })),
      "/mgmt/tm/ltm/virtual?name=a%20%26%20b");
  }
});

test("the native REST carrier preserves route and response fields",
     { skip: !process.env.BIGIP_REST_FIXTURE_PORT }, () => {
  const driver = new RestDriver({
    host: "127.0.0.1", username: "reader", password: "fixture",
    port: Number(process.env.BIGIP_REST_FIXTURE_PORT), verifyTLS: false,
  });
  const appliance = client.adaptor({ authority: "fixture", driver });
  const path = "/mgmt/tm/ltm/virtual";
  const key = "/Tenant/Apps/checkout";
  const collection = appliance.route(path);
  const instance = appliance.route(path + "/{resource-id}", key);

  const list = collection.get({ $select: "name,partition,destination,pool", $top: 10 });
  assert.equal(list.status, 200);
  assert.equal(list.json().items[0].name, "checkout");
  assert.deepEqual(list.headerEntries.filter(([name]) => name === "set-cookie").map(([, value]) => value),
                   ["a=1", "b=2"]);

  const detail = instance.get();
  assert.equal(detail.status, 200);
  assert.equal(detail.json().fullPath, key);
  assert.match(detail.text(), /^  \{"name": "checkout",.*\}  $/);

  for (const route of [collection, instance]) {
    const reply = route.options();
    assert.equal(reply.status, 204);
    assert.equal(reply.headers.get("allow"), "GET, OPTIONS");
    assert.equal(reply.body.length, 0);
  }
});
