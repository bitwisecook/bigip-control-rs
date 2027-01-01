// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Caches and ordered drivers, in both entries. The cases are those of bindings/c/tests/adaptor/cache_test.c.

import test from "node:test";
import assert from "node:assert/strict";
import { inspect } from "node:util";
import * as main from "bigip-control";
import { CachedDriver, ListDriver } from "bigip-control/driver";
import * as sync from "bigip-control/sync";
import { skip, POOL, WEB1, fixture, setRatio } from "./lab.mjs";

const { Exchange, InvalidError } = main;
const HOUR = 3_600_000;

const cached = driver => new CachedDriver(driver, { maxAgeMilliseconds: HOUR, maxBytes: 1 << 20 });
const ordered = (...children) => new ListDriver(children, "ordered");

// `await` also takes the value of the sync entry, so each case is the same for both entries.
for (const [label, entry] of [["async", main], ["sync", sync]]) {
  const { Adaptor, ArchiveDriver, Connection, RestDriver, TmctlDriver, TmshDriver } = entry;
  const check = (name, body) => test(`${name} (${label})`, { skip }, body);
  const rest = (lab, options) => new RestDriver(Connection.fixture(lab), options);
  const tmsh = lab => new TmshDriver(Connection.fixture(lab));

  async function open(t, driver) {
    const adaptor = await Adaptor.open({ "east-a": driver });
    t.after(() => adaptor.close());
    const device = adaptor.device("east-a");
    const pool = device.key("ltm/pool", POOL);
    const load = () => device.load({ keys: [pool] });
    const loadKept = (maxAgeMilliseconds = HOUR) => device.loadKept({ keys: [pool], maxAgeMilliseconds });
    const ratioIn = view => view.observation(pool).parts.get(WEB1).field("ratio").value.value;
    return {
      adaptor, device, pool, load, loadKept, ratioIn,
      ratio: async () => ratioIn(await load()),
      kept: async maxAge => ratioIn(await loadKept(maxAge)),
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
    return [cached(new RestDriver(Connection.exchange(exchange))), count];
  }

  check("a kept answer serves a load", async t => {
    const lab = fixture();
    const [driver, count] = counted(lab);
    const { device, load, loadKept, ratioIn, ratio, kept } = await open(t, driver);
    const start = Date.now();
    await load();
    const answered = Date.now();
    const { requests } = count;
    await changeElsewhere(t, lab, 5);

    const view = await loadKept();
    const { readAt } = view;
    assert.equal(ratioIn(view), 2n);
    assert.equal(count.requests, requests);
    assert.ok(readAt instanceof Date && readAt >= start - 1 && readAt <= answered, `read at ${readAt}`);
    const [status, ...others] = device.caches();
    assert.deepEqual(others, []);
    assert.ok(status.entries > 0 && status.bytes > 0 && status.hits > 0 && status.misses > 0, inspect(status));
    assert.equal(status.writes, 0);
    assert.ok(Object.isFrozen(status));

    // A plain load asks the device, and the cache keeps the new answer.
    assert.equal(await ratio(), 5n);
    assert.equal(await kept(), 5n);
    await changeElsewhere(t, lab, 6);
    assert.equal(await kept(), 5n);
    assert.equal(await kept(0), 6n);
    await changeElsewhere(t, lab, 7);
    device.clearCaches();
    assert.equal(device.caches()[0].entries, 0);
    assert.equal(await kept(), 7n);
  });

  check("the names of a kind use the cache on request", async t => {
    const [driver, count] = counted(fixture());
    const { device, pool } = await open(t, driver);
    const names = await device.names("ltm/pool");
    assert.equal(names.length, 1);
    assert.ok(names[0].equals(pool));
    assert.ok(Object.isFrozen(names));
    const { requests } = count;
    assert.ok((await device.namesKept("ltm/pool", { maxAgeMilliseconds: HOUR }))[0].equals(pool));
    assert.equal(count.requests, requests);
    await device.names("ltm/pool");
    assert.ok(count.requests > requests);
    await assert.rejects(async () => device.namesKept("ltm/pool", { maxAgeMilliseconds: -1 }), RangeError);
    await assert.rejects(async () => device.names("ltm/nothing"), InvalidError);
  });

  check("a write never uses a kept answer", async t => {
    const lab = fixture();
    const { device, pool, load, kept, commit } = await open(t, cached(rest(lab)));
    const before = await load();
    await changeElsewhere(t, lab, 5);
    assert.equal(await kept(), 2n);

    // The value before the change is that of the device, and not the kept one.
    const tx = device.transaction();
    setRatio(tx, pool, WEB1, 7);
    await tx.load();
    assert.equal(tx.preview().changes[0].before.value, 5n);
    await tx.close();

    // An adoption finds that the device changed after the kept view.
    await assert.rejects(
      async () => device.adopt([pool], { owner: "shop", actor: "test", approval: "test", expected: before }),
      { code: "bigip.adopt.changed" });

    // The write empties the cache.
    const outcome = await commit(7);
    assert.equal(await kept(), 7n);

    // A revert finds a later change by another program, although the cache does not have it.
    await changeElsewhere(t, lab, 9);
    assert.equal(await kept(), 7n);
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
    const { adaptor, device, ratio, kept, commit } = await open(t, driver);
    assert.equal(await ratio(), 2n);
    lose = true;
    await assert.rejects(async () => commit(4));
    assert.equal(lose, false);
    assert.deepEqual((await adaptor.recover()).map(({ state }) => state), ["committed"]);
    assert.equal(device.caches()[0].writes, 0);
    assert.equal(await kept(), 4n);
  });

  check("caches and ordered drivers nest in any order", async t => {
    const trees = {
      "a cache of a list": [lab => cached(ordered(rest(lab), tmsh(lab))), 1],
      "a list of a cache": [lab => ordered(cached(rest(lab)), tmsh(lab)), 1],
      "a cache of a list of caches": [lab => cached(ordered(cached(rest(lab)), cached(tmsh(lab)))), 3],
      "drivers of an authority": [lab => [cached(rest(lab)), tmsh(lab)], 1],
      "no cache": [lab => ordered(rest(lab)), 0],
    };
    for (const [name, [tree, count]] of Object.entries(trees)) {
      const { device, load, kept, commit } = await open(t, tree(fixture()));
      assert.equal(device.caches().length, count, name);
      await load();
      for (const value of [11, 12]) {
        await commit(value);
        assert.equal(await kept(), BigInt(value), name);
      }
    }
  });

  check("a name belongs to a real driver", async t => {
    const lab = fixture();
    const driver = cached(rest(lab, { name: "main" }));
    const { load, pool } = await open(t, driver);
    assert.equal((await load()).observation(pool).source, "main");
    assert.equal(driver.driver.name, "main");
    assert.equal(rest(lab).name, "rest");
    const file = Connection.file("/saved.ucs");
    assert.equal(new ArchiveDriver(file, { name: "saved" }).toJSON().name, "saved");
    assert.equal(new TmctlDriver(Connection.fixture(lab), { name: "figures" }).name, "figures");
    assert.throws(() => rest(lab, { name: 1 }), InvalidError);

    await assert.rejects(async () => Adaptor.open({ "east-a": ordered(rest(lab), rest(lab)) }),
      { code: "bigip.adaptor.drivers" });
  });
}
