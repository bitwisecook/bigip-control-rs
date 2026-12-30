// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [entry, shim] = process.argv.slice(2);
const wasm = await import(entry);
const browser = await import(shim);
wasm.initSync({ module: readFileSync(new URL("./index_bg.wasm", entry)) });
const operations = [];
browser.useModule(message => {
  operations.push(JSON.parse(message).operation);
  return wasm.invoke(message);
});
assert.equal(browser.observeHTTP, undefined, "browser must have no native socket collector");
globalThis.fetch = () => { throw new Error("the verifier attempted to fetch"); };

const selection = {
  target: {
    vantage: "edge-west", scopeRevision: "checkout-v1", endpoint: "[2001:db8::80]:443",
    authority: "checkout.example", resource: "/health?view=short", httpHost: null,
    protocol: "HTTP/3", method: "HEAD",
  },
  trust: { mode: "tls", rootsSHA256: "45".repeat(32), leafSHA256: "ab".repeat(32) },
  timeoutMs: 3000,
  notBeforeUnixNs: 1798531667000000000n,
  notAfterUnixNs: 1798531668000000000n,
};

const receipt = {
  target: { ...selection.target },
  peer: "[2001:0db8:0:0:0:0:0:80]:443", local: "[2001:db8::42]:32000", observedProtocol: "HTTP/3",
  status: 302,
  verified: { name: "checkout.example", leafSHA256: "ab".repeat(32), rootsSHA256: "45".repeat(32) },
  headers: [["server-timing", "sidecar;dur=2"], ["server-timing", "backend;dur=7"], ["content-type", ""]],
  startedAtUnixNs: "1798531667000000001", headersElapsedNs: "30001234",
};

const result = browser.importHTTPProbeEvidence(selection, receipt);
assert.equal(result.startedAtUnixNs, 1798531667000000001n);
assert.equal(result.headersElapsedNs, 30001234n);
assert.equal(result.status, 302);
assert.equal(result.endpoint, selection.target.endpoint);
assert.equal(result.observedProtocol, "HTTP/3");
assert.equal(result.requestedProtocol, "HTTP/3");
assert.deepEqual(result.verified.leafSHA256, Uint8Array.from({ length: 32 }, () => 171));
assert.deepEqual(result.headers, receipt.headers);
assert.equal(Object.isFrozen(result.headers[0]), true);
const detached = structuredClone(receipt);
const original = browser.importHTTPProbeEvidence(selection, detached);
detached.headers[0][1] = "changed";
detached.verified.leafSHA256 = "11".repeat(32);
assert.equal(original.headers[0][1], "sidecar;dur=2");
assert.equal(original.verified.leafSHA256[0], 171);
assert.equal(browser.importHTTPProbeEvidence(selection, receipt).verified.leafSHA256[0], 171);

for (const mutation of [
  { target: { ...receipt.target, vantage: "east" } },
  { target: { ...receipt.target, scopeRevision: "checkout-v2" } },
  { target: { ...receipt.target, resource: "/different" } },
  { target: { ...receipt.target, method: "GET" } },
  { target: { ...receipt.target, authority: "wrong.example" } },
  { target: { ...receipt.target, httpHost: "override.example" } },
  { peer: "[2001:db8::81]:443" },
  { local: "[2001:db8::42]:0" },
  { observedProtocol: "HTTP/2" },
  { verified: null },
  { verified: { ...receipt.verified, name: "wrong.example" } },
  { verified: { ...receipt.verified, rootsSHA256: null } },
  { verified: { ...receipt.verified, leafSHA256: "44".repeat(32) } },
  { startedAtUnixNs: "1798531666999999999" },
  { startedAtUnixNs: "1798531668000000001" },
  { headersElapsedNs: "3000000000" },
  { status: 101 },
  { headers: [["set-cookie", "secret=1"]] },
  { headers: [["location", "https://other.example"]] },
  { headers: [["server-timing", "bad\r\nheader"]] },
  { headers: [["server-timing", "x".repeat(1025)]] },
  { headers: Array.from({ length: 33 }, () => ["server-timing", "over limit"]) },
]) {
  assert.throws(() => browser.importHTTPProbeEvidence(selection, { ...receipt, ...mutation }),
    error => error.code === "bigip.http.probe-evidence");
}
for (const mutation of [
  { startedAtUnixNs: "1e9" },
  { startedAtUnixNs: "-1" },
  { startedAtUnixNs: 1798531667000 },
  { status: 99 },
  { body: "unrequested response body" },
  { verified: { ...receipt.verified, leafSHA256: "f".repeat(63) } },
]) {
  assert.throws(() => browser.importHTTPProbeEvidence(selection, { ...receipt, ...mutation }), browser.InvalidError);
}
assert.throws(() => browser.importHTTPProbeEvidence(selection, { ...receipt, headers: [["server", "a".repeat(262145)]] }),
  browser.InvalidRangeError);

const plain = {
  ...selection,
  target: { ...selection.target, endpoint: "192.0.2.42:8080", protocol: "HTTP/1.1", httpHost: "service.example" },
  trust: { mode: "plain" },
};
const clearReceipt = {
  ...receipt, target: { ...plain.target }, peer: plain.target.endpoint, local: null, observedProtocol: "HTTP/1.1",
  status: 503, verified: null,
};
assert.equal(browser.importHTTPProbeEvidence(plain, clearReceipt).verified, null);
assert.throws(() => browser.importHTTPProbeEvidence(plain, { ...clearReceipt, verified: receipt.verified }),
  error => error.code === "bigip.http.probe-evidence");

operations.length = 0;
let sends = 0;
const read = async requested => {
  sends++;
  assert.equal(Object.isFrozen(requested.target), true);
  assert.deepEqual(requested, selection);
  return receipt;
};
assert.equal((await browser.readHostedHTTPProbe(selection, read)).status, 302);
assert.deepEqual(operations, ["http_probe_review", "http_probe_verify"]);
for (const invalid of [
  { timeoutMs: 0 },
  { notBeforeUnixNs: selection.notAfterUnixNs + 1n },
  { target: { ...selection.target, endpoint: "checkout.example:443" } },
  { target: { ...selection.target, resource: "//outside.example" } },
  { trust: { mode: "plain" } },
]) {
  await assert.rejects(browser.readHostedHTTPProbe({ ...selection, ...invalid }, read), browser.InvalidError);
}
assert.equal(sends, 1, "invalid requests must never call the host");

const preAbort = new AbortController();
preAbort.abort(new Error("stop before dispatch"));
await assert.rejects(browser.readHostedHTTPProbe(selection, read, preAbort.signal), error => error === preAbort.signal.reason);
const midAbort = new AbortController();
operations.length = 0;
await assert.rejects(browser.readHostedHTTPProbe(selection, async (_asked, signal) => {
  assert.equal(signal, midAbort.signal);
  sends++;
  midAbort.abort(new Error("stop while awaiting the host"));
  return receipt;
}, midAbort.signal), error => error === midAbort.signal.reason);
assert.equal(sends, 2);
assert.deepEqual(operations, ["http_probe_review"], "discard a late receipt after cancellation");

console.log("Wasm verifies owned host HTTP evidence, bounds scope and trust, and opens no network connection");
