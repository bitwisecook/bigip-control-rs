// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The reads and the drafts of device.baseline, and the recovery of a lost reply.

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  Adaptor, Connection, Draft, InvalidError, NotFoundError, RestDriver, SecretToken, TmshDriver,
  Transaction,
} from "bigip-control";
import { parse } from "bigip-control/document/do";
import * as sync from "bigip-control/sync";
import { skip, rejectsWith } from "./lab.mjs";

const IMAGE = "BIGIP-21.1.0.4.0.0.3.iso";
const DIGEST = "0123456789abcdef".repeat(4);
const OLD = "example-worker-1.1.0-0001.noarch";
const NEW = "example-worker-1.2.0-0001.noarch";
const TASKS = "/mgmt/shared/iapp/package-management-tasks";
const QUERY = "96167cfe-de71-4ef8-93e5-5171510a4d31";
const CHANGE = "53bb5df0-7d55-466f-89ae-c248d1bc0106";

const json = (body, status = 200) => ({ status, headers: {}, body: JSON.stringify(body) });
const statistics = (path, fields) => {
  const entries = Object.fromEntries(Object.entries(fields).map(([name, description]) => [name, { description }]));
  return json({ entries: { [`https://localhost${path}/0`]: { nestedStats: { entries } } } });
};
const software = (volume, active, release) => `sys software status ${volume} {\n active ${active}\n build ${
  release ? "0.0.3" : "none"}\n product ${release ? "BIG-IP" : "none"}\n status complete\n version ${
  release ? "21.1.0.4" : "none"}\n volume ${volume}\n}\n`;
const packageOf = id => {
  const [, name, version, release] = /^(.*)-([\d.]+)-(\d+)\.noarch$/.exec(id);
  return { name, version, release, arch: "noarch", packageName: id, tags: ["IAPP"] };
};

/**
 * A device behind iControl REST, and tmsh behind its shell. It counts the writes. `lose` drops the reply of each write
 * after its effect.
 */
class Lab {
  verifiesTls = true;
  writes = 0;
  password = "expired-passphrase";
  packages = [OLD];
  level = "minimum";
  search = "{ old.example }";
  installed = false;
  task = null;

  constructor(lose = false) {
    this.lose = lose;
  }

  send({ method, target, headers, body }) {
    const path = target.split("?")[0];
    const sent = body?.length ? JSON.parse(Buffer.from(body).toString()) : null;
    if (path === "/mgmt/tm/util/bash") return this.#shell(sent.utilCmdArgs);
    if (path === "/mgmt/tm/sys/version") {
      const login = new Headers(headers).get("authorization");
      const expected = `Basic ${Buffer.from(`admin:${this.password}`).toString("base64")}`;
      if (login && login !== expected) return json({ code: 401, message: "unauthorized" }, 401);
      return login && this.password.startsWith("expired")
        ? json({ code: 401,
          message: "Authentication failed: Password expired. Update password via /mgmt/shared/authz/users." }, 401)
        : statistics(path, { Version: "21.1.0.4", Build: "0.0.3" });
    }
    if (path === "/mgmt/shared/authz/users/admin" && method === "PATCH") {
      return this.#write(() => { this.password = sent.password; }, {});
    }
    if (path === "/mgmt/tm/auth/user/admin") {
      return json({ name: "admin", partitionAccess: [{ name: "all-partitions", role: "admin" }] });
    }
    if (path === "/mgmt/tm/sys/mcp-state") return statistics(path, { phase: "running" });
    if (path === "/mgmt/tm/sys/ready") return statistics(path, { configReady: "yes", licenseReady: "no" });
    if (path === "/mgmt/tm/sys/license") {
      return statistics(path, { licensedVersion: "21.1.0", licenseEndDate: "2027/01/06", registrationKey: "fixture-key" });
    }
    if (path === "/mgmt/tm/cm/device") return json({ items: [{ selfDevice: "true", machineId: "fixture", baseMac: "02:00:00:00:00:01" }] });
    if (path === "/mgmt/shared/iapp/blocks") return json({ items: [] });
    if (path === TASKS) return this.#package(sent);
    if (path === `${TASKS}/${QUERY}`) {
      return json({ operation: "QUERY", id: QUERY, status: "FINISHED", queryResponse: this.packages.map(packageOf) });
    }
    if (path === `${TASKS}/${CHANGE}`) return json({ ...this.task, id: CHANGE, status: "FINISHED" });
    return json({ code: 404 }, 404);
  }

  #write(effect, reply) {
    this.writes += 1;
    effect();
    if (this.lose) throw new Error("the connection closed");
    return json(reply);
  }

  #package(sent) {
    if (sent.operation === "QUERY") return json({ operation: "QUERY", id: QUERY, status: "CREATED" });
    this.task = { operation: sent.operation, packageName: sent.packageName ?? NEW };
    return this.#write(() => { this.packages = sent.operation === "INSTALL" ? [NEW] : []; },
      { ...this.task, id: CHANGE, status: "CREATED" });
  }

  #shell(command) {
    const answer = text => json({ kind: "tm:util:bash:runstate", commandResult: `${text}\n__bigip_shell_status=0\n` });
    const has = text => command.includes(text);
    const write = effect => {
      const reply = this.#write(effect, null);
      return { ...reply, body: answer("").body };
    };
    if (has("modify /sys dns")) return write(() => { this.search = "{ b.example }"; });
    if (has("modify /sys provision")) return write(() => { this.level = "nominal"; });
    if (has("install /sys software image")) return write(() => { this.installed = true; });
    if (has("list /sys dns")) return answer(`sys dns {\n name-servers none\n search ${this.search}\n}\n`);
    if (has("list /sys ntp")) return answer("sys ntp {\n servers { 192.0.2.7 }\n timezone UTC\n}\n");
    if (has("list sys provision")) return answer(`sys provision ltm {\n level ${this.level}\n}\n`);
    if (has("show /sys mcp-state")) return answer("Sys::mcpd State:\nRunning Phase    running\n");
    if (has("show /sys ready")) return answer("sys bigip-ready {\n config-ready yes\n provision-ready yes\n}\n");
    if (has("show sys version")) return answer("Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n");
    if (has("base-mac")) return answer("cm device /Common/edge {\n self-device true\n base-mac 02:00:00:00:00:01\n}\n");
    if (has("list /sys software image")) {
      return answer(`sys software image ${IMAGE} {\n build 0.0.3\n product BIG-IP\n verified yes\n version 21.1.0.4\n}\n`);
    }
    if (has("show /sys software status")) {
      return answer(software("HD1.1", "yes", true) + software("HD1.2", "no", this.installed));
    }
    // The digest of the staged image, and the evidence of the private copy of a package.
    if (has("run util bash -c")) return answer(`${DIGEST}  /shared/images/${IMAGE}\n\n__bigip_shell_status=0\n`);
    return answer(`1:2:3:4\n1:3:4:4\n${DIGEST}  /var/config/rest/downloads/${NEW}.rpm\n`);
  }
}

const drivers = (Entry, lab) => {
  const rest = Entry.Connection.exchange(lab).withAccount("admin");
  return { "east-a": [new Entry.RestDriver(rest), new Entry.TmshDriver(Entry.Connection.shellOverRest(rest))] };
};
const main = { Connection, RestDriver, TmshDriver };
const secrets = { old: "expired-passphrase", new: "next-passphrase" };
const resolver = lookup => secrets[lookup.location] ?? null;
const token = (secret, version = "v1") => new SecretToken(secret, { version });
const reviewed = JSON.stringify({
  class: "Device", schemaVersion: "1.9.0", async: true,
  Common: { class: "Tenant", names: { class: "DNS", nameServers: ["192.0.2.1"] } },
});

/** The changes of the baseline, without their request ID. */
const changes = {
  replacePassword: { current: token("old"), replacement: token("new") },
  provision: { module: "ltm", level: "nominal" },
  setNetwork: { service: "dns", search: ["b.example"] },
  onboard: { reviewed, document: token("document") },
  installPackage: { package: NEW, sha256: DIGEST },
  upgradePackage: { from: OLD, to: NEW, sha256: DIGEST },
  uninstallPackage: { package: OLD },
  installSoftware: { image: IMAGE, sha256: DIGEST, volume: "HD1.2" },
};

test("the reads keep what the device did not say as null, in both entries", { skip }, async () => {
  const check = ([readiness, license, contact, dns, ntp, inventory]) => {
    assert.deepEqual(readiness,
      { configurationReady: true, mcpPhase: "running", config: true, license: false, provision: null });
    assert.deepEqual(license,
      { licensedVersion: "21.1.0", platformId: null, licenseEndDate: "2027/01/06", serviceCheckDate: null });
    assert.deepEqual(contact, { state: "expired", httpStatus: 401 });
    assert.deepEqual(dns, { service: "dns", nameServers: [], search: ["old.example"] });
    assert.deepEqual(ntp, { service: "ntp", servers: ["192.0.2.7"] });
    const release = { product: "BIG-IP", version: "21.1.0.4", build: "0.0.3" };
    assert.deepEqual(inventory.images, [{ name: IMAGE, release, verified: true }]);
    assert.deepEqual(inventory.volumes.map(volume => [volume.name, volume.active, volume.empty]),
      [["HD1.1", true, false], ["HD1.2", false, true]]);
    assert.deepEqual(inventory.volumes[1].release, null);
    for (const report of [readiness, license, contact, dns, dns.search, inventory, inventory.volumes[0]]) {
      assert.ok(Object.isFrozen(report));
    }
  };
  const reads = (baseline, options) => [
    baseline.readiness(options), baseline.license(options), baseline.firstContact(token("old"), options),
    baseline.network("dns", options), baseline.network("ntp", options), baseline.software(options),
  ];
  const lab = new Lab();
  const adaptor = await Adaptor.open(drivers(main, lab), { secrets: resolver });
  const { baseline } = adaptor.device("east-a");
  check(await Promise.all(reads(baseline)));
  await assert.rejects(baseline.network("smtp"), InvalidError);
  await rejectsWith(baseline.readiness({ timeout: 5 }), "bigip.call.option");
  await assert.rejects(baseline.firstContact("old"), TypeError);
  await assert.rejects(baseline.readiness({ signal: AbortSignal.abort(new Error("stop")) }), { message: "stop" });
  await adaptor.close();

  const local = sync.Adaptor.open(drivers(sync, lab), { secrets: resolver });
  check(reads(local.device("east-a").baseline, { timeout: 10_000 }));
  local.close();
  assert.equal(lab.writes, 0);
});

test("each change gives a draft with its request ID, and refuses a missing or unknown option", { skip }, async () => {
  const adaptor = await Adaptor.open(drivers(main, new Lab()));
  const { baseline } = adaptor.device("east-a");
  for (const [name, change] of Object.entries(changes)) {
    const draft = baseline[name]({ ...change, requestId: "change-1" });
    assert.ok(draft instanceof Draft && !(draft instanceof Transaction), name);
    assert.equal(draft.requestId, "change-1", name);
    assert.equal(await draft.findRun(), null, name);
    await draft.close();
    for (const wrong of [{ requestId: undefined }, { requestId: null }, { requestID: "a" }, { sha265: DIGEST }]) {
      assert.throws(() => baseline[name]({ ...change, requestId: "a", ...wrong }), { code: "bigip.call.option" }, name);
    }
    for (const missing of Object.keys(change).filter(option => option !== "search")) {
      assert.throws(() => baseline[name]({ ...change, requestId: "a", [missing]: undefined }),
        { code: "bigip.call.option" }, `${name} ${missing}`);
    }
  }
  const refused = (name, change) =>
    assert.throws(() => baseline[name]({ ...changes[name], requestId: "a", ...change }), InvalidError, name);
  refused("provision", { level: "maximum" });
  refused("setNetwork", { service: "smtp" });
  refused("setNetwork", { service: "ntp" });
  refused("setNetwork", { search: undefined });
  refused("setNetwork", { nameServers: ["not an address"] });
  refused("installPackage", { package: "../worker" });
  refused("installPackage", { sha256: "abc" });
  refused("onboard", { reviewed: "{" });
  refused("onboard", { document: new SecretToken("document") });
  refused("replacePassword", { current: new SecretToken("old") });
  assert.throws(() => baseline.replacePassword({ current: "old", replacement: "new", requestId: "a" }), TypeError);
  await adaptor.close();
});

test("a change of the network commits, and the device then has the list", { skip }, async t => {
  const directory = await mkdtemp(join(tmpdir(), "bigip-baseline-"));
  t.after(() => rm(directory, { recursive: true }));
  const lab = new Lab();
  const adaptor = await Adaptor.open(drivers(main, lab), { journal: directory });
  const { baseline } = adaptor.device("east-a");
  const draft = baseline.setNetwork({ requestId: "change-1", ...changes.setNetwork });
  await draft.load();
  const preview = draft.preview();
  assert.equal(preview.ready, true, JSON.stringify(preview.blockers));
  assert.deepEqual(preview.units[0].footprint, ["device.management.dns.search"]);
  if (preview.irreversible.length > 0) draft.acceptIrreversible();
  assert.equal((await draft.commit()).committed, true);
  assert.deepEqual((await baseline.network("dns")).search, ["b.example"]);
  assert.equal(lab.writes, 1);
  await adaptor.close();
});

test("onboarding needs the extension on the device", { skip }, async () => {
  const adaptor = await Adaptor.open(drivers(main, new Lab()));
  const draft = adaptor.device("east-a").baseline.onboard({ requestId: "change-1", ...changes.onboard });
  await assert.rejects(draft.load(), NotFoundError);
  await adaptor.close();
});

const DO = "/mgmt/shared/declarative-onboarding";
const TASK = "d7b29a78-374f-4d15-ae25-90e23bfc312c";
const inCommon = (...names) => json({ items: names.map(name => ({ name, partition: "Common" })) });

/** A device whose last document had a host name and the VLAN `old`. */
function onboarded({ inspected = true, task = { status: "OK", code: 200 } } = {}) {
  const documentOf = common => ({ class: "Device", schemaVersion: "1.9.0", Common: { class: "Tenant", ...common } });
  const last = documentOf({ hostname: "edge.example", old: { class: "VLAN", tag: 30 } });
  const now = { class: "DO", declaration: documentOf({ old: { class: "VLAN", tag: 30 } }) };
  const refusal = { class: "Result", code: 412, status: "ERROR", message: "Precondition failed", errors: [] };
  const replies = {
    [`${DO}/info`]: json([{ version: "1.47.0", schemaCurrent: "1.47.0", schemaMinimum: "1.0.0" }]),
    [DO]: json({ result: { status: "OK", code: 200 }, declaration: last }),
    [`${DO}/inspect`]: inspected ? json([{ result: { status: "OK", code: 200 }, declaration: now }])
      : json([{ result: refusal }]),
    [`${DO}/config`]: json([]),
    [`${DO}/task/${TASK}`]: json({ id: TASK, result: task }),
    "/mgmt/tm/net/vlan": inCommon("old"), "/mgmt/tm/net/self": inCommon(), "/mgmt/tm/net/route": inCommon(),
    "/mgmt/tm/net/tunnels/tunnel": inCommon("http-tunnel", "socks-tunnel"), "/mgmt/tm/sys/provision": json({ items: [] }),
  };
  const asked = [];
  const send = ({ method, target }) => {
    asked.push(method);
    return replies[target.split("?")[0]] ?? json({ code: 404 }, 404);
  };
  return { verifiesTls: true, asked, send };
}

test("the reads of Declarative Onboarding give names and no values, in both entries", { skip }, async () => {
  const document = JSON.stringify({
    class: "Device", schemaVersion: "1.9.0",
    Common: { class: "Tenant", internal: { class: "VLAN", tag: 4021 }, names: { class: "DNS", search: ["secret.example"] } },
  });
  const check = ([extension, preview, task]) => {
    assert.deepEqual(extension, { version: "1.47.0", schemaCurrent: "1.47.0", schemaMinimum: "1.0.0" });
    assert.deepEqual(preview.requested, [
      { class: "VLAN", name: "internal", properties: ["tag"] }, { class: "DNS", name: "names", properties: ["search"] },
    ]);
    const old = { class: "VLAN", name: "old", properties: ["tag"] };
    const before = [{ class: "Tenant", name: null, properties: ["hostname"] }, old];
    assert.deepEqual(preview.previous, { state: "applied", entries: before });
    assert.deepEqual(preview.observed, { state: "inspected", entries: [old] });
    assert.deepEqual(preview.possibleRestores, before);
    assert.deepEqual(preview.knownClasses, ["DNS", "Tenant", "VLAN"]);
    assert.deepEqual(preview.sideEffects,
      [{ kind: "remove", class: "VLAN", name: "old", text: "remove VLAN /Common/old" }]);
    assert.deepEqual(preview.unknownVariables, []);
    assert.deepEqual(preview.wrongVariables, {});
    assert.doesNotMatch(JSON.stringify(preview), /secret|4021|edge\.example/);
    assert.deepEqual(task, { id: TASK, state: "succeeded", resultCode: 200, rolledBack: false, messageId: null });
    for (const report of [extension, preview, preview.sideEffects[0], task]) assert.ok(Object.isFrozen(report));
  };
  const reads = baseline =>
    [baseline.onboardingExtension(), baseline.onboardingPreview(parse(document)), baseline.onboardingTask(TASK)];
  const device = onboarded();
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(device)) });
  const { baseline } = adaptor.device("east-a");
  check(await Promise.all(reads(baseline)));
  await rejectsWith(baseline.onboardingTask("../info"), "bigip.key.invalid");
  const error = await baseline.onboardingPreview('{"password": fixture-secret}').catch(caught => caught);
  assert.ok(error instanceof InvalidError);
  assert.doesNotMatch(String(error), /fixture-secret/);
  await adaptor.close();

  const local = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.exchange(device)) });
  check(reads(local.device("east-a").baseline));
  local.close();
  assert.deepEqual([...new Set(device.asked)], ["GET"]);
});

test("the changes of a document have the values of now and after, and no secret", { skip }, async () => {
  const state = (kind, name, fields) => json({ kind, name, partition: "Common", fullPath: `/Common/${name}`, generation: 3, ...fields });
  const replies = {
    "/mgmt/tm/net/vlan/~Common~internal": state("tm:net:vlan:vlanstate", "internal", { mtu: 1500, tag: 10 }),
  };
  const asked = new Set();
  const device = { verifiesTls: true, send: ({ method, target }) => {
    asked.add(method);
    return replies[target.split("?")[0]] ?? json({ code: 404, message: "The requested object was not found." }, 404);
  } };
  const document = {
    class: "Device", schemaVersion: "1.9.0", Common: {
      class: "Tenant",
      internal: { class: "VLAN", tag: 10, mtu: 9000, interfaces: [{ name: "1.1" }] },
      other: { class: "VLAN", tag: 40, interfaces: [{ name: "1.2" }] },
      operator: { class: "User", userType: "regular", password: "fixture-secret" },
      licence: { class: "License", licenseType: "regKey", regKey: "fixture-secret" },
    },
  };
  const check = ({ fields, unmapped }) => {
    const at = path => fields.find(({ paths }) => paths.includes(path));
    const { key, ...mtu } = at("/Common/internal/mtu");
    assert.equal(String(key), "net/vlan /Common/internal");
    assert.deepEqual(mtu, { paths: ["/Common/internal/mtu"], field: "mtu", effect: "change", now: 1500, after: 9000 });
    assert.equal(at("/Common/internal/tag").effect, "same");
    assert.deepEqual([at("/Common/other/tag").effect, at("/Common/other/tag").now], ["create", null]);
    const { effect, now, after } = at("/Common/operator/password");
    assert.deepEqual([effect, now, after], ["secret", null, null]);
    assert.ok(unmapped.some(one => one.class === "License" && one.path === "/Common/licence/regKey"));
    assert.ok(Object.isFrozen(fields) && Object.isFrozen(fields[0]) && Object.isFrozen(unmapped[0]));
    assert.doesNotMatch(JSON.stringify({ fields, unmapped }), /fixture-secret/);
  };
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(device)) });
  check(await adaptor.device("east-a").baseline.onboardingChanges(parse(document)));
  const error = await adaptor.device("east-a").baseline.onboardingChanges('{"password": fixture-secret}').catch(caught => caught);
  assert.ok(error instanceof InvalidError);
  assert.doesNotMatch(String(error), /fixture-secret/);
  await adaptor.close();
  const local = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.exchange(device)) });
  check(local.device("east-a").baseline.onboardingChanges(JSON.stringify(document)));
  local.close();
  assert.deepEqual([...asked], ["GET"]);
});

test("an inspection that Declarative Onboarding refuses is a part of the preview", { skip }, async () => {
  const device = onboarded({ inspected: false, task: { status: "ERROR", code: 422 } });
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(device)) });
  const { baseline } = adaptor.device("east-a");
  const { observed } = await baseline.onboardingPreview(reviewed);
  assert.deepEqual([observed.state, observed.code, observed.reasons.length], ["refused", 412, 1]);
  assert.match(observed.reasons[0], /declarative-onboarding\/inspect/);
  const { state, resultCode } = await baseline.onboardingTask(TASK);
  assert.deepEqual([state, resultCode], ["failed", 422]);
  await adaptor.close();
  const bare = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(new Lab())) });
  await assert.rejects(bare.device("east-a").baseline.onboardingExtension(), NotFoundError);
  await bare.close();
});

test("a new adaptor on the same journal finds the run of each change, and sends nothing again", { skip }, async t => {
  // A write of Declarative Onboarding needs a capability that no device has qualified.
  const others = {
    replacePassword: { replacement: token("new", "v2") }, provision: { level: "dedicated" },
    setNetwork: { search: ["c.example"] }, installPackage: { sha256: DIGEST.replace("0", "1") },
    upgradePackage: { sha256: DIGEST.replace("0", "1") }, uninstallPackage: { package: NEW },
    installSoftware: { volume: "HD1.3" },
  };
  for (const [name, other] of Object.entries(others)) {
    await t.test(name, async () => {
      const directory = await mkdtemp(join(tmpdir(), "bigip-baseline-"));
      try {
        const lab = new Lab(true);
        if (name === "installPackage") lab.packages = [];
        let resolved = 0;
        const start = () => Adaptor.open(drivers(main, lab), { journal: directory, secrets: lookup => {
            resolved += 1;
            return resolver(lookup);
          } });
        const change = { ...changes[name], requestId: "change-1" };
        const first = await start();
        const draft = first.device("east-a").baseline[name](change);
        await draft.load();
        assert.deepEqual(draft.preview().blockers, []);
        if (draft.preview().irreversible.length > 0) draft.acceptIrreversible();
        const run = await draft.submit();
        const end = await run.outcome().catch(error => error);
        assert.equal(lab.writes, 1, String(end));
        await first.close();

        const before = resolved;
        const second = await start();
        const { baseline } = second.device("east-a");
        const found = await baseline[name](change).findRun();
        assert.equal(found?.id, run.id);
        await rejectsWith(baseline[name]({ ...change, ...other }).findRun(), "bigip.request.reused");
        assert.equal(lab.writes, 1);
        assert.equal(resolved, before);
        await second.close();
      } finally {
        await rm(directory, { recursive: true });
      }
    });
  }
});
