// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { Endpoint } from "bigip-control/model";

const [mode, authority, caFile] = process.argv.slice(2);
assert.ok(mode === "async" || mode === "sync");
assert.equal(process.env.PATH, "");
const api = mode === "async" ? await import("bigip-control") : await import("bigip-control/sync");
const driver = new api.TmshDriver(api.Connection.shellOverRest(api.Connection.https(authority, "reader", { caFile })));
const options = {
  credentials(_authority, account) {
    assert.equal(account, "reader");
    return "fixture";
  },
};
const expected = { member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3" };
const query = { client: Endpoint.parse("192.0.2.1%0:51000"), listener: Endpoint.parse("192.0.2.2%0:443") };
const owner = { group: "/Common/floating", local: "/Common/local", members: ["/Common/local", "/Common/peer"] };
const local = { virtualServer: "/Common/listener", virtualAddress: "/Common/192.0.2.2" };
const floating = { ...local, owner };

const read = async (method, ...args) => {
  const result = driver[method](...args);
  assert.equal(result instanceof Promise, mode === "async");
  return result;
};
const exact = await read("exactTCPConnection", expected, query, options);
assert.deepEqual(exact.result, { match: "absent", count: 0 });
const scoped = await read("ownedTCPConnection", expected, query, owner, options);
assert.deepEqual(scoped.result, { match: "ambiguous", count: 2 });
const sample = await read("listenerTCPConnection", expected, query, local, options);
const selected = await read("listenerTCPConnection", expected, query, floating, options);
assert.equal(selected.result.match, "unique");
assert.ok(selected.result.connection.translatedSource.equals(Endpoint.parse("198.51.100.10%0:62000")));

await assert.rejects(read("listenerTCPConnection", expected, query, local, options),
  error => error instanceof api.StaleError && error.code === "bigip.preview.incomplete-baseline");
await assert.rejects(read("ownedTCPConnection", expected, query,
  { ...owner, members: [owner.local, owner.local] }, options), api.InvalidError);
await assert.rejects(read("exactTCPConnection", expected, { ...query, listener: Endpoint.parse("192.0.2.2:443") },
  options), api.InvalidError);
if (mode === "async") {
  const reason = new Error("cancel before native reads");
  await assert.rejects(read("exactTCPConnection", expected, query,
    { ...options, signal: AbortSignal.abort(reason) }), error => error === reason);
}
assert.deepEqual(sample.device, expected);
assert.ok(sample.query.client.equals(query.client));
assert.ok(sample.query.listener.equals(query.listener));
assert.equal(typeof sample.observedAtUnixNs, "bigint");
assert.ok(sample.observedAtUnixNs > 0n);
assert.equal(sample.result.match, "unique");
assert.equal(sample.result.count, 1);
const { clientSide, translatedSource, origin } = sample.result.connection;
assert.ok(clientSide.client.equals(Endpoint.parse("192.0.2.1:51000")));
assert.equal(translatedSource, null);
assert.ok(origin.equals(Endpoint.parse("198.51.100.20:8443")));
assert.ok(Object.isFrozen(sample) && Object.isFrozen(sample.result.connection));
console.log("TCP evidence verified");
