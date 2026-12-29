// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { AsyncLocalStorage } from "node:async_hooks";
import { createHash } from "node:crypto";
import { once } from "node:events";
import test from "node:test";
import { runInNewContext } from "node:vm";
import { Worker } from "node:worker_threads";
import * as asyncApi from "bigip-control";
import * as syncApi from "bigip-control/sync";

const bytes = Buffer.concat([Buffer.from("RRD\0" + "0003\0", "ascii"), Buffer.from(Array.from({ length: 20 }, (_, i) => i))]);
const origin = { authority: "east", device: { member: "lab", version: "21.1.0", build: "0.0.4" }, bootId: "boot-a" };
const request = { dataset: "cpu", maxBytes: bytes.length };
const sha256 = content => createHash("sha256").update(content).digest("hex");
const receipt = {
  origin, dataset: request.dataset, consistency: "coordinated-read", length: bytes.length, sha256: sha256(bytes),
};

const open = api => api.Adaptor.open({
  east: new api.RestDriver(api.Connection.exchange(() => assert.fail("raw RRD used the device driver"))),
});

function fixture({ content = bytes, evidence = receipt, first = origin, last = first, onRead, onClose } = {}) {
  const limits = [];
  let reads = 0, offset = 0, opens = 0, receipts = 0, closes = 0;
  let received;
  return {
    limits,
    get origins() { return reads; },
    get opens() { return opens; },
    get receipts() { return receipts; },
    get closes() { return closes; },
    get received() { return received; },
    origin() { return reads++ === 0 ? first : last; },
    open(expected, scope) {
      opens++;
      received = [expected, scope];
      return {
        read(limit) {
          limits.push(limit);
          if (onRead) return onRead(limit);
          const data = content.subarray(offset, offset + Math.min(limit, 7));
          offset += data.length;
          return data;
        },
        receipt() { receipts++; return evidence; },
        close() { closes++; return onClose?.(); },
      };
    },
  };
}

test("raw RRD returns owned bytes through both native entries", async () => {
  const context = new AsyncLocalStorage();
  const a = await open(asyncApi);
  const aFixture = fixture();
  const provider = {
    async origin() {
      assert.equal(context.getStore(), "archive");
      await new Promise(resolve => setImmediate(resolve));
      return aFixture.origin();
    },
    async open(expected, scope) {
      assert.equal(context.getStore(), "archive");
      const stream = aFixture.open(expected, scope);
      return {
        async read(limit) {
          assert.equal(context.getStore(), "archive");
          await new Promise(resolve => setImmediate(resolve));
          return runInNewContext("new Uint8Array(chunk)", { chunk: stream.read(limit) });
        },
        async receipt() { return stream.receipt(); },
        async close() { stream.close(); },
      };
    },
  };
  const asynchronous = await context.run("archive", () => a.device("east").rrdArchive(request, origin, provider));
  const s = open(syncApi);
  const sFixture = fixture();
  const synchronous = s.device("east").rrdArchive(request, origin, sFixture);
  a.close();
  s.close();

  for (const [result, mock] of [[asynchronous, aFixture], [synchronous, sFixture]]) {
    assert.ok(result.data instanceof Uint8Array);
    assert.deepEqual(Buffer.from(result.data), bytes);
    assert.deepEqual(result.receipt, receipt);
    assert.deepEqual(mock.received, [origin, request]);
    assert.ok(Object.isFrozen(mock.received[0].device));
    assert.equal(mock.origins, 2);
    assert.equal(mock.opens, 1);
    assert.equal(mock.receipts, 1);
    assert.equal(mock.closes, 1);
    assert.equal(mock.limits.at(-1), 1);
  }
  asynchronous.data[0] = 0;
  assert.equal(bytes[0], 82);
  assert.equal(synchronous.data[0], 82);
});

test("raw RRD refuses invalid scope before opening and closes on bad evidence", async () => {
  const adaptor = await open(asyncApi);
  const device = adaptor.device("east");
  const untouched = fixture();
  await assert.rejects(device.rrdArchive({ ...request, maxBytes: 0 }, origin, untouched), RangeError);
  await assert.rejects(device.rrdArchive(request, { ...origin, authority: "west" }, untouched),
    { code: "bigip.device.identity-changed" });
  assert.equal(untouched.origins, 0);
  assert.equal(untouched.opens, 0);

  const corrupt = Buffer.concat([Buffer.from("X"), bytes.subarray(1)]);
  const cases = [
    [fixture({ content: Buffer.concat([bytes, Buffer.of(99)]) }), "bigip.rrd.archive-size"],
    [fixture({ evidence: { ...receipt, sha256: "0".repeat(64) } }), "bigip.rrd.archive-receipt"],
    [fixture({ evidence: { ...receipt, dataset: "memory" } }), "bigip.rrd.archive-receipt"],
    [fixture({ evidence: { ...receipt, consistency: "unverified" } }), "bigip.rrd.archive-receipt"],
    [fixture({ content: corrupt, evidence: { ...receipt, sha256: sha256(corrupt) } }), "bigip.rrd.archive-receipt"],
    [fixture({ last: { ...origin, bootId: "boot-b" } }), "bigip.device.identity-changed"],
    [fixture({ onRead: limit => new Uint8Array(limit + 1) }), "bigip.rrd.archive-provider"],
    [fixture({ onRead: () => new Uint8Array(new SharedArrayBuffer(1)) }), "bigip.rrd.archive-provider"],
  ];
  for (const [mock, code] of cases) {
    await assert.rejects(device.rrdArchive(request, origin, mock), { code });
    assert.equal(mock.closes, 1, code);
  }
  adaptor.close();
});

test("raw RRD callback failures preserve their cause and close", async () => {
  const adaptor = await open(asyncApi);
  const device = adaptor.device("east");
  const cause = new Error("private provider details");
  for (const settings of [{ onRead: () => Promise.reject(cause) }, { onClose: () => Promise.reject(cause) }]) {
    const mock = fixture(settings);
    await assert.rejects(device.rrdArchive(request, origin, mock), error => {
      assert.ok(error instanceof asyncApi.BigipError);
      assert.equal(error.code, "bigip.rrd.archive-provider");
      assert.equal(error.cause, cause);
      assert.doesNotMatch(error.message, /private provider details/);
      return true;
    });
    assert.equal(mock.closes, 1);
  }
  adaptor.close();
});

test("raw RRD abort discards late bytes and closes the opened stream", { timeout: 5000 }, async () => {
  const adaptor = await open(asyncApi);
  const device = adaptor.device("east");
  const abort = new AbortController();
  const cause = new Error("cancelled archive");
  const entered = Promise.withResolvers();
  const release = Promise.withResolvers();
  const closed = Promise.withResolvers();
  const mock = fixture({
    onRead: () => {
      entered.resolve();
      return release.promise;
    },
    onClose: () => closed.resolve(),
  });
  const result = device.rrdArchive(request, origin, mock, { signal: abort.signal });
  await entered.promise;
  abort.abort(cause);
  await assert.rejects(result, error => error === cause);
  release.resolve(bytes);
  await closed.promise;
  assert.equal(mock.limits.length, 1);
  assert.equal(mock.receipts, 0);
  assert.equal(mock.closes, 1);

  const untouched = fixture();
  await assert.rejects(device.rrdArchive(request, origin, untouched, { signal: abort.signal }), error => error === cause);
  assert.equal(untouched.origins, 0);
  adaptor.close();
});

test("the sync archive rejects async callbacks and closes their streams", { timeout: 5000 }, async () => {
  const adaptor = open(syncApi);
  const device = adaptor.device("east");
  const mock = fixture({ onRead: async () => bytes });
  assert.throws(() => device.rrdArchive(request, origin, mock), { code: "bigip.rrd.archive-provider" });
  assert.equal(mock.receipts, 0);
  assert.equal(mock.closes, 1);

  const opened = Promise.withResolvers();
  const closed = Promise.withResolvers();
  const late = fixture({ onClose: () => closed.resolve() });
  assert.throws(() => device.rrdArchive(request, origin, { origin: late.origin, open: () => opened.promise }),
    { code: "bigip.rrd.archive-provider" });
  opened.resolve(late.open(origin, request));
  await closed.promise;
  assert.equal(late.limits.length, 0);
  assert.equal(late.closes, 1);
  adaptor.close();
});

test("terminating a worker can release an unanswered archive callback", { timeout: 5000 }, async () => {
  const worker = new Worker(`
    const { parentPort, workerData } = require("node:worker_threads");
    (async () => {
      const { Adaptor, RestDriver, Connection } = await import(workerData.entry);
      const adaptor = await Adaptor.open({ east: new RestDriver(Connection.exchange(() => {
        throw new Error("unexpected driver I/O");
      })) });
      await adaptor.device("east").rrdArchive(workerData.request, workerData.origin, {
        origin: () => workerData.origin,
        open: () => ({
          read() {
            parentPort.postMessage("reading");
            return new Promise(() => {});
          },
          receipt() { throw new Error("unexpected receipt"); },
          close() {},
        }),
      });
    })().catch(error => { throw error; });
  `, { eval: true, workerData: { entry: import.meta.resolve("bigip-control"), origin, request } });
  try {
    assert.deepEqual(await once(worker, "message"), ["reading"]);
    assert.equal(await worker.terminate(), 1);
  } finally {
    await worker.terminate();
  }
});
