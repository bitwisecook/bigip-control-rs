// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Connections and drivers with Promises: an async exchange of the program with a resolver of secrets, a list of
// drivers, the options of a driver, and the credentials function.

import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { inspect } from "node:util";
import {
  Adaptor, ArchiveDriver, Connection, Exchange, InvalidError, Providers, RestDriver, SecretToken, TmshDriver, TmuiDriver,
} from "../../index.mjs";
import { Adaptor as SyncAdaptor } from "../../sync/index.mjs";
import { skip, POOL, WEB1, fixture, setRatio, rejectsWith } from "./lab.mjs";

test("an async exchange of the program carries a secret from a resolver", { skip }, async () => {
  const lab = fixture().verified();
  assert.equal(lab.addMonitor("/P/probe", 5), true);
  let calls = 0;
  const exchange = {
    verifiesTls: true, // the fixture stands for a device that the exchange verifies
    async send(request) {
      calls += 1;
      await sleep(0);
      return lab.send(request);
    },
  };
  const resolver = {
    async resolve({ location }) {
      await sleep(0);
      return location === "probe-v1" ? "dummy-one" : null;
    },
  };
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(exchange)) },
    { providers: Providers.inMemory().secrets(resolver) });
  const device = adaptor.device("east-a");
  const probe = device.key("ltm/monitor/http", "/P/probe");

  const refused = device.transaction();
  refused.secret(probe, ["password"], new SecretToken("probe-v1"));
  await refused.load();
  assert.equal(JSON.stringify(refused.preview().toJSON()).includes("dummy"), false);
  // No record gives the secret that it replaces, so the step has no inverse: the preview says so, and the commit
  // needs an accept.
  const [step, ...others] = refused.preview().irreversible;
  assert.deepEqual(others, []);
  assert.equal(step.code, "bigip.preview.irreversible");
  assert.ok(step.reason.includes("password"), step.reason);
  assert.ok(Object.isFrozen(step));
  await rejectsWith(refused.commit(), "bigip.qualify.irreversible");
  refused.acceptIrreversible();
  refused.forbidIrreversible();
  await rejectsWith(refused.commit(), "bigip.call.irreversible");
  assert.equal(lab.hasPassword("/P/probe"), false);

  const tx = device.transaction();
  tx.secret(probe, ["password"], new SecretToken("probe-v1"));
  tx.acceptIrreversible();
  const outcome = await tx.commit();
  assert.equal(outcome.committed, true);
  assert.equal(lab.hasPassword("/P/probe"), true);
  assert.ok(calls > 0);
  await rejectsWith(outcome.revert(), "bigip.revert.irreversible");
  await adaptor.close();
});

test("an archive resolves its passphrase only for an encrypted read", { skip }, async t => {
  const fixtures = process.env.BIGIP_ARCHIVE_FIXTURES ??
    fileURLToPath(new URL("../../../../../bigip-archive-rs/fixtures", import.meta.url));
  if (!existsSync(fixtures)) return t.skip("the pinned archive fixture directory is absent");
  const asked = [];
  let deny = false;
  const resolver = {
    async resolve({ location, version }) {
      asked.push([location, version]);
      if (deny) throw new Error("private resolver message");
      return readFileSync(join(fixtures, "sample.passphrase"), "utf8");
    },
  };
  const passphrase = new SecretToken("archive-passphrase", { version: "v1" });
  const plain = Connection.file(join(fixtures, "sample.ucs"));
  const encrypted = Connection.file(join(fixtures, "sample-encrypted.ucs"));
  const bytes = Connection.bytes("snapshot", readFileSync(join(fixtures, "sample-encrypted.ucs")));
  const adaptor = await Adaptor.open({
    plain: new ArchiveDriver(plain, { format: "ucs", passphrase }),
    file: new ArchiveDriver(encrypted, { format: "ucs", passphrase }),
    bytes: new ArchiveDriver(bytes, { passphrase }),
    wrong: new ArchiveDriver(encrypted, { format: "qkview", passphrase }),
  }, { providers: Providers.inMemory().secrets(resolver) });
  const load = async authority => {
    const device = adaptor.device(authority);
    const pool = device.key("ltm/pool", "/Common/web_pool");
    return (await device.load({ keys: [pool] })).get(pool).presence;
  };
  assert.equal(await load("plain"), "present");
  await rejectsWith(load("wrong"), "bigip.archive.format");
  assert.deepEqual(asked, []);
  for (const authority of ["file", "bytes", "file"]) assert.equal(await load(authority), "present");
  assert.deepEqual(asked, Array(3).fill(["archive-passphrase", "v1"]));
  deny = true;
  await assert.rejects(load("bytes"), error => {
    assert.equal(error.code, "bigip.archive.decrypt");
    assert.equal(inspect(error, { depth: null }).includes("private resolver message"), false);
    return true;
  });
  await adaptor.close();
  await rejectsWith(Adaptor.open({ plain: new ArchiveDriver(plain, { format: "zip" }) }), "bigip.archive.format");
  assert.throws(() => new ArchiveDriver(plain, { passphrase: "cleartext" }), TypeError);
});

test("a list of drivers reads and writes through its first driver", { skip }, async () => {
  const lab = fixture();
  const sent = [];
  const rest = request => {
    sent.push(request.method);
    return lab.send(request);
  };
  const drivers = [new TmshDriver(Connection.fixture(lab)), new RestDriver(Connection.exchange(rest))];
  const adaptor = await Adaptor.open({ "east-a": drivers });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const view = await device.load({ keys: [pool] });
  const observed = view.get(pool);
  // tmsh answers first and gives each field that it reads.
  assert.equal(observed.source, "tmsh");
  const [name] = observed.fields.keys();
  assert.equal(observed.sourceOf(name), "tmsh");
  assert.equal(observed.sources.size, 0);
  assert.equal(observed.differences.size, 0);
  assert.equal(observed.parts.get(WEB1).sourceOf("ratio"), "tmsh");
  assert.ok(Object.isFrozen(view.differences()));
  for (const difference of view.differences()) {
    assert.equal(difference.source, "tmsh");
    assert.ok(difference.others.length > 0);
  }

  const tx = device.transaction({ requestId: "ordered-1" });
  setRatio(tx, pool, WEB1, 5);
  await tx.load();
  // tmsh carries the whole change, so it is one switch, not groups.
  assert.deepEqual(tx.preview().groups, []);
  assert.ok(Object.isFrozen(tx.preview().groups));
  tx.acceptOrdered();
  const outcome = await tx.commit();
  assert.equal(outcome.committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 5n);
  // REST only read the identity, which each driver gives, to compare.
  assert.deepEqual(sent.filter(method => method !== "GET"), []);
  outcome.acceptOrdered();
  await adaptor.close();
});

test("a live list rejects an archive and a standalone tmui driver", { skip }, async () => {
  const lab = fixture();
  const mixed = [new RestDriver(Connection.fixture(lab)), new ArchiveDriver(Connection.bytes("a.scf", new Uint8Array()))];
  await rejectsWith(Adaptor.open({ "east-a": mixed }), "bigip.adaptor.drivers");
  await rejectsWith(Adaptor.open({ "east-a": [] }), "bigip.adaptor.drivers");
  await assert.rejects(Adaptor.open({ "east-a": new TmuiDriver(Connection.fixture(lab)) }), TypeError);
  await assert.rejects(Adaptor.open({ "east-a": [new RestDriver(Connection.fixture(lab)), {}] }), TypeError);
  assert.throws(() => Connection.fixture(() => undefined), TypeError);
  assert.throws(() => Connection.exchange({}), TypeError);
  assert.throws(() => new TmshDriver(Connection.fixture(lab), { tmui: Connection.fixture(lab) }), TypeError);
  await assert.rejects(Adaptor.open({ "east-a": mixed }), error => error instanceof InvalidError);
});

test("a connection holds no password and gives its authority and account", () => {
  const https = Connection.https("bigip.example:443", "admin");
  assert.deepEqual([https.kind, https.authority, https.account], ["https", "bigip.example:443", "admin"]);
  const operator = https.withAccount("operator");
  assert.deepEqual([operator.kind, operator.authority, operator.account], ["https", "bigip.example:443", "operator"]);
  assert.equal(operator.withAccount("auditor").account, "auditor");
  const shell = Connection.shellOverRest(https);
  assert.deepEqual([shell.kind, shell.authority, shell.account], ["shellOverRest", "bigip.example:443", "admin"]);
  assert.equal(Connection.asmShell(shell).kind, "asmShell");
  const ssh = Connection.ssh("bigip.example:2222", "admin", "/dev/null");
  assert.deepEqual([ssh.kind, ssh.authority], ["ssh", "bigip.example:2222"]);
  const file = Connection.file("checkout.ucs");
  assert.deepEqual([file.kind, file.authority, file.account], ["file", null, null]);
  assert.equal(Connection.exchange(() => ({ status: 200 })).kind, "exchange");
  assert.ok(Object.isFrozen(https));
  assert.deepEqual(JSON.parse(JSON.stringify(new RestDriver(https))),
    { kind: "rest", connection: { kind: "https", authority: "bigip.example:443", account: "admin" } });
  const driver = new TmshDriver(ssh, { tmui: new TmuiDriver(https), asm: Connection.asmShell(shell), shell });
  assert.equal(driver.connection, ssh);
  for (const Driver of [RestDriver, TmshDriver, ArchiveDriver]) {
    assert.throws(() => new Driver({ host: "bigip", username: "u", password: "p" }), TypeError);
  }
  assert.throws(() => Connection.https("bigip.example:443"), TypeError);
  assert.throws(() => Connection.https("bigip.example:443", "admin", { caPem: Buffer.from("x") }), TypeError);
  assert.throws(() => new Connection(), TypeError);
});

test("a driver takes its options over a connection, and an Exchange gives its function", { skip }, async () => {
  const lab = fixture();
  let calls = 0;
  const exchange = new Exchange(request => {
    calls += 1;
    return lab.send(request);
  });
  const shell = new TmshDriver(Connection.fixture(lab), { shell: Connection.fixture(lab) });
  await assert.rejects(Adaptor.open({ "east-a": shell }), error => {
    assert.equal(error.name, "UnsupportedError");
    assert.ok(error.message.includes("ZoneRunner"), error.message);
    return true;
  });
  const tmsh = new TmshDriver(Connection.fixture(lab), { tmui: new TmuiDriver(Connection.fixture(lab).withAccount("admin")) });
  const adaptor = await Adaptor.open(new Map([["east-a", [new RestDriver(Connection.exchange(exchange)), tmsh]]]));
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const view = await device.load({ keys: [pool] });
  assert.equal(view.get(pool).source, "rest");
  assert.ok(calls > 0);
  await adaptor.close();
  await rejectsWith(Adaptor.open({ "east-a": new RestDriver(Connection.https("bad host:x", "admin")) }),
    "bigip.connection.authority");
  for (const options of [{ caPem: "no certificate" }, { caPem: "" }, { caFile: "missing.pem" },
    { caFile: "missing.pem", caPem: "no certificate" }, { caPem: "no certificate", verifyTls: false }]) {
    await rejectsWith(Adaptor.open({ "east-a": new RestDriver(Connection.https("bigip.example", "admin", options)) }),
      "bigip.connection.ca");
  }
  await rejectsWith(Adaptor.open({ "east-a": new RestDriver(Connection.file("checkout.ucs")) }),
    "bigip.connection.carrier");
});

test("the providers take a credentials function", { skip }, async () => {
  const asked = [];
  const providers = Providers.inMemory().credentials((authority, account) => {
    asked.push([authority, account]);
    return null;
  });
  assert.throws(() => Providers.inMemory().credentials("secret"), TypeError);
  // A connection to the fixture has no login, so the function is not called.
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.fixture(fixture())) }, { providers });
  await adaptor.device("east-a").load({ keys: [adaptor.device("east-a").key("ltm/pool", POOL)] });
  assert.deepEqual(asked, []);
  await adaptor.close();
});

test("a declared workload commits through the journal in both entries", { skip }, async t => {
  const declaration = JSON.stringify({ partition: "P", name: "shop", resources: [
    { kind: "tm:ltm:pool", properties: { name: "web" } },
  ] });
  const collection = "/mgmt/shared/declarative/app-service";
  for (const [label, Entry] of [["async", Adaptor], ["sync", SyncAdaptor]]) {
    await t.test(label, async t => {
      const journal = mkdtempSync(join(tmpdir(), "bigip-declared-"));
      t.after(() => rmSync(journal, { recursive: true, force: true }));
      let posts = 0;
      const reply = (status, document) => ({ status, body: JSON.stringify(document) });
      const exchange = new Exchange(({ method, target }) => {
        if (method === "GET" && target === "/mgmt/tm/sys/version") {
          return reply(200, { entries: { version: { nestedStats: { entries: {
            Version: { description: "21.1.0.4" }, Build: { description: "0.0.3" },
          } } } } });
        }
        if (method === "GET" && target === "/mgmt/tm/sys/folder/~P") return reply(200, { fullPath: "/P" });
        if (method === "GET" && target === collection) {
          return reply(200, posts === 0 ? [] : [{ name: "shop", partition: "P" }]);
        }
        if (method === "GET" && target === collection + "/~P~shop") {
          return posts === 0 ? reply(404, { code: 404 }) : reply(200, {
            partition: "P", name: "/P/shop", resources: [
              { kind: "tm:ltm:pool", properties: { name: "web", fullPath: "/P/shop/web" } },
            ],
          });
        }
        assert.equal(method, "POST");
        assert.equal(target, collection);
        posts += 1;
        return reply(200, {});
      }, { verifiesTls: true });
      const adaptor = await Entry.open({ edge: new RestDriver(Connection.exchange(exchange)) }, {
        providers: Providers.journal(journal),
      });
      const tx = adaptor.device("edge").declaredWorkload(declaration, { owner: "shop", requestId: "create" });
      try {
        await tx.load();
        assert.ok(tx.preview().ready, JSON.stringify(tx.preview().blockers));
        assert.equal(posts, 0);
        const outcome = await tx.commit();
        assert.equal(outcome.committed, true);
        assert.equal(posts, 1);
        const run = await adaptor.run(outcome.run.id);
        assert.equal((await run.outcome()).committed, true);
      } finally {
        tx.close();
        await adaptor.close();
      }
    });
  }
});

test("the inputs of an iApp give a warning", { skip }, async () => {
  // A device with no iApp service, and a folder for it.
  const exchange = {
    send: async ({ target }) => ({
      status: target.includes("/application/service/") ? 404 : 200,
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ fullPath: "/P" }),
    }),
  };
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(exchange)) });
  const device = adaptor.device("east-a");
  const service = device.key("sys/application/service", "/P/shop.app/shop");
  const tx = device.transaction();
  tx.set(service, ["review"], JSON.stringify({ path: "/P/web", generation: 5 }));
  tx.secret(service, ["parameters"], new SecretToken("inputs", { version: "v1" }));
  await tx.load();
  const preview = tx.preview();
  // No lab record permits an iApp service, so the preview is not ready.
  assert.deepEqual(preview.blockers.map(blocker => blocker.code), ["bigip.qualify.capability"]);
  const [warning, ...others] = preview.warnings;
  assert.deepEqual(others, []);
  assert.equal(warning.target, "sys application service /P/shop.app/shop");
  assert.ok(warning.reason.includes("a double quote or a backslash"), warning.reason);
  assert.ok(Object.isFrozen(warning));
  await tx.close();
  await adaptor.close();
});
