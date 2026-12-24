// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The generated classes of `bigip-control/model/<module>`, over the fixture device. The same cases as
// bindings/python/tests/model/test_kinds.py.

import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { Adaptor, Connection, Endpoint, FixtureDevice, NotLoadedError, RestDriver } from "bigip-control";
import * as sync from "bigip-control/sync";
import * as ltm from "bigip-control/model/ltm";
import { CATALOGUE, MODULES } from "../../dist/model/_catalogue.mjs";
import { interfaceDigest } from "../../dist/model/_kinds.mjs";

const POOL = "/P/checkout";
const WEB1 = "/P/web1:8443";
const WEB2 = "/P/web2:8443";

async function opened() {
  const lab = FixtureDevice.withPool(POOL, [[WEB1, 2], [WEB2, 3]]);
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) });
  return { lab, adaptor, device: adaptor.device("east-a") };
}

async function loaded() {
  const { adaptor, device } = await opened();
  const key = device.key("ltm/pool", POOL);
  const view = await device.load({ keys: [key] });
  return { adaptor, device, key, view, checkout: new ltm.Pool(view.get(key)) };
}

test("a class reads typed fields of an observation", async () => {
  const { adaptor, view, checkout } = await loaded();
  assert.equal(checkout.name, POOL);
  assert.equal(checkout.loadBalancingMode, "round-robin");
  assert.equal(checkout.description, null);
  assert.deepEqual([...checkout.members.keys()].sort(), [WEB1, WEB2]);
  const member = checkout.members.get(WEB1);
  assert.ok(member instanceof ltm.PoolMembers);
  assert.equal(member.ratio, 2n);
  assert.equal(checkout.members.get(WEB2).ratio, 3n);
  assert.equal(member.node, "/P/web1");
  assert.deepEqual([...ltm.Pool.allIn(view).keys()], [POOL]);
  assert.ok(ltm.Pool.allIn(view).get(POOL).key.equals(checkout.key));
  assert.throws(() => checkout.members.set(WEB1, member), TypeError);
  await adaptor.close();
});

test("a field that the load did not read is an error, not null", async () => {
  const { adaptor, checkout } = await loaded();
  assert.equal(checkout.fieldState("traffic-acceleration-status").state, "unread");
  assert.throws(() => checkout.trafficAccelerationStatus, error => {
    assert.ok(error instanceof NotLoadedError);
    assert.equal(error.code, "bigip.view.not-loaded");
    return true;
  });
  await adaptor.close();
});

test("classes have getters, no proxies and no dynamic properties", async () => {
  const { adaptor, checkout } = await loaded();
  assert.throws(() => { checkout.loadBalancingMode = "ratio-member"; }, TypeError);
  assert.throws(() => { checkout.noSuchField = 1; }, TypeError);
  assert.ok(Object.isFrozen(checkout));
  for (const Class of [ltm.Pool, ltm.PoolEdit, ltm.PoolMembers]) {
    assert.equal(typeof Object.getOwnPropertyDescriptor(Class.prototype, "description")?.get, "function", Class.name);
  }
  assert.equal(ltm.Pool.name, "Pool");
  await adaptor.close();
});

test("a class refuses an observation of another kind", async () => {
  const { adaptor, key, view } = await loaded();
  assert.throws(() => new ltm.Virtual(view.get(key)), TypeError);
  await adaptor.close();
});

test("an edit class sets and clears through the transaction", async () => {
  const { lab, adaptor, device } = await opened();
  const tx = device.transaction();
  const edit = new ltm.PoolEdit(tx, ltm.Pool.keyOf(device, POOL));
  edit.members.get(WEB1).ratio = 7;
  edit.members.get(WEB2).clearRatio();
  assert.throws(() => { edit.description = null; }, TypeError);
  assert.throws(() => { edit.descripton = "typo"; }, TypeError);
  assert.throws(() => edit.description, TypeError);
  assert.throws(() => new ltm.VirtualEdit(tx, device.key("ltm/pool", POOL)), TypeError);
  assert.equal((await tx.commit()).committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 7n);
  assert.equal(lab.ratio(POOL, WEB2), 1n);
  await adaptor.close();
});

test("an edit of a pool field is in the preview", async () => {
  // The fixture device writes only members, so this checks the preview.
  const { adaptor, device } = await opened();
  const tx = device.transaction();
  new ltm.PoolEdit(tx, device.key("ltm/pool", POOL)).description = "checkout";
  await tx.load();
  assert.deepEqual(tx.preview().changes.map(change => change.path), [["description"]]);
  await adaptor.close();
});

test("the sync entry gives the same observations to the classes", () => {
  const lab = sync.FixtureDevice.withPool(POOL, [[WEB1, 2]]);
  const adaptor = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.fixture(lab)) });
  const device = adaptor.device("east-a");
  const key = device.key("ltm/pool", POOL);
  const checkout = new ltm.Pool(device.load({ keys: [key] }).get(key));
  assert.equal(checkout.members.get(WEB1).ratio, 2n);
  const tx = device.transaction();
  new ltm.PoolEdit(tx, key).members.get(WEB1).ratio = 4;
  assert.equal(tx.commit().committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 4n);
  adaptor.close();
});

test("a field that the device sets has no edit", () => {
  const read = name => Object.getOwnPropertyDescriptor(ltm.Virtual.prototype, name);
  const edit = (Class, name) => Object.getOwnPropertyDescriptor(Class.prototype, name);
  assert.ok(read("fwActive"));
  assert.equal(edit(ltm.VirtualEdit, "fwActive"), undefined);
  assert.ok(edit(ltm.PoolEdit, "loadBalancingMode")?.set);
  assert.equal(typeof edit(ltm.PoolEdit, "clearLoadBalancingMode")?.value, "function");
  assert.deepEqual([ltm.Pool.KIND, ltm.PoolEdit.KIND], ["ltm/pool", "ltm/pool"]);
  assert.equal(ltm.Pool.ACCESS, "manage");
});

test("every generated module imports and matches its types", async () => {
  assert.equal(interfaceDigest("ltm"), CATALOGUE);
  for (const [module, name] of Object.entries(MODULES)) {
    const found = await import(`bigip-control/model/${name}`);
    const types = await readFile(new URL(`../../dist/model/${name}.d.mts`, import.meta.url), "utf8");
    assert.ok(Object.keys(found).length > 0, module);
    for (const [exported, value] of Object.entries(found)) {
      assert.equal(typeof value, "function", `${module}.${exported}`);
      // deno fmt can break the line before extends.
      assert.match(types, new RegExp(`export class ${exported}\\s+extends `), `${module}.${exported}`);
    }
  }
  await assert.rejects(import("bigip-control/model/_kinds"), { code: "ERR_PACKAGE_PATH_NOT_EXPORTED" });
});

test("a link refuses an object of another kind", async () => {
  const { adaptor, device, key, checkout } = await loaded();
  const web = device.key("ltm/virtual", "/P/web");
  const edit = new ltm.VirtualEdit(device.transaction(), web);
  assert.throws(() => { edit.defaultPool = web; }, { name: "InvalidError", message: /default-pool takes ltm\/pool, not ltm\/virtual/ });
  for (const right of [checkout, key, POOL]) edit.defaultPool = right;
  await adaptor.close();
});

test("endpoints are equal by their parts", () => {
  for (const [one, other] of [["/Common/10.0.0.1%5:any", "/Common/10.0.0.1%5:0"], ["[2001:db8:0::1]:443", "2001:db8::1.443"]]) {
    assert.ok(Endpoint.parse(one).equals(Endpoint.parse(other)), one);
    assert.equal(Endpoint.parse(one).id, Endpoint.parse(other).id);
  }
  const different = ["10.0.0.1:443", "10.0.0.1%0:443", "10.0.0.1%5:443", "10.0.0.1:80", "10.0.0.1",
    "10.0.0.2:443", "/Common/10.0.0.1:443", "/Common/App/10.0.0.1:443", "web.example.test:443"];
  assert.equal(new Set(Endpoint.parseAll(different).map(({ id }) => id)).size, different.length);
  assert.equal(Endpoint.parse("10.0.0.1:443").equals("10.0.0.1:443"), false);
});
