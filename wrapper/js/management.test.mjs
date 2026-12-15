// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { ArchiveDriver, EstateObjectId, ProjectionError, RestDriver, createClient } from "./index.mjs";

const bridge = process.env.BIGIP_TEST_BRIDGE;
const client = createClient({ executable: bridge });
const root = new URL("../../", import.meta.url);
const fixture = path => JSON.parse(readFileSync(new URL(path, root), "utf8"));

test("saved timing preserves full-width, zero and missing counters", { skip: !bridge }, () => {
  const document = readFileSync(new URL("wrapper/examples/rule-timing.json", root), "utf8");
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
  const repository = new URL("wrapper/examples/checkout.scf", root);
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
  const scenario = fixture("docs/design/f5/examples/checkout-rehearsal.json");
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

  const canary = fixture("docs/design/f5/examples/checkout-two-site-release.json");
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
  const scenario = fixture("docs/design/f5/examples/checkout-rehearsal.json");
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
  const scenario = fixture("docs/design/f5/examples/checkout-rehearsal.json");
  const topology = manifest(scenario.manifest);
  const archive = new ArchiveDriver(fileURLToPath(new URL("wrapper/examples/checkout.scf", root)));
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
  const raw = readFileSync(new URL("wrapper/examples/opcode-probe.jsonl", root), "utf8");
  const bytecode = JSON.parse(raw.split("\n")[0]);
  const bytes = text => Buffer.from(text, "hex");
  const disassembly = client.disassemble({
    code: bytes(bytecode.code_hex), source: bytes(bytecode.source_hex), commandCount: bytecode.command_count,
    commandMap: bytes(bytecode.command_map_hex), commandMapOffsets: bytecode.command_map_offsets,
    literals: bytecode.literal_hex?.map(bytes),
  });
  const first = disassembly.instructions[0];
  assert.equal(disassembly.instructionAt(first.pc), first);
  const records = readFileSync(new URL("wrapper/examples/branch-trace.txt", root), "utf8");
  const replay = client.replay({
    virtualPath: "/Common/__tcl_lsp_probe_fu21_s1_vs_b",
    rule: "/Common/__tcl_lsp_probe_fu21_s1_branch", event: "HTTP_REQUEST", records,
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

test("the browser surface unwraps results and rejects a connected estate before invoking WASM", async () => {
  const { createBrowserClient, BrowserBindingError } = await import("./browser.mjs");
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
