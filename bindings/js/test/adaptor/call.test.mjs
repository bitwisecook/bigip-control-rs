// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The wait of an async call: an abort before and after the admission, the event loop during a wait, and a
// Worker that closes during a wait.

import test from "node:test";
import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";
import { Worker } from "node:worker_threads";
import { Adaptor, Connection, RestDriver } from "../../index.mjs";
import { skip, POOL, WEB1, fixture, setRatio } from "./lab.mjs";

test("an abort ends the wait and not the run", { skip }, async () => {
  const lab = fixture();
  const late = new AbortController();
  const driver = {
    async send(request) {
      // The first write comes after the admission of the run.
      if (request.method !== "GET" && !late.signal.aborted) {
        late.abort(new Error("late"));
        await sleep(150);
      }
      return lab.send(request);
    },
  };
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(driver)) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const tx = device.transaction({ requestId: "late" });
  setRatio(tx, pool, WEB1, 6);

  await assert.rejects(tx.commit({ signal: late.signal }), { message: "late" });
  const run = tx.run;
  assert.notEqual(run, null);
  const outcome = await run.outcome();
  assert.equal(outcome.committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 6n);
  assert.equal(lab.commits, 1);

  const aborted = new AbortController();
  aborted.abort(new Error("stop"));
  await assert.rejects(device.load({ keys: [pool], signal: aborted.signal }), { message: "stop" });
  await adaptor.close();
});

/** A driver that holds each request that `holds(request)` selects until `release()`. */
function heldDriver(lab, holds) {
  let arrive, release;
  const arrived = new Promise(resolve => { arrive = resolve; });
  const gate = new Promise(resolve => { release = resolve; });
  const state = { holding: false, sent: 0, arrived, release };
  state.send = async request => {
    state.sent += 1;
    if (state.holding && holds(request)) {
      arrive();
      await gate;
    }
    return lab.send(request);
  };
  return state;
}

/** Waits until the driver gets no request for a time. */
async function quiet(driver) {
  for (let sent = -1; sent !== driver.sent;) {
    sent = driver.sent;
    await sleep(100);
  }
}

test("an abort before the admission ends the request", { skip }, async () => {
  const lab = fixture();
  const driver = heldDriver(lab, request => request.method === "GET");
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(driver.send)) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const tx = device.transaction({ requestId: "early" });
  setRatio(tx, pool, WEB1, 7);

  driver.holding = true;
  const controller = new AbortController();
  const committed = tx.commit({ signal: controller.signal });
  await driver.arrived; // a read before the admission
  const reason = new Error("stop before the admission");
  controller.abort(reason);
  await assert.rejects(committed, error => error === reason);
  driver.release();
  await quiet(driver);
  assert.equal(tx.run, null);
  assert.equal(lab.commits, 0);
  assert.equal(lab.writes, 0);
  assert.equal(lab.ratio(POOL, WEB1), 2n);

  // A signal that was aborted before the call sends nothing.
  const sent = driver.sent;
  await assert.rejects(tx.commit({ signal: AbortSignal.abort(reason) }), error => error === reason);
  assert.equal(driver.sent, sent);
  assert.equal(tx.run, null);
  await adaptor.close();
});

test("an abort during a held wait ends the wait, and the run commits once", { skip }, async () => {
  const lab = fixture();
  const driver = heldDriver(lab, request => request.method !== "GET");
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(driver.send)) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const tx = device.transaction({ requestId: "held" });
  setRatio(tx, pool, WEB1, 8);

  driver.holding = true;
  const controller = new AbortController();
  const committed = tx.commit({ signal: controller.signal });
  await driver.arrived; // a write after the admission
  const reason = new Error("stop the wait");
  controller.abort(reason);
  await assert.rejects(committed, error => error === reason);
  const run = tx.run;
  assert.notEqual(run, null);
  assert.equal(lab.commits, 0);
  driver.release();
  const outcome = await run.outcome();
  assert.equal(outcome.committed, true);
  assert.equal(outcome.run.id, run.id);
  assert.equal(lab.ratio(POOL, WEB1), 8n);
  await quiet(driver);
  assert.equal(lab.commits, 1);
  assert.equal((await run.status()).state, "committed");
  await adaptor.close();
});

test("the event loop stays free during a wait", { skip }, async () => {
  const lab = fixture();
  let ticks = 0;
  const timer = setInterval(() => { ticks += 1; }, 5);
  try {
    // Each answer needs a timer, so the wait can end only if the event loop runs.
    const driver = { send: async request => (await sleep(20), lab.send(request)) };
    const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(driver)) });
    const device = adaptor.device("east-a");
    const pool = device.key("ltm/pool", POOL);
    const before = ticks;
    const view = await device.load({ keys: [pool] });
    assert.equal(view.size, 1);
    assert.ok(ticks > before, "no timer fired during the wait");
    await adaptor.close();
  } finally {
    clearInterval(timer);
  }
});

test("a Worker closes while a run waits for its driver", { skip }, async () => {
  for (let i = 0; i < 3; ++i) {
    const worker = new Worker(new URL("./worker.fixture.mjs", import.meta.url));
    assert.equal(await new Promise((resolve, reject) => worker.once("message", resolve).once("error", reject)),
      "started");
    await sleep(40);
    await worker.terminate();
  }
});

test("an exchange can load from the device that calls it, and close the adaptor", { skip }, async () => {
  const lab = fixture();
  let hook = null;
  const driver = {
    async send(request) {
      const now = hook;
      hook = null;
      await now?.();
      return lab.send(request);
    },
  };
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(driver)) });
  const device = adaptor.device("east-a");
  const keys = [device.key("ltm/pool", POOL)];
  let nested = 0;
  hook = async () => { nested = (await device.load({ keys })).size; };
  assert.equal((await device.load({ keys })).size, 1);
  assert.equal(nested, 1);

  let closed;
  hook = () => { closed = adaptor.close(); };
  assert.equal((await device.load({ keys })).size, 1);
  await closed;
  assert.throws(() => adaptor.device("east-a"), { code: "bigip.adaptor.closed" });
});
