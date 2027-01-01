// SPDX-License-Identifier: MIT

import { Adaptor, Connection, FixtureDevice, RestDriver } from "bigip-control";
import { Pool } from "bigip-control/model/ltm";

// Make a pool with one member, and open an adaptor on it. The device is only in memory.
const member = "/Common/node:80";
const fixture = FixtureDevice.withPool("/Common/web", [[member, 2]]);
await using adaptor = await Adaptor.open({ site: new RestDriver(Connection.fixture(fixture)) });
const device = adaptor.device("site");
const key = Pool.keyOf(device, "/Common/web");

// Read the ratio from the device, with the class of the pool.
async function ratio() {
  const view = await device.load({ keys: [key] });
  return view.get(Pool, key)?.members.get(member)?.ratio;
}

// Put the new ratio in the draft. Then read the present state for the preview.
await using transaction = device.transaction({ requestId: "fixture-member-ratio" });
transaction.set(key, ["members", member, "ratio"], 5);
await transaction.load();
// The preview is ready, and the device keeps the old ratio.
const preview = transaction.preview();
if (!preview.ready || await ratio() !== 2) throw new Error("expected a ready draft and unchanged device");

// Commit the change. The next read gives the new ratio.
const outcome = await transaction.commit();
const changed = await ratio();
if (!outcome.committed || changed !== 5) throw new Error("expected one committed member change");

// Revert the change. The device has the first ratio again.
await outcome.revert();
const restored = await ratio();
if (restored !== 2) throw new Error("expected the original member ratio");
console.log(preview.ready, outcome.state, changed, restored);
