// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import test from "node:test";

import * as async from "bigip-control";
import * as sync from "bigip-control/sync";
import { skip } from "./lab.mjs";

const selectors = [
  [{ by: "client", ip: "192.0.2.10", routeDomain: 0 }, "client-addr 192.0.2.10%0", 0n],
  [{ by: "node", ip: "2001:db8::1" }, "node-addr 2001:db8::1", 1n],
  [{ by: "poolMember", pool: "/Tenant/App/web", ip: "2001:db8::1", routeDomain: 12, port: 8443 },
    "pool /Tenant/App/web node-addr 2001:db8::1%12 node-port 8443", 1n],
];
const summary = count => `Sys::Persistent Connections\n${count ? "opaque fixture row\n" : ""}Total records returned: ${count}\n`;

class Appliance {
  verifiesTls = true;
  commands = [];
  incomplete = false;
  moves = false;

  send({ method, target, body }) {
    assert.equal(method, "POST");
    assert.equal(target, "/mgmt/tm/util/bash");
    const { utilCmdArgs: command } = JSON.parse(Buffer.from(body).toString());
    let reply;
    if (command.includes("show sys version")) {
      reply = "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n";
    } else if (command.includes("list /cm device recursive self-device base-mac")) {
      const mac = this.moves && this.commands.length ? "02" : "01";
      reply = `cm device /Common/a {\n self-device true\n base-mac 02:00:00:00:00:${mac}\n}\n`;
    } else {
      this.commands.push(command);
      const selector = selectors.find(([, match]) => command.includes(`show ltm persistence persist-records ${match}`));
      assert.ok(selector, "expected one exact persistence selector");
      reply = this.incomplete ? "Sys::Persistent Connections\nTotal records returned: 1\n" : summary(selector[2]);
    }
    return { status: 200, headers: { "Content-Type": "application/json" }, body: JSON.stringify({
      kind: "tm:util:bash:runstate", commandResult: reply + "\n__bigip_shell_status=0\n",
    }) };
  }
}

const connections = (entry, fixture) => {
  const carrier = entry.Connection.exchange(fixture);
  return { "east-a": new entry.TmshDriver(entry.Connection.shellOverRest(carrier)) };
};
const integrity = code => error => error instanceof async.IntegrityError && error.code === code;

test("packaged async and sync persistence counts preserve scope, identity and time", { skip }, async t => {
  const lab = new Appliance();
  const adaptor = await async.Adaptor.open(connections(async, lab));
  t.after(() => adaptor.close());
  const blocking = sync.Adaptor.open(connections(sync, lab));
  t.after(() => blocking.close());
  const device = adaptor.device("east-a");
  const immediate = blocking.device("east-a");
  for (const [query, , records] of selectors) {
    const start = Date.now();
    const results = [
      await device.persistenceCount(query, { signal: AbortSignal.timeout(3000) }),
      immediate.persistenceCount(query, { timeout: 3000 }),
    ];
    for (const count of results) {
      assert.deepEqual(count.device, { member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3" });
      assert.deepEqual(count.query, query);
      assert.equal(count.records, records);
      assert.ok(Object.isFrozen(count) && Object.isFrozen(count.query));
      const { secondsSinceEpoch, nanoseconds } = count.readStartedAt;
      const at = secondsSinceEpoch * 1000 + Math.floor(nanoseconds / 1e6);
      assert.ok(at >= start && at <= Date.now());
      assert.ok(nanoseconds >= 0 && nanoseconds < 1e9);
    }
  }
  assert.equal(lab.commands.length, 6);
  const [query] = selectors[0];
  const reason = new Error("cancelled fixture read");
  await assert.rejects(device.persistenceCount(query, { signal: AbortSignal.abort(reason) }), error => error === reason);
  await assert.rejects(device.persistenceCount({ ...query, pool: "/Common/wrong" }), async.InvalidError);
  const [member] = selectors[2];
  assert.throws(() => immediate.persistenceCount({ ...member, port: 0 }), async.InvalidError);
  assert.equal(lab.commands.length, 6);
  lab.incomplete = true;
  await assert.rejects(device.persistenceCount(query), integrity("bigip.persistence.reply"));
  assert.throws(() => immediate.persistenceCount(query), integrity("bigip.persistence.reply"));
  assert.equal(lab.commands.length, 8);
});

test("packaged persistence count refuses a changed physical member", { skip }, async t => {
  const lab = new Appliance();
  lab.moves = true;
  const adaptor = await async.Adaptor.open(connections(async, lab));
  t.after(() => adaptor.close());
  await assert.rejects(adaptor.device("east-a").persistenceCount(selectors[0][0]),
    integrity("bigip.device.identity-changed"));
  assert.equal(lab.commands.length, 1);
});

test("aborting an in-flight persistence read never dispatches it again", { skip, timeout: 5000 }, async t => {
  const lab = new Appliance();
  const dispatched = Promise.withResolvers();
  const wait = Promise.withResolvers();
  const release = {
    verifiesTls: true,
    async send(request) {
      const reply = lab.send(request);
      if (lab.commands.length === 1 && Buffer.from(request.body).includes("persist-records")) {
        dispatched.resolve();
        await wait.promise;
      }
      return reply;
    },
  };
  const adaptor = await async.Adaptor.open(connections(async, release));
  t.after(() => adaptor.close());
  const device = adaptor.device("east-a");
  const stop = new AbortController();
  const read = device.persistenceCount(selectors[0][0], { signal: stop.signal });
  try {
    await dispatched.promise;
    const reason = new Error("cancelled after dispatch");
    stop.abort(reason);
    await assert.rejects(read, error => error === reason);
  } finally {
    wait.resolve();
  }
  assert.equal(lab.commands.length, 1);
});

test("decodes the exact unsigned record count before JavaScript can round it", async () => {
  const { persistenceCountOf } = await import("../../dist/adaptor/persistence.mjs");
  const evidence = persistenceCountOf(`{
    "device": {"member":"baseMac:02:00:00:00:00:01","version":"21.1.0.4","build":"0.0.3"},
    "query": {"by":"client","address":{"ip":"192.0.2.10","route_domain":null}},
    "read_started_at": {"secs_since_epoch":1798514220,"nanos_since_epoch":1},
    "records":18446744073709551615
  }`);
  assert.equal(evidence.records, 18446744073709551615n);
});
