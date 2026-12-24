// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// What `console.log` and `JSON.stringify` show: the fields and the codes, and never a secret.

import test from "node:test";
import assert from "node:assert/strict";
import { inspect } from "node:util";
import { Adaptor, Connection, Providers, RestDriver, SecretToken } from "../../index.mjs";
import { skip, POOL, WEB1, fixture } from "./lab.mjs";

const SECRET = "sentinel-hunter2";

test("a view, an object and a key show their fields, and a secret field shows no value", { skip }, async () => {
  const { Pool } = await import("../../model/ltm.mjs");
  const lab = fixture().verified();
  lab.addMonitor("/P/probe", 5);
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) },
    { providers: Providers.inMemory().secrets(() => SECRET) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const probe = device.key("ltm/monitor/http", "/P/probe");
  const tx = device.transaction();
  tx.secret(probe, ["password"], new SecretToken("probe-v1"));
  tx.acceptIrreversible();
  await tx.commit();
  assert.equal(lab.hasPassword("/P/probe"), true);

  const view = await device.load({ keys: [pool, probe] });
  assert.equal(inspect(pool), `Key ltm/pool ${POOL}`);
  const shown = inspect(view, { depth: null });
  assert.match(shown, /^View east-a \[/);
  assert.ok(shown.includes("'load-balancing-mode': 'round-robin'") && shown.includes("ratio: 2n"), shown);
  assert.match(shown, /password: <opaque <encrypted> [0-9a-f]{12}>/);
  assert.equal(inspect({ a: { b: { view } } }), "{ a: { b: { view: [View east-a] } } }");

  const json = JSON.parse(JSON.stringify(view));
  assert.equal(json.authority, "east-a");
  const object = json.objects.find(({ key }) => key.name === POOL);
  assert.deepEqual(object.parts[WEB1].fields.ratio, { name: "ratio", state: "known", value: { type: "integer", value: "2" } });

  const typed = new Pool(view.get(pool));
  assert.ok(inspect(typed).startsWith(`Pool ${POOL} {`) && inspect(typed).includes("loadBalancingMode: 'round-robin'"));
  assert.equal(JSON.parse(JSON.stringify(typed)).members[WEB1].ratio, "2");

  const all = [shown, JSON.stringify(view), inspect(tx.preview(), { depth: null }), JSON.stringify(tx.preview())];
  assert.ok(all.every(text => !text.includes(SECRET)));
  await adaptor.close();
});

test("an error shows its code, and its JSON leaves out the error of the program", { skip }, async () => {
  const lab = fixture();
  let isDown = false;
  const adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.exchange(request => {
    if (isDown) throw new Error(SECRET);
    return lab.send(request);
  })) });
  isDown = true;
  const device = adaptor.device("east-a");
  const error = await device.load({ keys: [device.key("ltm/pool", POOL)] }).then(assert.fail, reason => reason);
  assert.match(inspect(error), /code: 'bigip\.driver\.failed'/);
  assert.equal(error.cause.message, SECRET);
  const json = JSON.parse(JSON.stringify(error));
  assert.deepEqual([json.name, json.code, json.class], ["UnavailableError", "bigip.driver.failed", "unavailable"]);
  assert.ok(!JSON.stringify(error).includes(SECRET));
  await adaptor.close();
});
