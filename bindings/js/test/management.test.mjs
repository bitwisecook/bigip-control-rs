// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { inspect } from "node:util";
import {
  ArchiveDriver, ArgumentSecretResolver, BindingError, ChainSecretResolver, Declaration, DotEnvSecretResolver,
  EnvSecretResolver, EstateObjectId, KeyValueSecretResolver, ManagementClient, ProjectionError, RestDriver, SecretAgent,
  SecretError, SecretToken, SecretValue, TmshDriver, createClient, resolveSecret,
} from "../index.mjs";

const bridge = process.env.BIGIP_TEST_BRIDGE;
const client = createClient({ executable: bridge });
const root = new URL("../../../", import.meta.url);
const fixture = path => JSON.parse(readFileSync(new URL(path, root), "utf8"));

test("saved timing preserves full-width, zero and missing counters", { skip: !bridge }, () => {
  const document = readFileSync(new URL("fixtures/profiler/rule-timing.json", root), "utf8");
  const timing = client.parseRuleTiming("/Common/checkout", document);
  assert.equal(timing.path, "/Common/checkout");
  assert.equal(timing.generation, 12n);
  assert.equal(timing.warning, null);
  assert.deepEqual(timing.events, [{
    event: "HTTP_REQUEST", priority: 500n, executions: 9007199254740993n,
    failures: 0n, aborts: null, minCycles: 0n, avgCycles: 18n, maxCycles: 41n,
  }]);
  assert.throws(() => client.parseRuleTiming("/Common/another-rule", document), { code: "invalid_request" });
});

function manifest(topology) {
  return {
    ...topology, sites: topology.sites.map(({ name, listener, dns_member: dnsMember }) => ({ name, listener, dnsMember })),
  };
}

test("native links expose named members, typed endpoints and unavailable fields", { skip: !bridge }, () => {
  const repository = new URL("fixtures/checkout.scf", root);
  const appliance = client.adaptor({ authority: "east", driver: new ArchiveDriver(fileURLToPath(repository)) });
  const listener = appliance.virtualServer("/Common/checkout");
  assert.equal(listener.folder.path, "/Common");
  assert.equal(listener.destination.ip, "2001:db8::10");
  assert.equal(listener.poolLink.parent, listener);
  assert.equal(listener.poolLink.target.path.name, "backend");
  const [member] = listener.pool.members;
  assert.equal(member.name, "/Common/192.0.2.20:8443");
  assert.equal(member.endpoint.port, 8443);
  assert.equal(appliance.resolve(listener.id).path.name, "checkout");
  assert.throws(() => appliance.virtualServer("/Common/missing").destination, ProjectionError);
  const ipv6 = client.endpoint("/Common/App/[2001:db8::1%0]:any");
  assert.equal(ipv6.routeDomain, 0);
  assert.equal(ipv6.port, 0);
  assert.equal(ipv6.portSpelling, "any");
});

test("fixture deployment, compensation, and application traffic stay typed", { skip: !bridge }, () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const topology = manifest(scenario.manifest);
  const estate = client.estate(topology, { observed: scenario.observed });
  const finalStep = estate.preview().steps.at(-1);
  assert.ok(finalStep.id instanceof EstateObjectId);
  assert.equal(finalStep.id.kind, "wide_ip");
  assert.equal(finalStep.id.path.name, "checkout.example.net");
  assert.equal(finalStep.requires[0].path.folder.path, "/Common");
  assert.deepEqual(JSON.parse(JSON.stringify(finalStep.id)), topology.publication);
  assert.equal(estate.check().ready, true);
  const deployed = estate.deploy();
  assert.equal(deployed.mode, "complete");
  assert.ok(deployed.observed.every(({ id }) => id.path.partition === id.partition));

  const rejected = client.estate(topology, { observed: scenario.observed, reject: topology.publication });
  const result = rejected.rehearse();
  assert.equal(result.mode, "rolled_back");
  assert.ok(result.writes.some(write => write.restoring && write.object.path.name === "checkout"));
  assert.deepEqual(result.pending, []);

  const canary = fixture("fixtures/estate/checkout-two-site-release.json");
  const plan = client.planRelease({
    topology: manifest(canary.topology), ingress: canary.ingress, rollout: canary.rollout,
    blueRevision: canary.blue_revision, greenRevision: canary.green_revision,
  });
  const east = plan.stages[0].allocations.get("east");
  assert.equal(east.ingress.path.name, "checkout");
  assert.equal(east.after.at(-1).basisPoints, 500);
  assert.equal(east.after.at(-1).target.path.name, "checkout-green");
  assert.equal(plan.stages.at(-1).promotion, true);
});

test("estate results retain DNS identities whose names are not qualified paths", { skip: !bridge }, () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const topology = manifest(scenario.manifest);
  const name = "checkout.example.net";
  topology.objects.at(-1).id.name = name;
  topology.publication.name = name;
  const { id } = client.estate(topology).preview().steps.at(-1);
  assert.equal(id.name, name);
  assert.equal(id.path, null);
  assert.equal(Object.isFrozen(id), true);
});

test("connected estate checks return typed blockers and preserve the write guard", { skip: !bridge }, () => {
  const scenario = fixture("fixtures/estate/checkout-rehearsal.json");
  const topology = manifest(scenario.manifest);
  const archive = new ArchiveDriver(fileURLToPath(new URL("fixtures/checkout.scf", root)));
  const drivers = Object.fromEntries(Object.keys(topology.authorities).map(authority => [authority, archive]));
  const estate = client.estate(topology, { drivers });
  const result = estate.check();
  assert.equal(result.ready, false);
  assert.ok(result.blockers.some(({ id }) => id?.path?.name === "checkout.example.net"));
  assert.throws(() => estate.deploy(), { code: "deployment_blocked" });
});

test("monitor policies retain quorum thresholds and qualified object paths", { skip: !bridge }, () => {
  const policy = client.monitorPolicy("min 1 of { /Common/Checkout/tcp /Common/https }");
  assert.equal(policy.mode, "at_least");
  assert.equal(policy.minimum, 1);
  assert.deepEqual(policy.monitors.map(path => path.name), ["tcp", "https"]);
  assert.equal(policy.monitors[0].folder.path, "/Common/Checkout");
  assert.deepEqual(client.monitorPolicy("none").monitors, []);
  assert.throws(() => client.monitorPolicy("min 2 of { /Common/tcp }"), { code: "invalid_request" });
});

test("native profiler counters and bytecode navigation", { skip: !bridge }, () => {
  const raw = readFileSync(new URL("fixtures/profiler/opcode-probe.jsonl", root), "utf8");
  const bytecode = JSON.parse(raw.split("\n")[0]);
  const bytes = text => Buffer.from(text, "hex");
  const disassembly = client.disassemble({
    code: bytes(bytecode.code_hex), source: bytes(bytecode.source_hex), commandCount: bytecode.command_count,
    commandMap: bytes(bytecode.command_map_hex), commandMapOffsets: bytecode.command_map_offsets,
    literals: bytecode.literal_hex?.map(bytes),
  });
  const first = disassembly.instructions[0];
  assert.equal(disassembly.instructionAt(first.pc), first);
  const records = readFileSync(new URL("fixtures/profiler/branch-trace.txt", root), "utf8");
  const replay = client.replay({
    virtualPath: "/Common/checkout_vs",
    rule: "/Common/checkout_branch", event: "HTTP_REQUEST", records,
  });
  assert.equal(typeof replay.opcodeStacks[0].count, "bigint");
  assert.equal(typeof replay.frames[0].firstRawTime, "bigint");
});

test("REST route refuses repeated query values before opening a connection", () => {
  const appliance = client.adaptor({
    authority: "east", driver: new RestDriver({ host: "invalid.example", username: "reader", password: "fixture" }),
  });
  const route = appliance.route("/mgmt/tm/ltm/virtual");
  assert.throws(() => route.get(new URLSearchParams("$top=1&$top=2")), TypeError);
  assert.throws(() => route.requestTarget(new URLSearchParams("$top=1&$top=2")), TypeError);
  if (bridge) {
    assert.equal(route.requestTarget(new URLSearchParams({ name: "a & b" })),
      "/mgmt/tm/ltm/virtual?name=a%20%26%20b");
  }
});

const shop = (description, application = "/Common/shop", settings = {}) =>
  new Declaration(application, [{ kind: "tm:ltm:pool", properties: { name: "web", description } }], settings);

test("a declared plan shows its changes and can go back", { skip: !bridge }, () => {
  const plan = client.planDeclared({ previous: shop("before"), desired: shop("after") });
  assert.equal(plan.application.name, "shop");
  assert.equal(plan.action, "replace");
  assert.deepEqual(plan.changes, [{ kind: "tm:ltm:pool", name: "web", action: "update", properties: ["description"] }]);
  assert.equal(client.planDeclared({ previous: plan.desired, desired: plan.previous }).action, "replace");
  assert.equal(client.planDeclared({ desired: shop("after") }).action, "create");
  assert.equal(client.planDeclared({ previous: shop("after") }).action, "delete");
  assert.equal(client.planDeclared({ previous: shop("after"), desired: shop("after") }).action, "unchanged");
  for (const pair of [{}, { previous: shop("after"), desired: shop("after", "/Common/other") }]) {
    assert.throws(() => client.planDeclared(pair), { code: "invalid_request" });
  }
});

test("a saved response is compared with a declaration", { skip: !bridge }, () => {
  const properties = { fullPath: "/Common/shop/web", description: "other" };
  const response = { name: "/Common/shop", partition: "Common", resources: [{ kind: "tm:ltm:pool", properties }] };
  const { application, comparison } = client.compareDeclared(shop("after"), response);
  assert.equal(application.resources[0].path.name, "web");
  assert.equal(comparison.unconfirmed[0].doubt, "different");
  assert.throws(() => client.compareDeclared(shop("after", "/Common/other"), response), { code: "invalid_request" });
});

test("a rehearsal runs each action and gives each failure its fields", { skip: !bridge }, () => {
  for (const [previous, desired, action] of [
    [null, shop("after"), "create"], [shop("before"), shop("after"), "replace"],
    [shop("after"), shop("after"), "unchanged"], [shop("after"), null, "delete"],
  ]) {
    const applied = client.rehearseDeclared(client.planDeclared({ previous, desired }));
    assert.equal(applied.action, action);
    assert.ok(applied.comparison === null || applied.comparison.confirmed);
  }
  const plan = client.planDeclared({ previous: shop("before"), desired: shop("after") });
  const failure = options => {
    try { client.rehearseDeclared(plan, options); } catch (error) { return error.detail; }
    throw new Error("expected a failure");
  };
  const blocked = failure({ current: shop("other", "/Common/other") });
  assert.deepEqual([blocked.outcome, blocked.delivery, blocked.blockers[0].reason], ["blocked", "NotSent", "absent"]);
  assert.deepEqual(failure({ fault: "refuse" }), { outcome: "refused", application: "/Common/shop", delivery: "Answered" });
  const lost = failure({ fault: "lose_response" });
  assert.deepEqual([lost.outcome, lost.delivery, lost.observed.resources.length], ["uncertain", "MaybeDelivered", 2]);
});

test("an object can have other fields", { skip: !bridge }, () => {
  const rule = text => new Declaration("/Common/shop", [
    { kind: "tm:ltm:rule", properties: { name: "web" }, fromData: { text } },
  ]);
  assert.deepEqual(client.planDeclared({ previous: rule("a"), desired: rule("b") }).changes[0].properties, ["fromData"]);
});

test("a declaration that is not valid has its reason and fields", { skip: !bridge }, () => {
  const declare = (kind, properties) => ({ desired: new Declaration("/Common/shop", [{ kind, properties }]) });
  const web = { kind: "tm:ltm:pool", name: "web" };
  for (const [pair, detail] of [
    [{}, { reason: "no_declaration" }],
    [{ desired: new Declaration("/Common/shop", []) }, { reason: "no_resources", application: "/Common/shop" }],
    [declare("pool", { name: "web" }), { reason: "kind", kind: "pool" }],
    [declare(web.kind, { name: "web", generation: 1 }), { reason: "read_only", ...web, property: "generation" }],
  ]) {
    assert.throws(() => client.planDeclared(pair), error => {
      assert.deepEqual(error.detail, detail);
      return true;
    });
  }
});

test("a declaration refuses a bad path and a setting that replaces a field", () => {
  for (const path of ["shop", "/shop", "/Common/app/shop"]) assert.throws(() => shop("after", path), TypeError);
  assert.throws(() => shop("after", "/Common/shop", { partition: "Other" }), TypeError);
  assert.deepEqual(Object.keys(shop("after", "/Common/shop", { example: true }).toJSON()),
    ["example", "name", "partition", "resources"]);
});

test("a declared check has typed blockers and a comparison", async () => {
  const { ManagementClient } = await import("../management.mjs");
  const web = { kind: "tm:ltm:pool", name: "web" };
  const stub = new ManagementClient(() => ({
    device: { member: "machineId:one", version: "21.1.0", build: "0.0.26" }, ready: false,
    blockers: [{ reason: "missing_partition", partition: "Store", message: "no Store" },
      { reason: "missing_resource", resource: web, message: "no web" }],
    comparison: { missing: [], unexpected: [], unconfirmed: [{ ...web, property: "monitor", doubt: "not_reported" }], incomplete: true },
  }));
  const rest = stub.adaptor({ authority: "site", driver: new RestDriver({ host: "a", username: "b", password: "c" }) });
  const check = rest.checkDeclared({ previous: shop("before"), desired: null });
  assert.deepEqual(check.blockers.map(({ partition, resource }) => [partition, resource]), [["Store", null], [null, web]]);
  assert.equal(check.comparison.confirmed, false);
  assert.equal(check.comparison.incomplete, true);
  assert.ok(Object.isFrozen(check.comparison.unconfirmed[0]));
});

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
    (object.id.kind === "virtual" ? { ...object, desired: { ...object.desired, password: new SecretToken("other") } } : object));
  const target = { observed: document.observed };
  const estate = client.estate(desired, target);
  assert.deepEqual([...estate.secrets()], [["east", [new SecretToken("other")]]]);
  assert.equal(estate.check().ready, true);
  const { ready, blockers } = client.estate(desired, { ...target, agents: { east: client.secretMap(secretMap) } }).check();
  assert.equal(ready, false);
  assert.match(blockers[0].reason, /the secret map has no secret other/);
});

test("the browser surface unwraps results and rejects a connected estate before invoking WASM", async () => {
  const exported = await import("../browser.mjs");
  const { createBrowserClient, BrowserBindingError } = exported;
  assert.deepEqual(Object.keys(exported).filter(name => /Resolver|Agent|Value|resolve/.test(name)), []);
  const calls = [];
  const browser = createBrowserClient(request => {
    calls.push(JSON.parse(request));
    if (calls.at(-1).input === "bad") {
      return JSON.stringify({ version: 1, error: { code: "invalid_request", message: "bad monitor" } });
    }
    return JSON.stringify({ version: 1, result: { mode: "all_of", monitors: ["/Common/tcp"] } });
  });
  assert.deepEqual(browser.driverCapabilities, {
    archive: "read-only", rest: "native-host-required", tmsh: "native-host-required",
  });
  assert.equal(Object.isFrozen(browser.driverCapabilities), true);
  assert.equal(browser.monitorPolicy("/Common/tcp").monitors[0].name, "tcp");
  assert.throws(() => browser.monitorPolicy("bad"), error => error instanceof BrowserBindingError && error.code === "invalid_request");
  assert.throws(() => browser.estate({}, { drivers: { east: {} } }), TypeError);
  assert.throws(() => browser.archive({}).rule("/Common/checkout").sampleTiming(), /requires direct REST/);
  assert.throws(() => browser.archive({}).sampleConnections(443), /requires direct REST/);
  assert.throws(() => browser.archive({}).declaredApplications(), /requires direct REST/);
  await assert.rejects(browser.archive({}).writeSecret("ltm monitor http", "/Common/probe", "password", probe), TypeError);
  assert.equal(calls.length, 2);
  assert.equal(browser.adaptor, undefined);
});

test("the native REST carrier preserves route and response fields",
     { skip: !process.env.BIGIP_REST_FIXTURE_PORT }, () => {
  const driver = new RestDriver({
    host: "127.0.0.1", username: "reader", password: "fixture",
    port: Number(process.env.BIGIP_REST_FIXTURE_PORT), verifyTLS: false,
  });
  const appliance = client.adaptor({ authority: "fixture", driver });
  const path = "/mgmt/tm/ltm/virtual";
  const key = "/Tenant/Apps/checkout";
  const collection = appliance.route(path);
  const instance = appliance.route(path + "/{resource-id}", key);

  const list = collection.get({ $select: "name,partition,destination,pool", $top: 10 });
  assert.equal(list.status, 200);
  assert.equal(list.json().items[0].name, "checkout");
  assert.deepEqual(list.headerEntries.filter(([name]) => name === "set-cookie").map(([, value]) => value),
                   ["a=1", "b=2"]);

  const detail = instance.get();
  assert.equal(detail.status, 200);
  assert.equal(detail.json().fullPath, key);
  assert.match(detail.text(), /^  \{"name": "checkout",.*\}  $/);

  for (const route of [collection, instance]) {
    const reply = route.options();
    assert.equal(reply.status, 204);
    assert.equal(reply.headers.get("allow"), "GET, OPTIONS");
    assert.equal(reply.body.length, 0);
  }
});

test("no driver or object that holds one shows a password or a passphrase", () => {
  const password = "sentinel-hunter2", passphrase = "sentinel-passphrase";
  const connection = { host: "bigip", username: "deploy", password };
  const rest = new RestDriver(connection);
  const drivers = [
    rest, TmshDriver.overSSH({ ...connection, knownHosts: "known" }), TmshDriver.overREST(rest),
    new ArchiveDriver("backup.ucs", { format: "ucs", passphrase }),
  ];
  const adaptor = client.adaptor({ authority: "east", driver: rest });
  const holders = [
    ...drivers, adaptor, adaptor.virtualServer("/Common/web"), adaptor.pool("/Common/pool"),
    adaptor.tmshWriter(), { drivers },
  ];
  for (const holder of holders) {
    for (const text of [inspect(holder, { depth: Infinity, showHidden: true }), JSON.stringify(holder), String(holder)]) {
      assert.ok(!text.includes("sentinel"), text);
    }
  }
  assert.match(inspect(rest), /RestDriver \{ kind: 'rest', host: 'bigip' \}/);
  assert.deepEqual(JSON.parse(JSON.stringify(drivers[3])), { kind: "archive", path: "backup.ucs", format: "ucs" });
});

test("the browser client reads an archive through its reader", async () => {
  const { createBrowserClient } = await import("../browser.mjs");
  const requests = [];
  const reader = {
    observe(text) {
      requests.push(JSON.parse(text));
      return JSON.stringify({ observation: { state: "unknown" } });
    },
  };
  const invoke = () => JSON.stringify({ version: 1, error: { code: "unsupported", message: "no bridge here" } });
  const snapshot = createBrowserClient(invoke).archive(reader);
  const pool = snapshot.pool("/Tenant/App/web");
  assert.deepEqual(pool.observe("members"), { observation: { state: "unknown" } });
  assert.deepEqual(requests[0].fields, ["members"]);
});
