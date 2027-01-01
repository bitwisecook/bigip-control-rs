// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

const [moduleUrl, browserUrl] = process.argv.slice(2);
const { initSync, invoke, verifyRrdArchive } = await import(moduleUrl);
const { importRrdArchive, readHostedRrdArchive, useModule } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

const data = Uint8Array.of(82, 82, 68, 0, 48, 48, 48, 51, 0, 0xff, 0x80, 42);
const origin = { authority: "east", device: { member: "lab", version: "21.1.0", build: "0.0.4" }, bootId: "boot-a" };
const request = { dataset: "cpu", maxBytes: data.length };
const sha256 = bytes => createHash("sha256").update(bytes).digest("hex");
const receipt = {
  origin, dataset: request.dataset, consistency: "coordinated-read", length: data.length, sha256: sha256(data),
};
const capture = { before: origin, after: origin, receipt, data };
const metadata = JSON.stringify({ ...request, expected: origin, before: origin, after: origin, receipt });

useModule(invoke);
assert.throws(() => importRrdArchive(request, origin, capture), { code: "bigip.call.no-native" });
await assert.rejects(readHostedRrdArchive(request, origin, () => assert.fail("host called without verifier")),
  { code: "bigip.call.no-native" });
useModule(invoke, { verifyRrdArchive });
const archive = importRrdArchive(request, origin, capture);
assert.deepEqual(archive.data, data);
assert.deepEqual(archive.receipt, receipt);
assert.ok(Object.isFrozen(archive.receipt.origin.device));
assert.ok(Object.isFrozen(archive.receipt));
archive.data[0] = 0;
assert.equal(data[0], 82);
assert.equal(importRrdArchive(request, origin, capture).data[0], 82);

const padded = Uint8Array.of(1, ...data, 2).subarray(1, data.length + 1);
const foreign = runInNewContext("new Uint8Array(input)", { input: data });
for (const image of [padded, foreign]) {
  assert.deepEqual(importRrdArchive(request, origin, { ...capture, data: image }).data, data);
}
for (const image of [new Uint8Array(new SharedArrayBuffer(data.length)), new DataView(data.buffer),
  new Uint16Array(data), { [Symbol.toStringTag]: "Uint8Array", buffer: data.buffer, byteLength: data.length }]) {
  assert.throws(() => importRrdArchive(request, origin, { ...capture, data: image }), { class: "invalid" });
}
const sealedView = new Uint8Array(data);
Object.defineProperty(sealedView, "byteLength", { value: 1 });
assert.throws(() => importRrdArchive({ ...request, maxBytes: 1 }, origin, { ...capture, data: sealedView }),
  { code: "bigip.rrd.archive-size" });
// A raw Wasm caller also gets the byte limit before any image copy.
assert.throws(() => verifyRrdArchive(metadata, Uint8Array.of(...data, 0)),
  thrown => JSON.parse(thrown).code === "bigip.rrd.archive-size");

for (const altered of [
  { before: { ...origin, authority: "west" } },
  { after: { ...origin, bootId: "boot-b" } },
  { receipt: { ...receipt, origin: { ...origin, device: { ...origin.device, build: "0.0.5" } } } },
]) {
  assert.throws(() => importRrdArchive(request, origin, { ...capture, ...altered }),
    { code: "bigip.device.identity-changed" });
}
const badHeader = Uint8Array.from(data);
badHeader[0] = 0;
for (const altered of [
  { receipt: { ...receipt, consistency: "unverified" } },
  { receipt: { ...receipt, dataset: "memory" } },
  { receipt: { ...receipt, length: data.length - 1 } },
  { receipt: { ...receipt, sha256: "1".repeat(64) } },
  { data: badHeader, receipt: { ...receipt, sha256: sha256(badHeader) } },
]) {
  assert.throws(() => importRrdArchive(request, origin, { ...capture, ...altered }),
    { code: "bigip.rrd.archive-receipt" });
}

const signal = new AbortController().signal;
let calls = 0;
const hosted = await readHostedRrdArchive(request, origin, async (selection, expected, seen) => {
  ++calls;
  assert.deepEqual(selection, request);
  assert.deepEqual(expected, origin);
  assert.ok(Object.isFrozen(expected.device));
  assert.equal(seen, signal);
  return capture;
}, signal);
assert.equal(calls, 1);
assert.deepEqual(hosted.data, data);

const cause = new Error("cancelled archive");
await assert.rejects(readHostedRrdArchive(request, origin, () => assert.fail("already cancelled"),
  AbortSignal.abort(cause)), error => error === cause);
const controller = new AbortController();
const started = Promise.withResolvers();
const finish = Promise.withResolvers();
const pending = readHostedRrdArchive(request, origin, () => {
  started.resolve();
  return finish.promise;
}, controller.signal);
await started.promise;
controller.abort(cause);
await assert.rejects(pending, error => error === cause);
finish.resolve({ get data() { assert.fail("late capture was accessed"); } });
await Promise.resolve();

console.log("browser raw RRD: ok");
