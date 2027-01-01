// SPDX-License-Identifier: MIT

import { Adaptor, ArchiveDriver, Connection } from "bigip-control";
import { Virtual } from "bigip-control/model/ltm";

const source = Connection.file("fixtures/archive-objects.scf");
await using adaptor = await Adaptor.open({ snapshot: new ArchiveDriver(source, { format: "scf" }) });
const device = adaptor.device("snapshot");
// #region load-saved-listener
const key = Virtual.keyOf(device, "/Tenant/App/checkout");
const view = await device.load({ keys: [key], follow: ["default-pool"] });

const observation = view.observation(key);
const listener = view.get(Virtual, key);
// #endregion load-saved-listener
if (observation?.presence !== "present" || !listener?.defaultPool) {
  throw new Error("expected the saved listener with its pool");
}
console.log(view.authority, observation.presence, listener.defaultPool.name);
