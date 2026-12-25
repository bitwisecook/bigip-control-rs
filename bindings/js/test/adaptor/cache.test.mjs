// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Caches and lists of drivers, in both entries. The cases are those of bindings/c/tests/adaptor/cache_test.c.

import test from "node:test";
import assert from "node:assert/strict";
import { inspect } from "node:util";
import * as main from "bigip-control";
import * as sync from "bigip-control/sync";
import { skip, POOL, WEB1, fixture, setRatio } from "./lab.mjs";

const { Exchange, InvalidError, InvalidRangeError } = main;
const HOUR = 3_600_000;

// `await` also takes the value of the sync entry, so each case is the same for both entries.
for (const [label, entry] of [["async", main], ["sync", sync]]) {
  const { Adaptor, ArchiveDriver, CachedDriver, Connection, DriverList, RestDriver, TmctlDriver, TmshDriver } = entry;
  const check = (name, body) => test(`${name} (${label})`, { skip }, body);
  const rest = (lab, options) => new RestDriver(Connection.fixture(lab), options);
  const tmsh = lab => new TmshDriver(Connection.fixture(lab));

  async function open(t, driver) {
    const adaptor = await Adaptor.open({ "east-a": driver });
    t.after(() => adaptor.close());
    const device = adaptor.device("east-a");
    const pool = device.key("ltm/pool", POOL);
    const load = options => device.load({ keys: [pool], ...options });
    return {
      adaptor, device, pool, load,
      ratio: async options => (await load(options)).observation(pool).parts.get(WEB1).field("ratio").value.value,
      async commit(value) {
        const tx = device.transaction();
        setRatio(tx, pool, WEB1, value);
        try {
          return await tx.commit();
        } finally {
          await tx.close();
        }
      },
    };
  }

  /** A change by another program, which the caches of this one do not see. */
  async function changeElsewhere(t, lab, value) { await (await open(t, rest(lab))).commit(value); }

  /** A cached driver over an exchange that counts its requests. `answer` can replace an answer of the device. */
  function counted(lab, answer = (_, given) => given) {
    const count = { requests: 0 };
    const exchange = new Exchange(request => {
      count.requests += 1;
      return answer(request, lab.send(request));
    }, { verifiesTls: true });
    return [new CachedDriver(new RestDriver(Connection.exchange(exchange)), { maxAge: HOUR }), count];
  }

  check("a kept answer serves a load", async t => {
    const lab = fixture();
    const [driver, count] = counted(lab);
    const { device, load, ratio } = await open(t, driver);
    const start = Date.now();
    await load();
    const answered = Date.now();
    const { requests } = count;
    await changeElsewhere(t, lab, 5);

    const { readAt } = await load();
    assert.equal(await ratio(), 2n);
    assert.equal(count.requests, requests);
    assert.ok(readAt instanceof Date && readAt >= start - 1 && readAt <= answered, `read at ${readAt}`);
    const [status, ...others] = device.caches();
    assert.deepEqual(others, []);
    assert.ok(status.entries > 0 && status.bytes > 0 && status.hits > 0 && status.misses > 0, inspect(status));
    assert.equal(status.writes, 0);
    assert.ok(Object.isFrozen(status));

    // With 0 the device answers, and the cache keeps the new answer.
    assert.equal(await ratio({ maxAge: 0 }), 5n);
    assert.equal(await ratio(), 5n);
    await changeElsewhere(t, lab, 6);
    assert.equal(await ratio({ maxAge: HOUR }), 5n);
    device.clearCaches();
    assert.equal(device.caches()[0].entries, 0);
    assert.equal(await ratio(), 6n);
    for (const maxAge of [-1, NaN, Infinity, "1"]) {
      await assert.rejects(async () => load({ maxAge }), InvalidRangeError, String(maxAge));
    }
  });

  check("the names of a kind come from the cache", async t => {
    const [driver, count] = counted(fixture());
    const { device, pool } = await open(t, driver);
    const names = await device.names("ltm/pool");
    assert.equal(names.length, 1);
    assert.ok(names[0].equals(pool));
    assert.ok(Object.isFrozen(names));
    await device.names("ltm/pool");
    const { requests } = count;
    await device.names("ltm/pool");
    assert.equal(count.requests, requests);
    await assert.rejects(async () => device.names("ltm/nothing"), InvalidError);
  });

  check("a write never uses a kept answer", async t => {
    const lab = fixture();
    const { device, pool, load, ratio, commit } = await open(t, new CachedDriver(rest(lab), { maxAge: HOUR }));
    const kept = await load();
    await changeElsewhere(t, lab, 5);
    assert.equal(await ratio(), 2n);

    // The value before the change is that of the device, and not the kept one.
    const tx = device.transaction();
    setRatio(tx, pool, WEB1, 7);
    await tx.load();
    assert.equal(tx.preview().changes[0].before.value, 5n);
    await tx.close();

    // An adoption finds that the device changed after the kept view.
    await assert.rejects(
      async () => device.adopt([pool], { owner: "shop", actor: "test", approval: "test", expected: kept }),
      { code: "bigip.adopt.changed" });

    // The write empties the cache.
    const outcome = await commit(7);
    assert.equal(await ratio(), 7n);

    // A revert finds a later change by another program, although the cache does not have it.
    await changeElsewhere(t, lab, 9);
    assert.equal(await ratio(), 7n);
    await assert.rejects(async () => outcome.revert());
    assert.equal(lab.ratio(POOL, WEB1), 9n);
  });

  check("a recovery behind a cache reads from the device", async t => {
    let lose = false;
    const [driver] = counted(fixture(), ({ method, target }, answer) => {
      if (!lose || method !== "PATCH" || !target.startsWith("/mgmt/tm/transaction/")) return answer;
      lose = false;
      throw new Error("the reply is lost");
    });
    const { adaptor, device, ratio, commit } = await open(t, driver);
    assert.equal(await ratio(), 2n);
    lose = true;
    await assert.rejects(async () => commit(4));
    assert.equal(lose, false);
    assert.deepEqual((await adaptor.recover()).map(({ state }) => state), ["committed"]);
    assert.equal(device.caches()[0].writes, 0);
    assert.equal(await ratio(), 4n);
  });

  check("caches and lists nest in any order", async t => {
    const cached = driver => new CachedDriver(driver, { maxAge: HOUR, maxBytes: 1 << 20 });
    const trees = {
      "a cache of a list": [lab => cached(new DriverList([rest(lab), tmsh(lab)])), 1],
      "a list of a cache": [lab => new DriverList([cached(rest(lab)), tmsh(lab)]), 1],
      "a cache of a list of caches": [lab => cached(new DriverList([cached(rest(lab)), cached(tmsh(lab))])), 3],
      "drivers of an authority": [lab => [cached(rest(lab)), tmsh(lab)], 1],
      "no cache": [lab => new DriverList([rest(lab)]), 0],
    };
    for (const [name, [tree, count]] of Object.entries(trees)) {
      const { device, load, ratio, commit } = await open(t, tree(fixture()));
      assert.equal(device.caches().length, count, name);
      await load();
      for (const value of [11, 12]) {
        await commit(value);
        assert.equal(await ratio(), BigInt(value), name);
      }
    }
  });

  check("a name belongs to a real driver", async t => {
    const lab = fixture();
    const driver = new CachedDriver(rest(lab, { name: "main" }), { maxAge: HOUR });
    const { load, pool } = await open(t, driver);
    assert.equal((await load()).observation(pool).source, "main");
    assert.equal(driver.driver.name, "main");
    assert.equal(rest(lab).name, "rest");
    const file = Connection.file("/saved.ucs");
    assert.equal(new ArchiveDriver(file, { name: "saved" }).toJSON().name, "saved");
    assert.equal(new TmctlDriver(Connection.fixture(lab), { name: "figures" }).name, "figures");
    assert.match(inspect(driver), /^CachedDriver \{\s*driver: RestDriver/);

    await assert.rejects(async () => Adaptor.open({ "east-a": new DriverList([rest(lab), rest(lab)]) }),
      { code: "bigip.adaptor.drivers" });
  });

  test(`a cache and a list check their arguments (${label})`, () => {
    const driver = new RestDriver(Connection.https("bigip.example", "admin"));
    for (const list of [[], [null], [driver, {}]]) assert.throws(() => new DriverList(list), InvalidError);
    assert.throws(() => new CachedDriver(null, { maxAge: 1 }), InvalidError);
    for (const options of [undefined, {}, { maxAge: 1, maxage: 2 }]) {
      assert.throws(() => new CachedDriver(driver, options), InvalidError);
    }
    for (const options of [{ maxAge: -1 }, { maxAge: "1" }, { maxAge: 1, maxBytes: 0 }, { maxAge: 1, maxBytes: 1.5 }]) {
      assert.throws(() => new CachedDriver(driver, options), InvalidRangeError);
    }
    // A part of a millisecond rounds up, so that only 0 is 0.
    assert.equal(new CachedDriver(driver, { maxAge: 0.2 }).maxAge, 1);
    assert.throws(() => new RestDriver(Connection.https("bigip.example", "admin"), { name: 1 }), InvalidError);
    assert.deepEqual([...new DriverList(new Set([driver]))], [driver]);
  });
}
