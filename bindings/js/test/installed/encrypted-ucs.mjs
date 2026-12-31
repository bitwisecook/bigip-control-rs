// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import * as asyncApi from "bigip-control";
import * as syncApi from "bigip-control/sync";

const data = Buffer.concat([Buffer.of(0x8c), Buffer.from("verified archive body tail")]);
const request = {
  member: "machineId:edge", version: "21.1.0.4", build: "0.0.3", name: "reviewed.ucs",
  size: data.length, sha256: createHash("sha256").update(data).digest("hex"),
};
const options = { maxBytes: BigInt(data.length) };
const receipt = {
  member: request.member, version: request.version, build: request.build, size: BigInt(data.length), sha256: request.sha256,
};

function fixture(api, { corrupt = false } = {}) {
  const calls = [];
  const stage = [];
  let flushes = 0;
  let versions = 0;
  const driver = new api.RestDriver(api.Connection.exchange({
    verifiesTls: true,
    send({ method, target, headers }) {
      assert.equal(method, "GET");
      if (target === "/mgmt/tm/auth/user/ucs-reader") {
        return { status: 200, body: JSON.stringify({ partitionAccess: [{ name: "all-partitions", role: "admin" }] }) };
      }
      if (target === "/mgmt/tm/sys/version") {
        versions += 1;
        return { status: 200, body: JSON.stringify({ entries: { v: { nestedStats: { entries: {
          Version: { description: request.version }, Build: { description: request.build },
        } } } } }) };
      }
      if (target === "/mgmt/tm/cm/device") {
        return { status: 200, body: JSON.stringify({ items: [{ selfDevice: true, machineId: "edge" }] }) };
      }
      assert.equal(target, "/mgmt/shared/file-transfer/ucs-downloads/reviewed.ucs");
      const range = Object.entries(headers).find(([name]) => name.toLowerCase() === "content-range")?.[1];
      calls.push(range);
      if (calls.length === 1) {
        assert.equal(range, "0-26/0");
        return { status: 200, headers: { "Content-Range": "0-21/27" }, body: data.subarray(0, 22) };
      }
      assert.equal(calls.length, 2);
      assert.equal(range, "22-26/0");
      return { status: 200, headers: { "Content-Range": "22-26/27" },
        body: corrupt ? Buffer.from(" fail") : data.subarray(22) };
    },
  }).withAccount("ucs-reader"));
  return {
    calls, driver, stage,
    get flushes() { return flushes; },
    get versions() { return versions; },
    sink: {
      write(bytes) { stage.push(Buffer.from(bytes)); },
      flush() { flushes += 1; },
    },
  };
}

for (const [mode, api] of [["async", asyncApi], ["sync", syncApi]]) {
  const f = fixture(api);
  const adaptor = await api.Adaptor.open({ edge: f.driver });
  try {
    const output = mode === "async" ? { async write(bytes) { f.sink.write(bytes); }, flush: f.sink.flush } : f.sink;
    const result = await adaptor.device("edge").downloadEncryptedUCS(request, output, options);
    assert.deepEqual(result, receipt);
    assert.ok(Object.isFrozen(result));
    assert.deepEqual(Buffer.concat(f.stage), data);
    assert.equal(f.flushes, 1);
    assert.equal(f.versions, 2);
  } finally {
    await adaptor.close();
  }
}

{
  const f = fixture(syncApi, { corrupt: true });
  const adaptor = syncApi.Adaptor.open({ edge: f.driver });
  try {
    assert.throws(() => adaptor.device("edge").downloadEncryptedUCS(request, f.sink, options),
      { code: "bigip.file.digest" });
    assert.equal(f.calls.length, 2);
    assert.equal(f.flushes, 0);
  } finally {
    adaptor.close();
  }
}

{
  const f = fixture(asyncApi);
  const adaptor = await asyncApi.Adaptor.open({ edge: f.driver });
  const cause = new Error("private staging write failed");
  try {
    await assert.rejects(adaptor.device("edge").downloadEncryptedUCS(request,
      { async write() { throw cause; }, flush: f.sink.flush }, options),
    error => error.code === "bigip.file.sink" && error.cause === cause);
    assert.equal(f.calls.length, 1);
    assert.equal(f.flushes, 0);
  } finally {
    await adaptor.close();
  }
}

{
  const f = fixture(asyncApi);
  const adaptor = await asyncApi.Adaptor.open({ edge: f.driver });
  const abort = new AbortController();
  const cause = new Error("caller cancelled");
  const started = Promise.withResolvers();
  const release = Promise.withResolvers();
  const output = {
    async write(bytes) { started.resolve(); await release.promise; f.sink.write(bytes); },
    flush: f.sink.flush,
  };
  const pending = adaptor.device("edge").downloadEncryptedUCS(request, output, { ...options, signal: abort.signal });
  const rejected = assert.rejects(pending, error => error === cause);
  try {
    await Promise.race([started.promise, pending]);
    abort.abort(cause);
    const pendingUntilRelease = await Promise.race([
      pending.then(() => false, () => false), new Promise(resolve => setImmediate(() => resolve(true))),
    ]);
    assert.ok(pendingUntilRelease);
  } finally {
    release.resolve();
    await rejected;
    await adaptor.close();
  }
  assert.equal(f.stage.length, 1);
  assert.equal(f.calls.length, 1);
  assert.equal(f.flushes, 0);
}

console.log("Node encrypted UCS: verified staging in both entry points, integrity, writer error and joined abort");
