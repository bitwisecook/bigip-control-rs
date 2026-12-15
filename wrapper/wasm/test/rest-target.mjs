// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl, cataloguePath] = process.argv.slice(2);
const { initSync, invoke } = await import(moduleUrl);
const { createBrowserClient } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

const client = createBrowserClient(invoke);
const template = "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}";
const keys = ["/Common/app/pool", "/Common/2001:db8::1%7.443"];
const query = { name: "a & b", $select: "fullPath,generation" };
assert.equal(client.restRequestTarget(template, keys, query),
  "/mgmt/tm/ltm/pool/~Common~app~pool/members/~Common~2001%3Adb8%3A%3A1%257.443?%24select=fullPath%2Cgeneration&name=a%20%26%20b");
assert.throws(() => client.restRequestTarget(template, ["/Common/../pool", keys[1]]), /invalid BIG-IP route argument/);
assert.throws(() => client.restRequestTarget("/mgmt/tm/unknown"), /route is not in the v21 catalogue/);

const { routes } = JSON.parse(readFileSync(cataloguePath, "utf8"));
for (const { path } of routes) {
  const parameters = [];
  const expected = path.split("/").map(segment => {
    if (!segment.startsWith("{") && !segment.startsWith("<")) return segment;
    const index = parameters.length;
    parameters.push(`/Tenant/Apps/object-${index}-é%7:443`);
    return `~Tenant~Apps~object-${index}-%C3%A9%257%3A443`;
  }).join("/");
  assert.equal(client.restRequestTarget(path, parameters), expected, path);
}
assert.equal(client.driverCapabilities.rest, "native-host-required");
assert.equal("rest" in client, false);
console.log(`Browser WebAssembly bound ${routes.length} catalogue routes offline`);
