// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Sends the requests of bindings/tests/test_tmsh_change.py, in their order.

import assert from "node:assert/strict";
import { BigipError, Connection, InternalError, SecretToken, TmshDriver } from "bigip-control";
import { openEnvelope } from "../../dist/adaptor/call.mjs";

async function fails(call, type, text) {
  const error = await call().then(() => assert.fail("expected an error"), reason => reason);
  assert.ok(error instanceof type, `expected ${type.name}, got ${error.stack}`);
  assert.ok(error.message.includes(text) && !error.message.includes("hunter2"), error.message);
  return error;
}
async function refused(delivery, text, call) {
  const error = await fails(call, BigipError, text);
  assert.equal(error.delivery, delivery);
  return error;
}

function checkPool(output) {
  assert.deepEqual(output.warnings, ["ltm/pool is deprecated"]);
  assert.deepEqual(output.options, ["all-properties"]);
  const [entry] = output.entries;
  assert.equal(entry.header, "ltm pool web");
  assert.equal(entry.name, "/Common/web");
  assert.deepEqual(entry.settings, [["load-balancing-mode", "round-robin"], ["members", "none"]]);
}

const https = Connection.https(`127.0.0.1:${process.env.BIGIP_REST_PORT}`, "reader", { verifyTls: false });
const driver = new TmshDriver(Connection.shellOverRest(https));
const settings = { credentials: () => "fixture" };
const writer = driver.writer({ limitMs: 90_000, ...settings });
const read = query => driver.read(query, settings);

const pool = { component: "ltm pool", name: "/Common/web" };
checkPool(await read(pool));
await read({ action: "show", component: "ltm pool", pattern: "/Common/w*", arguments: ["members"] });
await read({ component: "ltm pool", folder: "/Common", withoutDefaults: true });
const help = await read({ action: "help", component: "ltm pool" });
assert.equal(help.entries, null);
assert.equal(help.text, "done");
await fails(() => read({ component: "sys nothing", name: "a" }), BigipError, "01020036:3");
await fails(() => read({ component: "ltm pool", name: "all" }), BigipError, "more than one object");
checkPool(await read(pool));

for (const verb of ["cp", "create", "delete", "generate", "install", "load", "modify", "mv", "publish", "reset-stats",
  "restart", "revoke", "run", "save", "send-mail", "start", "stop", "uninstall"]) {
  assert.equal(await writer.run({ verb, component: "ltm pool", name: "a" }), "done");
}
await writer.run({ verb: "reboot" });
await writer.run({ verb: "shutdown" });
await writer.run({ verb: "save-to-file", query: { action: "show", component: "sys connection" }, file: "connections" });
await writer.run({ verb: "delete", component: "ltm pool", pattern: "/Common/w*" });
const members = { verb: "modify", component: "ltm pool", name: "/Common/web",
  arguments: ["members", "add", ["192.0.2.1:80", ["description", "two words"]]] };
await writer.run(members);
await writer.transaction([members], "validate");
await writer.transaction([members], "apply");
const stanza = "ltm data-group internal /Common/a {\n    type string\n}\n";
await writer.merge(stanza, "apply");
await writer.merge(stanza, "validate");
assert.equal(await writer.edit("ltm pool", "/Common/web", "apply", text => text), false);
assert.equal(await writer.edit("ltm pool", "/Common/web", "apply", async text => `${text}# edited\n`), true);

await refused("answered", "01020036:3", () => writer.run({ verb: "save", component: "sys config" }));
await refused("maybe-delivered", "not known", () => writer.run({ verb: "run", component: "util ping" }));
await refused("not-sent", "more than one object", () => writer.run({ verb: "delete", component: "ltm pool", name: "all" }));
await refused("not-sent", "no commands", () => writer.transaction([], "apply"));
await refused("not-sent", "only create, modify and delete", () => writer.transaction([{ verb: "reboot" }], "apply"));
await fails(() => writer.run({ verb: "delete", component: "ltm pool", name: undefined }), TypeError, "has no value");
await fails(() => writer.run({ verb: "reboot", slot: "1" }), TypeError, "has no field slot");
const password = { verb: "modify", component: "ltm monitor http", name: "p",
  arguments: ["password", new SecretToken("probe")] };
assert.equal((await fails(() => writer.run(password), BigipError, "resolver")).code, "bigip.secret.no-resolver");
const withSecrets = driver.writer({ ...settings, secrets: () => "sentinel-hunter2" });
await refused("not-sent", "Use SSH", () => withSecrets.run(password));
assert.throws(() => driver.writer({ limitMs: 0 }), RangeError);

const reason = new Error("the program does not wait");
const asked = new AbortController();
const waiting = { credentials: () => { asked.abort(reason); return new Promise(() => {}); } };
assert.equal(await driver.read(pool, { ...waiting, signal: asked.signal }).catch(error => error), reason);

// An exchange of the program gets the same request. This one is offline after the first change.
let isOffline = false;
const answers = {
  "/mgmt/tm/sys/version": { entries: { version: { nestedStats: { entries: {
    Version: { description: "21.1.0.4" }, Build: { description: "0.0.3" } } } } } },
  "/mgmt/tm/cm/device": { items: [{ selfDevice: true, machineId: "lab" }] },
  "/mgmt/tm/util/bash": { kind: "tm:util:bash:runstate", command: "run",
    commandResult: "done\n__bigip_shell_status=0\n" },
};
const own = new TmshDriver(Connection.shellOverRest(Connection.exchange(({ target, method }) => {
  if (isOffline && method === "POST") throw new Error("sentinel-hunter2");
  return { status: 200, headers: { "Content-Type": "application/json" }, body: JSON.stringify(answers[target]) };
})));
assert.equal((await own.read({ action: "help", component: "ltm" })).text, "done");
assert.equal(await own.writer().run({ verb: "save", component: "sys config" }), "done");
isOffline = true;
const lost = await refused("maybe-delivered", "not known", () => own.writer().run({ verb: "reboot" }));
assert.equal(lost.cause.message, "sentinel-hunter2");

// A failure without a known delivery is in doubt.
const opened = reply => {
  try {
    return openEnvelope(JSON.stringify(reply), undefined, "maybe-delivered");
  } catch (error) {
    return error;
  }
};
const failure = fields =>
  opened({ version: 1, error: { class: "internal", code: "bigip.c.panic", message: "fault", ...fields } }).delivery;
assert.deepEqual([{}, { delivery: "maybe-delivered" }, { delivery: "not-sent" }, { delivery: "answered" }].map(failure),
  ["maybe-delivered", "maybe-delivered", "not-sent", "answered"]);
const wrong = opened({ version: 2 });
assert.ok(wrong instanceof InternalError);
assert.equal(wrong.delivery, "maybe-delivered");
