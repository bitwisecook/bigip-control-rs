// SPDX-License-Identifier: MIT

import { RestDriver, TmshDriver, createClient, type VirtualReadback } from "../../index.mjs";

const [path, option, ...extra] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password,
  BIGIP_REST_PORT: port, BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!path || (option !== undefined && option !== "--tmsh") || extra.length || !host || !username || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified virtual server path");
}
const connection = new RestDriver({
  host, username, password, port: Number(port ?? 443),
  verifyTLS: !(host === "127.0.0.1" && insecure === "1"),
});
const driver = option === "--tmsh" ? TmshDriver.overREST(connection) : connection;
const virtual = createClient().adaptor({ authority: "site", driver }).virtualServer(path);
const readback: VirtualReadback = virtual.readConfiguration();
const { destination, pool, rules, revision } = readback;
console.log(destination.address, destination.routeDomain ?? "-", destination.port ?? "-", revision);
console.log("pool", pool === null ? "-" : String(pool.path));
for (const rule of rules) console.log("rule", String(rule.path));
