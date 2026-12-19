// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The front door with Promises: an adaptor, a device, a load, and a transaction with its run and outcome, over the
// fixture device. The same cases as bindings/c/tests/adaptor/front_test.c.

import test from "node:test";
import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";
import { Worker } from "node:worker_threads";
import {
  Adaptor, BigipError, ConflictError, FixtureDevice, InvalidError, InvalidRangeError, NotFoundError, Pending, Prepared,
  Profile, Providers, SecretToken, StaleError, isBigipError, isRetryable,
} from "../../index.mjs";
import { makeError } from "../../adaptor/errors.mjs";
import { View } from "../../adaptor/front.mjs";

// The front door needs the native module, which tools/node_binding.py builds.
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
const open = lab => Adaptor.open({ "east-a": Profile.rest(lab) });

function setRatio(tx, pool, member, value) { tx.set(pool, ["members", member, "ratio"], value); }

async function rejectsWith(promise, code) {
  await assert.rejects(promise, error => {
    assert.ok(error instanceof BigipError, `not a BigipError: ${error}`);
    assert.equal(error.code, code, error.message);
    return true;
  });
}

test("a load gives a typed view", { skip }, async () => {
  const adaptor = await open(fixture());
  const device = adaptor.device("east-a");
  assert.equal(device.authority, "east-a");
  const pool = device.key("ltm/pool", POOL);
  assert.equal(pool.kind, "ltm/pool");
  assert.equal(pool.name, POOL);

  const view = await device.load({ keys: [pool] });
  assert.equal(view.size, 1);
  assert.ok(Object.isFrozen(view));
  const observed = view.get(pool);
  assert.equal(observed.presence, "present");
  assert.equal(observed.source, "rest");
  assert.ok(observed.key.equals(pool));
  const mode = observed.field("load-balancing-mode");
  assert.equal(mode.state, "known");
  assert.equal(mode.value.type, "text");
  assert.equal(observed.parts.size, 2);
  const web1 = observed.parts.get(WEB1);
  assert.deepEqual(web1.field("ratio").value, { type: "integer", value: 2n });
  const members = observed.field("members");
  assert.equal(members.state, "known");
  assert.equal(members.value.type, "list");
  assert.deepEqual(members.value.items.map(item => item.value), [WEB1, WEB2]);
  assert.equal(observed.field("no-such-field").state, "unread");
  assert.throws(() => observed.fields.set("x", null), TypeError);

  await assert.rejects(device.load({}), error => {
    assert.ok(error instanceof InvalidError && error instanceof TypeError && error instanceof BigipError);
    assert.equal(error.class, "invalid");
    assert.equal(error.code, "bigip.c.argument");
    assert.equal(isRetryable(error), false);
    return true;
  });
  assert.throws(() => device.key("ltm/no-such-kind", "/P/x"), error => isBigipError(error));
  await adaptor.close();
});

test("an error of a value out of range is an InvalidError and a RangeError", () => {
  const error = makeError({
    record: {
      kind: "error", class: "invalid", code: "bigip.view.not-recognised", message: "no", delivery: "not-sent",
      retry: { advice: "never", seconds: null }, retryable: false, attempts: [], cause: {
        kind: "error", class: "not-found", code: "bigip.rest.404", message: "gone", delivery: "answered",
        retry: { advice: "never", seconds: null }, retryable: false, attempts: [], cause: null,
      },
    },
  });
  assert.ok(error instanceof InvalidRangeError && error instanceof InvalidError && error instanceof RangeError);
  assert.ok(!(error instanceof TypeError) && error instanceof BigipError);
  assert.equal(error.retry, "never");
  assert.ok(error.cause instanceof BigipError);
  assert.equal(error.cause.code, "bigip.rest.404");
  assert.equal(isRetryable(error.cause), false);
  assert.equal(isRetryable(new Error("not of the library")), false);
});

test("a transaction commits and reverts", { skip }, async () => {
  const lab = fixture();
  const adaptor = await open(lab);
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const tx = device.transaction({ requestId: "change-1" });
  assert.equal(tx.requestId, "change-1");
  setRatio(tx, pool, WEB1, 5);
  assert.throws(() => tx.set(pool, ["members", WEB1, "ratio"], null), { code: "bigip.c.argument" });

  await tx.load();
  const preview = tx.preview();
  assert.equal(preview.ready, true);
  assert.equal(preview.changes.length, 1);
  const [change] = preview.changes;
  assert.equal(change.classification, "managed_change");
  assert.equal(change.kind, "ltm/pool");
  assert.equal(change.name, POOL);
  assert.deepEqual(change.path, ["members", WEB1, "ratio"]);
  assert.deepEqual(change.before, { type: "integer", value: 2n });
  assert.equal(change.operation, "set");
  assert.deepEqual(change.value, { type: "integer", value: 5n });
  assert.equal(preview.digest.length, 64);
  assert.deepEqual(tx.check(), []);

  assert.equal(tx.run, null);
  const outcome = await tx.commit();
  assert.equal(outcome.committed, true);
  assert.notEqual(outcome.attempt, null);
  assert.equal(lab.ratio(POOL, WEB1), 5n);
  assert.equal(lab.ratio(POOL, WEB2), 1n);

  const run = tx.run;
  assert.equal(outcome.run.id, run.id);
  const found = await adaptor.run(run.id);
  const status = await found.status();
  assert.equal(status.state, "committed");
  assert.equal(status.id, run.id);

  const reverted = await outcome.revert();
  assert.equal(reverted.committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 2n);
  // Symbol.asyncDispose gives `await using`.
  await tx[Symbol.asyncDispose ?? Symbol.for("nodejs.asyncDispose")]();
  await adaptor[Symbol.asyncDispose ?? Symbol.for("nodejs.asyncDispose")]();
  assert.throws(() => adaptor.device("east-a"), { code: "bigip.adaptor.closed" });
});

test("converge with a pending value, then a stored preview in a second adaptor", { skip }, async () => {
  const lab = fixture();
  const adaptor = await open(lab);
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);

  const later = device.transaction();
  later.converge(pool, { description: new Pending("the cloud address") });
  await later.load();
  await rejectsWith(later.qualify(), "bigip.preview.pending");

  const planned = device.transaction({ requestId: "plan-1" });
  setRatio(planned, pool, WEB1, 7);
  await planned.load();
  const stored = planned.stored();
  assert.equal(typeof stored.digest, "string");

  const other = await open(lab);
  const again = other.device("east-a");
  const restored = again.restore(stored);
  const outcome = await restored.commit();
  assert.equal(outcome.committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 7n);
  assert.throws(() => again.restore({ version: 0 }), error => error instanceof BigipError);
  await other.close();
  await adaptor.close();
});

test("an async driver of the program carries a secret from a resolver", { skip }, async () => {
  const lab = fixture().verified();
  assert.equal(lab.addMonitor("/P/probe", 5), true);
  let calls = 0;
  const driver = {
    verifiesTls: true, // the fixture stands for a device that the driver verifies
    async send(request) {
      calls += 1;
      await sleep(0);
      return lab.send(request);
    },
  };
  const resolver = {
    async resolve({ location }) {
      await sleep(0);
      return location === "probe-v1" ? "dummy-one" : null;
    },
  };
  const adaptor = await Adaptor.open({ "east-a": Profile.rest(driver) },
    { providers: Providers.inMemory().secrets(resolver) });
  const device = adaptor.device("east-a");
  const probe = device.key("ltm/monitor/http", "/P/probe");

  const refused = device.transaction();
  refused.secret(probe, ["password"], new SecretToken("probe-v1"));
  await refused.load();
  assert.equal(JSON.stringify(refused.preview().toJSON()).includes("dummy"), false);
  // No record gives the secret that it replaces, so the step has no inverse: the preview says so, and the commit
  // needs an accept.
  const [step, ...others] = refused.preview().irreversible;
  assert.deepEqual(others, []);
  assert.equal(step.code, "bigip.preview.irreversible");
  assert.ok(step.reason.includes("password"), step.reason);
  assert.ok(Object.isFrozen(step));
  await rejectsWith(refused.commit(), "bigip.qualify.irreversible");
  refused.acceptIrreversible();
  refused.forbidIrreversible();
  await rejectsWith(refused.commit(), "bigip.call.irreversible");
  assert.equal(lab.hasPassword("/P/probe"), false);

  const tx = device.transaction();
  tx.secret(probe, ["password"], new SecretToken("probe-v1"));
  tx.acceptIrreversible();
  const outcome = await tx.commit();
  assert.equal(outcome.committed, true);
  assert.equal(lab.hasPassword("/P/probe"), true);
  assert.ok(calls > 0);
  await rejectsWith(outcome.revert(), "bigip.revert.irreversible");
  await adaptor.close();
});

test("an abort ends the wait and not the run", { skip }, async () => {
  const lab = fixture();
  const driver = {
    async send(request) {
      if (request.method !== "GET") await sleep(150);
      return lab.send(request);
    },
  };
  const adaptor = await Adaptor.open({ "east-a": Profile.rest(driver) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const tx = device.transaction({ requestId: "late" });
  setRatio(tx, pool, WEB1, 6);

  const signal = AbortSignal.timeout(50);
  await assert.rejects(tx.commit({ signal }), error => {
    assert.equal(error, signal.reason);
    assert.equal(error.name, "TimeoutError");
    return true;
  });
  let run = tx.run;
  for (let i = 0; run === null && i < 100; ++i) {
    await sleep(10);
    run = tx.run;
  }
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
  const adaptor = await Adaptor.open({ "east-a": Profile.rest(driver.send) });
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
  const adaptor = await Adaptor.open({ "east-a": Profile.rest(driver.send) });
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
    const adaptor = await Adaptor.open({ "east-a": Profile.rest(driver) });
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
    const worker = new Worker(new URL("./front-worker.fixture.mjs", import.meta.url));
    assert.equal(await new Promise((resolve, reject) => worker.once("message", resolve).once("error", reject)),
      "started");
    await sleep(40);
    await worker.terminate();
  }
});

test("a prepared transaction switches on commit, or stops", { skip }, async () => {
  const lab = fixture();
  assert.equal(lab.addPortal("/P/portal"), true);
  const adaptor = await open(lab);
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const item = device.key("apm/policy/policy-item", "/P/portal_ent");

  const tx = device.transaction();
  tx.set(item, ["caption"], "Begin");
  setRatio(tx, pool, WEB1, 7);
  tx.setHoldLimit(120);
  const prepared = await tx.prepare();
  assert.ok(prepared instanceof Prepared);
  assert.ok(Object.isFrozen(prepared));
  assert.equal(prepared.preview.ready, true);
  assert.equal((await prepared.run.status()).state, "prepared");
  assert.equal(lab.ratio(POOL, WEB1), 2n);
  assert.equal(lab.locks, 6);
  const outcome = await prepared.commit();
  assert.equal(outcome.committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 7n);
  assert.equal(lab.locks, 0);
  // A commit uses the handle up.
  await assert.rejects(prepared.stop(), error => {
    assert.ok(error instanceof ConflictError, `not a ConflictError: ${error}`);
    assert.equal(error.code, "bigip.prepare.done");
    return true;
  });
  await prepared.close();
  await tx.close();

  // A stop gives up the locks and leaves traffic alone.
  const second = device.transaction();
  second.set(item, ["caption"], "Again");
  setRatio(second, pool, WEB1, 3);
  const held = await second.prepare();
  const status = await held.stop();
  assert.equal(status.state, "stopped");
  assert.equal(lab.ratio(POOL, WEB1), 7n);
  assert.equal(lab.locks, 0);
  await held[Symbol.asyncDispose ?? Symbol.for("nodejs.asyncDispose")]();
  assert.throws(() => second.setHoldLimit(-1), RangeError);
  await second.close();
  await adaptor.close();
});

test("an owner that traffic uses changes by copy or in place", { skip }, async () => {
  const lab = fixture();
  assert.equal(lab.addPortal("/P/portal"), true);
  assert.equal(lab.serve("/P/vs", "/P/portal"), true);
  const adaptor = await open(lab);
  const device = adaptor.device("east-a");
  const item = device.key("apm/policy/policy-item", "/P/portal_ent");
  const profile = device.key("apm/profile/access", "/P/portal");

  const tx = device.transaction();
  tx.set(item, ["caption"], "Begin");
  assert.throws(() => tx.activation(profile, "maybe"), error => error instanceof InvalidError);
  tx.activation(profile, "in-place");
  await tx.load();
  const preview = tx.preview();
  assert.equal(preview.ready, true);
  const [owner, ...others] = preview.inPlace;
  assert.deepEqual(others, []);
  assert.ok(owner.reason.includes("before the switch"), owner.reason);
  assert.ok(Object.isFrozen(owner));
  assert.equal((await tx.commit()).committed, true);
  // In place: the virtual server keeps the profile, with no copy.
  assert.equal(lab.virtualProfiles("/P/vs"), 2);
  await tx.close();

  // A kind without a choice of activation is a blocker.
  const other = device.transaction();
  other.activation(device.key("ltm/pool", POOL), "copy");
  await other.load();
  assert.deepEqual(other.preview().blockers.map(blocker => blocker.code), ["bigip.activation.kind"]);
  await other.close();
  await adaptor.close();
});

test("an ordered profile reads and writes through its first driver", { skip }, async () => {
  const lab = fixture();
  const sent = [];
  const rest = request => {
    sent.push(request.method);
    return lab.send(request);
  };
  const adaptor = await Adaptor.open({ "east-a": Profile.ordered([Profile.tmsh(lab), Profile.rest(rest)]) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const view = await device.load({ keys: [pool] });
  const observed = view.get(pool);
  // tmsh answers first and gives each field that it reads.
  assert.equal(observed.source, "tmsh");
  const [name] = observed.fields.keys();
  assert.equal(observed.sourceOf(name), "tmsh");
  assert.equal(observed.sources.size, 0);
  assert.equal(observed.differences.size, 0);
  assert.equal(observed.parts.get(WEB1).sourceOf("ratio"), "tmsh");
  assert.ok(Object.isFrozen(view.differences()));
  for (const difference of view.differences()) {
    assert.equal(difference.source, "tmsh");
    assert.ok(difference.others.length > 0);
  }

  const tx = device.transaction({ requestId: "ordered-1" });
  setRatio(tx, pool, WEB1, 5);
  await tx.load();
  // tmsh carries the whole change, so it is one switch, not groups.
  assert.deepEqual(tx.preview().groups, []);
  assert.ok(Object.isFrozen(tx.preview().groups));
  tx.acceptOrdered();
  const outcome = await tx.commit();
  assert.equal(outcome.committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 5n);
  // REST only read the identity, which each driver gives, to compare.
  assert.deepEqual(sent.filter(method => method !== "GET"), []);
  outcome.acceptOrdered();
  await adaptor.close();
});

test("an ordered profile takes only REST and tmsh", { skip }, () => {
  const lab = fixture();
  assert.throws(() => Profile.ordered([Profile.rest(lab), Profile.archive("a.scf", new Uint8Array())]), error => {
    assert.ok(error instanceof InvalidError);
    assert.equal(error.code, "bigip.profile.drivers");
    return true;
  });
  assert.throws(() => Profile.ordered([Profile.rest(lab), {}]), TypeError);
  assert.throws(() => Profile.tmsh(() => undefined), TypeError);
});

test("a view joins the differences of each field and gives them to its object", () => {
  const text = value => ({ name: "description", state: "known", value: { type: "text", value } });
  const ratio = value => ({ name: "ratio", state: "known", value: { type: "integer", value } });
  const member = { kind: "ltm/pool/members", name: WEB1, source: "tmsh", presence: "present", revision: null,
    fields: [ratio(2n)], sources: [], parts: [] };
  const raw = {
    authority: "east-a",
    observations: [{ kind: "ltm/pool", name: POOL, source: "tmsh", presence: "present", revision: null,
      fields: [text("a"), { name: "monitor", state: "unset" }], sources: [["monitor", "rest"]],
      parts: [[WEB1, member]] }],
    differences: [
      { kind: "ltm/pool", name: POOL, field: "description", keptSource: "tmsh", kept: text("a"), source: "rest",
        other: text("b") },
      { kind: "ltm/pool", name: POOL, field: "description", keptSource: "tmsh", kept: text("a"), source: "archive",
        other: text("c") },
      { kind: "ltm/pool/members", name: WEB1, field: "ratio", keptSource: "tmsh", kept: ratio(2n), source: "rest",
        other: ratio(3n) },
    ],
  };
  const view = new View(raw);
  const [pool, web1] = view.differences();
  assert.equal(view.differences().length, 2);
  assert.equal(pool.key.toString(), `ltm/pool ${POOL}`);
  assert.equal(pool.field, "description");
  assert.equal(pool.source, "tmsh");
  assert.deepEqual(pool.kept, text("a"));
  assert.deepEqual(pool.others, [{ source: "rest", field: text("b") }, { source: "archive", field: text("c") }]);
  assert.ok(Object.isFrozen(pool) && Object.isFrozen(pool.others));
  assert.deepEqual(web1.others, [{ source: "rest", field: ratio(3n) }]);
  const observed = view.values()[0];
  assert.equal(observed.sourceOf("monitor"), "rest");
  assert.equal(observed.sourceOf("description"), "tmsh");
  assert.deepEqual([...observed.sources], [["monitor", "rest"]]);
  assert.deepEqual([...observed.differences.keys()], ["description"]);
  assert.equal(observed.differences.get("description"), pool.others);
  assert.deepEqual(observed.parts.get(WEB1).differences.get("ratio"), web1.others);
  assert.throws(() => observed.differences.set("x", []), TypeError);
});

test("a closed adaptor refuses a device", { skip }, async () => {
  const adaptor = await open(fixture());
  await adaptor.close();
  assert.throws(() => adaptor.device("east-a"), { code: "bigip.adaptor.closed" });
  assert.throws(() => Profile.rest({}), TypeError);
});

const adoption = { owner: "shop", managed: ["members"], actor: "ops", approval: "CHG-1" };

test("an adoption is a claim in the journal and writes nothing", { skip }, async () => {
  const { mkdtemp } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const { join } = await import("node:path");
  const journal = await mkdtemp(join(tmpdir(), "bigip-js-adopt-"));
  const lab = fixture();
  const providers = Providers.journal(journal);
  const device = (await Adaptor.open({ "east-a": Profile.rest(lab) }, { providers })).device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const review = await device.load({ keys: [pool] });
  const [claim] = await device.adopt([pool], { ...adoption, expected: review });
  assert.deepEqual([claim.owner, claim.managed, claim.actor, claim.approval], ["shop", ["members"], "ops", "CHG-1"]);
  assert.ok(claim.key.equals(pool) && claim.authority === "east-a");
  assert.equal(typeof claim.revision, "bigint");
  assert.ok(Object.isFrozen(claim) && Object.isFrozen(claim.managed));
  const later = (await Adaptor.open({ "east-a": Profile.rest(lab) }, { providers })).device("east-a");
  const [found] = later.claims([pool]);
  assert.ok(found.equals(claim));
  assert.equal(lab.writes, 0);
  assert.throws(() => device.adopt([pool], { ...adoption, expected: {} }), TypeError);
});

test("a claim blocks another owner until it is relinquished", { skip }, async () => {
  const lab = fixture();
  const device = (await open(lab)).device("east-a");
  const pool = device.key("ltm/pool", POOL);
  await device.adopt([pool], adoption);
  for (const owner of [null, "billing"]) {
    const tx = device.transaction({ owner });
    setRatio(tx, pool, WEB1, 5);
    await tx.load();
    assert.deepEqual(tx.preview().blockers.map(blocker => blocker.code), ["bigip.ownership.other"]);
    await assert.rejects(tx.commit(), error => error instanceof ConflictError && error.code === "bigip.ownership.other");
  }
  await assert.rejects(device.adopt([pool], { ...adoption, owner: "billing" }), ConflictError);
  assert.equal(lab.writes, 0);
  const tx = device.transaction({ owner: "shop" });
  setRatio(tx, pool, WEB1, 5);
  assert.ok((await tx.commit()).committed);
  assert.equal(lab.ratio(POOL, WEB1), 5n);
  const [gone] = device.relinquish([pool], { owner: "shop", actor: "ops", approval: "CHG-2" });
  assert.equal(gone.owner, "shop");
  assert.deepEqual(device.claims([pool]), [null]);
  assert.throws(() => device.relinquish([pool], { owner: "shop", actor: "ops", approval: "CHG-2" }),
    error => error instanceof NotFoundError && error.code === "bigip.ownership.none");
});

test("an adoption needs the object as reviewed", { skip }, async () => {
  const device = (await open(fixture())).device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const review = await device.load({ keys: [pool] });
  const tx = device.transaction();
  setRatio(tx, pool, WEB1, 7);
  await tx.commit();
  await assert.rejects(device.adopt([pool], { ...adoption, expected: review }),
    error => error instanceof StaleError && error.code === "bigip.adopt.changed");
  await assert.rejects(device.adopt([device.key("ltm/pool", "/P/none")], adoption),
    error => error instanceof NotFoundError && error.code === "bigip.adopt.absent");
  await assert.rejects(device.adopt([pool], { ...adoption, approval: "" }),
    error => error instanceof InvalidError && error.code === "bigip.adopt.invalid");
});
