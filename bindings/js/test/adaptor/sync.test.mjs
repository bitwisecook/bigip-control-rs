// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The sync entry: the same names with sync results. It accepts only sync exchanges, resolvers and credentials
// functions, and runs them on the thread that waits.

import test from "node:test";
import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";
import * as main from "bigip-control";
import {
  Adaptor, BigipError, Connection, ConflictError, FixtureDevice, InvalidError, Prepared, RestDriver,
  SecretToken, StaleError, TmshDriver, UnsupportedError, WaitTimeoutError,
} from "bigip-control/sync";
import { asksForAs3 } from "./lab.mjs";

// The adaptor needs the native module, which tools/node_binding.py builds.
let skip = false;
try {
  FixtureDevice.withPool("/P/x", [["/P/y:80", 1]]);
} catch (error) {
  // After the native build, a missing module is a failure, not a skip.
  if (process.env.BIGIP_NATIVE_REQUIRED === "1") throw error;
  skip = `no native module: ${error.message}`;
}

const POOL = "/P/checkout";
const WEB1 = "/P/web1:8443";
const WEB2 = "/P/web2:8443";

const fixture = () => FixtureDevice.withPool(POOL, [[WEB1, 2], [WEB2, 1]]);
const pause = milliseconds => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, milliseconds);

test("the sync entry gives the same preview and outcome as the main entry", { skip }, async () => {
  const asyncLab = main.FixtureDevice.withPool(POOL, [[WEB1, 2], [WEB2, 1]]);
  const asyncAdaptor = await main.Adaptor.open({ "east-a": new main.RestDriver(main.Connection.fixture(asyncLab)) });
  const asyncDevice = asyncAdaptor.device("east-a");
  const asyncTx = asyncDevice.transaction({ requestId: "r-1" });
  asyncTx.set(asyncDevice.key("ltm/pool", POOL), ["members", WEB1, "ratio"], 5);
  await asyncTx.load();
  const expected = asyncTx.preview();
  const asyncOutcome = await asyncTx.commit();

  const lab = fixture();
  const adaptor = Adaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const view = device.load({ keys: [pool] });
  assert.equal(view.observation(pool).presence, "present");
  const tx = device.transaction({ requestId: "r-1" });
  tx.set(pool, ["members", WEB1, "ratio"], 5n);
  assert.equal(tx.load(), undefined);
  const preview = tx.preview();
  assert.deepEqual(preview.changes, expected.changes);
  assert.equal(preview.ready, expected.ready);
  const outcome = tx.commit();
  assert.equal(outcome.committed, asyncOutcome.committed);
  assert.equal(lab.ratio(POOL, WEB1), 5n);
  assert.equal(adaptor.run(tx.run.id).status().state, "committed");
  assert.equal(outcome.revert().committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 2n);
  // Symbol.dispose gives `using`.
  tx[Symbol.dispose ?? Symbol.for("nodejs.dispose")]();
  adaptor[Symbol.dispose ?? Symbol.for("nodejs.dispose")]();
  await asyncAdaptor.close();
});

test("the sync entry refuses an async exchange, resolver and credentials function", { skip }, () => {
  const driver = { async send() { return { status: 200 }; } };
  assert.throws(() => Adaptor.open({ "east-a": new RestDriver(Connection.exchange(driver)) }), error => {
    assert.ok(error instanceof UnsupportedError && error instanceof BigipError);
    assert.equal(error.code, "bigip.call.async-in-sync");
    return true;
  });
  const resolver = async () => "dummy";
  assert.throws(() => Adaptor.open({ "east-a": new RestDriver(Connection.fixture(fixture())) },
    { secrets: resolver }), { code: "bigip.call.async-in-sync" });
  const password = async () => "unused";
  assert.throws(() => Adaptor.open({ "east-a": new RestDriver(Connection.fixture(fixture())) },
    { credentials: password }), { code: "bigip.call.async-in-sync" });
});

test("a sync driver and resolver run on the thread that waits", { skip }, () => {
  const lab = fixture().verified();
  lab.addMonitor("/P/probe", 5);
  let calls = 0;
  const driver = { verifiesTls: true, send(request) { calls += 1; return lab.send(request); } };
  const resolver = { resolve: ({ location }) => (location === "probe-v1" ? "dummy-one" : null) };
  const adaptor = Adaptor.open({ "east-a": new RestDriver(Connection.exchange(driver)) },
    { secrets: resolver });
  const device = adaptor.device("east-a");
  const probe = device.key("ltm/monitor/http", "/P/probe");
  const refused = device.transaction();
  refused.secret(probe, ["password"], new SecretToken("probe-v1"));
  refused.load();
  assert.equal(refused.preview().irreversible.length, 1);
  assert.throws(() => refused.commit(), { code: "bigip.qualify.irreversible" });
  refused.acceptIrreversible();
  refused.forbidIrreversible();
  assert.throws(() => refused.commit(), { code: "bigip.call.irreversible" });

  const tx = device.transaction();
  tx.secret(probe, ["password"], new SecretToken("probe-v1"));
  tx.load();
  tx.acceptIrreversible();
  const outcome = tx.commit();
  assert.equal(outcome.committed, true);
  assert.equal(lab.hasPassword("/P/probe"), true);
  assert.ok(calls > 0);
  assert.throws(() => outcome.revert(), { code: "bigip.revert.irreversible" });
  adaptor.close();
});

test("a sync prepared transaction switches on commit, or stops", { skip }, () => {
  const lab = fixture();
  assert.equal(lab.addPortal("/P/portal"), true);
  const adaptor = Adaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const item = device.key("apm/policy/policy-item", "/P/portal_ent");

  const tx = device.transaction();
  tx.set(item, ["caption"], "Begin");
  tx.set(pool, ["members", WEB1, "ratio"], 7);
  tx.setHoldLimitMs(120_000);
  const prepared = tx.prepare();
  assert.ok(prepared instanceof Prepared);
  assert.equal(prepared.preview.ready, true);
  assert.equal(prepared.run.status().state, "prepared");
  assert.equal(lab.ratio(POOL, WEB1), 2n);
  assert.equal(lab.locks, 6);
  assert.equal(prepared.commit().committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 7n);
  assert.equal(lab.locks, 0);
  // A commit uses the handle up.
  assert.throws(() => prepared.stop(), error => {
    assert.ok(error instanceof ConflictError);
    assert.equal(error.code, "bigip.prepare.done");
    return true;
  });
  prepared.close();

  // A stop gives up the locks and leaves traffic alone.
  const second = device.transaction();
  second.set(item, ["caption"], "Again");
  second.set(pool, ["members", WEB1, "ratio"], 3);
  const held = second.prepare();
  const stopped = held.stop();
  assert.deepEqual([stopped.state, stopped.cause.class], ["stopped", "cancelled"]);
  assert.equal(lab.ratio(POOL, WEB1), 7n);
  assert.equal(lab.locks, 0);
  held[Symbol.dispose ?? Symbol.for("nodejs.dispose")]();
  adaptor.close();
});

test("a sync transaction changes an owner that traffic uses in place", { skip }, () => {
  const lab = fixture();
  assert.equal(lab.addPortal("/P/portal"), true);
  assert.equal(lab.serve("/P/vs", "/P/portal"), true);
  const adaptor = Adaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) });
  const device = adaptor.device("east-a");
  const profile = device.key("apm/profile/access", "/P/portal");

  const tx = device.transaction();
  tx.set(device.key("apm/policy/policy-item", "/P/portal_ent"), ["caption"], "Begin");
  assert.throws(() => tx.activation(profile, "maybe"), error => error instanceof InvalidError);
  tx.activation(profile, "in-place");
  tx.followCopies();
  tx.load();
  assert.equal(tx.preview().inPlace.length, 1);
  assert.equal(tx.commit().committed, true);
  assert.equal(lab.virtualProfiles("/P/vs"), 2);
  assert.equal(device.presentCopy(profile), null);

  const other = device.transaction();
  other.activation(device.key("ltm/pool", POOL), "copy");
  other.load();
  assert.deepEqual(other.preview().blockers.map(blocker => blocker.code), ["bigip.activation.kind"]);
  adaptor.close();
});

test("a sync list of drivers reads and writes through its first driver", { skip }, () => {
  const lab = fixture();
  const drivers = [new TmshDriver(Connection.fixture(lab)), new RestDriver(Connection.fixture(lab))];
  const adaptor = Adaptor.open({ "east-a": drivers });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const view = device.load({ keys: [pool] });
  const observed = view.observation(pool);
  assert.equal(observed.source, "tmsh");
  assert.equal(observed.sourceOf("members"), "tmsh");
  assert.equal(observed.sources.size, 0);
  assert.deepEqual(view.differences(), []);

  const tx = device.transaction({ requestId: "ordered-1" });
  tx.set(pool, ["members", WEB1, "ratio"], 5);
  tx.load();
  assert.deepEqual(tx.preview().groups, []);
  tx.acceptOrdered();
  const outcome = tx.commit();
  assert.equal(outcome.committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 5n);
  outcome.acceptOrdered();
  adaptor.close();
});

test("a sync limit ends the wait and not the run", { skip }, () => {
  const lab = fixture();
  let slow = true;
  const driver = {
    send(request) {
      // The first write comes after the admission of the run.
      if (slow && request.method !== "GET") {
        slow = false;
        pause(600);
      }
      return lab.send(request);
    },
  };
  const adaptor = Adaptor.open({ "east-a": new RestDriver(Connection.exchange(driver)) });
  const device = adaptor.device("east-a");
  const tx = device.transaction({ requestId: "late" });
  tx.set(device.key("ltm/pool", POOL), ["members", WEB1, "ratio"], 6);
  tx.load();
  let waited;
  assert.throws(() => tx.commit({ timeout: 300 }), error => {
    waited = error;
    assert.ok(error instanceof WaitTimeoutError);
    assert.equal(error.name, "TimeoutError");
    assert.equal(error.class, "cancelled");
    assert.equal(error.code, "bigip.wait.timeout");
    return true;
  });
  let run = tx.run;
  for (let i = 0; run === null && i < 100; ++i) {
    pause(10);
    run = tx.run;
  }
  assert.notEqual(run, null);
  assert.equal(waited.run?.id, run.id);
  const outcome = run.outcome();
  assert.equal(outcome.committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 6n);
  assert.equal(lab.commits, 1);
  adaptor.close();
});

test("a sync limit before the admission ends the request", { skip }, async () => {
  const lab = fixture();
  let holding = false;
  let sent = 0;
  const driver = {
    send(request) {
      sent += 1;
      if (holding) pause(150);
      return lab.send(request);
    },
  };
  const adaptor = Adaptor.open({ "east-a": new RestDriver(Connection.exchange(driver)) });
  const device = adaptor.device("east-a");
  const tx = device.transaction({ requestId: "early" });
  tx.set(device.key("ltm/pool", POOL), ["members", WEB1, "ratio"], 7);
  holding = true;
  assert.throws(() => tx.commit({ timeout: 50 }), error => {
    assert.ok(error instanceof WaitTimeoutError);
    assert.equal(error.code, "bigip.wait.timeout");
    assert.equal(error.run, null);
    return true;
  });
  holding = false;
  // The event loop runs each request that the work sends after the limit.
  for (let before = -1; before !== sent;) {
    before = sent;
    await sleep(100);
  }
  assert.equal(tx.run, null);
  assert.equal(lab.commits, 0);
  assert.equal(lab.writes, 0);
  adaptor.close();
});

test("a sync adoption claims, blocks another owner and relinquishes", { skip }, () => {
  const lab = fixture();
  const device = Adaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) }).device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const review = device.load({ keys: [pool] });
  const adoption = { owner: "shop", managed: ["members"], actor: "ops", approval: "CHG-1" };
  const [claim] = device.adopt([pool], { ...adoption, expected: review, timeout: 10_000 });
  assert.equal(claim.owner, "shop");
  assert.ok(device.claims([pool])[0].equals(claim));
  assert.equal(lab.writes, 0);
  const other = device.transaction({ owner: "billing" });
  other.set(pool, ["members", WEB1, "ratio"], 5);
  assert.throws(() => other.commit(), error => error instanceof ConflictError && error.code === "bigip.ownership.other");
  const tx = device.transaction({ owner: "shop" });
  tx.set(pool, ["members", WEB1, "ratio"], 5);
  assert.ok(tx.commit().committed);
  assert.throws(() => device.adopt([pool], { ...adoption, expected: review }),
    error => error instanceof StaleError && error.code === "bigip.adopt.changed");
  const [gone] = device.relinquish([pool], { owner: "shop", actor: "ops", approval: "CHG-2" });
  assert.equal(gone.owner, "shop");
  assert.deepEqual(device.claims([pool]), [null]);
});

test("the inputs of an iApp give a warning", { skip }, () => {
  // A device with no iApp service and no AS3, and a folder for the service.
  const exchange = {
    send: request => ({
      status: request.target.includes("/application/service/") || asksForAs3(request) ? 404 : 200,
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ fullPath: "/P" }),
    }),
  };
  const adaptor = Adaptor.open({ "east-a": new RestDriver(Connection.exchange(exchange)) });
  const device = adaptor.device("east-a");
  const service = device.key("sys/application/service", "/P/shop.app/shop");
  const tx = device.transaction();
  tx.set(service, ["review"], JSON.stringify({ path: "/P/web", generation: 5 }));
  tx.secret(service, ["parameters"], new SecretToken("inputs", { version: "v1" }));
  tx.load();
  const preview = tx.preview();
  assert.deepEqual(preview.blockers, []);
  const [warning, ...others] = preview.warnings;
  assert.deepEqual(others, []);
  assert.equal(warning.target, "sys application service /P/shop.app/shop");
  assert.ok(warning.reason.includes("a double quote or a backslash"), warning.reason);
  assert.ok(Object.isFrozen(warning));
  tx.close();
  adaptor.close();
});
