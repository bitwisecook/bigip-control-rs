// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A device with Promises: a load into a typed view, and a closed adaptor, over the fixture device.

import test from "node:test";
import assert from "node:assert/strict";
import * as asyncApi from "bigip-control";
import * as syncApi from "bigip-control/sync";
import { BigipError, Connection, InvalidError, isBigipError, isRetryable } from "bigip-control";
import { skip, POOL, WEB1, WEB2, fixture, open } from "./lab.mjs";

test("a load gives a typed view", { skip }, async () => {
  const adaptor = await open(fixture());
  const device = adaptor.device("east-a");
  assert.equal(device.authority, "east-a");
  const pool = device.key("ltm/pool", POOL);
  assert.equal(pool.kind, "ltm/pool");
  assert.equal(pool.name, POOL);

  const view = await device.load({ keys: [pool] });
  assert.equal(view.size, 1);
  assert.ok(Object.isFrozen(view));
  const observed = view.observation(pool);
  assert.equal(observed.presence, "present");
  assert.equal(observed.source, "rest");
  assert.ok(observed.key.equals(pool));
  const mode = observed.field("load-balancing-mode");
  assert.equal(mode.state, "known");
  assert.equal(mode.value.type, "text");
  assert.equal(observed.parts.size, 2);
  const web1 = observed.parts.get(WEB1);
  assert.deepEqual(web1.field("ratio").value, { type: "integer", value: 2n });
  const members = observed.field("members");
  assert.equal(members.state, "known");
  assert.equal(members.value.type, "list");
  assert.deepEqual(members.value.items.map(item => item.value), [WEB1, WEB2]);
  assert.equal(observed.field("no-such-field").state, "unread");
  assert.throws(() => observed.fields.set("x", null), TypeError);

  await assert.rejects(device.load({}), error => {
    assert.ok(error instanceof InvalidError && error instanceof TypeError && error instanceof BigipError);
    assert.equal(error.class, "invalid");
    assert.equal(error.code, "bigip.c.argument");
    assert.equal(isRetryable(error), false);
    return true;
  });
  assert.throws(() => device.key("ltm/no-such-kind", "/P/x"), error => isBigipError(error));
  await adaptor.close();
});

test("a closed adaptor refuses a device", { skip }, async () => {
  const adaptor = await open(fixture());
  await adaptor.close();
  assert.throws(() => adaptor.device("east-a"), { code: "bigip.adaptor.closed" });
  assert.throws(() => Connection.exchange({}), TypeError);
});

for (const [form, api] of [["async", asyncApi], ["sync", syncApi]]) {
  test(`the ${form} statistics facet joins tmctl rows and keeps exact counters`, { skip }, async () => {
    let shellCalls = 0;
    const connection = api.Connection.exchange({ send(request) {
      let body;
      switch (request.target) {
      case "/mgmt/tm/ltm/virtual/~P~service?expandSubcollections=true":
        assert.equal(request.method, "GET");
        body = { fullPath: "/P/service", generation: 9 };
        break;
      case "/mgmt/tm/auth/user/stat-reader":
        assert.equal(request.method, "GET");
        body = { partitionAccess: [{ name: "all-partitions", role: "admin" }] };
        break;
      case "/mgmt/tm/util/bash":
        assert.equal(request.method, "POST");
        ++shellCalls;
        body = { kind: "tm:util:bash:runstate", commandResult: [
          "name,clientside.pkts_in,clientside.pkts_out", "/P/service,9007199254740993,bad", "/P/unseen,1,2",
          "__bigip_shell_status=0", "",
        ].join("\n") };
        break;
      default: assert.fail(`unexpected route ${request.target}`);
      }
      return { status: 200, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
    } }).withAccount("stat-reader");
    const rest = new api.RestDriver(connection);
    const tmctl = new api.TmctlDriver(api.Connection.shellOverRest(connection));
    const adaptor = await api.Adaptor.open({ "east-a": [tmctl, rest], "east-b": rest });
    try {
      const device = adaptor.device("east-a");
      const other = adaptor.device("east-b");
      const kind = "ltm/virtual";
      const view = await device.load({ keys: [device.key(kind, "/P/service")] });
      if (form === "async") {
        await assert.rejects(device.statistics({}, kind), TypeError);
        await assert.rejects(other.statistics(view, kind), { code: "bigip.key.invalid" });
        const controller = new AbortController();
        const reason = new Error("no read");
        controller.abort(reason);
        await assert.rejects(device.statistics(view, kind, { signal: controller.signal }), error => error === reason);
      } else {
        assert.throws(() => device.statistics({}, kind), TypeError);
        assert.throws(() => other.statistics(view, kind), { code: "bigip.key.invalid" });
      }
      assert.equal(shellCalls, 0);

      const wait = form === "async" ? { signal: AbortSignal.timeout(10_000) } : { timeout: 10_000 };
      const pending = device.statistics(view, kind, wait);
      assert.equal(pending instanceof Promise, form === "async");
      const facet = await pending;
      assert.equal(facet.authority, "east-a");
      assert.equal(facet.samples.length, 1);
      const [sample] = facet.samples;
      assert.deepEqual(sample.object, { kind, name: "/P/service", parent: null });
      assert.equal(sample.source, "tmctl");
      assert.equal(sample.values[`${kind}#clientside.pkts-in`], 9_007_199_254_740_993n);
      assert.equal(sample.time, null);
      assert.equal(sample.epoch, null);
      assert.equal(facet.unjoined.length, 1);
      assert.equal(facet.refused[0].text, "bad");
      assert.ok(Object.isFrozen(sample.values));
      assert.equal(shellCalls, 1);
    } finally {
      await adaptor.close();
    }
  });
}
