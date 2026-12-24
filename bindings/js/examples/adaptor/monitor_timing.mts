// SPDX-License-Identifier: MIT

// Show the interval and the timeout of a TCP monitor, in seconds.
//
// The program reads a BIG-IP with iControl REST, and it changes nothing. It needs BIGIP_HOST, BIGIP_USERNAME and
// BIGIP_PASSWORD in the environment.
//
//     node monitor_timing.mts /Common/tcp

import { Adaptor, Connection, RestDriver } from "bigip-control";
import { MonitorTcp } from "bigip-control/model/ltm";

const [path, ...extra] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!path || extra.length || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified TCP monitor path");
}

// Connect to the management address with HTTPS, and verify the TLS certificate of the device.
// The verification stops only for the test device of this repository, which has no certificate.
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});

// Open one device, with the name "site". An adaptor can have many devices.
// The library asks for the password only when it logs in, and it does not keep it.
const adaptor = await Adaptor.open({ site: new RestDriver(connection) }, { credentials: () => password });
const device = adaptor.device("site");

// Load only this monitor. The class gives the kind, because a name does not tell the kind of a monitor.
const key = MonitorTcp.keyOf(device, path);
const monitor = MonitorTcp.find(await device.load({ keys: [key] }), key);
if (monitor?.observation.presence !== "present") throw new Error(`${path} is ${monitor?.observation.presence}`);

// A field gives null if the device has no value for it.
const { interval, timeout, observation: { revision } } = monitor;
if (interval === null || timeout === null) throw new Error(`${path} has no timing`);
console.log(interval, timeout, String(revision));

// Close the adaptor. The library then ends its session on the device.
await adaptor.close();
