// SPDX-License-Identifier: MIT

import { Adaptor, Connection, FixtureDevice, RestDriver } from "bigip-control";
import { Adaptor as SyncAdaptor, Connection as SyncConnection, RestDriver as SyncRestDriver } from "bigip-control/sync";

// Make a pool with one member. The device is only in memory.
const pool = "/Common/web";
const member = "/Common/node:80";
const fixture = FixtureDevice.withPool(pool, [[member, 2]]);

{
  // First use the adaptor with promises. Prepare a change, and then switch to it.
  await using adaptor = await Adaptor.open({ site: new RestDriver(Connection.fixture(fixture)) });
  const device = adaptor.device("site");
  const key = device.key("ltm/pool", pool);
  await using tx = device.transaction({ requestId: "prepared-commit" });
  // Put the new ratio in the draft, and read the present state of the pool.
  tx.set(key, ["members", member, "ratio"], 5);
  await tx.load();

  // The change is ready on the device, but traffic does not use it. The ratio is the old one.
  await using prepared = await tx.prepare();
  const status = await prepared.run.status();
  if (!prepared.preview.ready || status.state !== "prepared" || fixture.ratio(pool, member) !== 2n) {
    throw new Error("expected a prepared run and an unchanged ratio");
  }
  console.log(status.state, fixture.ratio(pool, member));

  // The switch puts the change into effect. It is the same run.
  const outcome = await prepared.commit();
  if (!outcome.committed || outcome.run.id !== prepared.run.id || fixture.ratio(pool, member) !== 5n) {
    throw new Error("expected a commit of the prepared run");
  }
  console.log(outcome.state, fixture.ratio(pool, member));

  // The revert is a new run.
  const inverse = await outcome.revert();
  if (!inverse.committed || inverse.run.id === outcome.run.id || fixture.ratio(pool, member) !== 2n) {
    throw new Error("expected a separate revert with the original ratio");
  }
  console.log("reverted", fixture.ratio(pool, member));
}

{
  // Now use the adaptor without promises. Prepare a change, and then stop it.
  using adaptor = SyncAdaptor.open({ site: new SyncRestDriver(SyncConnection.fixture(fixture)) });
  const device = adaptor.device("site");
  const key = device.key("ltm/pool", pool);
  using tx = device.transaction({ requestId: "prepared-stop" });
  tx.set(key, ["members", member, "ratio"], 8);
  tx.load();

  using prepared = tx.prepare();
  // The stop drops the change and the locks. The device keeps its ratio.
  const status = prepared.stop();
  if (status.state !== "stopped" || fixture.locks !== 0 || fixture.ratio(pool, member) !== 2n) {
    throw new Error("expected the stop to release the locks and keep the original ratio");
  }
  console.log(status.state, fixture.ratio(pool, member));
}
