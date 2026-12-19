// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A device with Promises: a load into a typed view, and a closed adaptor, over the fixture device.

import test from "node:test";
import assert from "node:assert/strict";
import { BigipError, Connection, InvalidError, isBigipError, isRetryable } from "../../index.mjs";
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
  const observed = view.get(pool);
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
