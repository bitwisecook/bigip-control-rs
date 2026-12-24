// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A second process that makes the same change with the same request ID. A new adaptor on the same journal stands for
// the new process. The fixture counts the commits of the device.

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  Adaptor, ConflictError, Connection, InDoubtError, Providers, RefusedError, RestDriver, SecretToken,
} from "../../index.mjs";
import * as sync from "../../sync/index.mjs";
import { skip, POOL, WEB1, fixture, setRatio, rejectsWith } from "./lab.mjs";

const PROBE = "/P/probe";

/** Runs `body` with a function that opens the adaptor of a new process. `fault` changes the answer of each request. */
async function withJournal(body) {
  const directory = await mkdtemp(join(tmpdir(), "bigip-recovery-"));
  const lab = fixture().verified();
  lab.addMonitor(PROBE, 5);
  const counts = { resolved: 0 };
  const open = (fault = null) => {
    const send = async request => (await fault?.(request, lab)) ?? lab.send(request);
    const rest = () => new RestDriver(Connection.exchange({ verifiesTls: true, send }));
    const providers = Providers.journal(directory).secrets(() => { counts.resolved += 1; return "dummy"; });
    return Adaptor.open({ "east-a": rest(), "west-a": rest() }, { providers });
  };
  try {
    await body({ directory, lab, counts, open });
  } finally {
    await rm(directory, { recursive: true });
  }
}

const isCommit = request => request.method === "PATCH" && request.target.startsWith("/mgmt/tm/transaction/");

/** The change of these tests: a ratio, and a password that the resolver gives. */
function draft(adaptor, { authority = "east-a", owner = "shop", ratio = 5, version = "1" } = {}) {
  const device = adaptor.device(authority);
  const tx = device.transaction({ requestId: "change-1", owner });
  setRatio(tx, device.key("ltm/pool", POOL), WEB1, ratio);
  tx.secret(device.key("ltm/monitor/http", PROBE), ["password"], new SecretToken("probe", { version }));
  tx.acceptIrreversible();
  return tx;
}

test("a new process finds the run of a lost reply, and the device has one commit", { skip }, async () => {
  await withJournal(async ({ directory, lab, counts, open }) => {
    let lose = true;
    const first = await open((request, device) => {
      if (!lose || !isCommit(request)) return null;
      lose = false;
      device.send(request);
      throw new Error("the connection closed");
    });
    const tx = draft(first);
    assert.equal(await tx.findRun(), null);
    assert.equal(await first.runForRequest("change-1"), null);
    let id;
    await assert.rejects(tx.commit(), error => {
      assert.ok(error instanceof InDoubtError, `not in doubt: ${error}`);
      assert.equal(error.kind, "in-doubt");
      id = error.run.id;
      return true;
    });
    assert.equal(lab.commits, 1);
    const resolved = counts.resolved;
    await first.close();

    const second = await open();
    const again = draft(second);
    const run = await again.findRun();
    assert.equal(run.id, id);
    assert.equal(again.run.id, id);
    const status = await run.status();
    assert.equal(status.state, "in-doubt");
    assert.ok(status.cause !== null);
    assert.equal((await second.runForRequest("change-1")).id, id);

    const outcome = await run.outcome();
    assert.equal(outcome.committed, true);
    assert.equal((await run.status()).state, "committed");
    // The found run is the run of the draft, so a commit gives its outcome and sends nothing.
    assert.equal((await again.commit()).attempt, outcome.attempt);
    assert.equal(lab.commits, 1);
    assert.equal(lab.ratio(POOL, WEB1), 5n);
    assert.equal(counts.resolved, resolved);
    await second.close();

    // The sync entry reads the same journal.
    withAdaptor(sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.fixture(sync.FixtureDevice.withPool(POOL, []))) },
      { providers: sync.Providers.journal(directory) }), adaptor => {
      assert.equal(draft(adaptor).findRun({ timeout: 10_000 }).id, id);
      assert.equal(adaptor.runForRequest("change-1").id, id);
      assert.equal(adaptor.runForRequest("change-2"), null);
      assert.throws(() => draft(adaptor, { ratio: 6 }).findRun(), { code: "bigip.request.reused" });
    });
  });
});

function withAdaptor(adaptor, body) {
  try {
    body(adaptor);
  } finally {
    adaptor.close();
  }
}

test("the request ID of another change is refused", { skip }, async () => {
  await withJournal(async ({ lab, open }) => {
    const first = await open();
    await draft(first).commit();
    await first.close();
    const second = await open();
    for (const other of [{ ratio: 6 }, { owner: "billing" }, { owner: null }, { authority: "west-a" }, { version: "2" }]) {
      const tx = draft(second, other);
      await assert.rejects(tx.findRun(), error => {
        assert.ok(error instanceof ConflictError);
        assert.equal(error.code, "bigip.request.reused", JSON.stringify(other));
        return true;
      });
      assert.equal(tx.run, null);
    }
    // The lookup by ID compares nothing.
    assert.equal((await (await second.runForRequest("change-1")).outcome()).committed, true);
    assert.equal(lab.commits, 1);
    await second.close();
  });
});

test("a run that the device refused gives its error again, and sends nothing", { skip }, async () => {
  await withJournal(async ({ lab, open }) => {
    const refusal = { code: 400, message: "01070734:3: Configuration error: no", errorStack: [] };
    const first = await open(request => isCommit(request)
      ? { status: 400, headers: { "content-type": "application/json" }, body: JSON.stringify(refusal) } : null);
    let code;
    await assert.rejects(draft(first).commit(), error => {
      assert.ok(error instanceof RefusedError, `not refused: ${error}`);
      code = error.code;
      return true;
    });
    await first.close();

    const second = await open();
    const run = await draft(second).findRun();
    const status = await run.status();
    assert.equal(status.state, "refused");
    assert.equal(status.cause.class, "refused");
    const { writes } = lab;
    await assert.rejects(run.outcome(), error => error instanceof RefusedError && error.code === code);
    assert.equal(lab.writes, writes);
    assert.equal(lab.commits, 0);
    await second.close();
  });
});

test("an abort ends a lookup", { skip }, async () => {
  await withJournal(async ({ open }) => {
    const adaptor = await open();
    const signal = AbortSignal.abort(new Error("stop"));
    await assert.rejects(draft(adaptor).findRun({ signal }), { message: "stop" });
    await assert.rejects(adaptor.runForRequest("change-1", { signal }), { message: "stop" });
    await adaptor.close();
    await rejectsWith(adaptor.runForRequest("change-1"), "bigip.adaptor.closed");
  });
});
