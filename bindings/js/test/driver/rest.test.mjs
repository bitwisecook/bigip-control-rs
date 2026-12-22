// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { Connection, Providers, RestDriver, Route } from "../../index.mjs";
import { RestDriver as SyncRestDriver } from "../../sync/index.mjs";

test("a REST route refuses a repeated query name before it opens a connection", () => {
  const route = new RestDriver(Connection.https("invalid.example", "reader")).route("/mgmt/tm/ltm/virtual");
  assert.throws(() => route.get(new URLSearchParams("$top=1&$top=2")), TypeError);
  assert.throws(() => route.requestTarget(new URLSearchParams("$top=1&$top=2")), TypeError);
  assert.equal(route.requestTarget(new URLSearchParams({ name: "a & b" })), "/mgmt/tm/ltm/virtual?name=a%20%26%20b");
  assert.throws(() => Route.requestTarget("/mgmt/tm/not/a/route"), { code: "bigip.protocol.invalid-request" });
});

for (const [form, Driver] of [["async", RestDriver], ["sync", SyncRestDriver]]) {
  test(`the ${form} HTTPS connection preserves route and response fields`,
    { skip: !process.env.BIGIP_REST_FIXTURE_PORT }, async () => {
      const connection = Connection.https(`127.0.0.1:${process.env.BIGIP_REST_FIXTURE_PORT}`, "reader", { verifyTls: false });
      const options = { providers: Providers.inMemory().credentials(() => "fixture") };
      const path = "/mgmt/tm/ltm/virtual";
      const key = "/Tenant/Apps/checkout";
      const driver = new Driver(connection);
      const collection = driver.route(path);
      const instance = driver.route(path + "/{resource-id}", key);

      const list = await collection.get({ $select: "name,partition,destination,pool", $top: 10 }, options);
      assert.equal(list.status, 200);
      assert.equal(list.json().items[0].name, "checkout");
      assert.deepEqual(list.headerEntries.filter(([name]) => name === "set-cookie").map(([, value]) => value),
        ["a=1", "b=2"]);

      const detail = await instance.get({}, options);
      assert.equal(detail.status, 200);
      assert.equal(detail.json().fullPath, key);
      assert.match(detail.text(), /^  \{"name": "checkout",.*\}  $/);

      for (const route of [collection, instance]) {
        const reply = await route.options({}, options);
        assert.equal(reply.status, 204);
        assert.equal(reply.headers.get("allow"), "GET, OPTIONS");
        assert.equal(reply.body.length, 0);
      }
    });
}
