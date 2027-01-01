// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl, ...files] = process.argv.slice(2);
const { initSync, NativeProjectedSnapshot } = await import(moduleUrl);
const { inventoryLink, inventoryRows, loadedView, searchInventory } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

const known = (type, value) => ({ state: "known", value: { type, value } });
const row = (kind, path, generation, fields) => ({
  key: { kind, name: "/Common/" + path }, source: "rest", presence: "present",
  revision: generation, fields, parts: [],
});
const capture = (readAt, observations) => ({
  authority: "site", member: "machineId:lab", version: "21.1.0.1", build: "0.0.26",
  read_at_ms: readAt, observations,
});
const pools = capture(100, [
  row("ltm/pool", "back", "9007199254740993", { description: known("text", "backend") }),
  row("ltm/pool", "later", "2", { description: { state: "unread" } }),
]);
const listeners = capture(200, [
  row("ltm/virtual", "front", "7", { "default-pool": known("text", "/Common/back") }),
  row("ltm/virtual", "pending", "9", { "default-pool": known("text", "/Common/missing") }),
]);
const documents = files.length ? files.map(path => readFileSync(path, "utf8")) : [pools, listeners].map(capture => JSON.stringify(capture));
const snapshot = NativeProjectedSnapshot.fromDocuments(documents);
assert.equal(snapshot.member, "machineId:lab");
assert.equal(snapshot.version, "21.1.0.1");
assert.equal(snapshot.build, "0.0.26");
const earliest = Math.min(...documents.map(document => JSON.parse(document).read_at_ms));
assert.equal(snapshot.readAtMilliseconds, BigInt(earliest));
const view = loadedView(snapshot);
assert.equal(view.authority, "site");
assert.equal(view.size, 4);
const key = name => view.keys().find(key => key.name === "/Common/" + name);
const linked = inventoryLink(snapshot, key("front"), "default-pool");
assert.equal(linked.reason, "resolved");
assert.equal(linked.observation.key.name, "/Common/back");
assert.equal(linked.observation.revision, 9007199254740993n);
assert.deepEqual(inventoryLink(snapshot, key("pending"), "default-pool"), { reason: "not-loaded", observation: null });
assert.deepEqual(inventoryLink(snapshot, key("front"), "description"), { reason: "not-loaded", observation: null });

const scan = snapshot.scan("ltm/pool", "Common", undefined);
const identity = snapshot.scan("ltm/pool", "Common", "[]");
assert.ok(scan.sharesRevision(identity));
const named = searchInventory(snapshot, {
  criteria: [{ type: "name", text: "frnt", maxEdits: 1 },
    { type: "field", field: "default-pool", test: { match: "equals", value: { type: "text", value: "/Common/back" } } }],
  fields: [],
});
assert.ok(scan.sharesRevision(named));
const namedPage = named.page(2);
assert.deepEqual(inventoryRows(namedPage).map(row => [row.key.name, row.fields.size]), [["/Common/front", 0]]);
assert.equal(named.hasCoverage, false);
namedPage.free();
named.free();
snapshot.free();
const first = scan.page(1);
const [back] = inventoryRows(first);
const cursor = first.next();
assert.ok(cursor);
first.free();
assert.equal(back.field("description").value.value, "backend");
assert.equal(back.revision, 9007199254740993n);
const last = scan.continuePage(1, cursor);
assert.equal(inventoryRows(last)[0].key.name, "/Common/later");
assert.equal(last.next(), undefined);
assert.equal(scan.hasCoverage, false);
last.free();
cursor.free();
identity.free();
scan.free();

const refused = (code, captures) => assert.throws(
  () => NativeProjectedSnapshot.fromDocuments(captures.map(capture => JSON.stringify(capture))),
  error => JSON.parse(error).code === code,
);
refused("bigip.inventory.duplicate", [pools, pools]);
refused("bigip.inventory.authority", [pools, { ...listeners, authority: "other" }]);
refused("bigip.device.identity-changed", [pools, { ...listeners, build: "other" }]);
refused("bigip.device.identity-changed", [pools, { ...listeners, member: "machineId:other" }]);
refused("bigip.inventory.scope", []);
for (const patch of [
  { presence: "absent" }, { source: "archive" }, { key: { kind: "ltm/pool", name: "unqualified" } },
  { revision: 9007199254740992 }, { fields: { test: known("integer", "9223372036854775808") } },
  { fields: { test: known("address", "unknown") } }, { parts: [["member", {}]] },
]) refused("bigip.inventory.document", [{ ...pools, observations: [{ ...pools.observations[0], ...patch }] }]);

const types = capture(100, [row("ltm/virtual", "typed", "4", {
  destination: known("endpoint", "192.0.2.1:443"),
  "source-address": known("address", "192.0.2.2%42"),
  values: known("list", [{ type: "integer", value: "-9007199254740993" }, { type: "flag", value: true }]),
  opaque: { state: "opaque", raw: "native-token" },
  null: { state: "null" }, unset: { state: "unset" }, unread: { state: "unread" },
})]);
const typed = NativeProjectedSnapshot.fromDocuments([JSON.stringify(types)]);
const [record] = loadedView(typed).values();
assert.equal(record.field("destination").value.value, "192.0.2.1:443");
assert.equal(record.field("source-address").value.value, "192.0.2.2%42");
assert.equal(record.field("values").value.items[0].value, -9007199254740993n);
assert.equal(record.field("values").value.items[1].value, true);
assert.equal(record.field("opaque").text, "native-token");
for (const state of ["null", "unset", "unread"]) assert.equal(record.field(state).state, state);
for (const [field, ip, id] of [["destination", "192.0.2.1", 0], ["source-address", "192.0.2.2", 42]]) {
  const mode = id === 0 ? { mode: "unqualified" } : { mode: "exact", id };
  const filter = searchInventory(typed, { criteria: [{ type: "address", field, ip, routeDomain: mode }] });
  const result = filter.page(2);
  assert.deepEqual(inventoryRows(result).map(row => row.key.name), ["/Common/typed"]);
  assert.equal(filter.hasCoverage, false);
  result.free();
  filter.free();
}
const raw = searchInventory(typed, {
  criteria: [{ type: "field", field: "opaque", test: { match: "opaque-contains", value: "TOKEN" } }],
});
const rawPage = raw.page(1);
assert.deepEqual(inventoryRows(rawPage).map(row => row.key.name), ["/Common/typed"]);
rawPage.free();
raw.free();
const wrongDomain = searchInventory(typed, {
  criteria: [{ type: "address", field: "destination", ip: "192.0.2.1", routeDomain: { mode: "exact", id: 0 } }],
});
const wrongPage = wrongDomain.page(2);
assert.deepEqual(inventoryRows(wrongPage), []);
assert.equal(wrongDomain.hasCoverage, false);
wrongPage.free();
wrongDomain.free();
assert.throws(() => searchInventory(typed, { criteria: [{ type: "address", ip: "unknown" }] }),
  error => JSON.parse(error).code === "bigip.inventory.search");
typed.free();

const logProfiles = "security/log/profile";
const classificationCapture = capture(100, [
  row(logProfiles, "system", "9007199254740993", { "built-in": known("text", "enabled") }),
  { ...row(logProfiles, "unread", "13", { "built-in": { state: "unread" } }),
    classification: { kind: "system", field: "built-in", source: "rest", revision: "13" } },
  row(logProfiles, "user", "14", { "built-in": known("flag", false) }),
]);
const classified = NativeProjectedSnapshot.fromDocuments([JSON.stringify(classificationCapture)]);
const expectedClassifications = [
  { kind: "system", field: "built-in", source: "rest", revision: 9007199254740993n },
  { kind: "unknown" },
  { kind: "user", field: "built-in", source: "rest", revision: 14n },
];
assert.deepEqual([...loadedView(classified)].map(row => row.classification), expectedClassifications);
const classificationScan = classified.scan(logProfiles, "Common", "[]");
classified.free();
const classificationPage = classificationScan.page(3);
const classifiedRows = inventoryRows(classificationPage);
classificationPage.free();
classificationScan.free();
assert.deepEqual(classifiedRows.map(row => row.classification), expectedClassifications);
assert.ok(classifiedRows.every(row => row.fields.size === 0 && Object.isFrozen(row.classification)));
assert.equal(classifiedRows[0].toJSON().classification.revision, "9007199254740993");
