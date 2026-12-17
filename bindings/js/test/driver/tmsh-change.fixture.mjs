// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Sends the requests of bindings/tests/test_tmsh_change.py, in their order.

import assert from "node:assert/strict";
import {
  ArchiveDriver, BindingError, CustomRestDriver, RestDriver, SecretError, SecretToken, TmshError, createClient,
} from "../../index.mjs";

async function fails(call, type, text) {
  const error = await call().then(() => assert.fail("expected an error"), reason => reason);
  assert.ok(error instanceof type, `expected ${type.name}, got ${error.stack}`);
  assert.ok(error.message.includes(text) && !error.message.includes("hunter2"), error.message);
  return error;
}
async function refused(delivery, text, call) {
  const error = await fails(call, TmshError, text);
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

const settings = { host: "127.0.0.1", username: "reader", password: "fixture", verifyTLS: false,
  port: Number(process.env.BIGIP_REST_PORT) };
const adaptorOf = driver => createClient().adaptor({ authority: "fixture", driver });
const adaptor = adaptorOf(new RestDriver(settings));
const writer = adaptor.tmshWriter({ limitSeconds: 90 });
const read = async (query, source = adaptor) => source.tmsh(query);

const pool = { component: "ltm pool", name: "/Common/web" };
checkPool(adaptor.tmsh(pool));
adaptor.tmsh({ action: "show", component: "ltm pool", pattern: "/Common/w*", arguments: ["members"] });
adaptor.tmsh({ component: "ltm pool", folder: "/Common", withoutDefaults: true });
const help = adaptor.tmsh({ action: "help", component: "ltm pool" });
assert.equal(help.entries, null);
assert.equal(help.text, "done");
await fails(() => read({ component: "sys nothing", name: "a" }), BindingError, "01020036:3");
await fails(() => read({ component: "ltm pool", name: "all" }), BindingError, "more than one object");
checkPool(adaptor.tmsh(pool));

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

await refused("Answered", "01020036:3", () => writer.run({ verb: "save", component: "sys config" }));
await refused("MaybeDelivered", "not known", () => writer.run({ verb: "run", component: "util ping" }));
await refused("NotSent", "more than one object", () => writer.run({ verb: "delete", component: "ltm pool", name: "all" }));
await refused("NotSent", "no commands", () => writer.transaction([], "apply"));
await refused("NotSent", "only create, modify and delete", () => writer.transaction([{ verb: "reboot" }], "apply"));
await fails(() => writer.run({ verb: "delete", component: "ltm pool", name: undefined }), TypeError, "has no value");
await fails(() => writer.run({ verb: "reboot", slot: "1" }), TypeError, "has no field slot");
const password = { verb: "modify", component: "ltm monitor http", name: "p",
  arguments: ["password", new SecretToken("probe")] };
assert.equal((await fails(() => writer.run(password), SecretError, "resolver")).reason, "no_resolver");
const withSecrets = adaptorOf(new RestDriver({ ...settings, secrets: () => "sentinel-hunter2" })).tmshWriter();
await refused("NotSent", "Use SSH", () => withSecrets.run(password));
assert.throws(() => adaptorOf(new ArchiveDriver("bigip.conf")).tmshWriter(), TypeError);

const noBridge = createClient({ executable: "does-not-exist" }).adaptor({ authority: "a", driver: new RestDriver(settings) });
await refused("NotSent", "", () => noBridge.tmshWriter().run({ verb: "reboot" }));

// A driver of the user gets the same request. This one is offline after the first change.
if (process.env.BIGIP_NATIVE_TEST !== "0") {
  let isOffline = false;
  const answers = {
    "/mgmt/tm/sys/version": { entries: { version: { nestedStats: { entries: {
      Version: { description: "21.1.0.4" }, Build: { description: "0.0.3" } } } } } },
    "/mgmt/tm/cm/device": { items: [{ selfDevice: true, machineId: "lab" }] },
    "/mgmt/tm/util/bash": { kind: "tm:util:bash:runstate", command: "run",
      commandResult: "done\n__tcl_lsp_tmsh_status=ok\n" },
  };
  const own = adaptorOf(new CustomRestDriver(({ target, method }) => {
    if (isOffline && method === "POST") throw new Error("sentinel-hunter2");
    return { status: 200, headers: { "Content-Type": "application/json" }, body: JSON.stringify(answers[target]) };
  }));
  assert.equal((await own.tmsh({ action: "help", component: "ltm" })).text, "done");
  assert.equal(await own.tmshWriter().run({ verb: "save", component: "sys config" }), "done");
  isOffline = true;
  const lost = await refused("MaybeDelivered", "not known", () => own.tmshWriter().run({ verb: "reboot" }));
  assert.equal(lost.cause.message, "sentinel-hunter2");
}
