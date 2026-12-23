// SPDX-License-Identifier: MIT

import { Adaptor, Connection, Endpoint, Providers, RestDriver, TmshDriver } from "../../index.mjs";
import { Virtual } from "../../model/ltm.mjs";

const [path, option, ...extra] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!path || (option !== undefined && option !== "--tmsh") || extra.length || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified virtual server path");
}
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});
const providers = Providers.inMemory().credentials(() => password);
const driver = option === "--tmsh" ? new TmshDriver(Connection.shellOverRest(connection)) : new RestDriver(connection);
const adaptor = await Adaptor.open({ site: driver }, { providers });
const device = adaptor.device("site");
const key = Virtual.keyOf(device, path);
const observed = (await device.load({ keys: [key] })).get(key);
if (observed?.presence !== "present") throw new Error(`${path} is ${observed?.presence}`);
const virtual = new Virtual(observed);
if (virtual.destination === null) throw new Error(`${path} has no destination`);
const rules = virtual.rules ?? []; // throws if the device gave a rule without its folder
const { address, routeDomain, port: service } = Endpoint.parse(virtual.destination);
console.log(address, routeDomain ?? "-", service ?? "-", String(observed.revision ?? "-"));
console.log("pool", virtual.defaultPool ?? "-");
for (const rule of rules) console.log("rule", rule);
await adaptor.close();
