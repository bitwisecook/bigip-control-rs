// SPDX-License-Identifier: MIT

import { RestDriver, createClient, type MonitorTiming } from "../js/index.mjs";

const [path, ...extra] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password,
  BIGIP_REST_PORT: port, BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!path || extra.length || !host || !username || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified TCP monitor path");
}
const driver = new RestDriver({
  host, username, password, port: Number(port ?? 443),
  verifyTLS: !(host === "127.0.0.1" && insecure === "1"),
});
const monitor = createClient().adaptor({ authority: "site", driver }).monitor(path);
const timing: MonitorTiming = monitor.readTiming();
console.log(timing.interval, timing.timeout, timing.revision);
