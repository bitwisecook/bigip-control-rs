// SPDX-License-Identifier: MIT

// A Worker that starts a commit through a slow driver of the program, then tells its parent.

import { parentPort } from "node:worker_threads";
import { setTimeout as sleep } from "node:timers/promises";
import { Adaptor, FixtureDevice, Profile } from "../../index.mjs";

const lab = FixtureDevice.withPool("/P/checkout", [["/P/web1:8443", 2]]);
const adaptor = await Adaptor.open({ "east-a": Profile.rest({ send: async request => (await sleep(30), lab.send(request)) }) });
const device = adaptor.device("east-a");
const tx = device.transaction();
tx.set(device.key("ltm/pool", "/P/checkout"), ["members", "/P/web1:8443", "ratio"], 3);
tx.commit().catch(() => {});
parentPort.postMessage("started");
