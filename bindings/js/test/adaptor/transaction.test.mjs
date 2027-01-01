// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A transaction with Promises over the fixture device: a commit and a revert, a converge and a stored
// preview, a prepared transaction, and the activation of an owner that traffic uses.

import test from "node:test";
import assert from "node:assert/strict";
import { BigipError, ConflictError, InvalidError, Pending, Prepared } from "bigip-control";
import { skip, POOL, WEB1, WEB2, fixture, open, setRatio, rejectsWith } from "./lab.mjs";

test("a transaction commits and reverts", { skip }, async () => {
  const lab = fixture();
  const adaptor = await open(lab);
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const tx = device.transaction({ requestId: "change-1" });
  assert.equal(tx.requestId, "change-1");
  setRatio(tx, pool, WEB1, 5);
  assert.throws(() => tx.set(pool, ["members", WEB1, "ratio"], null), { code: "bigip.c.argument" });

  const unread = tx.preview();
  assert.equal(unread.ready, false);
  assert.deepEqual(unread.blockers, []);
  assert.deepEqual(unread.requirements, [`ltm pool ${POOL}`]);

  await tx.load();
  const preview = tx.preview();
  assert.equal(preview.ready, true);
  assert.deepEqual(preview.requirements, []);
  assert.equal(preview.changes.length, 1);
  const [change] = preview.changes;
  assert.equal(change.classification, "managed_change");
  assert.equal(change.key.equals(pool), true);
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
  assert.equal(status.cause, null);
  assert.equal(status.id, run.id);

  const reverted = await outcome.revert();
  assert.equal(reverted.committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 2n);
  // Symbol.asyncDispose gives `await using`.
  await tx[Symbol.asyncDispose ?? Symbol.for("nodejs.asyncDispose")]();
  await adaptor[Symbol.asyncDispose ?? Symbol.for("nodejs.asyncDispose")]();
  assert.throws(() => adaptor.device("east-a"), { code: "bigip.adaptor.closed" });
});

test("a named entry is added or deleted", { skip }, async () => {
  const lab = fixture();
  const adaptor = await open(lab);
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const members = "ltm/pool/members";
  const web3 = pool.part(members, "/P/web3:8443");
  assert.equal(web3.parent.equals(pool), true);
  assert.equal(pool.parent, null);
  assert.equal(web3.equals(device.key("ltm/pool", "/P/other").part(members, web3.name)), false);
  assert.deepEqual(web3.toJSON(), { kind: members, name: web3.name, parent: { kind: "ltm/pool", name: POOL } });

  // The key of a part from a view names the same member.
  const web1 = (await device.load({ keys: [pool] })).observation(pool).parts.get(WEB1).key;
  assert.equal(web1.equals(pool.part(members, WEB1)), true);
  const tx = device.transaction({ requestId: "members-1" });
  tx.add(web3, { ratio: 5 });
  tx.delete(web1);
  await tx.load();
  const preview = tx.preview();
  assert.equal(preview.ready, true);
  assert.deepEqual(preview.changes.map(change => change.key.toJSON()), [web3.toJSON(), web1.toJSON()]);
  assert.equal((await tx.commit()).committed, true);
  assert.deepEqual([lab.ratio(POOL, web3.name), lab.ratio(POOL, WEB2)], [5n, 1n]);
  const parts = (await device.load({ keys: [pool] })).observation(pool).parts;
  assert.deepEqual([...parts.keys()].sort(), [WEB2, web3.name]);
  await adaptor.close();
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
  tx.setHoldLimitMs(120_000);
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
  assert.equal(status.cause.class, "cancelled");
  assert.equal(lab.ratio(POOL, WEB1), 7n);
  assert.equal(lab.locks, 0);
  await held[Symbol.asyncDispose ?? Symbol.for("nodejs.asyncDispose")]();
  assert.throws(() => second.setHoldLimitMs(-1), RangeError);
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

test("a transaction can follow the copy of an original", { skip }, async () => {
  const lab = fixture();
  lab.addPortal("/P/portal");
  lab.serve("/P/vs", "/P/portal");
  const adaptor = await open(lab);
  const device = adaptor.device("east-a");
  const item = device.key("apm/policy/policy-item", "/P/portal_ent");
  const profile = device.key("apm/profile/access", "/P/portal");
  const change = async (caption, follow) => {
    const tx = device.transaction();
    if (follow) tx.followCopies();
    else tx.activation(profile, "copy");
    tx.set(item, ["caption"], caption);
    await tx.load();
    return tx;
  };
  assert.equal(await device.presentCopy(profile), null);
  assert.equal((await (await change("Begin", false)).commit()).committed, true);
  const copy = await device.presentCopy(profile);
  assert.equal(copy.key.kind, "apm/profile/access");
  assert.match(copy.key.name, /^\/P\/portal_g/);
  assert.ok(copy.version && Object.isFrozen(copy));

  const refused = (await change("Next", false)).preview();
  assert.deepEqual(refused.blockers.map(({ code }) => code), ["bigip.copy.superseded"]);
  const followed = (await change("Next", true)).preview();
  assert.equal(followed.ready, true);
  assert.ok(followed.warnings.some(({ code }) => code === "bigip.copy.followed"));
  await adaptor.close();
});
