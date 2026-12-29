// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [moduleUrl, browserUrl] = process.argv.slice(2);
const { initSync, lookupConnections, persistenceCount } = await import(moduleUrl);
const { BrowserRestDriver, driverCapabilities } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

const origin = "https://management.example:9443";
const device = { member: "machineId:lab", version: "21.1.0.4", build: "0.0.5" };
const version = "/mgmt/tm/sys/version";
const member = "/mgmt/tm/cm/device";
const bash = "/mgmt/tm/util/bash";
const observed = [version, member, bash, version, member];
const cases = [
  [{ by: "client", ip: "192.0.2.10", routeDomain: 0 }, "client-addr 192.0.2.10%0"],
  [{ by: "node", ip: "2001:db8::1" }, "node-addr 2001:db8::1"],
  [{ by: "poolMember", pool: "/Tenant/App/web", ip: "2001:db8::1", routeDomain: 12, port: 8443 },
    "pool /Tenant/App/web node-addr 2001:db8::1%12 node-port 8443"],
];
const canary = "opaque-persistence-cookie-fixture";
const title = "Sys::Persistent Connections";
const opts = { token: "fixture-token" };
const scratch = mkdtempSync(join(tmpdir(), "bigip-wasm-persistence-"));

try {
  // Exercise the real generated program, with no network or native device.
  writeFileSync(join(scratch, "timeout"), `#!/bin/sh
[ "$1" = -k ] && [ "$2" = 2 ] && [ "$3" = 10 ] || exit 33
shift 3
exec "$@"
`, { mode: 0o700 });
  writeFileSync(join(scratch, "tmsh"), `#!/bin/sh
[ "$#" = 3 ] && [ "$1" = -q ] && [ "$2" = -c ] && [ "$3" = "$EXPECTED" ] || exit 34
printf '%s' "$FIXTURE"
if [ -n "$DIAGNOSTIC" ]; then printf '%s\\n' "$DIAGNOSTIC" >&2; fi
exit "$STATUS"
`, { mode: 0o700 });

  let scenario = "match";
  let scope;
  let records = 0;
  let signal;
  const calls = [];
  let runs = 0;
  globalThis.fetch = async (target, options) => {
    assert.equal(target.origin, origin);
    assert.equal(options.headers.get("X-F5-Auth-Token"), opts.token);
    assert.equal(options.credentials, "omit");
    assert.equal(options.redirect, "error");
    assert.equal(options.cache, "no-store");
    assert.equal(options.signal, signal ?? null);
    calls.push(target.pathname);
    let status = 200;
    let body;
    if (target.pathname === bash) {
      assert.equal(options.method, "POST");
      assert.equal(options.headers.get("Content-Type"), "application/json");
      const request = JSON.parse(options.body);
      assert.equal(request.command, "run");
      assert.equal(Object.keys(request).length, 2);
      assert.match(request.utilCmdArgs, /^-c "[\s\S]+"$/);
      const program = request.utilCmdArgs.slice(4, -1).replace(/\\([\\"])/g, "$1");
      assert.ok(!program.includes(canary));
      let fixture = `${title}\n${records ? canary + "\n" : ""}Total records returned: ${records}\n`;
      if (scenario === "truncated") fixture = `${title}\n${canary}\nTotal records returned: 2\n`;
      if (scenario === "oversized") fixture = `${title}\n${canary.repeat(3000)}\nTotal records returned: 1\n`;
      runs++;
      const output = execFileSync("/bin/bash", ["--noprofile", "--norc", "-c", program], {
        encoding: "utf8",
        env: {
          BASH_ENV: "/dev/null",
          PATH: `${scratch}:/usr/bin:/bin`,
          EXPECTED: `cd / ; show ltm persistence persist-records ${scope}`,
          FIXTURE: fixture,
          DIAGNOSTIC: scenario === "diagnostic" ? canary : "",
          STATUS: scenario === "native-refusal" ? "1" : "0",
        },
      });
      assert.ok(!output.includes(canary));
      body = { kind: "tm:util:bash:runstate", commandResult: output };
      if (scenario === "foreign-kind") body.kind = "unexpected";
      if (scenario === "missing-status") body.commandResult = "bigip-persistence-count-v1: 0\n";
      if (scenario === "http-refusal") {
        status = 403;
        body = { message: canary };
      }
      if (scenario === "oversized-http") body = { extra: "x".repeat(16384) };
    } else {
      assert.equal(options.method, "GET");
      assert.equal(options.body, undefined);
      if (target.pathname === version) {
        body = { entries: { v: { nestedStats: { entries: {
          Version: { description: device.version }, Build: { description: device.build },
        } } } } };
      } else {
        assert.equal(target.pathname, member);
        const changed = scenario === "changed" && calls.length === 5 || scenario === "wrong-member";
        body = { items: [{ selfDevice: true, machineId: changed ? "other" : "lab" }] };
      }
    }
    const response = new Response(JSON.stringify(body), { status });
    Object.defineProperty(response, "url", { value: target.href });
    return response;
  };

  const driver = new BrowserRestDriver(origin, device, lookupConnections, persistenceCount);
  assert.equal(driverCapabilities.persistenceCount, "read-only");
  for (const [query, selector] of cases) {
    calls.length = 0;
    scope = selector;
    const count = await driver.persistenceCount(query, opts);
    assert.deepEqual(calls, observed);
    assert.deepEqual(count.query, query);
    assert.deepEqual(count.device, device);
    assert.equal(count.records, BigInt(records));
    assert.ok(Object.isFrozen(count) && Object.isFrozen(count.query));
    assert.ok(Math.abs(Date.now() - count.readStartedAt.secondsSinceEpoch * 1000) < 10_000);
    records = 1;
  }
  assert.equal(runs, 3);

  const [query, selector] = cases[0];
  scope = selector;
  for (const [mode, code, count] of [
    ["truncated", "bigip.persistence.reply", 3],
    ["oversized", "bigip.persistence.reply", 3],
    ["oversized-http", "bigip.protocol.too-large", 3],
    ["diagnostic", "bigip.persistence.reply", 3],
    ["native-refusal", "bigip.persistence.reply", 3],
    ["foreign-kind", "bigip.persistence.reply", 3],
    ["missing-status", "bigip.persistence.reply", 3],
    ["http-refusal", "bigip.rest.403", 3],
    ["changed", "bigip.device.identity-changed", 5],
    ["wrong-member", "bigip.device.identity-changed", 2],
  ]) {
    scenario = mode;
    calls.length = 0;
    await assert.rejects(driver.persistenceCount(query, opts), error => {
      assert.equal(error.code, code);
      assert.ok(!JSON.stringify(error).includes(canary) && !error.message.includes(canary));
      return true;
    });
    assert.deepEqual(calls, observed.slice(0, count));
  }
  calls.length = 0;
  await assert.rejects(driver.persistenceCount({ ...cases[2][0], pool: "../invalid" }, opts));
  await assert.rejects(driver.persistenceCount({ ...cases[2][0], pool: "/Common/" + "p".repeat(16384) }, opts));
  const connectionOnly = new BrowserRestDriver(origin, device, lookupConnections);
  await assert.rejects(connectionOnly.persistenceCount(query, opts), { code: "bigip.wasm.persistence" });
  const foreign = new BrowserRestDriver(origin, device, lookupConnections,
    async (_device, _query, send) => send("https://foreign.example/mgmt/tm/util/bash", "{}"));
  await assert.rejects(foreign.persistenceCount(query, opts));
  signal = AbortSignal.abort(new Error("cancelled before lookup"));
  await assert.rejects(driver.persistenceCount(query, { ...opts, signal }), error => error === signal.reason);
  assert.deepEqual(calls, []);
  console.log("Installed Wasm verified scoped persistence counts and withheld native rows and diagnostics");
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
