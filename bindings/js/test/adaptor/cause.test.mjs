// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The error that a function of the program throws is the cause of the error of its own call, and of no other.

import test from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:net";
import { setTimeout as sleep } from "node:timers/promises";
import { Adaptor, BigipError, Connection, RestDriver, SecretToken } from "bigip-control";
import * as sync from "bigip-control/sync";
import { skip, POOL, WEB1, fixture } from "./lab.mjs";

const open = (send, settings) => Adaptor.open(
  { "east-a": new RestDriver(Connection.exchange({ send, verifiesTls: true })) }, settings);
const failure = promise => promise.then(() => assert.fail("expected an error"), error => error);

/** The errors of a cause chain. */
function chain(error) {
  const list = [];
  for (let at = error; at instanceof Error; at = at.cause) list.push(at);
  return list;
}

test("each parallel call has the error of its own exchange", { skip }, async () => {
  const lab = fixture();
  let number = 0;
  let isDown = false;
  const send = async request => {
    if (!isDown) return lab.send(request);
    await sleep(Math.random() * 10);
    throw new Error(`sentinel ${number += 1} ${request.target}`);
  };
  // One device for each call: after five failures in sequence, a session pauses and sends nothing.
  const names = Array.from({ length: 24 }, (_, index) => `pool-${index}`);
  const adaptor = await Adaptor.open(Object.fromEntries(names.map(name =>
    [name, new RestDriver(Connection.exchange({ send, verifiesTls: true }))])));
  isDown = true;
  const load = (name, options) => {
    const device = adaptor.device(name);
    return failure(device.load({ keys: [device.key("ltm/pool", `/P/${name}`)], ...options }));
  };
  const errors = await Promise.all(names.map(name => load(name)));
  for (const [index, error] of errors.entries()) {
    assert.equal(error.code, "bigip.driver.failed");
    assert.ok(!error.message.includes("sentinel"));
    assert.match(error.cause.message, new RegExp(`sentinel .*pool-${index}\\b`));
  }
  isDown = false;
  const refused = await load("pool-0", { follow: ["no-such-field"] });
  assert.equal(refused.cause, undefined);
  await adaptor.close();
});

test("an error in doubt has the error of the exchange", { skip }, async () => {
  const lab = fixture();
  const lost = new Error("socket hang up");
  const adaptor = await open(request => {
    const answer = lab.send(request);
    if (request.method === "PATCH" && request.target.includes("/transaction/")) throw lost;
    return answer;
  });
  const device = adaptor.device("east-a");
  const tx = device.transaction();
  tx.set(device.key("ltm/pool", POOL), ["members", WEB1, "ratio"], 5);
  const error = await failure(tx.commit());
  assert.equal(error.kind, "in-doubt");
  assert.ok(chain(error).includes(lost), `${error.lastAttempt?.code}`);
  await adaptor.close();
});

test("a resolver and a credentials function give their error too", { skip }, async () => {
  const lab = fixture().verified();
  lab.addMonitor("/P/probe", 5);
  const sealed = new Error("the store is sealed");
  const adaptor = await open(request => lab.send(request), { secrets: async () => { throw sealed; } });
  const device = adaptor.device("east-a");
  const tx = device.transaction();
  tx.secret(device.key("ltm/monitor/http", "/P/probe"), ["password"], new SecretToken("probe-v1"));
  tx.acceptIrreversible();
  assert.ok(chain(await failure(tx.commit())).includes(sealed));
  await adaptor.close();

  const locked = new Error("the vault is locked");
  const remote = await Adaptor.open({ east: new RestDriver(Connection.https("127.0.0.1:9", "admin")) },
    { credentials: () => { throw locked; } });
  const edge = remote.device("east");
  const error = await failure(edge.load({ keys: [edge.key("ltm/pool", POOL)] }));
  assert.equal(error.code, "bigip.credentials.failed");
  assert.equal(error.cause, locked);
  await remote.close();
});

test("a refused connection has the code of Node.js", { skip }, async () => {
  const listener = createServer().listen(0, "127.0.0.1");
  await once(listener, "listening");
  const { port } = listener.address();
  listener.close();
  await once(listener, "close");
  const adaptor = await Adaptor.open({ east: new RestDriver(Connection.https(`127.0.0.1:${port}`, "admin")) },
    { credentials: () => "x" });
  const device = adaptor.device("east");
  const error = await failure(device.load({ keys: [device.key("ltm/pool", POOL)] }));
  const last = chain(error).at(-1);
  assert.equal(last.code, "ECONNREFUSED");
  assert.ok(last instanceof Error && !(last instanceof BigipError));
  assert.ok(chain(error).some(one => one instanceof BigipError && one.native.osError === "ECONNREFUSED"));
  await adaptor.close();
});

test("the sync entry gives the error of the exchange", { skip }, () => {
  const lab = fixture();
  const down = new Error("no route");
  let isDown = false;
  const adaptor = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.exchange({
    send(request) { if (isDown) throw down; return lab.send(request); },
  })) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  isDown = true;
  for (const options of [{}, { timeout: 10_000 }]) {
    assert.throws(() => device.load({ keys: [pool], ...options }), error => error.cause === down);
  }
  adaptor.close();
});
