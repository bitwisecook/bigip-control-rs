// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The end of a run in doubt. The answer to the create of an iApp service is lost, so no later read settles the run, and
// it holds the whole device. The iApp paths have their answers here, and the fixture device has the rest.

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Adaptor, Connection, InDoubtError, Key, RestDriver, SecretToken } from "bigip-control";
import * as sync from "bigip-control/sync";
import { skip, POOL, WEB1, fixture, rejectsWith, setRatio } from "./lab.mjs";

const SERVICES = "/mgmt/tm/sys/application/service";
const json = (status, body) => ({
  status, headers: { "content-type": "application/json" }, body: JSON.stringify(body),
});

/** Leaves the create of `/P/shop` in doubt, and gives a new adaptor on the same journal. */
async function inDoubt(body) {
  const directory = await mkdtemp(join(tmpdir(), "bigip-closing-"));
  const lab = fixture().verified();
  const service = { fullPath: "/P/shop.app/shop", generation: 7, template: "/P/web", strictUpdates: "enabled" };
  const state = { exists: false, posts: 0, service };
  const send = async request => {
    const { method, target } = request;
    if (method === "POST" && target.startsWith(SERVICES)) {
      state.posts += 1;
      state.exists = true;
      throw new Error("the connection closed");
    }
    if (target.startsWith(`${SERVICES}/`)) return state.exists ? json(200, service) : json(404, { message: "absent" });
    if (target.startsWith("/mgmt/tm/sys/application/template/")) {
      return json(200, { fullPath: "/P/web", generation: 5, prerequisiteErrors: "",
        actions: [{ name: "definition", implementation: "script" }] });
    }
    // The limit of the device for a script, in seconds.
    if (target.startsWith("/mgmt/tm/sys/scriptd")) return json(200, { kind: "tm:sys:scriptd:scriptdstate", maxScriptRunTime: 390 });
    return lab.send(request);
  };
  const open = () => Adaptor.open({ "east-a": new RestDriver(Connection.exchange({ verifiesTls: true, send })) },
    { journal: directory, secrets: () => '{"variables":[]}' });
  try {
    const first = await open();
    const draft = first.device("east-a").workloads.createIapp({
      name: "/P/shop", template: { name: "/P/web", generation: 5 }, parameters: new SecretToken("inputs", { version: "1" }),
      owner: "shop", requestId: "create",
    });
    await draft.load();
    draft.acceptIrreversible();
    await assert.rejects(draft.commit(), InDoubtError);
    await first.close();
    const adaptor = await open();
    await body({ adaptor, directory, lab, state, run: await adaptor.runForRequest("create") });
    await adaptor.close();
    assert.equal(state.posts, 1);
  } finally {
    await rm(directory, { recursive: true });
  }
}

/** Moves the start of the doubt back, as if the limit of a late request passed. */
async function pass(directory, run) {
  const path = join(directory, `${run.id}.json`);
  const record = JSON.parse(await readFile(path, "utf8"));
  record.doubt_since -= 24 * 3600;
  await writeFile(path, JSON.stringify(record));
}

const decision = { actor: "engineer", reason: "the service is there" };

test("a person ends a run in doubt after a review, and the device is free again", { skip }, async () => {
  await inDoubt(async ({ adaptor, directory, lab, run }) => {
    const change = async requestId => {
      const device = adaptor.device("east-a");
      const tx = device.transaction({ requestId });
      setRatio(tx, device.key("ltm/pool", POOL), WEB1, 5);
      return tx.commit();
    };
    await rejectsWith(run.outcome(), "bigip.commit.unknown");
    await rejectsWith(change("pool-1"), "bigip.lock.held");

    const review = await run.review();
    assert.equal(review.run, run.id);
    assert.ok(review.target instanceof Key);
    assert.deepEqual(review.present.map(({ key, generation }) => [key.kind, key.name, generation]),
      [["sys/application/service", "/P/shop.app/shop", 7]]);
    // The run waits for the limit of the device and 90 s more.
    const wait = review.closeAfter - Date.now();
    assert.ok(wait > 420_000 && wait <= 481_000, `${wait} ms`);
    assert.equal((await run.status()).closed, null);
    await rejectsWith(run.close(review, decision), "bigip.lock.held");
    await rejectsWith(run.close(review, { ...decision, reason: " " }), "bigip.run.closure");
    await rejectsWith(run.close(review, { actor: "engineer" }), "bigip.call.option");
    await assert.rejects(run.close({}, decision), TypeError);

    await pass(directory, run);
    const status = await run.close(review, decision);
    assert.equal(status.state, "in-doubt");
    const { at, ...closed } = status.closed;
    assert.ok(Math.abs(at - Date.now()) < 60_000);
    assert.deepEqual(closed, { ...decision, digest: review.digest });
    assert.deepEqual((await run.status()).closed, status.closed);

    // The result is still not known, and nothing sends the create again.
    await assert.rejects(run.outcome(), InDoubtError);
    await rejectsWith(run.review(), "bigip.run.not-closable");
    assert.equal((await change("pool-2")).state, "committed");
    assert.equal(lab.ratio(POOL, WEB1), 5n);
  });
});

test("a close needs the device as its review saw it", { skip }, async () => {
  await inDoubt(async ({ directory, run, state }) => {
    const seen = await run.review();
    await pass(directory, run);
    state.service.generation = 8;
    await rejectsWith(run.close(seen, decision), "bigip.preview.changed");
    state.exists = false;
    await rejectsWith(run.close(seen, decision), "bigip.preview.changed");
    assert.equal((await run.status()).closed, null);
    const absent = await run.review();
    assert.deepEqual(absent.present, []);
    assert.equal((await run.close({ digest: absent.digest }, decision)).closed.digest, absent.digest);
  });
});

test("a run that ended has no review, also in the sync form", { skip }, () => {
  const lab = sync.FixtureDevice.withPool(POOL, [[WEB1, 2]]);
  const adaptor = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.fixture(lab)) });
  try {
    const device = adaptor.device("east-a");
    const tx = device.transaction({ requestId: "pool-1" });
    setRatio(tx, device.key("ltm/pool", POOL), WEB1, 5);
    const { run } = tx.commit();
    assert.throws(() => run.review({ timeout: 10_000 }), { code: "bigip.run.not-closable" });
    assert.throws(() => run.close({ digest: "0" }, { ...decision, timeout: 10_000 }), { code: "bigip.run.not-closable" });
  } finally {
    adaptor.close();
  }
});
