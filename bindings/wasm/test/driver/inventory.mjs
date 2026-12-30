// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl] = process.argv.slice(2);
const wasm = await import(moduleUrl);
const { readProjectedInventory, isBigipError } = await import(browserUrl);
wasm.initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

const versionPath = "/mgmt/tm/sys/version";
const memberPath = "/mgmt/tm/cm/device";
const pagePath = "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
  + "&%24filter=partition%20eq%20Common&%24top=1&%24skip=";

const version = JSON.stringify({ entries: { v: { nestedStats: { entries: {
  Version: { description: "21.1.0.4" }, Build: { description: "0.0.3" },
} } } } });
const member = '{"items":[{"selfDevice":true,"machineId":"fixture"}]}';
const page = (name, interval, next = "") => '{"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":2,'
  + `"items":[{"fullPath":"/Common/${name}","generation":9007199254740993,"interval":${interval},"name":"${name}","partition":"Common","extra":"unselected"}]`
  + next + "}";

const selection = { authority: "site", kind: "ltm/monitor/http", partition: "Common",
  fields: ["interval"], pageSize: 1, maxRows: 2 };
const appliance = { member: "machineId:fixture", version: "21.1.0.4", build: "0.0.3" };
const fixture = [
  [versionPath, version],
  [memberPath, member],
  [pagePath + "0", page("first", 5, ',"nextLink":"https://unexpected.invalid/redirect"')],
  [pagePath + "1", page("second", 9)],
  [versionPath, version],
  [memberPath, member],
];

const run = async (replies, request = selection, options = {}) => {
  let index = 0;
  try {
    return await readProjectedInventory(request, {
      module: wasm, appliance, ...options,
      exchange: async (path, signal) => {
        assert.equal(signal, options.signal);
        const [expected, body, status] = replies[index++];
        assert.equal(path, expected);
        if (typeof body === "function") return body();
        return new Response(body, { status: status ?? 200 });
      },
    });
  } finally {
    assert.equal(index, replies.length);
  }
};

const matches = code => error => isBigipError(error) && error.code === code;
const result = await run(fixture);
assert.equal(result.authority, "site");
assert.equal(result.member, appliance.member);
assert.equal(result.version, appliance.version);
assert.equal(result.build, appliance.build);
assert.ok(result.readAtMilliseconds > 0);
assert.deepEqual(result.observations.map(row => row.key.name), ["/Common/first", "/Common/second"]);
assert.equal(result.observations[0].revision, 9007199254740993n);
assert.deepEqual(result.observations[0].field("interval").value, { type: "integer", value: 5n });
assert.equal(result.observations[0].field("extra").state, "unread");
assert.ok(Object.isFrozen(result.observations));

await assert.rejects(run([[versionPath, version.replace("21.1.0.4", "21.1.0.1")]]),
  matches("bigip.device.identity-changed"));
await assert.rejects(run([...fixture.slice(0, -1), [memberPath, member.replace("fixture", "another")]]),
  matches("bigip.device.identity-changed"));
await assert.rejects(run([...fixture.slice(0, 3), [pagePath + "1", page("first", 9)]]),
  matches("bigip.inventory.reply"));
await assert.rejects(run(fixture.slice(0, 3), { ...selection, maxRows: 1 }),
  matches("bigip.inventory.budget"));
await assert.rejects(run([[versionPath, "denied", 403]]),
  error => matches("bigip.rest.reply")(error) && error.class === "denied");
await assert.rejects(run([[versionPath, () => new Response(new Uint8Array(16 * 1024 * 1024 + 1))]]),
  matches("bigip.inventory.budget"));

const abort = new AbortController();
await assert.rejects(run([[versionPath, () => { abort.abort(); return new Response(version); }]],
  selection, { signal: abort.signal }), { name: "AbortError" });
console.log("Browser inventory verified two pages, exact generations, identity brackets and refusal boundaries.");
