// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The generated classes of `bigip-control/model/<module>`, over the fixture device. The same cases as
// bindings/python/tests/model/test_kinds.py.

import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import {
  Adaptor, ArchiveDriver, Connection, Endpoint, FixtureDevice, NotLoadedError, ProbeTarget, RestDriver, SecretToken,
  UnsupportedError,
} from "bigip-control";
import * as sync from "bigip-control/sync";
import * as ltm from "bigip-control/model/ltm";
import * as sys from "bigip-control/model/sys";
import { CATALOGUE, MODULES } from "../../dist/model/_catalogue.mjs";
import { native, unwrap } from "../../dist/adaptor/call.mjs";

const POOL = "/P/checkout";
const WEB1 = "/P/web1:8443";
const WEB2 = "/P/web2:8443";

async function opened() {
  const lab = FixtureDevice.withPool(POOL, [[WEB1, 2], [WEB2, 3]]);
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) });
  return { lab, adaptor, device: adaptor.device("east-a") };
}

async function loaded() {
  const { adaptor, device } = await opened();
  const key = device.key("ltm/pool", POOL);
  const view = await device.load({ keys: [key] });
  return { adaptor, device, key, view, checkout: view.get(ltm.Pool, key) };
}

test("a class reads typed fields of an observation", async () => {
  const { adaptor, view, checkout } = await loaded();
  assert.equal(checkout.name, POOL);
  assert.equal(checkout.loadBalancingMode, "round-robin");
  assert.equal(checkout.description, null);
  assert.deepEqual([...checkout.members.keys()].sort(), [WEB1, WEB2]);
  const member = checkout.members.get(WEB1);
  assert.ok(member instanceof ltm.PoolMember);
  assert.equal(member.ratio, 2);
  assert.equal(member.parent, checkout);
  assert.equal(checkout.members.get(WEB2).ratio, 3);
  assert.equal(member.nodeName, "/P/web1");
  assert.throws(() => member.node, NotLoadedError);
  assert.deepEqual([...view.all(ltm.Pool).keys()], [POOL]);
  assert.equal(view.get(ltm.Pool, POOL), checkout);
  assert.throws(() => view.get(ltm.Pool, "/P/other"), NotLoadedError);
  assert.equal(view.get(ltm.PoolMember, member.ref), member);
  assert.throws(() => view.all(ltm.Virtual), NotLoadedError);
  assert.ok(view.all(ltm.Pool).get(POOL).ref.equals(checkout.ref));
  assert.throws(() => checkout.members.set(WEB1, member), TypeError);
  await adaptor.close();
});

test("a field that the load did not read is an error, not null", async () => {
  const { adaptor, checkout } = await loaded();
  assert.equal(checkout.fieldState("traffic-acceleration-status").state, "unread");
  assert.throws(() => checkout.trafficAccelerationStatus, error => {
    assert.ok(error instanceof NotLoadedError);
    assert.equal(error.code, "bigip.view.not-loaded");
    return true;
  });
  await adaptor.close();
});

test("classes have getters, no proxies and no dynamic properties", async () => {
  const { adaptor, checkout } = await loaded();
  assert.throws(() => { checkout.loadBalancingMode = "ratio-member"; }, TypeError);
  assert.throws(() => { checkout.noSuchField = 1; }, TypeError);
  assert.ok(Object.isFrozen(checkout));
  for (const Class of [ltm.Pool, ltm.PoolMember]) {
    assert.equal(typeof Object.getOwnPropertyDescriptor(Class.prototype, "description")?.get, "function", Class.name);
  }
  assert.equal(ltm.Pool.name, "Pool");
  await adaptor.close();
});

test("a view tells an object that the device does not have from one that the load did not read", async () => {
  const { adaptor, device } = await loaded();
  const none = ltm.Pool.keyOf(device, "/P/none");
  const view = await device.load({ keys: [none] });
  assert.equal(view.observation(none).presence, "absent");
  assert.equal(view.get(ltm.Pool, none), undefined);
  assert.equal(view.has(none), false);
  assert.throws(() => view.get(ltm.Pool, POOL), NotLoadedError);
  assert.equal((await device.load({ kind: "ltm/pool", whole: true })).get(ltm.Pool, none), undefined);
  for (const wrong of [() => view.get(none), () => view.all("ltm/pool"), () => view.get(ltm.Virtual, none)]) {
    assert.throws(wrong, error => error instanceof TypeError && error.code === "bigip.call.argument");
  }
  await adaptor.close();
});

test("a class refuses an observation of another kind", async () => {
  const { adaptor, key, view } = await loaded();
  assert.throws(() => new ltm.Virtual(view.observation(key)), TypeError);
  await adaptor.close();
});

test("an edit sets and clears fields through the transaction", async () => {
  const { lab, adaptor, device } = await opened();
  const tx = device.transaction();
  const edit = new ltm.PoolEdit(tx, ltm.Pool.keyOf(device, POOL));
  edit.set({ members: { [WEB1]: { ratio: 7 } } });
  edit.members.get(WEB2).clear("ratio");
  for (const wrong of [{ description: null }, { descripton: "typo" }, { minActiveMembers: "2" }, { allowNat: "yes" },
    { minUpMembersAction: "explode" }, { members: { [WEB1]: { ratoi: 1 } } }]) {
    assert.throws(() => edit.set({ description: "not sent", ...wrong }), { name: "InvalidError" }, JSON.stringify(wrong));
  }
  assert.throws(() => edit.clear("members.ratio"), TypeError);
  assert.throws(() => new ltm.VirtualEdit(tx, device.key("ltm/pool", POOL)), TypeError);
  assert.deepEqual(tx.preview().changes.filter(({ path }) => path[0] === "description"), []);
  assert.equal((await tx.commit()).committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 7n);
  assert.equal(lab.ratio(POOL, WEB2), 1n);
  await adaptor.close();
});

test("an edit of a pool field is in the preview, with a boolean as the word of BIG-IP", async () => {
  // The fixture device writes only members, so this checks the preview.
  const { adaptor, device } = await opened();
  const tx = device.transaction();
  new ltm.PoolEdit(tx, device.key("ltm/pool", POOL)).set({ description: "checkout", allowNat: false, monitor: undefined });
  await tx.load();
  const values = Object.fromEntries(tx.preview().changes.map(({ path, value }) => [path[0], value?.value]));
  assert.deepEqual(values, { "description": "checkout", "allow-nat": "no" });
  await adaptor.close();
});

test("add makes an object with its parts and its secrets", async () => {
  const { adaptor, device } = await opened();
  const tx = device.transaction();
  const pool = ltm.PoolEdit.add(tx, ltm.Pool.keyOf(device, "/P/new"), {
    loadBalancingMode: "ratio-member", members: { "/P/web3:80": { ratio: 5 } },
  });
  pool.members.add("/P/web4:80", { ratio: 6 });
  ltm.ProfileClientSslEdit.add(tx, ltm.ProfileClientSsl.keyOf(device, "/P/tls"), {
    certKeyChain: { shop: { cert: "/P/shop.crt", key: "/P/shop.key", passphrase: new SecretToken("shop-v1") } },
  });
  await tx.load();
  const changes = tx.preview().changes.map(({ operation, key }) => `${operation} ${key.kind} ${key.name}`);
  for (const line of ["ltm/pool /P/new", "ltm/pool/members /P/web3:80", "ltm/pool/members /P/web4:80",
    "ltm/profile/client-ssl/cert-key-chain shop"]) {
    assert.ok(changes.some(change => change.endsWith(line)), `${line} in ${changes}`);
  }
  assert.throws(() => ltm.PoolEdit.add(tx, device.key("ltm/node", "/P/n"), {}), TypeError);
  await adaptor.close();
});

test("the sync entry gives the same observations to the classes", () => {
  const lab = sync.FixtureDevice.withPool(POOL, [[WEB1, 2]]);
  const adaptor = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.fixture(lab)) });
  const device = adaptor.device("east-a");
  const key = device.key("ltm/pool", POOL);
  const checkout = new ltm.Pool(device.load({ keys: [key] }).observation(key));
  assert.equal(checkout.members.get(WEB1).ratio, 2);
  const tx = device.transaction();
  new ltm.PoolEdit(tx, key).members.get(WEB1).set({ ratio: 4 });
  assert.equal(tx.commit().committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 4n);
  adaptor.close();
});

test("a field that the device sets has no edit", async () => {
  const { adaptor, device } = await opened();
  assert.ok("fwActive" in ltm.Virtual.prototype);
  const edit = new ltm.VirtualEdit(device.transaction(), ltm.Virtual.keyOf(device, "/P/web"));
  assert.throws(() => edit.set({ fwActive: true }), { message: "VirtualEdit has no field fwActive" });
  assert.deepEqual([ltm.Pool.KIND, ltm.PoolEdit.KIND], ["ltm/pool", "ltm/pool"]);
  assert.equal(ltm.Pool.ACCESS, "manage");
  await adaptor.close();
});

test("a list of words is an array, and an empty list is not a field that is not set", async t => {
  const file = fileURLToPath(new URL("../../../../fixtures/lists.scf", import.meta.url));
  const adaptor = await Adaptor.open({ backup: new ArchiveDriver(Connection.file(file), { format: "scf" }) });
  t.after(() => adaptor.close());
  const device = adaptor.device("backup");
  const all = async Kind => [...(await device.load({ kind: Kind.KIND })).all(Kind).values()];
  const view = await device.load({ kind: "ltm/profile/http" });
  const cookies = name => view.get(ltm.ProfileHttp, `/Common/${name}`).encryptCookies;
  assert.deepEqual(["two-words", "one-word", "no-word"].map(cookies), [["session", "basket"], ["session"], []]);
  assert.ok(Object.isFrozen(cookies("two-words")));
  const [modes] = await all(ltm.ProfileHttp2);
  assert.deepEqual(modes.activationModes, ["alpn", "h3"], "also a word that the catalogue does not have");
  const [session] = await all(ltm.MessageRoutingDiameterProfileSession);
  assert.deepEqual(session.arrayAcctApplicationId, [3, 4]);

  // The settings of a device have no name.
  const sshd = await all(sys.Sshd);
  assert.equal(sshd.length, 1);
  assert.deepEqual(sshd[0].allow, ["10.0.0.0/8", "192.0.2.5", "ALL"]);

  // The destination of a monitor has an address and a port, and each can be that of the member.
  const [own] = (await all(ltm.MonitorTcp)).map(monitor => monitor.destination);
  assert.deepEqual([own.address, own.port, own.bare, String(own)], [null, 8080, false, "*:8080"]);
  const [six] = (await all(ltm.MonitorHttps)).map(monitor => monitor.destination);
  assert.deepEqual([six.address, six.port], ["2001:db8::5", 443]);
  const [one] = (await all(ltm.MonitorIcmp)).map(monitor => monitor.destination);
  assert.ok(one.bare && one.equals(ProbeTarget.parse("192.0.2.5")));
  for (const text of ["web", "*:http", "192.0.2.5:70000"]) assert.throws(() => ProbeTarget.parse(text), text);
});

test("a program goes from a virtual server to its certificate and key, and back", async () => {
  const archive = new URL("../../../../fixtures/tls-path/backup.ucs", import.meta.url).pathname;
  const adaptor = await Adaptor.open({ backup: new ArchiveDriver(Connection.file(archive), { format: "ucs" }) });
  const device = adaptor.device("backup");
  const view = await device.load({
    kind: "ltm/virtual", follow: ["profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"],
  });
  const pairs = name => view.get(ltm.Virtual, name).profiles.of(ltm.ProfileClientSsl).settled()
    .flatMap(({ value }) => [...value.certKeyChain.values()]);
  const [entry] = pairs("/Shop/checkout");
  const { cert: certificate, key } = entry;
  assert.ok(certificate instanceof sys.FileSslCert && key instanceof sys.FileSslKey);
  assert.equal(certificate.serialNumber, "4A0FC301");
  assert.ok(certificate.notBefore instanceof Date && certificate.notAfter > certificate.notBefore);
  assert.equal(certificate.matches(key), true);
  assert.equal(entry.cert, certificate, "the same object each time");

  const [other] = pairs("/Shop/mismatch");
  assert.equal(other.cert.matches(other.key), false);
  const [locked] = pairs("/Shop/locked");
  assert.throws(() => locked.cert.matches(locked.key), error => error instanceof UnsupportedError
    && error.code === "bigip.view.not-readable" && error.source === "archive" && /locked\.key public-key/.test(error.message));
  assert.throws(() => certificate.matches(certificate), TypeError);

  const profiles = certificate.usedBy.of(ltm.ProfileClientSsl);
  assert.deepEqual(profiles.flatMap(({ usedBy }) => usedBy.of(ltm.Virtual)).map(String).sort(),
    ["Virtual /Shop/checkout", "Virtual /Shop/locked"]);

  // The load followed only the client SSL profiles, so the link to the TCP profile is an error and hides no other.
  const { profiles: links } = view.get(ltm.Virtual, "/Shop/checkout");
  assert.deepEqual(links.names, ["/Common/tcp", "/Shop/shop-tls"]);
  assert.deepEqual(links.settled().map(({ status }) => status), ["rejected", "fulfilled"]);
  assert.throws(() => [...links], NotLoadedError);
  assert.equal(view.get(ltm.Virtual, "/Shop/checkout").links.profiles.get("/Shop/shop-tls").context, "clientside");
  assert.equal(view.get(ltm.Virtual, "/Shop/checkout").defaultPool, null);
  await adaptor.close();
});

test("every generated module imports and matches its types", async () => {
  assert.equal(JSON.parse(unwrap(native().interfaceModule("ltm"))).digest, CATALOGUE);
  for (const [module, name] of Object.entries(MODULES)) {
    const found = await import(`bigip-control/model/${name}`);
    const types = await readFile(new URL(`../../dist/model/${name}.d.mts`, import.meta.url), "utf8");
    assert.ok(Object.keys(found).length > 0, module);
    for (const [exported, value] of Object.entries(found)) {
      assert.equal(typeof value, "function", `${module}.${exported}`);
      // deno fmt can break the line before extends.
      assert.match(types, new RegExp(`export class ${exported}\\s+extends `), `${module}.${exported}`);
    }
  }
  await assert.rejects(import("bigip-control/model/_kinds"), { code: "ERR_PACKAGE_PATH_NOT_EXPORTED" });
});

test("a link refuses an object of another kind", async () => {
  const { adaptor, device, key, checkout } = await loaded();
  const web = device.key("ltm/virtual", "/P/web");
  const edit = new ltm.VirtualEdit(device.transaction(), web);
  assert.throws(() => edit.set({ defaultPool: web }),
    { name: "InvalidError", message: "defaultPool takes ltm/pool, not ltm/virtual" });
  for (const right of [checkout, key, POOL]) edit.set({ defaultPool: right });
  await adaptor.close();
});

test("endpoints are equal by their parts", () => {
  for (const [one, other] of [["/Common/10.0.0.1%5:any", "/Common/10.0.0.1%5:0"], ["[2001:db8:0::1]:443", "2001:db8::1.443"]]) {
    assert.ok(Endpoint.parse(one).equals(Endpoint.parse(other)), one);
    assert.equal(Endpoint.parse(one).id, Endpoint.parse(other).id);
  }
  const different = ["10.0.0.1:443", "10.0.0.1%0:443", "10.0.0.1%5:443", "10.0.0.1:80", "10.0.0.1",
    "10.0.0.2:443", "/Common/10.0.0.1:443", "/Common/App/10.0.0.1:443", "web.example.test:443"];
  assert.equal(new Set(Endpoint.parseAll(different).map(({ id }) => id)).size, different.length);
  assert.equal(Endpoint.parse("10.0.0.1:443").equals("10.0.0.1:443"), false);
});
