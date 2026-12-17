// SPDX-License-Identifier: MIT

import { RestDriver, createClient, type PoolMember } from "../../index.mjs";

const [path, option, ...extra] = process.argv.slice(2);
if (extra.length !== 0 || (option !== undefined && option !== "--with-monitor")) {
  throw new Error("usage: pool_members QUALIFIED_POOL [--with-monitor]");
}
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password,
  BIGIP_REST_PORT: port, BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!path || !host || !username || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified pool path");
}
const driver = new RestDriver({
  host, username, password, port: Number(port ?? 443),
  verifyTLS: !(host === "127.0.0.1" && insecure === "1"),
});
const pool = createClient().adaptor({ authority: "site", driver }).pool(path);
const configuration = option === "--with-monitor" ? pool.readConfiguration() : null;
const members: readonly PoolMember[] = configuration?.members ?? pool.members;
for (const { name, endpoint } of members) {
  if (endpoint === null) {
    console.log(name, "-");
  } else {
    console.log(name, endpoint.ip, endpoint.routeDomain ?? "-", endpoint.port ?? "-");
  }
}
if (configuration !== null) {
  const { mode, minimum, monitors } = configuration.monitorPolicy;
  console.log("policy", minimum === null ? mode : `${mode}:${minimum}`);
  console.log("revision", configuration.revision);
  for (const monitor of monitors) console.log("monitor", String(monitor));
}
