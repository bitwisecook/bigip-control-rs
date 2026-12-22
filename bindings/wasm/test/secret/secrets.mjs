// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl, exampleUrl, estatePath] = process.argv.slice(2);
const { initSync, invoke } = await import(moduleUrl);
const browser = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });
const { explainSecrets } = await import(exampleUrl);

const { EstateFixture, SecretError, SecretMap, SecretToken } = browser;
const toml = `
[sources.vault-prod]
kind = "vault"
allow = [{ application = "checkout", locations = ["kv/shop/*"] }]
[secrets.checkout-probe]
source = "vault-prod"
secret = "kv/shop/probe#password"
`;
const { manifest, observed } = JSON.parse(readFileSync(estatePath, "utf8"));
const virtual = manifest.objects.find(object => object.id.kind === "ltm/virtual");
virtual.desired.probes = [
  { password: new SecretToken("checkout-probe") },
  { password: new SecretToken("kv/bank/api", { source: "vault-prod" }) },
];
const plan = JSON.parse(JSON.stringify(manifest));
assert.deepEqual((await explainSecrets(plan, { east: toml })).sort((left, right) => (left.secret < right.secret ? -1 : 1)), [
  { authority: "east", secret: "checkout-probe", source: "vault-prod", location: "kv/shop/probe#password" },
  { authority: "east", secret: "kv/bank/api in vault-prod",
    problem: "the application checkout is not permitted to use kv/bank/api in vault-prod" },
]);
assert.equal((await explainSecrets(plan, {})).filter(row => row.problem).length, 2);

const map = SecretMap.parse(toml);
assert.throws(() => map.lookup("bank", new SecretToken("checkout-probe")),
  error => error instanceof SecretError && error.reason === "not_allowed");
assert.equal(new EstateFixture(plan, { observed }).check().ready, true);
assert.equal(new EstateFixture(plan, { observed, agents: { east: map } }).check().ready, false);
assert.throws(() => SecretMap.parse("token = sentinel-hunter2"),
  error => error.code === "bigip.protocol.invalid-request" && !error.message.includes("sentinel"));

// A page is not a safe place for a secret, so the package has only the tokens, the map and the names that a plan needs.
assert.deepEqual(Object.keys(browser).filter(name => /secret|resolver/i.test(name)).sort(), ["SecretError", "SecretMap", "SecretToken", "estateSecrets"]);
const write = { driver: {}, target: {}, token: { secret: "checkout-probe" }, value: "sentinel-hunter2" };
const answer = invoke(JSON.stringify({ version: 1, operation: "secret_write", input: write }));
const rejected = JSON.parse(answer).error;
assert.equal(rejected.code, "bigip.protocol.operation");
assert.equal(rejected.class, "unsupported");
assert.ok(!answer.includes("sentinel"));
console.log("Browser WebAssembly found the sources of the secrets offline");
