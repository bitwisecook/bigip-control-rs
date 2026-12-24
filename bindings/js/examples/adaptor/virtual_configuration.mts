// SPDX-License-Identifier: MIT

// Show the address, the pool and the iRules of a virtual server.
//
// The program reads a BIG-IP, and it changes nothing. It uses iControl REST, or tmsh with --tmsh. It needs BIGIP_HOST,
// BIGIP_USERNAME and BIGIP_PASSWORD in the environment.
//
//     node virtual_configuration.mts /Common/checkout --tmsh

import { Adaptor, Connection, RestDriver, TmshDriver } from "bigip-control";
import { Virtual } from "bigip-control/model/ltm";

const [path, option, ...extra] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!path || (option !== undefined && option !== "--tmsh") || extra.length || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified virtual server path");
}

// Connect to the management address with HTTPS, and verify the TLS certificate of the device.
// The verification stops only for the test device of this repository, which has no certificate.
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});

// Select the driver: iControl REST, or the tmsh command through the same HTTPS connection.
// Each driver gives the same objects, so the other steps do not change.
const driver = option === "--tmsh" ? new TmshDriver(Connection.shellOverRest(connection)) : new RestDriver(connection);

// The library asks for the password only when it logs in, and it does not keep it.
const adaptor = await Adaptor.open({ site: driver }, { credentials: () => password });
const device = adaptor.device("site");

// Load only the virtual server. The load does not follow its links.
const key = Virtual.keyOf(device, path);
const server = Virtual.find(await device.load({ keys: [key] }), key);
if (server?.observation.presence !== "present") throw new Error(`${path} is ${server?.observation.presence}`);
if (server.destination === null) throw new Error(`${path} has no destination`);

// Show the address, the route domain and the port. A part that the device does not have is null.
// The links come first, because a rule without its folder in the answer of the device is an error.
const rules = server.rules.names;
const { address, routeDomain, port: service } = server.destination;
console.log(address, routeDomain ?? "-", service ?? "-", String(server.observation.revision ?? "-"));

// Show the full path of the pool and of each iRule. The names are in the view, also when the objects are not.
console.log("pool", server.defaultPoolName ?? "-");
for (const rule of rules) console.log("rule", rule);

// Close the adaptor. The library then ends its session on the device.
await adaptor.close();
