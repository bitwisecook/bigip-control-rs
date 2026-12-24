// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Ownership claims with Promises: an adoption, a claim that blocks another owner, and a relinquish.

import test from "node:test";
import assert from "node:assert/strict";
import {
  Adaptor, Connection, ConflictError, InvalidError, NotFoundError, Providers, RestDriver, StaleError,
} from "../../index.mjs";
import { skip, POOL, WEB1, fixture, open, setRatio } from "./lab.mjs";

const adoption = { owner: "shop", managed: ["members"], actor: "ops", approval: "CHG-1" };

test("an adoption is a claim in the journal and writes nothing", { skip }, async () => {
  const { mkdtemp } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const { join } = await import("node:path");
  const journal = await mkdtemp(join(tmpdir(), "bigip-js-adopt-"));
  const lab = fixture();
  const providers = Providers.journal(journal);
  const drivers = { "east-a": new RestDriver(Connection.fixture(lab)) };
  const device = (await Adaptor.open(drivers, { providers })).device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const review = await device.load({ keys: [pool] });
  const [claim] = await device.adopt([pool], { ...adoption, expected: review });
  assert.deepEqual([claim.owner, claim.managed, claim.actor, claim.approval], ["shop", ["members"], "ops", "CHG-1"]);
  assert.ok(claim.key.equals(pool) && claim.authority === "east-a");
  assert.equal(typeof claim.revision, "bigint");
  assert.ok(Object.isFrozen(claim) && Object.isFrozen(claim.managed));
  const later = (await Adaptor.open(drivers, { providers })).device("east-a");
  const [found] = await later.claims([pool]);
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
  const [gone] = await device.relinquish([pool], { owner: "shop", actor: "ops", approval: "CHG-2" });
  assert.equal(gone.owner, "shop");
  assert.deepEqual(await device.claims([pool]), [null]);
  await assert.rejects(device.relinquish([pool], { owner: "shop", actor: "ops", approval: "CHG-2" }),
    error => error instanceof NotFoundError && error.code === "bigip.ownership.none");
  const ended = AbortSignal.abort();
  await assert.rejects(device.claims([pool], { signal: ended }), error => error === ended.reason);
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
