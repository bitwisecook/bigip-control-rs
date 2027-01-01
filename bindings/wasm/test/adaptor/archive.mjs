// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl, exampleUrl, format, path] = process.argv.slice(2);
const { initSync, NativeAdaptor, NativeDrivers } = await import(moduleUrl);
const { driverCapabilities, inventoryRows, loadedView } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

const thrown = (code, text) => error => {
  const record = JSON.parse(error);
  return record.code === code && record.message.includes(text);
};
const drivers = new NativeDrivers();
assert.throws(() => drivers.addArchive("a", "a", new Uint8Array(), "unknown"),
  thrown("bigip.archive.format", "an archive format is scf, ucs or qkview"));
const refused = (bytes, archiveFormat, code, text) => {
  const other = new NativeDrivers();
  other.addArchive("a", "a", bytes, archiveFormat);
  const adaptor = NativeAdaptor.open(other);
  assert.throws(() => adaptor.device("a").loadView("ltm/pool", [], "[]", false), thrown(code, text));
  adaptor.free();
  other.free();
};
refused(Uint8Array.of(255), "scf", "bigip.archive.encoding", "UTF-8");
refused(new TextEncoder().encode("-----BEGIN PGP MESSAGE-----"), "ucs", "bigip.archive.passphrase", "passphrase");
assert.equal(driverCapabilities.archive, "read-only");

const bytes = readFileSync(path);
const { readTopology } = await import(exampleUrl);
const topology = await readTopology(new Blob([bytes]), format);

drivers.addArchive("site", path, bytes, format);
bytes.fill(0);
const adaptor = NativeAdaptor.open(drivers);
drivers.free();
const device = adaptor.device("site");
const load = (kind, name) => {
  const native = name === undefined
    ? device.loadView(kind, [], "[]", false)
    : device.loadView(null, [device.key(kind, name)], "[]", false);
  const view = loadedView(native);
  native.free();
  return view.values();
};
const [empty] = load("ltm/pool", "/Tenant/App/empty");
assert.equal(empty.key.name, "/Tenant/App/empty");
assert.equal(empty.presence, "present");
assert.equal(empty.parts.size, 0);
assert.equal(load("ltm/pool", "/Tenant/App/missing")[0]?.presence ?? "absent", "absent");

console.log(topology.destination);
console.log(topology.pool);
const [rule] = topology.rules;
console.log(rule.name);
console.log(rule.source);
const [pool] = load("ltm/pool", topology.pool);
assert.deepEqual(topology.members, [...pool.parts.keys()]);
for (const [name, member] of pool.parts) console.log(name, member.field("node").value.value);
assert.deepEqual(topology.monitorPolicy.monitors, ["/Tenant/App/check"]);
console.log(topology.monitorPolicy.mode);
for (const { kind, interval, timeout } of topology.monitors) console.log(kind.split("/").at(-1), interval, timeout);
console.log(topology.wideIp.kind, topology.wideIp.poolLbMode, ...topology.wideIp.pools);
// An archive gives its other objects too.
for (const dns of load("gtm/pool/a").filter(({ key }) => key.kind === "gtm/pool/a"))
  console.log(dns.key.kind, dns.field("load-balancing-mode").value.value, ...[...dns.parts.values()].map(part => part.key.name));
const [omitted] = load("ltm/virtual", "/Tenant/App/without-rules");
console.log(omitted.field("rules").state === "unset" ? "no rules" : `rules are ${omitted.field("rules").state}`);
// A scan pins the view independently. Copied rows and cursors have independent lifetimes too.
const pinned = device.loadView("ltm/pool", [], "[]", false);
const scan = pinned.scan("ltm/pool", "Tenant", undefined);
const identity = pinned.scan("ltm/pool", "Tenant", "[]");
const fresh = device.loadView("ltm/pool", [], "[]", false);
const freshScan = fresh.scan("ltm/pool", "Tenant", undefined);
assert.equal(scan.sharesRevision(identity), true);
assert.equal(scan.sharesRevision(freshScan), false);
assert.throws(() => pinned.scan("ltm/pool", "Tenant", "null"),
  thrown("bigip.wasm.argument", "must be a JSON array"));
freshScan.free();
fresh.free();
pinned.free();

const first = scan.page(1);
const [back] = inventoryRows(first);
const cursor = first.next();
assert.ok(cursor);
first.free();
assert.equal(back.key.name, "/Tenant/App/backend");
assert.equal(back.field("monitor").state, "known");
assert.throws(() => identity.continuePage(1, cursor),
  thrown("bigip.inventory.continuation", "another inventory scan"));
assert.throws(() => scan.continuePage(0, cursor), thrown("bigip.wasm.argument", "positive"));
const second = scan.continuePage(3, cursor);
assert.equal(inventoryRows(second)[0].key.name, "/Tenant/App/empty");
assert.equal(second.next(), undefined);
second.free();
cursor.free();
const idPage = identity.page(4);
assert.equal(idPage.next(), undefined);
assert.deepEqual(inventoryRows(idPage).map(row => row.fields.size), [0, 0, 0, 0]);
idPage.free();
identity.free();
scan.free();

const partial = device.loadView(null, [device.key("ltm/pool", "/Tenant/App/backend")], "[]", false);
const partialScan = partial.scan("ltm/pool", "Tenant", undefined);
const partialPage = partialScan.page(10);
assert.equal(partialScan.hasCoverage, false);
assert.equal(partialPage.next(), undefined);
assert.equal(inventoryRows(partialPage).length, 1);
partialPage.free();
partialScan.free();
partial.free();
device.free();
adaptor.free();
