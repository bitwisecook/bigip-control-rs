// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { AsyncLocalStorage } from "node:async_hooks";
import { spawnSync } from "node:child_process";
import { lookup } from "node:dns/promises";
import { readFile } from "node:fs/promises";
import { inspect } from "node:util";
import { Worker } from "node:worker_threads";
import { BigipError, Connection, Exchange, IntegrityError, RestDriver } from "bigip-control";
import { Connection as SyncConnection, RestDriver as SyncRestDriver } from "bigip-control/sync";

const SECRET = "sentinel-hunter2";
const entry = import.meta.resolve("bigip-control");
const version = JSON.stringify({
  entries: { version: { nestedStats: { entries: { Version: { description: "21.1.0.1" }, Build: { description: "0.0.26" } } } } },
});
const machine = JSON.stringify({ items: [{ selfDevice: true, machineId: "lab" }] });

/** A device in memory that has one monitor. */
class Device {
  requests = [];
  headers = { "Content-Type": "application/json", "Set-Cookie": ["a=1", "b=é"], "X-None": undefined };
  beforeAnswer = () => {};

  send = async request => {
    assert.ok(!Object.keys(request.headers).some(name => name.toLowerCase() === "authorization"));
    this.requests.push(request);
    const { status } = await this.beforeAnswer(request) ?? {};
    const answer = (normal, body) => ({ status: status ?? normal, headers: this.headers, body });
    switch (request.target) {
      case "/mgmt/tm/sys/version": return answer(200, version);
      case "/mgmt/tm/cm/device": return answer(200, Buffer.from(machine));
      default: return answer(404, '{"code":404,"message":"The requested object was not found."}');
    }
  };

  // The device is in this process.
  driver() { return new RestDriver(Connection.exchange(new Exchange(this.send, { verifiesTls: true }))); }
}

async function fails(promise, type) {
  const error = await promise.then(() => assert.fail("expected an error"), reason => reason);
  assert.ok(error instanceof type, inspect(error));
  assert.ok(!error.message.includes("sentinel"));
  return error;
}

const readVersion = driver => driver.route("/mgmt/tm/sys/version").get();

test("a read gives a Promise, and the error of the driver is the cause", async () => {
  const device = new Device();
  const driver = device.driver();
  const response = await readVersion(driver);
  assert.equal(response.status, 200);
  assert.equal(response.text(), version);
  assert.deepEqual(response.headerEntries.filter(([name]) => name === "set-cookie").map(([, value]) => value), ["a=1", "b=é"]);
  assert.ok(device.requests.every(({ body }) => body === null));

  const offline = new Error(SECRET);
  device.beforeAnswer = () => { throw offline; };
  for (const read of [
    () => readVersion(driver), () => driver.sampleRuleTiming("/Common/rule"), () => driver.sampleConnections(443),
    () => driver.declaredApplications(), () => driver.declaredApplication("/Common/shop"),
  ]) {
    const error = await fails(read(), BigipError);
    assert.equal(error.cause, offline, `${read}: ${error.message}`);
  }
  // The error of one call is not the cause of the next one.
  assert.equal((await fails(driver.route("not a route").get(), BigipError)).cause, undefined);
});

const lookupTarget = "/mgmt/tm/sys/connection?options=" +
  "cs-client-addr,2001:db8::80%257,cs-client-port,4321,ss-server-port,8443,all-properties";
const flowQuery = { endpoints: { client: { ip: "2001:db8::80", routeDomain: 7, port: 4321 }, origin: { port: 8443 } }, maxRows: 10 };

function flowDevice() {
  const state = { requests: [], origin: 8443 };
  state.send = request => {
    state.requests.push(request.target);
    assert.equal(request.method, "GET");
    assert.equal(request.body, null);
    if (request.target === "/mgmt/tm/sys/version") return { status: 200, body: version };
    if (request.target === "/mgmt/tm/cm/device") return { status: 200, body: machine };
    assert.equal(request.target, lookupTarget);
    const body = `{"kind":"tm:sys:connection:connectionstats","selfLink":"https://localhost${lookupTarget}&ver=21.1.0.1",
      "entries":{"row":{"nestedStats":{"entries":{
        "csClientAddr":{"description":"2001:db8::80%7"},"csClientPort":{"value":4321},
        "csServerAddr":{"description":"192.0.2.9"},"csServerPort":{"value":443},
        "ssClientAddr":{"description":"192.0.2.10"},"ssClientPort":{"value":3210},
        "ssServerAddr":{"description":"198.51.100.10"},"ssServerPort":{"value":${state.origin}},
        "csBytesIn":{"value":18446744073709551615},"protocol":{"value":6},"slot":{"description":"1"}
      }}}}}`;
    return { status: 200, headers: { "X-F5-API-Status": "sampled" }, body };
  };
  return state;
}

function checkFlow(sample) {
  assert.equal(sample.device.member, "machineId:lab");
  assert.deepEqual(sample.query, flowQuery);
  assert.ok(Math.abs(Date.now() - sample.readStartedAt.secondsSinceEpoch * 1000) < 10_000);
  assert.ok(sample.readStartedAt.nanoseconds >= 0 && sample.readStartedAt.nanoseconds < 1e9);
  assert.equal(sample.warning, "sampled");
  assert.equal(sample.connections.length, 1);
  const [row] = sample.connections;
  assert.deepEqual(row.client, { ip: "2001:db8::80", routeDomain: 7, port: 4321 });
  assert.equal(row.listener.port, 443);
  assert.equal(row.appliance.port, 3210);
  assert.equal(row.origin.port, 8443);
  assert.equal(row.clientLeg.bytesReceived, 18446744073709551615n);
  assert.equal(row.originLeg.bytesReceived, null);
  assert.ok(Object.isFrozen(row.origin));
}

test("scoped connection lookup preserves scope and counters in async and sync Node", async () => {
  const fixture = flowDevice();
  const driver = new RestDriver(Connection.exchange(fixture.send));
  const sync = new SyncRestDriver(SyncConnection.exchange(fixture.send));
  checkFlow(await driver.lookupConnections(flowQuery));
  checkFlow(sync.lookupConnections(flowQuery));
  fixture.origin = 8444;
  assert.equal((await fails(driver.lookupConnections(flowQuery), IntegrityError)).code, "bigip.rest.reply");
  assert.throws(() => sync.lookupConnections(flowQuery), { code: "bigip.rest.reply" });
  assert.equal(fixture.requests.filter(target => target === lookupTarget).length, 4);
});

test("scoped connection lookup rejects invalid filters before transport and honours abort", async () => {
  const fixture = flowDevice();
  const driver = new RestDriver(Connection.exchange(fixture.send));
  for (const query of [
    { ...flowQuery, maxRows: 0 },
    { ...flowQuery, endpoints: {} },
    { ...flowQuery, endpoints: { peer: { port: 443 } } },
    { ...flowQuery, endpoints: { client: { routeDomain: 7 } } },
    { ...flowQuery, endpoints: { origin: { port: 65536 } } },
  ]) await assert.rejects(driver.lookupConnections(query));
  const reason = new Error("cancel the lookup");
  await assert.rejects(driver.lookupConnections(flowQuery, { signal: AbortSignal.abort(reason) }), error => error === reason);
  assert.deepEqual(fixture.requests, []);
});

test("an answer must be a correct HTTP response", async () => {
  const send = give => readVersion(new RestDriver(Connection.exchange(
    ({ target }) => target.endsWith("/device") ? { status: 200, body: machine } : give())));
  for (const answer of [
    undefined, {}, ...[-1, 0, 99, 1000, 65736, "200", NaN].map(status => ({ status })), { status: 200, body: 5 },
    ...[{ "not a name": "text" }, { "X-Text": "two\nlines" }, { "X-Text": "a\0b" }, { "X-Text": "€" }]
      .map(headers => ({ status: 200, headers })),
  ]) assert.ok((await fails(send(() => answer), BigipError)).cause instanceof TypeError, inspect(answer));
  for (const give of [
    () => new Response(version, { headers: { "X-Note": "café" } }),
    () => ({ status: 200, headers: new Headers({ "X-Note": "café" }), body: version }),
    () => ({ status: 200, headers: [["X-Note", "café"]], body: new TextEncoder().encode(version).buffer }),
  ]) {
    const response = await send(give);
    assert.equal(response.text(), version);
    assert.equal(response.headers.get("x-note"), "café");
  }
});

test("operations do not wait for each other", { timeout: 30_000 }, async () => {
  const device = new Device();
  const driver = device.driver();
  device.beforeAnswer = async () => { await Promise.all([readFile(new URL(import.meta.url)), lookup("localhost")]); };
  const storage = new AsyncLocalStorage();
  const answers = await Promise.all(Array.from({ length: 64 }, () => readVersion(driver)));
  assert.ok(answers.every(({ status }) => status === 200));
  let nested;
  device.beforeAnswer = async () => {
    device.beforeAnswer = () => {};
    nested = await readVersion(driver);
    assert.equal(storage.getStore(), "request 7");
  };
  assert.equal((await storage.run("request 7", () => readVersion(driver))).status, 200);
  assert.equal(nested.status, 200);
});

test("no driver, connection or provider shows a function of the program or its result", async () => {
  const exchange = new Exchange(function sentinel() {});
  const settings = { credentials: () => SECRET, secrets: () => SECRET };
  const driver = new RestDriver(Connection.exchange(exchange));
  for (const holder of [exchange, driver, driver.route("/mgmt/tm/sys/version"), settings]) {
    const text = inspect(holder, { depth: 9, showHidden: true }) + JSON.stringify(holder) + String(holder);
    assert.ok(!text.includes("sentinel"), text);
  }
  assert.throws(() => new Exchange(), TypeError);
});

test("an abort ends the wait of a raw read with its reason", async () => {
  const reason = new Error("the program does not wait");
  const stop = new AbortController();
  const driver = new RestDriver(Connection.exchange(() => { stop.abort(reason); return new Promise(() => {}); }));
  const read = signal => driver.route("/mgmt/tm/sys/version").get({}, { signal });
  await assert.rejects(read(stop.signal), error => error === reason);
  await assert.rejects(read(stop.signal), error => error === reason);
});

const never = `import { Connection, RestDriver } from ${JSON.stringify(entry)};
const driver = new RestDriver(Connection.exchange(() => { globalThis.started?.(); return new Promise(() => {}); }));
const read = signal => driver.route("/mgmt/tm/sys/version").get({}, { signal });`;

test("a signal ends a call to a driver that gives no answer, and then the program can stop", () => {
  const run = spawnSync(process.execPath, ["--input-type=module", "-"], { input: `${never}\nawait read(AbortSignal.timeout(50)).catch(() => {});`, timeout: 20_000 });
  assert.equal(run.error, undefined);
  assert.equal(run.status, 0, run.stderr.toString());
});

test("a worker thread can stop during an operation", { timeout: 60_000 }, async () => {
  const source = `${never}
import { parentPort } from "node:worker_threads";
let left = 8;
globalThis.started = () => { if (--left === 0) parentPort.postMessage("waits"); };
for (let index = 0; index < 8; ++index) read();
setInterval(() => {}, 1000);`;
  for (let index = 0; index < 5; ++index) {
    const worker = new Worker(new URL(`data:text/javascript,${encodeURIComponent(source)}`));
    await new Promise((resolve, reject) => { worker.once("message", resolve).once("error", reject); });
    assert.equal(await worker.terminate(), 1);
  }
  assert.equal((await readVersion(new Device().driver())).status, 200);
});

test("native REST inventories keep field state and exact generations in both entries", async () => {
  const target = "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
    + "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0";
  const send = request => {
    assert.equal(request.method, "GET");
    switch (request.target) {
      case "/mgmt/tm/sys/version": return { status: 200, body: version };
      case "/mgmt/tm/cm/device": return { status: 200, body: machine };
      case target: return {
        status: 200,
        body: '{"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":1,"items":['
          + '{"name":"probe","partition":"Common","fullPath":"/Common/probe","generation":9007199254740993,"interval":5}]}',
      };
      default: assert.fail(`unexpected route ${request.target}`);
    }
  };
  const selection = { authority: "site", kind: "ltm/monitor/http", partition: "Common",
    fields: ["interval"], pageSize: 2, maxRows: 2 };
  const asynchronous = new RestDriver(Connection.exchange(new Exchange(send, { verifiesTls: true })));
  const synchronous = new SyncRestDriver(SyncConnection.exchange(send));
  for (const result of [await asynchronous.inventory(selection), synchronous.inventory(selection)]) {
    assert.equal(result.authority, "site");
    assert.equal(result.member, "machineId:lab");
    assert.equal(result.version, "21.1.0.1");
    assert.equal(result.build, "0.0.26");
    assert.ok(result.readAtMilliseconds > 0);
    assert.equal(result.observations.length, 1);
    const [row] = result.observations;
    assert.equal(row.key.name, "/Common/probe");
    assert.equal(row.revision, 9007199254740993n);
    assert.deepEqual(row.field("interval"), { name: "interval", state: "known", value: { type: "integer", value: 5n } });
  }
});

const memoryWindow = () => ({
  dataset: "memory",
  start: new Date(1_700_000_000_000),
  end: new Date(1_700_000_110_000),
  resolutionSeconds: 30,
});

function rrdExchange({ change = false, beforeReturn } = {}) {
  let reads = 0;
  let exchanges = 0;
  return {
    verifiesTls: true,
    get reads() { return reads; },
    get exchanges() { return exchanges; },
    send(request) {
      exchanges++;
      const { target } = request;
      if (target === "/mgmt/tm/sys/version") return { status: 200, body: version };
      if (target === "/mgmt/tm/cm/device") {
        const body = reads && change
          ? JSON.stringify({ items: [{ selfDevice: true, machineId: "other" }] }) : machine;
        return { status: 200, body };
      }
      assert.equal(target, "/mgmt/tm/util/bash");
      assert.equal(request.method, "POST");
      assert.ok(Buffer.from(request.body).toString().includes(
        "rrdtool fetch /var/rrd/memory AVERAGE --resolution 30 --start 1700000000 --end 1700000110"));
      reads++;
      const response = { status: 200, body: JSON.stringify({
        kind: "tm:util:bash:runstate",
        commandResult: "Rtmmused Rtmmmemory\n1700000040: NaN 0\n1700000100: 25.25 90\n\n__bigip_shell_status=0\n",
      }) };
      return beforeReturn ? beforeReturn().then(() => response) : response;
    },
  };
}

test("both native entries copy the verified RRD window, cadence and nullable rows", async () => {
  const asyncPeer = rrdExchange();
  const syncPeer = rrdExchange();
  const query = memoryWindow();
  const asynchronous = new RestDriver(Connection.exchange(asyncPeer)).rrdHistory(query);
  query.start.setTime(1);
  const synchronous = new SyncRestDriver(SyncConnection.exchange(syncPeer)).rrdHistory(memoryWindow());
  for (const sample of [await asynchronous, synchronous]) {
    assert.deepEqual(sample.device, { member: "machineId:lab", version: "21.1.0.1", build: "0.0.26" });
    assert.deepEqual(sample.query, memoryWindow());
    assert.ok(sample.readStartedAt.getTime() > 0);
    assert.deepEqual(sample.columns, ["Rtmmmemory", "Rtmmused"]);
    assert.equal(sample.observedStepSeconds, 60);
    assert.deepEqual(sample.rows, [
      { time: new Date(1_700_000_040_000), values: [0, null] },
      { time: new Date(1_700_000_100_000), values: [90, 25.25] },
    ]);
  }
  assert.equal(asyncPeer.reads, 1);
  assert.equal(syncPeer.reads, 1);
});

test("RRD history refuses invalid windows without I/O and checks identity after the utility", async () => {
  const peer = rrdExchange({ change: true });
  const driver = new RestDriver(Connection.exchange(peer));
  await assert.rejects(driver.rrdHistory({ ...memoryWindow(), start: new Date(1_700_000_000_001) }), RangeError);
  const cancelled = new Error("cancelled");
  await assert.rejects(driver.rrdHistory(memoryWindow(), { signal: AbortSignal.abort(cancelled) }),
    error => error === cancelled);
  assert.equal(peer.exchanges, 0);
  const failure = await fails(driver.rrdHistory(memoryWindow()), BigipError);
  assert.equal(failure.code, "bigip.device.identity-changed");
  assert.equal(peer.reads, 1);
});

test("an abort ends the RRD wait while the exchange is still serving one utility read", { timeout: 5000 }, async () => {
  const started = Promise.withResolvers();
  const release = Promise.withResolvers();
  const peer = rrdExchange({ beforeReturn() { started.resolve(); return release.promise; } });
  const controller = new AbortController();
  const waiting = new RestDriver(Connection.exchange(peer)).rrdHistory(memoryWindow(), { signal: controller.signal });
  try {
    await Promise.race([started.promise, waiting.then(() => assert.fail("RRD history returned before the utility"))]);
    const reason = new Error("held RRD wait cancelled");
    controller.abort(reason);
    await assert.rejects(waiting, error => error === reason);
    assert.equal(peer.reads, 1);
  } finally {
    release.resolve();
  }
});

test("native snapshot scans page through pinned observations without another exchange", async () => {
  const request = (kind, fields) => ({ authority: "site", kind, partition: "Common", fields, pageSize: 10 });
  const requests = [request("ltm/pool", ["description"]), request("ltm/virtual", ["default-pool"])];
  const calls = [];
  const send = request => {
    calls.push(request.target);
    assert.equal(request.method, "GET");
    assert.equal(request.body, null);
    const target = new URL(request.target, "https://sdk.invalid");
    const ok = body => ({ status: 200, body });
    switch (target.pathname) {
      case "/mgmt/tm/cm/device": return ok(machine);
      case "/mgmt/tm/sys/version": return ok(version);
      case "/mgmt/tm/ltm/pool":
        assert.equal(target.searchParams.get("$filter"), "partition eq Common");
        return ok(`{"kind":"tm:ltm:pool:poolcollectionstate","totalItems":2,"items":[
          {"name":"later","partition":"Common","fullPath":"/Common/later","generation":1,"description":"other"},
          {"name":"back","partition":"Common","fullPath":"/Common/back","generation":9007199254740993,"description":"backend"}]}`);
      case "/mgmt/tm/ltm/virtual":
        return ok(`{"kind":"tm:ltm:virtual:virtualcollectionstate","totalItems":2,"items":[
          {"name":"front","partition":"Common","fullPath":"/Common/front","generation":7,"pool":"/Common/back"},
          {"name":"pending","partition":"Common","fullPath":"/Common/pending","generation":9,"pool":"/Common/missing"}]}`);
      default: assert.fail(`unexpected request ${request.target}`);
    }
  };
  const asynchronous = new RestDriver(Connection.exchange(async request => send(request)));
  const synchronous = new SyncRestDriver(SyncConnection.exchange(send));
  for (const capture of [() => asynchronous.inventorySnapshot(requests), () => synchronous.inventorySnapshot(requests)]) {
    const snapshot = await capture();
    assert.equal(snapshot.authority, "site");
    assert.equal(snapshot.member, "machineId:lab");
    assert.equal(snapshot.version, "21.1.0.1");
    assert.equal(snapshot.build, "0.0.26");
    assert.ok(snapshot.readAtMilliseconds > 0);
    const before = calls.length;
    const view = snapshot.view();
    assert.equal(view.size, 4);
    const key = name => view.keys().find(key => key.name === "/Common/" + name);
    const linked = snapshot.link(key("front"), "default-pool");
    assert.equal(linked.reason, "resolved");
    assert.equal(linked.observation.key.name, "/Common/back");
    assert.deepEqual(snapshot.link(key("pending"), "default-pool"), { reason: "not-loaded", observation: null });

    const scan = snapshot.scan({ kind: "ltm/pool", partition: "Common" });
    const identity = snapshot.scan({ kind: "ltm/pool", fields: [] });
    const search = snapshot.search({
      criteria: [{ type: "name", text: "frnt", maxEdits: 1 },
        { type: "field", field: "default-pool", test: { match: "equals", value: { type: "text", value: "/Common/back" } } }],
      fields: [],
    });
    assert.ok(scan.sharesRevision(search));
    assert.equal(search.hasCoverage, false);
    assert.deepEqual(search.page(2).rows.map(row => [row.key.name, row.fields.size]), [["/Common/front", 0]]);
    search.close();
    assert.ok(scan.sharesRevision(identity));
    assert.equal(scan.hasCoverage, false);
    snapshot.close();
    assert.throws(() => snapshot.view(), { code: "ERR_BIGIP_CLOSED" });
    const first = scan.page(1);
    assert.equal(first.rows[0].key.name, "/Common/back");
    assert.equal(first.rows[0].revision, 9007199254740993n);
    assert.equal(first.rows[0].field("description").state, "known");
    assert.ok(first.next);
    assert.throws(() => identity.page(1, first.next), BigipError);
    assert.throws(() => scan.page(0, first.next), RangeError);
    assert.equal(identity.page(1).rows[0].field("description").state, "unread");
    const last = scan.page(1, first.next);
    assert.equal(last.rows[0].key.name, "/Common/later");
    assert.equal(last.next, null);
    assert.equal(scan.page(1, first.next).rows[0].key.name, "/Common/later");
    scan.close();
    identity[Symbol.dispose]();
    assert.throws(() => scan.page(1), { code: "ERR_BIGIP_CLOSED" });
    assert.equal(view.size, 4);
    assert.equal(calls.length, before);
  }
  assert.equal(calls.filter(target => target.includes("/mgmt/tm/ltm/")).length, 4);
  const exported = JSON.parse(await asynchronous.inventoryDocument(requests[0]));
  const syncExported = JSON.parse(synchronous.inventoryDocument(requests[1]));
  assert.equal(exported.member, "machineId:lab");
  assert.equal(exported.observations.find(row => row.key.name === "/Common/back").revision, "9007199254740993");
  assert.equal(syncExported.observations[0].fields["default-pool"].value.value, "/Common/back");


  const before = calls.length;
  const aborted = AbortSignal.abort(new Error("stop capture"));
  await assert.rejects(asynchronous.inventorySnapshot(requests, { signal: aborted }), error => error === aborted.reason);
  assert.equal(calls.length, before);
  const controller = new AbortController();
  const during = new RestDriver(Connection.exchange(() => {
    controller.abort(aborted.reason);
    return new Promise(() => {});
  }));
  await assert.rejects(during.inventorySnapshot(requests, { signal: controller.signal }), error => error === aborted.reason);
  await assert.rejects(asynchronous.inventorySnapshot([requests[0], requests[0]]), { code: "bigip.inventory.duplicate" });
});

test("native scoped refresh keeps prior revisions and only rereads selected collections", async t => {
  const pool = { authority: "site", kind: "ltm/pool", partition: "Common", fields: ["description"] };
  const virtual = { ...pool, kind: "ltm/virtual", fields: ["default-pool"] };
  const selected = [];
  let generation = "9007199254740993";
  let onPool = null;
  let virtualFails = false;
  const cause = new Error("fixture virtual unavailable");
  const send = request => {
    assert.equal(request.method, "GET");
    assert.equal(request.body, null);
    const target = new URL(request.target, "https://sdk.invalid");
    const ok = body => ({ status: 200, body });
    switch (target.pathname) {
      case "/mgmt/tm/cm/device": return ok(machine);
      case "/mgmt/tm/sys/version": return ok(version);
      case "/mgmt/tm/ltm/pool": {
        selected.push(pool.kind);
        assert.equal(target.searchParams.get("$filter"), "partition eq Common");
        const response = ok('{"kind":"tm:ltm:pool:poolcollectionstate","totalItems":1,"items":['
          + '{"name":"back","partition":"Common","fullPath":"/Common/back","generation":'
          + generation + ',"description":"backend"}]}');
        return onPool === null ? response : onPool(response);
      }
      case "/mgmt/tm/ltm/virtual":
        selected.push(virtual.kind);
        if (virtualFails) throw cause;
        return ok('{"kind":"tm:ltm:virtual:virtualcollectionstate","totalItems":1,"items":['
          + '{"name":"front","partition":"Common","fullPath":"/Common/front","generation":7,"pool":"/Common/back"}]}');
      default: assert.fail(`unexpected request ${request.target}`);
    }
  };

  const set = await new RestDriver(Connection.exchange(async request => send(request))).inventorySet([pool, virtual]);
  t.after(() => set.close());
  const first = set.snapshot();
  t.after(() => first.close());
  const oldScan = first.scan(pool);
  t.after(() => oldScan.close());
  const virtualTime = set.projection(virtual).readAtMilliseconds;
  assert.equal(oldScan.page(1).rows[0].revision, 9007199254740993n);
  selected.length = 0;
  await set.refresh([]);
  await assert.rejects(() => set.refresh([{ ...pool, partition: "Other" }]), BigipError);
  assert.deepEqual(selected, []);

  generation = "9007199254740994";
  await set.refresh([pool, pool]);
  assert.deepEqual(selected, [pool.kind]);
  assert.equal(set.projection(virtual).readAtMilliseconds, virtualTime);
  const current = set.snapshot();
  t.after(() => current.close());
  const currentScan = current.scan(pool);
  t.after(() => currentScan.close());
  assert.equal(oldScan.sharesRevision(currentScan), false);
  assert.equal(currentScan.page(1).rows[0].revision, 9007199254740994n);

  generation = "9007199254740995";
  virtualFails = true;
  await assert.rejects(() => set.refresh([pool, virtual]), error => error instanceof BigipError && error.cause === cause);
  assert.equal(set.projection(pool).observations[0].revision, 9007199254740994n);
  virtualFails = false;

  const abort = new AbortController();
  const stopped = new Error("stop in-flight scoped refresh");
  let releasePool;
  const enteredPool = new Promise(entered => {
    onPool = response => new Promise(resolve => {
      releasePool = () => resolve(response);
      entered();
    });
  });
  const pending = set.refresh([pool], { signal: abort.signal });
  await enteredPool;
  assert.throws(() => set.snapshot(), { code: "bigip.inventory.busy" });
  abort.abort(stopped);
  releasePool();
  await assert.rejects(pending, error => error === stopped);
  onPool = null;
  const settleDeadline = Date.now() + 5_000;
  let retained;
  while (retained === undefined) {
    try {
      retained = set.projection(pool);
    } catch (error) {
      if (error.code !== "bigip.inventory.busy" || Date.now() >= settleDeadline) throw error;
      await new Promise(resolve => setImmediate(resolve));
    }
  }
  set.close();
  assert.throws(() => set.snapshot(), { code: "ERR_BIGIP_CLOSED" });
  assert.equal(retained.observations[0].revision, 9007199254740994n);
  assert.equal(oldScan.page(1).rows[0].revision, 9007199254740993n);

  const syncSet = new SyncRestDriver(SyncConnection.exchange(send)).inventorySet([pool, virtual]);
  t.after(() => syncSet.close());
  selected.length = 0;
  generation = "9007199254740996";
  assert.equal(syncSet.refresh([pool], { timeout: 1_000 }), undefined);
  assert.deepEqual(selected, [pool.kind]);
  assert.equal(syncSet.projection(pool).observations[0].revision, 9007199254740996n);
});
