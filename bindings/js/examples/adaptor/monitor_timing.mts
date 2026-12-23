// SPDX-License-Identifier: MIT

import { Adaptor, Connection, Providers, RestDriver } from "../../index.mjs";
import { MonitorTcp } from "../../model/ltm.mjs";

const [path, ...extra] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!path || extra.length || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified TCP monitor path");
}
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});
const providers = Providers.inMemory().credentials(() => password);
const adaptor = await Adaptor.open({ site: new RestDriver(connection) }, { providers });
const device = adaptor.device("site");
const key = MonitorTcp.keyOf(device, path);
const observed = (await device.load({ keys: [key] })).get(key);
if (observed?.presence !== "present") throw new Error(`${path} is ${observed?.presence}`);
const { interval, timeout } = new MonitorTcp(observed);
if (interval === null || timeout === null) throw new Error(`${path} has no timing`);
console.log(String(interval), String(timeout), String(observed.revision));
await adaptor.close();
