// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The profiles with Promises: an async driver of the program with a resolver of secrets, and an
// ordered profile.

import test from "node:test";
import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";
import { Adaptor, InvalidError, Profile, Providers, SecretToken } from "../../index.mjs";
import { skip, POOL, WEB1, fixture, setRatio, rejectsWith } from "./lab.mjs";

test("an async driver of the program carries a secret from a resolver", { skip }, async () => {
  const lab = fixture().verified();
  assert.equal(lab.addMonitor("/P/probe", 5), true);
  let calls = 0;
  const driver = {
    verifiesTls: true, // the fixture stands for a device that the driver verifies
    async send(request) {
      calls += 1;
      await sleep(0);
      return lab.send(request);
    },
  };
  const resolver = {
    async resolve({ location }) {
      await sleep(0);
      return location === "probe-v1" ? "dummy-one" : null;
    },
  };
  const adaptor = await Adaptor.open({ "east-a": Profile.rest(driver) },
    { providers: Providers.inMemory().secrets(resolver) });
  const device = adaptor.device("east-a");
  const probe = device.key("ltm/monitor/http", "/P/probe");

  const refused = device.transaction();
  refused.secret(probe, ["password"], new SecretToken("probe-v1"));
  await refused.load();
  assert.equal(JSON.stringify(refused.preview().toJSON()).includes("dummy"), false);
  // No record gives the secret that it replaces, so the step has no inverse: the preview says so, and the commit
  // needs an accept.
  const [step, ...others] = refused.preview().irreversible;
  assert.deepEqual(others, []);
  assert.equal(step.code, "bigip.preview.irreversible");
  assert.ok(step.reason.includes("password"), step.reason);
  assert.ok(Object.isFrozen(step));
  await rejectsWith(refused.commit(), "bigip.qualify.irreversible");
  refused.acceptIrreversible();
  refused.forbidIrreversible();
  await rejectsWith(refused.commit(), "bigip.call.irreversible");
  assert.equal(lab.hasPassword("/P/probe"), false);

  const tx = device.transaction();
  tx.secret(probe, ["password"], new SecretToken("probe-v1"));
  tx.acceptIrreversible();
  const outcome = await tx.commit();
  assert.equal(outcome.committed, true);
  assert.equal(lab.hasPassword("/P/probe"), true);
  assert.ok(calls > 0);
  await rejectsWith(outcome.revert(), "bigip.revert.irreversible");
  await adaptor.close();
});

test("an ordered profile reads and writes through its first driver", { skip }, async () => {
  const lab = fixture();
  const sent = [];
  const rest = request => {
    sent.push(request.method);
    return lab.send(request);
  };
  const adaptor = await Adaptor.open({ "east-a": Profile.ordered([Profile.tmsh(lab), Profile.rest(rest)]) });
  const device = adaptor.device("east-a");
  const pool = device.key("ltm/pool", POOL);
  const view = await device.load({ keys: [pool] });
  const observed = view.get(pool);
  // tmsh answers first and gives each field that it reads.
  assert.equal(observed.source, "tmsh");
  const [name] = observed.fields.keys();
  assert.equal(observed.sourceOf(name), "tmsh");
  assert.equal(observed.sources.size, 0);
  assert.equal(observed.differences.size, 0);
  assert.equal(observed.parts.get(WEB1).sourceOf("ratio"), "tmsh");
  assert.ok(Object.isFrozen(view.differences()));
  for (const difference of view.differences()) {
    assert.equal(difference.source, "tmsh");
    assert.ok(difference.others.length > 0);
  }

  const tx = device.transaction({ requestId: "ordered-1" });
  setRatio(tx, pool, WEB1, 5);
  await tx.load();
  // tmsh carries the whole change, so it is one switch, not groups.
  assert.deepEqual(tx.preview().groups, []);
  assert.ok(Object.isFrozen(tx.preview().groups));
  tx.acceptOrdered();
  const outcome = await tx.commit();
  assert.equal(outcome.committed, true);
  assert.equal(lab.ratio(POOL, WEB1), 5n);
  // REST only read the identity, which each driver gives, to compare.
  assert.deepEqual(sent.filter(method => method !== "GET"), []);
  outcome.acceptOrdered();
  await adaptor.close();
});

test("an ordered profile takes only REST and tmsh", { skip }, () => {
  const lab = fixture();
  assert.throws(() => Profile.ordered([Profile.rest(lab), Profile.archive("a.scf", new Uint8Array())]), error => {
    assert.ok(error instanceof InvalidError);
    assert.equal(error.code, "bigip.profile.drivers");
    return true;
  });
  assert.throws(() => Profile.ordered([Profile.rest(lab), {}]), TypeError);
  assert.throws(() => Profile.tmsh(() => undefined), TypeError);
});
