// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { inspect } from "node:util";
import {
  ArchiveDriver, ArgumentSecretResolver, BindingError, ChainSecretResolver, DotEnvSecretResolver, EnvSecretResolver,
  KeyValueSecretResolver, ManagementClient, RestDriver, SecretAgent, SecretError, SecretToken, SecretValue,
  TmshDriver, createClient, resolveSecret,
} from "../../index.mjs";

const bridge = process.env.BIGIP_TEST_BRIDGE;
const client = createClient({ executable: bridge });
const root = new URL("../../../../", import.meta.url);
const fixture = path => JSON.parse(readFileSync(new URL(path, root), "utf8"));

function manifest(topology) {
  return {
    ...topology, sites: topology.sites.map(({ name, listener, dns_member: dnsMember }) => ({ name, listener, dnsMember })),
  };
}

const secret = "sentinel-hunter2";
const secretMap = `
[sources.vault-prod]
kind = "vault"
address = "https://vault.shop.example:8200"
allow = [{ application = "checkout", locations = ["kv/shop/*"] }]
[secrets.checkout-probe]
source = "vault-prod"
secret = "kv/shop/probe#password"
version = "3"
`;
const probe = new SecretToken("checkout-probe");
const refusal = reason => error =>
  error instanceof SecretError && error.reason === reason && !error.message.includes(secret);

test("a secret token is a part of a plan, and its value is hidden", () => {
  const located = new SecretToken("kv/shop/probe", { source: "vault-prod", version: "12" });
  assert.equal(String(located), "kv/shop/probe in vault-prod version 12");
  assert.equal(JSON.stringify([probe, located]),
    '[{"secret":"checkout-probe"},{"secret":"kv/shop/probe","source":"vault-prod","version":"12"}]');

  const bytes = new TextEncoder().encode(secret);
  for (const value of [new SecretValue(secret), new SecretValue(bytes)]) {
    assert.equal(value.reveal(), secret);
    for (const text of [String(value), inspect(value, { showHidden: true }), inspect({ value }, { depth: 9 })]) {
      assert.ok(!text.includes(secret) && !text.includes("115, 101"), text);
    }
    assert.throws(() => JSON.stringify({ value }), TypeError);
    value[Symbol.dispose ?? Symbol.for("Symbol.dispose")]();
    assert.equal(value.reveal(), "");
  }
  assert.ok(bytes.every(byte => byte === 0));
  assert.equal(new SecretValue("\ufeffsecret").reveal(), "\ufeffsecret");
  for (const wrong of [undefined, 5, "half \ud83d"]) assert.throws(() => new SecretValue(wrong), TypeError);
});

test("a secret map finds a source and does not repeat its text in an error", { skip: !bridge }, () => {
  const map = client.secretMap(secretMap);
  assert.deepEqual([...map.sources], [["vault-prod", "vault"]]);
  assert.deepEqual(map.names, ["checkout-probe"]);
  assert.deepEqual(client.secretMap(map.toJSON()).toJSON(), map.toJSON());
  assert.deepEqual(map.lookup("checkout", probe), {
    source: "vault-prod", kind: "vault", settings: { address: "https://vault.shop.example:8200" },
    location: "kv/shop/probe#password", version: "3", application: "checkout",
  });
  assert.equal(map.lookup("checkout", new SecretToken("kv/shop/a", { source: "vault-prod" })).version, null);
  assert.throws(() => map.lookup("bank", probe), refusal("not_allowed"));
  assert.throws(() => map.lookup("checkout", new SecretToken("other")), refusal("unknown_secret"));
  assert.throws(() => map.lookup("checkout", new SecretToken(`${secret}!`)), refusal("invalid_token"));
  assert.throws(() => map.lookup("checkout", secret), TypeError);
  for (const text of [`token = ${secret}`, `${secretMap}password = "${secret}"`, { sources: secret }]) {
    assert.throws(() => client.secretMap(text), error => error.code === "invalid_request" && !error.message.includes(secret));
  }
});

test("an agent gets a secret from the resolver for its source", { skip: !bridge }, async () => {
  const map = client.secretMap(secretMap);
  const agent = resolver => new SecretAgent(map, { vault: resolver });
  await agent(() => secret).check("checkout", probe);
  await assert.rejects(new SecretAgent(map, {}).get("checkout", probe), refusal("no_resolver"));
  await assert.rejects(agent(() => undefined).get("checkout", probe), refusal("not_found"));
  await assert.rejects(agent(() => secret).get("checkout", new SecretToken("two words")), refusal("invalid_token"));

  const shop = agent({ resolve: async ({ location, version }) => `${location} ${version}` }).forApplication("checkout");
  assert.equal((await resolveSecret(shop, probe)).reveal(), "kv/shop/probe#password 3");
  const newer = new SecretToken("kv/shop/other", { source: "vault-prod", version: "4" });
  assert.equal((await resolveSecret(shop, newer)).reveal(), "kv/shop/other 4");
  await assert.rejects(resolveSecret(agent(() => secret).forApplication("bank"), probe), refusal("not_allowed"));
});

test("a chain asks the next resolver only if the source of an agent does not have the secret", { skip: !bridge }, async () => {
  const map = client.secretMap(secretMap);
  const chain = (resolvers, application = "checkout") =>
    new ChainSecretResolver(new SecretAgent(map, resolvers).forApplication(application), () => "last");
  const absent = { vault: () => null };
  assert.equal((await resolveSecret(chain(absent), probe)).reveal(), "last");
  await assert.rejects(resolveSecret(new SecretAgent(map, absent).forApplication("checkout"), probe), refusal("not_found"));
  await assert.rejects(new SecretAgent(map, absent).check("checkout", probe), refusal("not_found"));
  for (const [resolver, token, reason] of [
    [chain(absent), new SecretToken("other"), "unknown_secret"], [chain(absent, "bank"), probe, "not_allowed"],
    [chain({}), probe, "no_resolver"], [chain({ vault: () => "" }), probe, "invalid_value"],
    [chain({ vault: () => { throw new Error(secret); } }), probe, "resolver_failed"],
  ]) {
    await assert.rejects(resolveSecret(resolver, token), refusal(reason));
  }
});

test("a resolver is an object or a function, and each failure has a reason", async () => {
  const token = new SecretToken("kv/shop/a", { source: "vault", version: "2" });
  const lookups = [];
  for (const answer of [secret, Buffer.from(secret), new SecretValue(secret), Promise.resolve(secret)]) {
    const resolve = lookup => { lookups.push(lookup); return answer; };
    assert.equal((await resolveSecret(resolve, token)).reveal(), secret);
    assert.equal((await resolveSecret({ resolve }, probe)).reveal(), secret);
  }
  assert.deepEqual(lookups.slice(0, 2), [
    { location: "kv/shop/a", source: "vault", version: "2", kind: "", settings: {}, application: "" },
    { location: "checkout-probe", source: "", version: null, kind: "", settings: {}, application: "" },
  ]);
  for (const [answer, reason] of [
    [undefined, "not_found"], [null, "not_found"], [5, "resolver_failed"], ["", "invalid_value"],
    [`$M$ab$${secret}`, "invalid_value"], [Uint8Array.of(0x73, 0xff), "invalid_value"],
  ]) {
    await assert.rejects(resolveSecret(() => answer, probe), refusal(reason));
  }
  await assert.rejects(resolveSecret(null, probe), refusal("no_resolver"));
  await assert.rejects(resolveSecret(() => secret, secret), error => error instanceof TypeError && !error.message.includes(secret));
  const cause = new Error(secret);
  for (const resolve of [() => { throw cause; }, () => Promise.reject(cause)]) {
    await assert.rejects(resolveSecret({ resolve }, probe), error => refusal("resolver_failed")(error) && error.cause === cause);
  }
});

const expected = fixture("fixtures/secrets/expected.json");
const secretFile = name => new URL(`fixtures/secrets/${name}`, root);
const lookup = location => ({ location, source: "", version: null, kind: "", settings: {}, application: "" });
async function assertFinds(resolver, values) {
  for (const [location, value] of Object.entries(values)) {
    assert.equal((await resolver.resolve(lookup(location))) ?? null, value, location);
  }
}

test("a file gives each name its value, and an error has the line and not its text", async () => {
  await assertFinds(new DotEnvSecretResolver(secretFile("example.env")), expected["example.env"]);
  await assertFinds(new KeyValueSecretResolver(fileURLToPath(secretFile("example.properties"))), expected["example.properties"]);
  await assertFinds(new DotEnvSecretResolver(secretFile("example.env"), "KV_"), { "shop-api-key": "sentinel-path" });
  for (const [name, place] of Object.entries(expected.failures)) {
    const Resolver = name.endsWith(".env") ? DotEnvSecretResolver : KeyValueSecretResolver;
    await assert.rejects(new Resolver(secretFile(name)).resolve(lookup("good")), error =>
      error.message.startsWith(`${place} `) && !error.message.includes("sentinel"));
  }
});

test("a .env file has the same spaces and characters as in the other languages", async () => {
  const folder = mkdtempSync(join(tmpdir(), "bigip-secrets-"));
  const path = join(folder, ".env");
  const directory = process.cwd();
  try {
    writeFileSync(path, "A__B=\u0085﻿ one﻿\u0085\r\nC=\"two \\\u{1f511}\" # comment \nD=a\u0085#b\n");
    process.chdir(folder);
    await assertFinds(new DotEnvSecretResolver(), {
      "a_\u{1f511}b": "﻿ one﻿", "a\u{1f511}b": null, c: "two \\\u{1f511}", d: "a",
    });
    writeFileSync(path, Buffer.from("A=sentinel\xff", "latin1"));
    await assert.rejects(resolveSecret(new DotEnvSecretResolver(), new SecretToken("a")), refusal("resolver_failed"));
  } finally {
    process.chdir(directory);
    rmSync(folder, { recursive: true });
  }
});

test("the environment uses capital letters, and these resolvers refuse a version", async () => {
  for (const [location, variable] of Object.entries(expected.environment)) {
    process.env[variable] = secret;
    process.env[`BIGIP_${variable}`] = "prefixed";
    try {
      await assertFinds(new EnvSecretResolver(), { [location]: secret });
      await assertFinds(new EnvSecretResolver("BIGIP_"), { [location]: "prefixed" });
    } finally {
      delete process.env[variable];
      delete process.env[`BIGIP_${variable}`];
    }
    await assertFinds(new EnvSecretResolver(), { [location]: null });
  }
  for (const resolver of [
    new EnvSecretResolver(), new DotEnvSecretResolver(secretFile("example.env")),
    new KeyValueSecretResolver(secretFile("example.properties")), new ArgumentSecretResolver([]),
  ]) {
    await assert.rejects(resolveSecret(resolver, new SecretToken("twice", { version: "2" })), refusal("resolver_failed"));
  }
});

test("arguments give the last value for a name", async () => {
  const { given, expected: values, refused } = expected.arguments;
  await assertFinds(new ArgumentSecretResolver(given), values);
  const { argv } = process;
  process.argv = [...argv.slice(0, 2), ...given];
  try {
    await assertFinds(new ArgumentSecretResolver(), values);
  } finally {
    process.argv = argv;
  }
  for (const args of refused) {
    assert.throws(() => new ArgumentSecretResolver(args), error =>
      error instanceof TypeError && !error.message.includes("sentinel"));
  }
});

test("a chain stops at the first value or failure", async () => {
  const pairs = new KeyValueSecretResolver(secretFile("example.properties"));
  const chain = new ChainSecretResolver(pairs, () => undefined, () => "last");
  await assertFinds(chain, { equals: "sentinel=one=two", absent: "last", empty: "" });
  await assertFinds(new ChainSecretResolver(), { absent: null });
  const broken = new ChainSecretResolver(new KeyValueSecretResolver(secretFile("no-name.properties")), () => "last");
  await assert.rejects(resolveSecret(broken, new SecretToken("absent")), refusal("resolver_failed"));
});

test("only the driver gets the value of a secret, and it clears the value", async () => {
  const connection = { host: "bigip", username: "deploy", password: "fixture" };
  const requests = [];
  let failure = null;
  const stub = new ManagementClient((operation, input) => {
    requests.push(JSON.parse(JSON.stringify({ operation, input })));
    if (failure !== null) throw failure;
    return { state: "encrypted" };
  });
  const bytes = [];
  const secrets = { resolve() { bytes.push(new TextEncoder().encode(secret)); return bytes.at(-1); } };
  const write = (driver, token = probe) =>
    stub.adaptor({ authority: "site", driver }).writeSecret("ltm monitor http", "/Common/probe", "password", token);

  const rest = new RestDriver({ ...connection, secrets });
  const restSettings = { kind: "rest", ...connection, verify_tls: true };
  for (const [driver, settings] of [
    [rest, restSettings],
    [TmshDriver.overSSH({ ...connection, knownHosts: "known", secrets }), { kind: "ssh", ...connection, known_hosts: "known" }],
    [TmshDriver.overREST(rest), { ...restSettings, tmsh: true }],
  ]) {
    assert.equal(driver.secrets, secrets);
    assert.ok(!inspect(driver).includes("secrets") && !JSON.stringify(driver).includes("secrets"));
    assert.equal(await write(driver), "encrypted");
    assert.deepEqual(requests.pop(), { operation: "secret_write", input: {
      driver: settings, token: { secret: "checkout-probe" }, value: secret,
      target: { component: "ltm monitor http", object: "/Common/probe", field: "password" },
    } });
  }
  failure = new BindingError("denied", "cannot write", { secret: { reason: "refused", delivery: "Answered" } });
  await assert.rejects(write(rest), refusal("refused"));
  failure = new BindingError("transport", "no connection");
  await assert.rejects(write(rest), error => error === failure);
  assert.ok(bytes.length === 5 && bytes.every(array => array.every(byte => byte === 0)));

  requests.length = 0;
  await assert.rejects(write(new RestDriver(connection)), refusal("no_resolver"));
  await assert.rejects(write(rest, secret), error => error instanceof TypeError && !error.message.includes(secret));
  await assert.rejects(write(new ArchiveDriver("checkout.scf")), TypeError);
  assert.deepEqual(requests, []);
});

test("the library refuses a field that is not for a secret, and tmsh over REST", { skip: !bridge }, async () => {
  const rest = new RestDriver({ host: "test.invalid", username: "deploy", password: "fixture", secrets: () => secret });
  for (const [driver, field] of [[rest, "description"], [TmshDriver.overREST(rest), "password"]]) {
    const written = client.adaptor({ authority: "site", driver }).writeSecret("ltm monitor http", "/Common/probe", field, probe);
    await assert.rejects(written, error =>
      error instanceof BindingError && error.code === "invalid_request" && !error.message.includes(secret));
  }
});

test("an estate finds its secrets and checks them with the map of each agent", { skip: !bridge }, () => {
  const document = fixture("fixtures/estate/checkout-rehearsal.json");
  const desired = manifest(document.manifest);
  desired.objects = desired.objects.map(object =>
    (object.id.kind === "ltm/virtual" ? { ...object, desired: { ...object.desired, password: new SecretToken("other") } } : object));
  const target = { observed: document.observed };
  const estate = client.estate(desired, target);
  assert.deepEqual([...estate.secrets()], [["east", [new SecretToken("other")]]]);
  assert.equal(estate.check().ready, true);
  const { ready, blockers } = client.estate(desired, { ...target, agents: { east: client.secretMap(secretMap) } }).check();
  assert.equal(ready, false);
  assert.match(blockers[0].reason, /the secret map has no secret other/);
});
