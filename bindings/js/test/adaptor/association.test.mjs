// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { once } from "node:events";
import { test } from "node:test";
import { Worker } from "node:worker_threads";
import * as asyncApi from "bigip-control";
import * as syncApi from "bigip-control/sync";

process.env.PATH = "";
const checkout = { provider: "registry", name: "checkout" };
const billing = { provider: "registry", name: "billing" };
const byWorkload = { by: "workload", workload: checkout };

function scope(api) {
  const sources = {};
  for (const authority of ["east", "west"]) {
    sources[authority] = new api.RestDriver(api.Connection.exchange(() => {
      assert.fail("association lookup used a device transport");
    }));
  }
  return sources;
}

function selectors(adaptor) {
  const device = adaptor.device("east");
  const pool = device.key("ltm/pool", "/P/pool");
  const member = pool.part("ltm/pool/members", "/P/m:443");
  const east = { authority: "east", key: member };
  const west = { authority: "west", key: member };
  const byObject = { by: "object", object: west };
  return {
    device, pool, west, byObject,
    resolver: lookup => {
      let associations;
      if (lookup.by === "workload") {
        assert.deepEqual(lookup, byWorkload);
        associations = [
          { workload: checkout, object: east },
          { workload: checkout, object: west, ambiguity: "candidate" },
        ];
      } else {
        assert.equal(lookup.object.authority, "west");
        assert.ok(lookup.object.key.equals(member));
        associations = [
          { workload: checkout, object: west }, { workload: billing, object: west },
        ];
      }
      return [
        { source: "registry", revision: "rev-2", associations },
        { source: "labels", revision: null, partialReason: "unavailable", associations: [] },
      ];
    },
  };
}

function checkReports(forward, reverse, west) {
  assert.deepEqual(forward.lookup, byWorkload);
  const [registry, labels] = forward.sources;
  assert.equal(registry.source, "registry");
  assert.equal(registry.revision, "rev-2");
  assert.equal(registry.partialReason, null);
  assert.deepEqual(labels, { source: "labels", revision: null, partialReason: "unavailable", associations: [] });
  assert.equal(registry.associations[0].object.authority, "east");
  assert.equal(registry.associations[0].ambiguity, null);
  assert.equal(registry.associations[1].object.authority, "west");
  assert.equal(registry.associations[1].ambiguity, "candidate");
  assert.ok(registry.associations[1].object.key.equals(west.key));
  assert.equal(registry.associations[1].object.key.parent.name, "/P/pool");
  assert.ok(Object.isFrozen(registry.associations));
  assert.ok(Object.isFrozen(registry.associations[0].object));
  assert.ok(reverse.lookup.object.key.equals(west.key));
  const rows = reverse.sources[0].associations;
  assert.deepEqual(rows.map(row => row.workload), [checkout, billing]);
  assert.ok(rows.every(row => row.ambiguity === null));
}

test("sync native estate resolves both directions and checks exact scope", t => {
  const adaptor = syncApi.Adaptor.open(scope(syncApi));
  t.after(() => adaptor.close());
  const estate = adaptor.estate();
  assert.ok(estate instanceof syncApi.ConnectedEstate);
  const { device, pool, west, byObject, resolver } = selectors(adaptor);
  checkReports(estate.workloadAssociations(byWorkload, resolver),
    estate.workloadAssociations(byObject, resolver), west);
  assert.deepEqual(device.claims([pool]), [null]);

  const other = device.key("ltm/pool", "/P/other").part("ltm/pool/members", "/P/m:443");
  assert.throws(() => estate.workloadAssociations(byObject, () => [
    { source: "registry", revision: "rev-1", associations: [
      { workload: checkout, object: { authority: "west", key: other } },
    ] },
  ]), { code: "bigip.observation.invalid" });
  assert.throws(() => estate.workloadAssociations(byWorkload, async () => []),
    { code: "bigip.call.async-in-sync" });
  assert.throws(() => estate.workloadAssociations(byWorkload, () => Promise.resolve([])),
    error => error.code === "bigip.observation.invalid" && error.cause.code === "bigip.call.async-in-sync");
  let ran = false;
  assert.throws(() => estate.workloadAssociations(byWorkload, lookup => {
    ran = true;
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 180);
    return resolver(lookup);
  }, { timeout: 100 }), { code: "bigip.wait.timeout" });
  assert.equal(ran, true);
});

test("async native estate resolves both directions and preserves native error causes", async t => {
  const adaptor = await asyncApi.Adaptor.open(scope(asyncApi));
  t.after(() => adaptor.close());
  const estate = adaptor.estate();
  assert.ok(estate instanceof asyncApi.ConnectedEstate);
  const { device, pool, west, byObject, resolver } = selectors(adaptor);
  checkReports(await estate.workloadAssociations(byWorkload, async lookup => resolver(lookup)),
    await estate.workloadAssociations(byObject, resolver), west);
  assert.deepEqual(await device.claims([pool]), [null]);
  const cause = new Error("registry unavailable");
  await assert.rejects(estate.workloadAssociations(byWorkload, async () => { throw cause; }),
    error => error.code === "bigip.observation.invalid" && error.cause === cause);
  await assert.rejects(estate.workloadAssociations(byWorkload, () => [
    { source: "registry", revision: "rev-1", associations: [
      { workload: checkout, object: { authority: "outside", key: west.key } },
    ] },
  ]), { code: "bigip.adaptor.authority" });
  await assert.rejects(estate.workloadAssociations({
    by: "object", object: { authority: "outside", key: west.key },
  }, () => assert.fail("resolver was called for an authority outside the estate")), { code: "bigip.adaptor.authority" });
});

test("aborting a lookup retires the native wait even with an unsettled resolver", async t => {
  const adaptor = await asyncApi.Adaptor.open(scope(asyncApi));
  t.after(() => adaptor.close());
  const estate = adaptor.estate();
  const controller = new AbortController();
  const cause = new Error("lookup cancelled");
  let started, publish;
  const entered = new Promise(resolve => { started = resolve; });
  const reply = new Promise(resolve => { publish = resolve; });
  const result = estate.workloadAssociations(byWorkload, (lookup, signal) => {
    assert.deepEqual(lookup, byWorkload);
    assert.equal(signal, controller.signal);
    started();
    return reply;
  }, { signal: controller.signal });
  await entered;
  controller.abort(cause);
  await assert.rejects(result, error => error === cause);
  publish([{ source: "late registry", revision: "late", associations: [] }]);
  await assert.rejects(estate.workloadAssociations(byWorkload, () => {
    assert.fail("pre-cancelled resolver ran");
  }, { signal: controller.signal }), error => error === cause);
  assert.deepEqual((await estate.workloadAssociations(byWorkload, () => [])).sources, []);
});


test("terminating a worker releases an unanswered association callback", { timeout: 5000 }, async () => {
  const worker = new Worker(`
    const { parentPort, workerData } = require("node:worker_threads");
    (async () => {
      const { Adaptor, RestDriver, Connection } = await import(workerData.entry);
      const adaptor = await Adaptor.open({
        east: new RestDriver(Connection.exchange(() => { throw new Error("unexpected driver I/O"); })),
      });
      await adaptor.estate().workloadAssociations(workerData.lookup, () => {
        parentPort.postMessage("observing");
        return new Promise(() => {});
      });
    })().catch(error => { throw error; });
  `, { eval: true, workerData: { entry: import.meta.resolve("bigip-control"), lookup: byWorkload } });
  try {
    assert.deepEqual(await once(worker, "message"), ["observing"]);
    assert.equal(await worker.terminate(), 1);
  } finally {
    await worker.terminate();
  }
});
