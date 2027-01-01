// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Each entry of the package operates in a program that imports only that entry, with `import` and `require()`.

import test from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { readFileSync } from "node:fs";
import { promisify } from "node:util";
import { skip } from "./lab.mjs";

// A call can be refused, if the library refuses it.
const CALLS = {
  ".": 'api.FixtureDevice.withPool("/P/x", [])',
  "./transport": 'new api.RestDriver(api.Connection.https("invalid.example", "reader")).route("/mgmt/tm/ltm/pool")',
  "./driver": 'api.Route.requestTarget("/mgmt/tm/ltm/pool")',
  "./model": 'api.Endpoint.parse("/P/10.0.0.1:80")',
  "./document": "new api.DeviceLink()",
  "./adaptor": 'api.FixtureDevice.withPool("/P/x", [])',
  "./workload": "api.defineWorkload({})",
  "./application": "api.planRelease({ topology: { sites: [] } })",
  "./estate": "api.estateSecrets({ sites: [] })",
  "./secret": 'api.SecretMap.parse("")',
  "./profile": "api.replay({}, {})",
  "./protocol": 'api.invoke("monitor_policy", "/Common/tcp")',
  "./sync": 'api.FixtureDevice.withPool("/P/x", [])',
};
const { exports } = JSON.parse(readFileSync(new URL("../../package.json", import.meta.url), "utf8"));
const run = promisify(execFile);
const cwd = import.meta.dirname;

test("each entry has a call here", () => {
  const entries = Object.keys(exports).filter(key => !/^\.\/(model|document)\//.test(key) && key !== "./baseline");
  assert.deepEqual(entries.sort(), Object.keys(CALLS).sort());
});

for (const [entry, call] of Object.entries(CALLS)) {
  test(`a program can use ${entry} alone`, { skip }, async () => {
    const name = `bigip-control${entry.slice(1)}`;
    const body = `try { ${call}; } catch (error) { if (!error.code?.startsWith("bigip.") || error.code === "bigip.call.no-native") throw error; }`;
    await run(process.execPath, ["--input-type=module", "--eval", `import * as api from "${name}"; ${body}`], { cwd });
    await run(process.execPath, ["--input-type=commonjs", "--eval", `const api = require("${name}"); ${body}`], { cwd });
  });
}


test("the native protocol and adaptor work with child processes disabled", { skip }, async () => {
  const program = `
    import childProcess from "node:child_process";
    import { syncBuiltinESMExports } from "node:module";
    import assert from "node:assert/strict";
    for (const method of ["exec", "execFile", "execSync", "execFileSync", "fork", "spawn", "spawnSync"]) {
      childProcess[method] = () => { throw new Error("SDK attempted a child process"); };
    }
    syncBuiltinESMExports();
    const { invoke } = await import("bigip-control/protocol");
    const { Connection, RestDriver, Adaptor, FixtureDevice } = await import("bigip-control");
    const { Adaptor: SyncAdaptor } = await import("bigip-control/sync");
    const { ListDriver } = await import("bigip-control/driver");
    assert.ok(invoke("monitor_policy", "/Common/tcp"));
    const wire = FixtureDevice.withPool("/P/pool", [["/P/web:80", 2]]);
    const driver = new ListDriver([new RestDriver(Connection.fixture(wire))], "ordered");
    for (const Entry of [Adaptor, SyncAdaptor]) {
      const adaptor = await Entry.open({ east: driver });
      const device = adaptor.device("east");
      const key = device.key("ltm/pool", "/P/pool");
      const view = await device.load({ keys: [key] });
      assert.equal(view.size, 1);
      assert.equal(view.observation(key).presence, "present");
      await adaptor.close();
    }
    assert.equal(wire.commits, 0);
  `;
  await run(process.execPath, ["--input-type=module", "--eval", program], { cwd });
});
