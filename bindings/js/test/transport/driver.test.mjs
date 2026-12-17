// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { AsyncLocalStorage } from "node:async_hooks";
import { spawnSync } from "node:child_process";
import { lookup } from "node:dns/promises";
import { readFile } from "node:fs/promises";
import { inspect } from "node:util";
import { Worker } from "node:worker_threads";
import { BindingError, CustomRestDriver, SecretError, SecretToken, createClient } from "../../index.mjs";

const SECRET = "sentinel-hunter2";
const entry = new URL("../../index.mjs", import.meta.url).href;
const probe = new SecretToken("checkout-probe");
const version = JSON.stringify({
  entries: { version: { nestedStats: { entries: { Version: { description: "21.1.0.1" }, Build: { description: "0.0.26" } } } } },
});
const machine = JSON.stringify({ items: [{ selfDevice: true, machineId: "lab" }] });

/** A device in memory that has one monitor. */
class Device {
  changes = [];
  requests = [];
  headers = { "Content-Type": "application/json", "Set-Cookie": ["a=1", "b=é"], "X-None": undefined };
  shown = "$M$ab$sealed";
  beforeAnswer = () => {};

  send = async request => {
    assert.ok(!Object.keys(request.headers).some(name => name.toLowerCase() === "authorization"));
    this.requests.push(request);
    const { status } = await this.beforeAnswer(request) ?? {};
    const answer = (normal, body) => ({ status: status ?? normal, headers: this.headers, body });
    switch (request.target) {
      case "/mgmt/tm/sys/version": return answer(200, version);
      case "/mgmt/tm/cm/device": return answer(200, Buffer.from(machine));
      case "/mgmt/tm/ltm/monitor/http/~Common~probe":
        if (request.method === "PATCH") this.changes.push(new TextDecoder().decode(request.body));
        return answer(200, JSON.stringify({
          kind: "tm:ltm:monitor:http:httpstate", name: "probe", fullPath: "/Common/probe",
          ...this.changes.length ? { password: this.shown } : {},
        }));
      default: return answer(404, '{"code":404,"message":"The requested object was not found."}');
    }
  };

  // The device is in this process.
  adaptor(secrets, verifiesTls = true) {
    return createClient().adaptor({ authority: "site", driver: new CustomRestDriver(this.send, { secrets, verifiesTls }) });
  }

  write(secrets, object = "/Common/probe", field = "password", verifiesTls = true) {
    return this.adaptor(secrets, verifiesTls).writeSecret("ltm monitor http", object, field, probe);
  }
}

async function fails(promise, type) {
  const error = await promise.then(() => assert.fail("expected an error"), reason => reason);
  assert.ok(error instanceof type, inspect(error));
  assert.ok(!error.message.includes("sentinel"));
  return error;
}

const readVersion = adaptor => adaptor.route("/mgmt/tm/sys/version").get();

test("a read gives a Promise, and the error of the driver is the cause", async () => {
  const device = new Device();
  const adaptor = device.adaptor();
  const response = await readVersion(adaptor);
  assert.equal(response.status, 200);
  assert.equal(response.text(), version);
  assert.deepEqual(response.headerEntries.filter(([name]) => name === "set-cookie").map(([, value]) => value), ["a=1", "b=é"]);
  assert.ok(device.requests.every(({ body }) => body === null));

  const offline = new Error(SECRET);
  device.beforeAnswer = () => { throw offline; };
  for (const read of [
    () => readVersion(adaptor), () => adaptor.pool("/Common/web").members, () => adaptor.pool("/Common/web").monitors,
    () => adaptor.virtualServer("/Common/web").poolLink, () => adaptor.rule("/Common/rule").sampleTiming(),
    () => adaptor.monitor("/Common/probe").readTiming(), () => adaptor.sampleConnections(443),
    () => adaptor.declaredApplications(), () => adaptor.declaredApplication("/Common/shop"),
  ]) {
    const error = await fails(read(), BindingError);
    assert.equal(error.cause, offline, `${read}: ${error.message}`);
  }
  // The error of one call is not the cause of the next one.
  assert.equal((await fails(adaptor.route("not a route").get(), BindingError)).cause, undefined);
});

test("an answer must be a correct HTTP response", async () => {
  const send = give => readVersion(createClient().adaptor({
    authority: "site",
    driver: new CustomRestDriver(({ target }) => target.endsWith("/device") ? { status: 200, body: machine } : give()),
  }));
  for (const answer of [
    undefined, {}, ...[-1, 0, 99, 1000, 65736, "200", NaN].map(status => ({ status })), { status: 200, body: 5 },
    ...[{ "not a name": "text" }, { "X-Text": "two\nlines" }, { "X-Text": "a\0b" }, { "X-Text": "€" }]
      .map(headers => ({ status: 200, headers })),
  ]) assert.ok((await fails(send(() => answer), BindingError)).cause instanceof TypeError, inspect(answer));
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
  const adaptor = device.adaptor();
  device.beforeAnswer = async () => { await Promise.all([readFile(new URL(import.meta.url)), lookup("localhost")]); };
  const storage = new AsyncLocalStorage();
  const answers = await Promise.all(Array.from({ length: 64 }, () => readVersion(adaptor)));
  assert.ok(answers.every(({ status }) => status === 200));
  let nested;
  device.beforeAnswer = async () => {
    device.beforeAnswer = () => {};
    nested = await readVersion(adaptor);
    assert.equal(storage.getStore(), "request 7");
  };
  assert.equal((await storage.run("request 7", () => readVersion(adaptor))).status, 200);
  assert.equal(nested.status, 200);
});

test("a write gives the secret only to the driver", async () => {
  const secrets = () => SECRET;
  const device = new Device();
  let shown;
  device.beforeAnswer = request => {
    if (request.body !== null) shown = inspect(request, { depth: 9, showHidden: true }) + JSON.stringify(request);
  };
  assert.equal(await device.write(secrets), "encrypted");
  assert.deepEqual(device.changes, [JSON.stringify({ password: SECRET })]);
  assert.ok(shown.includes("PATCH") && !shown.includes("sentinel"));
  const bodies = ({ requests }) => requests.flatMap(({ body }) => body === null ? [] : [body]);
  assert.ok(bodies(device)[0].every(unit => unit === 0)); // the library overwrote the body

  const lost = new Device();
  const offline = new Error(SECRET);
  lost.beforeAnswer = ({ body }) => { if (body !== null) throw offline; };
  const error = await fails(lost.write(secrets), SecretError);
  assert.deepEqual([error.reason, error.cause], ["uncertain", offline]);
  assert.ok(bodies(lost)[0].every(unit => unit === 0));

  const clear = Object.assign(new Device(), { shown: SECRET });
  assert.equal((await fails(clear.write(secrets), SecretError)).reason, "not_encrypted");
  const refuses = new Device();
  refuses.beforeAnswer = ({ body }) => body === null ? undefined : { status: 400 };
  assert.equal((await fails(refuses.write(secrets), SecretError)).reason, "refused");
  assert.equal((await fails(device.write(), SecretError)).reason, "no_resolver");
  assert.equal((await fails(device.write(() => null), SecretError)).reason, "not_found");
  const unverified = new Device();
  const refused = await fails(unverified.write(secrets, "/Common/probe", "password", false), SecretError);
  assert.equal(refused.reason, "not_written");
  assert.equal(unverified.changes.length, 0);
  const absent = await fails(device.write(secrets, "/Common/absent"), SecretError);
  assert.deepEqual([absent.reason, absent.cause], ["not_written", undefined]);
  assert.equal((await fails(device.write(secrets, "/Common/probe", "description"), BindingError)).code, "invalid_request");
  assert.equal(device.changes.length, 1);
});

test("the driver shows nothing, and a change needs a driver of the library", () => {
  const driver = new CustomRestDriver(function sentinel() {}, { secrets: () => SECRET });
  assert.ok(!/sentinel|secrets/.test(inspect(driver, { depth: 9 }) + JSON.stringify(driver)));
  assert.throws(() => new CustomRestDriver(), TypeError);
  const client = createClient();
  assert.throws(() => client.adaptor({ authority: "site", driver }).applyDeclared({}), /needs a RestDriver of the library/);
  const estate = client.estate({ sites: [] }, { drivers: { east: driver } });
  assert.throws(() => estate.preview(), /needs drivers of the library/);
});

const never = `import { CustomRestDriver, createClient } from ${JSON.stringify(entry)};
const driver = new CustomRestDriver(() => { globalThis.started?.(); return new Promise(() => {}); });
const read = () => createClient().adaptor({ authority: "site", driver }).route("/mgmt/tm/sys/version").get();`;

test("a driver that gives no answer does not keep the program in operation", () => {
  const run = spawnSync(process.execPath, ["--input-type=module", "-"], { input: `${never}\nread();`, timeout: 20_000 });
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
  assert.equal((await readVersion(new Device().adaptor())).status, 200);
});
