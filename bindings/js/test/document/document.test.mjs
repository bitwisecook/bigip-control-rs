// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The generated classes of `bigip-control/document/<engine>`.

import test from "node:test";
import assert from "node:assert/strict";
import { inspect } from "node:util";
import { Adaptor, Connection, FixtureDevice, InvalidError, NotFoundError, NotLoadedError, RestDriver } from "bigip-control";
import { DeviceLink, DocumentNode, DocumentObject, UnknownObject } from "bigip-control/document";
import * as as3 from "bigip-control/document/as3";
import * as onboarding from "bigip-control/document/do";
import * as fast from "bigip-control/document/fast";
import * as ltm from "bigip-control/model/ltm";

const POOL = "/P/checkout";

const adc = application => ({
  class: "ADC", schemaVersion: "3.54.0", shop: { class: "Tenant", web: { class: "Application", ...application } },
});
const device = (common, more = {}) => ({
  class: "Device", schemaVersion: "1.47.0", ...more, Common: { class: "Tenant", ...common },
});
const codeOf = (Type, code) => error => {
  assert.ok(error instanceof Type, String(error));
  assert.equal(error.code, code);
  return true;
};

test("a link gives the object of the document, and usedBy goes back", () => {
  const document = as3.parse(adc({
    service: { class: "Service_HTTP", virtualAddresses: ["192.0.2.1"], pool: "pool" },
    pool: { class: "Pool", monitors: ["http", { use: "health" }], members: [{ servicePort: 80 }] },
    health: { class: "Monitor", monitorType: "http", receive: "ok" },
  }));
  assert.deepEqual(document.findings, []);
  const web = document.root.objects.get("shop").objects.get("web");
  const service = web.objects.get("service");
  assert.ok(service instanceof as3.ServiceHttp);
  assert.equal(service.pool, web.objects.of(as3.Pool).get("pool"));
  assert.equal(service.pool, document.at("/shop/web/pool"));
  const [word, health] = service.pool.monitors;
  assert.equal(word, "http");
  assert.ok(health instanceof as3.MonitorHttp && health instanceof as3.Monitor);
  assert.equal(health.receive, "ok");
  assert.deepEqual(service.pool.node.usedBy.map(({ object, path }) => [object, path]),
    [[service, "/shop/web/service/pool"]]);
  assert.equal(health.node.parent, web);
  assert.equal(health.node.name, "health");
  assert.deepEqual(document.all(as3.Monitor), [health]);
});

test("a property that is not there gives its default or null, and has tells", () => {
  const [pool] = as3.parse(adc({ pool: { class: "Pool", label: "x" } })).all(as3.Pool);
  assert.equal(pool.loadBalancingMode, "round-robin");
  assert.equal(pool.members, null);
  assert.equal(pool.node.has("loadBalancingMode"), false);
  assert.equal(pool.node.has("label"), true);
  const [self] = onboarding.parse(device({ self: { class: "SelfIp", address: "192.0.2.1/24" } })).all(onboarding.SelfIp);
  assert.equal(self.trafficGroup.path, "/Common/traffic-group-local-only");
  assert.throws(() => self.vlan, codeOf(InvalidError, "bigip.document.missing"));
});

test("a value of a wrong type and a link to nothing throw at the read, and not before", () => {
  const document = as3.parse(adc({
    service: { class: "Service_HTTP", virtualAddresses: ["192.0.2.1"], virtualPort: [], pool: "none", iRules: ["pool"] },
    pool: { class: "Pool" },
  }));
  const [service] = document.all(as3.ServiceHttp);
  assert.equal(document.findings.length, 1);
  assert.equal(document.findings[0].level, "error");
  assert.throws(() => service.virtualPort, codeOf(InvalidError, "bigip.document.type"));
  assert.throws(() => service.pool, codeOf(NotFoundError, "bigip.document.no-object"));
  assert.throws(() => service.iRules, codeOf(InvalidError, "bigip.document.type"));
});

test("a class or a word that the types do not have gives a general object", () => {
  const document = onboarding.parse(device({
    later: { class: "Later", size: 5 }, license: { class: "License", licenseType: "later" },
  }));
  const { objects } = document.root.Common;
  for (const name of ["later", "license"]) assert.ok(objects.get(name) instanceof UnknownObject, name);
  assert.equal(objects.get("later").node.json.size, 5);
  assert.deepEqual(document.findings.map(({ level }) => level), ["warning", "warning"]);
});

test("Declarative Onboarding takes text for a number, and a pointer", () => {
  const document = onboarding.parse(device({
    first: { class: "VLAN", tag: "4094", interfaces: [{ name: 1.1, tagged: "true" }] },
    second: { class: "VLAN", tag: "/Credentials/0/tag", interfaces: [] },
    third: { class: "VLAN", tag: "/Credentials/1/tag", interfaces: [] },
  }, { Credentials: [{ tag: "7" }] }));
  const [first, second, third] = document.all(onboarding.Vlan);
  assert.equal(first.tag, 4094);
  assert.deepEqual([first.interfaces[0].name, first.interfaces[0].tagged], ["1.1", true]);
  assert.equal(second.tag, 7);
  assert.throws(() => third.tag, codeOf(NotFoundError, "bigip.document.no-object"));
});

test("a time is a Date, and a map is a ReadonlyMap", () => {
  const document = as3.parse({ ...adc({}), controls: { class: "Controls", archiveTimestamp: "2026-12-24T18:30:00Z" } });
  assert.equal(document.root.controls.archiveTimestamp.getTime(), Date.UTC(2026, 11, 24, 18, 30));
  const [external] = as3.parse(adc({
    monitor: { class: "Monitor", monitorType: "external", script: { url: "https://example.net/a" }, environmentVariables: { A: "1" } },
  })).all(as3.MonitorExternal);
  assert.deepEqual([...external.environmentVariables], [["A", "1"]]);
  assert.throws(() => external.environmentVariables.set("B", "2"));
});

test("FAST selects the parameters with the name of the template", () => {
  const document = fast.parse({
    name: "bigip-fast-templates/http",
    parameters: { tenant_name: "shop", application_name: "web", virtual_address: "192.0.2.1", pool_members: [{ serverAddresses: ["198.51.100.1"] }] },
  });
  assert.ok(document.root instanceof fast.FastApplicationDefinitionBigipFastTemplatesHttp);
  assert.ok(document.root.parameters instanceof fast.HttpParameters);
  assert.deepEqual(document.root.parameters.pool_members[0].serverAddresses, ["198.51.100.1"]);
  const other = fast.parse({ name: "mine/other", parameters: { size: 5 } });
  assert.equal(other.root.parameters.size, 5);
});

test("no error, finding or output of console.log shows a secret", () => {
  const document = onboarding.parse(device({
    "hush-name": { class: "SnmpCommunity", name: "hush-real", access: 5, ipv6: "hush-flag" },
    admin: { class: "User", userType: "regular", password: "hush-password", passwrod: "hush-typo" },
    wrong: { class: "VLAN", tag: "hush-tag" },
  }));
  const [community] = document.all(onboarding.SnmpCommunity);
  const errors = ["ipv6"].map(name => { try { return community[name]; } catch (error) { return inspect(error); } });
  const shown = [inspect(document, { depth: 9 }), inspect(community), ...errors, JSON.stringify(document.findings)].join("\n");
  assert.doesNotMatch(shown, /hush/);
  assert.match(shown, /<secret>/);
  assert.match(shown, /\/Common\/\*\/ipv6/);
  // The document itself is complete, because a program sends it.
  assert.match(JSON.stringify(document), /hush-password/);
  assert.throws(() => as3.parse('{"passphrase": "hush'), error => {
    assert.doesNotMatch(inspect(error), /hush/);
    return codeOf(InvalidError, "bigip.call.argument")(error);
  });
});

test("a link to the device finds its object in a view", async t => {
  const adaptor = await Adaptor.open({
    "east-a": new RestDriver(Connection.fixture(FixtureDevice.withPool(POOL, [["/P/web1:80", 1]]))),
  });
  t.after(() => adaptor.close());
  const box = adaptor.device("east-a");
  const service = (path, name = "pool") => as3.parse(adc({
    service: { class: "Service_HTTP", virtualAddresses: ["192.0.2.1"], [name]: { bigip: path } },
  })).all(as3.ServiceHttp)[0];
  const link = service(POOL).pool;
  assert.ok(link instanceof DeviceLink);
  assert.deepEqual([link.path, link.kinds], [POOL, ["ltm/pool"]]);
  const view = await box.load({ keys: [ltm.Pool.keyOf(box, POOL)] });
  assert.equal(link.find(view), ltm.Pool.find(view, POOL));
  assert.throws(() => service("/P/other").pool.find(view), error => error instanceof NotLoadedError || error instanceof NotFoundError);
  assert.throws(() => service("/P/t", "profileHTTP").profileHTTP.find(view), NotLoadedError);
});

test("a document cannot change, and only parse makes objects", () => {
  const source = adc({ pool: { class: "Pool" } });
  const document = as3.parse(source);
  source.shop.web.pool.label = "later";
  const [pool] = document.all(as3.Pool);
  assert.equal(pool.label, null);
  assert.throws(() => { pool.label = "x"; }, TypeError);
  assert.throws(() => { pool.node.json.label = "x"; }, TypeError);
  for (const Type of [as3.Pool, DocumentObject, DocumentNode, DeviceLink]) assert.throws(() => new Type(), InvalidError);
  assert.throws(() => as3.parse(5), InvalidError);
  assert.throws(() => document.at("shop"), InvalidError);
  assert.equal(document.at("/shop/none"), undefined);
});
