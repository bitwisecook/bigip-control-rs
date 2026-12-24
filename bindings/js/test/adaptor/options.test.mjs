// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Each call refuses an option that it does not have. The compiler finds a misspelt name only in an object literal, and
// not in settings from a file.

import test from "node:test";
import assert from "node:assert/strict";
import {
  Adaptor, ArchiveDriver, Connection, Estate, EstateFixture, Exchange, InvalidError, RestDriver, SecretToken, TmshDriver,
} from "../../index.mjs";
import * as sync from "../../sync/index.mjs";
import { skip, POOL, fixture, open, rejectsWith } from "./lab.mjs";

const refused = name => error => {
  assert.ok(error instanceof InvalidError && error instanceof TypeError, String(error));
  assert.equal(error.code, "bigip.call.option");
  assert.ok(error.message.includes(name), error.message);
  return true;
};

test("a constructor refuses an unknown option", () => {
  const https = Connection.https("bigip.example", "admin");
  const manifest = { version: 1, objects: [] };
  const calls = {
    verifyTLS: options => Connection.https("bigip.example", "admin", options),
    verifiesTLS: options => new Exchange(() => null, options),
    Tmui: options => new RestDriver(https, options),
    tmctl: options => new TmshDriver(https, options),
    pass: options => new ArchiveDriver(Connection.file("a.ucs"), options),
    limit: options => new TmshDriver(https).writer(options),
    vesion: options => new SecretToken("probe", options),
    provider: options => new Estate(manifest, {}, options),
    observe: options => new EstateFixture(manifest, options),
  };
  for (const [name, call] of Object.entries(calls)) {
    assert.throws(() => call({ [name]: null }), refused(name), name);
  }
  assert.throws(() => new SecretToken("probe", "v1"), { code: "bigip.call.option" });
  assert.equal(new SecretToken("probe", null).version, null);
});

test("a call without I/O refuses an unknown option", { skip }, async () => {
  const adaptor = await open(fixture());
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  assert.throws(() => device.transaction({ requestID: "change-1" }), refused("requestID"));
  assert.throws(() => device.workloads.declared("{}", { owner: "shop", requestID: "a" }), refused("requestID"));
  await assert.rejects(device.relinquish([pool], { owner: "shop", by: "ops" }), refused("by"));
  await assert.rejects(device.claims([pool], { timeout: 5 }), refused("timeout"));
  assert.throws(() => device.transaction().converge(pool, {}, { manged: [] }), refused("manged"));
  // An option can be undefined.
  const tx = device.transaction({ requestId: "change-1", owner: undefined });
  assert.equal(tx.requestId, "change-1");
  await tx.load({ signal: undefined });
  await adaptor.close();
});

test("a call with I/O rejects an unknown option and sends nothing", { skip }, async () => {
  const lab = fixture();
  let sent = 0;
  const rest = new RestDriver(Connection.exchange(request => { sent += 1; return lab.send(request); }));
  await rejectsWith(Adaptor.open({ "east-a": rest }, { provider: null }), "bigip.call.option");
  const adaptor = await Adaptor.open({ "east-a": rest });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const tx = device.transaction();
  const before = sent;
  // The main entry has a signal, and no timeout.
  for (const call of [
    options => adaptor.run("r", options), options => adaptor.runForRequest("r", options), options => adaptor.recover(options),
    options => device.load({ keys: [pool], ...options }), options => device.adopt([pool], { owner: "shop", ...options }),
    options => tx.load(options), options => tx.findRun(options), options => tx.qualify(options),
    options => tx.submit(options), options => tx.commit(options), options => tx.prepare(options),
    options => rest.route("/mgmt/tm/sys/version").get({}, options), options => rest.declaredApplications(options),
  ]) {
    await assert.rejects(call({ timeout: 5 }), refused("timeout"), String(call));
  }
  assert.equal(sent, before);
  await adaptor.close();
});

test("the sync entry has a timeout and no signal", { skip }, () => {
  const rest = new sync.RestDriver(sync.Connection.fixture(fixture()));
  const signal = AbortSignal.abort();
  assert.throws(() => sync.Adaptor.open({ "east-a": rest }, { signal }), refused("signal"));
  const adaptor = sync.Adaptor.open({ "east-a": rest }, { timeout: 10_000 });
  const tx = adaptor.device("east-a").transaction();
  assert.throws(() => tx.commit({ signal }), refused("signal"));
  assert.throws(() => tx.findRun({ signal }), refused("signal"));
  assert.equal(tx.run, null);
  adaptor.close();
});
