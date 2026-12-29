// SPDX-License-Identifier: MIT

import { Adaptor, Connection, FixtureDevice, RestDriver } from "bigip-control";
import { Pool } from "bigip-control/model/ltm";

const member = "/Common/node:80";
const fixture = FixtureDevice.withPool("/Common/web", [[member, 2]]);
await using adaptor = await Adaptor.open({ site: new RestDriver(Connection.fixture(fixture)) });
const device = adaptor.device("site");
const key = Pool.keyOf(device, "/Common/web");

async function ratio() {
  const view = await device.load({ keys: [key] });
  return Pool.find(view, key)?.members.get(member)?.ratio;
}

await using transaction = device.transaction({ requestId: "fixture-member-ratio" });
transaction.set(key, ["members", member, "ratio"], 5);
await transaction.load();
const preview = transaction.preview();
if (!preview.ready || await ratio() !== 2) throw new Error("expected a ready draft and unchanged device");

const outcome = await transaction.commit();
const changed = await ratio();
if (!outcome.committed || changed !== 5) throw new Error("expected one committed member change");

await outcome.revert();
const restored = await ratio();
if (restored !== 2) throw new Error("expected the original member ratio");
console.log(preview.ready, outcome.state, changed, restored);
