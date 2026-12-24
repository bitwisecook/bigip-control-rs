// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Each way to fail gives an error of the one family: an argument, a secret, a raw call and the protocol.

import test from "node:test";
import assert from "node:assert/strict";
import * as api from "../../index.mjs";
import * as sync from "../../sync/index.mjs";
import { invoke, respond } from "../../protocol/index.mjs";
import { skip, fixture } from "./lab.mjs";

const { Adaptor, BigipError, Connection, Declaration, RestDriver, SecretMap, SecretToken, TmshDriver } = api;
const caught = async call => {
  try {
    await call();
  } catch (error) {
    assert.ok(api.isBigipError(error) && error instanceof BigipError, String(error?.stack));
    return error;
  }
  return assert.fail("expected an error");
};
const lab = send => new RestDriver(Connection.exchange({ send, verifiesTls: true }));

test("an argument that is not correct is an InvalidError and a TypeError", { skip }, async () => {
  const drivers = { edge: new RestDriver(Connection.fixture(fixture())) };
  for (const call of [
    () => new RestDriver({ host: "bigip" }),
    () => new SecretToken(5),
    () => Adaptor.open(drivers, { credentials: "secret" }),
    () => Adaptor.open(drivers, { secrets: {} }),
    () => Adaptor.open(drivers, { providers: {} }),
    () => Adaptor.open({ edge: {} }),
    () => new TmshDriver(Connection.fixture(fixture())).writer({ limitSeconds: 5 }),
  ]) {
    const error = await caught(call);
    assert.ok(error instanceof TypeError && error instanceof api.InvalidError, String(call));
    assert.deepEqual([error.class, error.delivery, error.retryable()], ["invalid", "not-sent", false]);
    assert.ok(!error.message.includes("secret\""));
  }
  const range = await caught(() => sync.Adaptor.open(drivers, { timeout: -1 }));
  assert.ok(range instanceof RangeError && range instanceof api.InvalidError);
});

test("a raw call of a driver has the classes of the front door", { skip }, async () => {
  const lost = new Error("socket hang up");
  const driver = lab(() => { throw lost; });
  const front = await Adaptor.open({ edge: driver });
  const device = front.device("edge");
  const loaded = await caught(() => device.load({ keys: [device.key("ltm/pool", "/P/web")] }));
  const raw = await caught(() => driver.route("/mgmt/tm/sys/version").get());
  assert.equal(raw.constructor, loaded.constructor);
  assert.equal(raw.cause, lost);
  assert.equal((await caught(() => driver.route("/mgmt/none").get())).class, "invalid");
  await front.close();
});

test("the reason of a secret is in the code, and selects the class", async () => {
  const map = SecretMap.parse({ sources: { store: { kind: "file", allow: [{ application: "a", locations: ["*"] }] } } });
  const agent = new api.SecretAgent(map, { file: () => null });
  const token = new SecretToken("probe", { source: "store" });
  const refused = await caught(() => map.lookup("b", token));
  assert.ok(refused instanceof api.DeniedError && refused.code === "bigip.secret.not-allowed");
  const missing = await caught(() => agent.get("a", token));
  assert.ok(missing instanceof api.MissingInputError && missing.code === "bigip.secret.not-found");
});

test("an edit that fails at its read did not reach the device", { skip }, async () => {
  const lost = new Error("socket hang up");
  const shell = Connection.shellOverRest(Connection.exchange({ send: () => { throw lost; }, verifiesTls: true }));
  const error = await caught(() => new TmshDriver(shell).writer().edit("ltm pool", "/P/web", "apply", text => text));
  assert.equal(error.delivery, "not-sent");
  assert.equal(error.cause, lost);
});

test("a declared application that fails gives its outcome in detail", { skip }, async () => {
  const shop = description => new Declaration("/Common/shop", [{ kind: "tm:ltm:pool", properties: { name: "web", description } }]);
  const plan = Declaration.plan({ previous: shop("before"), desired: shop("after") });
  const error = await caught(() => plan.rehearse({ fault: "refuse" }));
  assert.ok(error.detail !== null && Object.isFrozen(error.detail), JSON.stringify(error));
});

test("the protocol gives a refusal as an error or as a reply", { skip }, async () => {
  const input = "min impossible of { /Common/tcp }";
  const error = await caught(() => invoke("monitor_policy", input));
  const reply = JSON.parse(respond(JSON.stringify({ version: 1, operation: "monitor_policy", input })));
  assert.deepEqual([reply.error.code, reply.error.class], [error.code, error.class]);
  assert.equal((await caught(() => respond({}))).code, "bigip.call.argument");
  assert.equal("invoke" in api, false);
});
