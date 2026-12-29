// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import test from "node:test";
import * as asyncApi from "bigip-control";
import { CachedDriver, ListDriver } from "bigip-control/driver";
import * as syncApi from "bigip-control/sync";
import { fixture, POOL, setRatio, skip, WEB1 } from "./lab.mjs";

test("driver trees own their descriptors and validate their limits", () => {
  const rest = new asyncApi.RestDriver(asyncApi.Connection.https("east.example", "reader"));
  const children = [rest];
  const list = new ListDriver(children, "ordered");
  children.pop();
  assert.deepEqual(list.children, [rest]);
  assert.ok(Object.isFrozen(list) && Object.isFrozen(list.children));
  assert.equal(new CachedDriver(list, { maxAgeMilliseconds: 60_000 }).maxBytes, 64 * 1024 * 1024);
  assert.throws(() => new ListDriver([], "ordered"), TypeError);
  assert.throws(() => new ListDriver([rest], "parallel"), TypeError);
  for (const invalid of [-1, 0.1, Infinity, NaN, Number.MAX_SAFE_INTEGER + 1]) {
    assert.throws(() => new CachedDriver(list, { maxAgeMilliseconds: invalid }), RangeError);
    assert.throws(() => new CachedDriver(list, { maxAgeMilliseconds: 1, maxBytes: invalid }), RangeError);
  }
  assert.equal(ListDriver, syncApi.ListDriver);
});

for (const [mode, api] of [["async", asyncApi], ["sync", syncApi]]) {
  test(`${mode} legacy and explicit lists keep the same routing order`, { skip }, async () => {
    const wire = fixture();
    const connection = api.Connection.fixture(wire);
    const children = [new api.TmshDriver(connection), new api.RestDriver(connection)];
    for (const driver of [children, new ListDriver(children, "ordered")]) {
      const adaptor = await api.Adaptor.open(new Map([["east", driver]]));
      try {
        const device = adaptor.device("east");
        const key = device.key("ltm/pool", POOL);
        assert.equal((await device.load({ keys: [key] })).observation(key).source, "tmsh");
      } finally {
        await adaptor.close();
      }
    }
    assert.equal(wire.commits, 0);
  });

  test(`${mode} cache age is opt-in and does not change qualification`, { skip }, async () => {
    const wire = fixture();
    const rest = new api.RestDriver(api.Connection.fixture(wire));
    const tree = new CachedDriver(new ListDriver([rest], "ordered"), { maxAgeMilliseconds: 60_000 });
    const adaptor = await api.Adaptor.open({ east: tree });
    const outside = await api.Adaptor.open({ east: rest });
    try {
      const device = adaptor.device("east");
      const writer = outside.device("east");
      const key = device.key("ltm/pool", POOL);
      const ratio = view => view.observation(key).parts.get(WEB1).field("ratio").value.value;
      const kept = () => device.loadKept({ keys: [key], maxAgeMilliseconds: 60_000 });
      const first = kept();
      assert.equal(first instanceof Promise, mode === "async");
      assert.equal(ratio(await first), 2n);

      const change = writer.transaction({ requestId: "outside-change" });
      setRatio(change, writer.key("ltm/pool", POOL), WEB1, 3n);
      assert.equal((await change.commit()).committed, true);
      assert.equal(ratio(await kept()), 2n);
      assert.equal(ratio(await device.load({ keys: [key] })), 3n);

      const tx = device.transaction({ requestId: "cache-qualification" });
      setRatio(tx, key, WEB1, 4n);
      await tx.load();
      const later = writer.transaction({ requestId: "outside-later" });
      setRatio(later, writer.key("ltm/pool", POOL), WEB1, 5n);
      assert.equal((await later.commit()).committed, true);
      await assert.rejects(async () => tx.qualify(), { code: "bigip.preview.changed" });
      assert.equal(tx.run, null);
      assert.equal(ratio(await device.loadKept({ keys: [key], maxAgeMilliseconds: 0 })), 5n);
      assert.equal(wire.commits, 2);
    } finally {
      await outside.close();
      await adaptor.close();
    }
  });
}

test("a nested callback runs with the async adaptor and is refused by the sync adaptor", { skip }, async () => {
  const wire = fixture();
  let requests = 0;
  const rest = new asyncApi.RestDriver(asyncApi.Connection.exchange(async request => {
    ++requests;
    return wire.send(request);
  }));
  const tree = new CachedDriver(new ListDriver([rest], "ordered"), { maxAgeMilliseconds: 60_000 });
  assert.throws(() => syncApi.Adaptor.open({ east: tree }), { code: "bigip.call.async-in-sync" });
  assert.equal(requests, 0);
  const adaptor = await asyncApi.Adaptor.open({ east: tree });
  try {
    const device = adaptor.device("east");
    assert.equal((await device.load({ keys: [device.key("ltm/pool", POOL)] })).size, 1);
    assert.ok(requests > 0);
    assert.equal(wire.writes, 0);
  } finally {
    await adaptor.close();
  }
});
