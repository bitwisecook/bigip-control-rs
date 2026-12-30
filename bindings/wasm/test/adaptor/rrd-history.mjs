// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, browserUrl] = process.argv.slice(2);
const { initSync, invoke, useBrowserClock } = await import(moduleUrl);
const { decodeRrdHistory, readHostedRrdHistory, useModule } = await import(browserUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });
useBrowserClock();
useModule(invoke);

const query = {
  dataset: "memory", start: new Date(1700000000000), end: new Date(1700000110000), resolutionSeconds: 30,
};
const text = "Rtmmused Rtmmmemory\n1699999980: 50 90\n1700000040: NaN 0\n1700000100: 25.25 90\n1700000160: 40 95\n";
const history = decodeRrdHistory(query, text);
assert.deepEqual(history.query, query);
assert.deepEqual(history.columns, ["Rtmmmemory", "Rtmmused"]);
assert.equal(history.observedStepSeconds, 60);
assert.deepEqual(history.rows.map(row => [row.time.getTime(), row.values]),
  [[1700000040000, [0, null]], [1700000100000, [90, 25.25]]]);
assert.ok(!("device" in history));
assert.throws(() => decodeRrdHistory(query, text.replace("25.25", "inf")), { code: "bigip.rrd.reply" });
assert.throws(() => decodeRrdHistory(query, text.replaceAll("Rtmmused", "Rtmmmemory")), { code: "bigip.rrd.reply" });
assert.throws(() => decodeRrdHistory(query, "x".repeat(32769)), { code: "bigip.rrd.budget" });
assert.throws(() => decodeRrdHistory(query, "π".repeat(16385)), { code: "bigip.rrd.budget" });
assert.throws(() => decodeRrdHistory({ ...query, resolutionSeconds: 0 }, text), RangeError);
const unavailable = JSON.parse(invoke(JSON.stringify({version: 1, operation: "rrd_history", input: {}})));
assert.match(unavailable.error.message, /needs a driver/);

const device = { member: "machineId:lab", version: "21.1.0.4", build: "0.0.3" };
const controller = new AbortController();
const readStartedAt = new Date(1710000000000);
const host = { ...history, device: { ...device }, readStartedAt };
let calls = 0;
const result = await readHostedRrdHistory(query, device, async (window, target, signal) => {
  ++calls;
  assert.deepEqual(window, query);
  assert.deepEqual(target, device);
  assert.equal(signal, controller.signal);
  return host;
}, controller.signal);
assert.equal(calls, 1);
host.device.member = "other";
host.readStartedAt.setTime(0);
host.rows[0].time.setTime(0);
assert.deepEqual(result.device, device);
assert.equal(result.readStartedAt.getTime(), 1710000000000);
assert.equal(result.rows[0].time.getTime(), 1700000040000);
assert.deepEqual(result.rows[0].values, [0, null]);

await assert.rejects(readHostedRrdHistory(query, device, async () => host), { code: "bigip.device.identity-changed" });
await assert.rejects(readHostedRrdHistory(query, device, async () => ({
  ...result, query: { ...query, resolutionSeconds: 35 },
})), { code: "bigip.rrd.reply" });
await assert.rejects(readHostedRrdHistory(query, device, async () => ({
  ...result, columns: [...result.columns].reverse(),
})), { code: "bigip.rrd.reply" });
await assert.rejects(readHostedRrdHistory(query, device, async () => ({
  ...result, rows: [result.rows[1], result.rows[0]],
})), { code: "bigip.rrd.reply" });
await assert.rejects(readHostedRrdHistory({ ...query, end: new Date(1710000000000) }, device, async () => {
  assert.fail("over-budget query dispatched");
}), { class: "invalid" });
controller.abort();
await assert.rejects(readHostedRrdHistory(query, device, async () => {
  assert.fail("cancelled query dispatched");
}, controller.signal), { name: "AbortError" });
const inFlight = new AbortController();
await assert.rejects(readHostedRrdHistory(query, device, async () => {
  inFlight.abort();
  return result;
}, inFlight.signal), { name: "AbortError" });
const held = new AbortController();
const started = Promise.withResolvers();
const finish = Promise.withResolvers();
const waiting = readHostedRrdHistory(query, device, async () => {
  started.resolve();
  return finish.promise;
}, held.signal);
await started.promise;
held.abort();
await assert.rejects(waiting, { name: "AbortError" });
finish.resolve(result);
console.log("Browser RRD: installed Wasm decoder and explicitly hosted read verified");
