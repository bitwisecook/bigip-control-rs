// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A browser has a clock, but no thread that can wait. Each case ends at once.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl] = process.argv.slice(2);
const { initSync, NativeAdaptor, NativeDriver, NativeDrivers, NativeFixture, useBrowserClock } = await import(moduleUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });
useBrowserClock();

const POOL = "/Tenant/App/web";
const MEMBER = "/Tenant/App/web1:80";
const PORTAL = "/Tenant/App/portal";

const site = () => {
  const fixture = NativeFixture.withPool(POOL, JSON.stringify([[MEMBER, 2]]));
  const drivers = new NativeDrivers();
  drivers.addFixture("site", fixture);
  const adaptor = NativeAdaptor.open(drivers);
  const device = adaptor.device("site");
  const transaction = device.transaction();
  transaction.set(device.key("ltm/pool", POOL), JSON.stringify(["members", MEMBER, "ratio"]), "5");
  return { fixture, adaptor, device, transaction };
};
const thrown = work => {
  try {
    work();
  } catch (error) {
    assert.equal(typeof error, "string", `the module stopped: ${error}`);
    return JSON.parse(error);
  }
  return assert.fail("the call had to fail");
};

{
  const { fixture, transaction } = site();
  const outcome = transaction.commit();
  assert.ok(outcome.committed);
  assert.equal(fixture.ratio(POOL, MEMBER), 5n);
  assert.ok(outcome.revert().committed);
  assert.equal(fixture.ratio(POOL, MEMBER), 2n);
}

{
  // An apply cycle, whose task the core asks for its state.
  const { fixture, device } = site();
  fixture.addPortal(PORTAL);
  const transaction = device.transaction();
  transaction.set(device.key("apm/policy/policy-item", `${PORTAL}_ent`), '["caption"]', '"Begin"');
  transaction.acceptIrreversible();
  assert.ok(transaction.commit().committed);
}

{
  // An edit of an original can follow its copy.
  const PORTAL = "/Common/portal";
  const { fixture, device } = site();
  fixture.addPortal(PORTAL);
  fixture.serve("/P/vs", PORTAL);
  const profile = device.key("apm/profile/access", PORTAL);
  const draft = (caption) => {
    const transaction = device.transaction();
    transaction.set(device.key("apm/policy/policy-item", `${PORTAL}_ent`), '["caption"]', caption);
    transaction.acceptIrreversible();
    return transaction;
  };
  assert.equal(device.presentCopy(profile), undefined);
  const first = draft('"First"');
  first.activation(profile, "copy");
  assert.ok(first.commit().committed);
  const copy = device.presentCopy(profile);
  assert.ok(copy.key.name.startsWith(`${PORTAL}_g`) && copy.version);
  const second = draft('"Second"');
  second.followCopies();
  assert.ok(second.commit().committed);
}

{
  // A host with threads waits here and tries again. A browser gives the problem
  // after one try, and the caller can try later.
  const { fixture, transaction } = site();
  fixture.fault("GET", "/mgmt/tm/ltm/pool", false);
  const error = thrown(() => transaction.commit());
  assert.equal(error.code, "bigip.transport.not-sent");
  assert.equal(error.retry.advice, "after-delay");
  assert.equal(error.attempts.length, 1);
  assert.equal(fixture.commits, 0);
  assert.ok(transaction.commit().committed);
}

{
  // The device commits and the reply is lost. The recovery sends nothing again.
  const { fixture, adaptor, transaction } = site();
  fixture.fault("PATCH", "/mgmt/tm/transaction", true);
  assert.equal(thrown(() => transaction.commit()).kind, "in-doubt");
  assert.equal(JSON.parse(transaction.run.status()).state, "in-doubt");
  assert.deepEqual(JSON.parse(adaptor.recover()).map(({ state }) => state), ["committed"]);
  assert.equal(fixture.commits, 1);
}

{
  const fixture = NativeFixture.withPool(POOL, JSON.stringify([[MEMBER, 2]]));
  const leaf = NativeDriver.fixture(fixture);
  const ordered = NativeDriver.ordered([leaf.named("primary"), leaf.named("secondary")]);
  leaf.free();
  const cached = ordered.cached(1000, 1048576);
  const drivers = new NativeDrivers();
  drivers.addDriver("site", cached);
  ordered.free();
  cached.free();
  const adaptor = NativeAdaptor.open(drivers);
  drivers.free();
  const device = adaptor.device("site");
  const fresh = device.loadView(null, [device.key("ltm/pool", POOL)], "[]", false);
  const kept = device.loadViewKept(null, [device.key("ltm/pool", POOL)], "[]", false, 1000);
  assert.equal(JSON.parse(fresh.document()).authority, "site");
  assert.equal(JSON.parse(kept.document()).objects.length, 1);
  kept.free();
  fresh.free();
  device.free();
  adaptor.free();
  fixture.free();
}
