// SPDX-License-Identifier: MIT

import { RestDriver, createClient, type PoolMember } from "../js/index.mjs";

const [path] = process.argv.slice(2);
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
const members: readonly PoolMember[] = pool.members;
for (const { name, endpoint } of members) {
  if (endpoint === null) {
    console.log(name, "-");
  } else {
    console.log(name, endpoint.ip, endpoint.routeDomain ?? "-", endpoint.port ?? "-");
  }
}
