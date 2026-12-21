// SPDX-License-Identifier: MIT

// Run from a consumer directory with the packaged module in node_modules.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { Adaptor as RootAdaptor, isBigipError } from "bigip-control";
import { Adaptor, FixtureDevice, Providers } from "bigip-control/adaptor";
import { SecretToken } from "bigip-control/secret";
import { Adaptor as SyncAdaptor } from "bigip-control/sync";
import { Connection, RestDriver } from "bigip-control/transport";

assert.equal(RootAdaptor, Adaptor);
assert.notEqual(SyncAdaptor, Adaptor);

const poolPath = "/P/checkout";
const member = "/P/web1:8443";
const monitor = "/P/probe";
const secret = "installed-fixture-value";
const lab = FixtureDevice.withPool(poolPath, [[member, 2]]).verified();
assert.equal(lab.addMonitor(monitor, 5), true);

let requests = 0;
let failure;
let lookups = 0;
const driver = new RestDriver(Connection.exchange({
  verifiesTls: true,
  async send(request) {
    requests += 1;
    if (failure) throw failure;
    return lab.send(request);
  },
}));
const drivers = { "east-a": driver };
const journal = await mkdtemp(join(tmpdir(), "bigip-installed-"));
const providers = Providers.journal(journal).secrets(async ({ location }) => {
  lookups += 1;
  return location === "installed-probe" ? secret : null;
});

try {
  const adaptor = await Adaptor.open(drivers, { providers });
  let runId;
  try {
    const device = adaptor.device("east-a");
    const pool = device.key("ltm/pool", poolPath);
    const signal = AbortSignal.abort(new Error("cancel installed wait"));
    const before = requests;
    await assert.rejects(device.load({ keys: [pool], signal }), error => error === signal.reason);
    assert.equal(requests, before);

    const view = await device.load({ keys: [pool] });
    assert.equal(view.get(pool).parts.get(member).field("ratio").value.value, 2n);
    const change = device.transaction({ requestId: "installed-ratio" });
    change.set(pool, ["members", member, "ratio"], 5);
    const outcome = await change.commit();
    assert.equal(outcome.committed, true);
    assert.equal(lab.ratio(poolPath, member), 5n);
    assert.equal(lab.commits, 1);
    runId = outcome.run.id;

    const protectedWrite = device.transaction({ requestId: "installed-secret" });
    protectedWrite.secret(device.key("ltm/monitor/http", monitor), ["password"], new SecretToken("installed-probe"));
    await protectedWrite.load();
    assert.equal(JSON.stringify(protectedWrite.preview().toJSON()).includes(secret), false);
    assert.equal(lookups, 0);
    protectedWrite.acceptIrreversible();
    assert.equal((await protectedWrite.commit()).committed, true);
    assert.ok(lookups > 0);
    assert.equal(lab.hasPassword(monitor), true);
    assert.equal(lab.commits, 2);

    failure = new Error(secret);
    await assert.rejects(device.load({ keys: [pool] }), error => {
      assert.ok(isBigipError(error));
      assert.equal(error.code, "bigip.driver.failed");
      assert.equal(error.message.includes(secret), false);
      return true;
    });
    failure = undefined;
  } finally {
    await adaptor.close();
  }
  assert.throws(() => adaptor.device("east-a"), { code: "bigip.adaptor.closed" });

  const reopened = await Adaptor.open(drivers, { providers });
  try {
    assert.equal((await (await reopened.run(runId)).status()).state, "committed");
    assert.equal(lab.ratio(poolPath, member), 5n);
    assert.equal(lab.commits, 2);
  } finally {
    await reopened.close();
  }

  const sync = SyncAdaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) });
  try {
    const device = sync.device("east-a");
    const pool = device.key("ltm/pool", poolPath);
    assert.equal(device.load({ keys: [pool] }).get(pool).parts.get(member).field("ratio").value.value, 5n);
  } finally {
    sync.close();
  }
} finally {
  await rm(journal, { recursive: true, force: true });
}
