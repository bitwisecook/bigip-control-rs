// SPDX-License-Identifier: MIT

import { Adaptor, Connection, FixtureDevice, RestDriver } from "bigip-control";
import { Adaptor as SyncAdaptor, Connection as SyncConnection, RestDriver as SyncRestDriver } from "bigip-control/sync";

const pool = "/Common/web";
const member = "/Common/node:80";
const fixture = FixtureDevice.withPool(pool, [[member, 2]]);

{
  await using adaptor = await Adaptor.open({ site: new RestDriver(Connection.fixture(fixture)) });
  const device = adaptor.device("site");
  const key = device.key("ltm/pool", pool);
  await using tx = device.transaction({ requestId: "prepared-commit" });
  tx.set(key, ["members", member, "ratio"], 5);
  await tx.load();

  await using prepared = await tx.prepare();
  const status = await prepared.run.status();
  if (!prepared.preview.ready || status.state !== "prepared" || fixture.ratio(pool, member) !== 2n) {
    throw new Error("expected a prepared run and an unchanged ratio");
  }
  console.log(status.state, fixture.ratio(pool, member));

  const outcome = await prepared.commit();
  if (!outcome.committed || outcome.run.id !== prepared.run.id || fixture.ratio(pool, member) !== 5n) {
    throw new Error("expected a commit of the prepared run");
  }
  console.log(outcome.state, fixture.ratio(pool, member));

  const inverse = await outcome.revert();
  if (!inverse.committed || inverse.run.id === outcome.run.id || fixture.ratio(pool, member) !== 2n) {
    throw new Error("expected a separate revert with the original ratio");
  }
  console.log("reverted", fixture.ratio(pool, member));
}

{
  using adaptor = SyncAdaptor.open({ site: new SyncRestDriver(SyncConnection.fixture(fixture)) });
  const device = adaptor.device("site");
  const key = device.key("ltm/pool", pool);
  using tx = device.transaction({ requestId: "prepared-stop" });
  tx.set(key, ["members", member, "ratio"], 8);
  tx.load();

  using prepared = tx.prepare();
  const status = prepared.stop();
  if (status.state !== "stopped" || fixture.locks !== 0 || fixture.ratio(pool, member) !== 2n) {
    throw new Error("expected the stop to release the locks and keep the original ratio");
  }
  console.log(status.state, fixture.ratio(pool, member));
}
