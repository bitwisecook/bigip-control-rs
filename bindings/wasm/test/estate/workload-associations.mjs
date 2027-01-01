// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl] = process.argv.slice(2);
const { initSync, invoke, NativeAssociationIndex, verifyWorkloadAssociations } = await import(moduleUrl);
const { AssociationEstate, objectKey, useModule } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

useModule(invoke);
assert.throws(() => AssociationEstate.open(["east"]), { code: "bigip.call.no-native" });
const moduleBinding = { verify: verifyWorkloadAssociations, NativeAssociationIndex };
useModule(invoke, { workloadAssociations: moduleBinding });
assert.throws(() => AssociationEstate.open(["east", "east"]), { class: "invalid" });
const scope = ["east", "west"];
const estate = AssociationEstate.open(scope);
scope.push("foreign");
const key = objectKey({ kind: "ltm/pool", name: "/Common/web" }).part("ltm/pool/members", "/Common/node:80");
const object = { authority: "east", key };
const workload = { provider: "registry", name: "web" };
const otherWorkload = { ...workload, name: "other" };
const selector = { by: "workload", workload };
const row = { workload, object, ambiguity: "shared pool" };
const other = { workload: otherWorkload, object };
const source = { source: "registry", revision: "42", associations: [row] };
const partial = { source: "annotations", revision: null, partialReason: "one site offline", associations: [] };

const snapshot = estate.index([{ ...source, associations: [row, other] }, partial]);
row.ambiguity = "changed after indexing";
const forward = snapshot.workloadAssociations(selector);
assert.equal(forward.sources[0].associations.length, 1);
assert.equal(forward.sources[0].associations[0].ambiguity, "shared pool");
assert.equal(forward.sources[1].revision, null);
assert.equal(forward.sources[1].partialReason, "one site offline");
const reverse = snapshot.workloadAssociations({ by: "object", object });
assert.deepEqual(reverse.sources[0].associations.map(item => item.workload.name), ["web", "other"]);
assert.ok(reverse.lookup.object.key.equals(key));
assert.equal(reverse.lookup.object.key.parent.name, "/Common/web");
assert.equal(snapshot.workloadAssociations({ by: "workload", workload: { ...workload, name: "absent" } })
  .sources[0].associations.length, 0);
assert.throws(() => snapshot.workloadAssociations({ by: "object", object: { ...object, authority: "foreign" } }),
  { code: "bigip.adaptor.authority" });
snapshot.close();
snapshot.close();
assert.equal(reverse.lookup.object.key.name, "/Common/node:80");
assert.ok(Object.isFrozen(reverse.sources[0].associations[0]));
assert.throws(() => snapshot.workloadAssociations(selector), { class: "invalid" });

assert.throws(() => estate.index([{ ...source, revision: null }]), { code: "bigip.observation.invalid" });
assert.throws(() => estate.index([source, source]), { code: "bigip.observation.invalid" });
assert.throws(() => estate.index([{ ...source, associations: [row, row] }]), { code: "bigip.observation.invalid" });
assert.throws(() => estate.index([{ ...source, associations: [{ ...row, object: { ...object, authority: "foreign" } }] }]),
  { code: "bigip.adaptor.authority" });
assert.throws(() => estate.index([{ ...source, associations: [{
  ...row, object: { ...object, key: key.parent.part("ltm/pool/members", "name\0part") },
}] }]), { code: "bigip.observation.invalid" });

const hosted = await estate.workloadAssociations(selector, received => {
  assert.deepEqual(received, selector);
  assert.ok(Object.isFrozen(received.workload));
  return [source, partial];
});
assert.equal(hosted.sources[0].associations[0].ambiguity, row.ambiguity);
assert.deepEqual((await estate.workloadAssociations(selector, () => [])).sources, []);
await assert.rejects(estate.workloadAssociations(selector, () => [{ ...source, associations: [other] }]),
  { code: "bigip.observation.invalid" });
await assert.rejects(estate.workloadAssociations({ by: "object", object: { ...object, authority: "foreign" } },
  () => assert.fail("out-of-scope callback")), { code: "bigip.adaptor.authority" });
const failure = new Error("transport failure");
await assert.rejects(estate.workloadAssociations(selector, () => { throw failure; }),
  error => error.code === "bigip.observation.invalid" && error.cause === failure);

const aborted = new AbortController();
aborted.abort(new Error("cancelled before lookup"));
await assert.rejects(estate.workloadAssociations(selector, () => assert.fail("aborted callback"), aborted.signal),
  aborted.signal.reason);

const controller = new AbortController();
let late;
let entered;
const started = new Promise(resolve => { entered = resolve; });
const pending = estate.workloadAssociations(selector, (_, signal) => {
  assert.equal(signal, controller.signal);
  return new Promise(resolve => { late = resolve; entered(); });
}, controller.signal);
await started;
controller.abort(new Error("cancelled during lookup"));
await assert.rejects(pending, controller.signal.reason);
late([source]);

useModule(invoke, { workloadAssociations: {
  ...moduleBinding, verify: () => assert.fail("redirected across modules"),
} });
assert.equal((await estate.workloadAssociations(selector, () => [source])).sources[0].revision, "42");

console.log("WebAssembly workload associations passed");
