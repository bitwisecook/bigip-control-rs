// SPDX-License-Identifier: MIT

import { BindingError, RestDriver, createClient, type ConnectionSample } from "../js/index.mjs";

const [listenerPort] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password,
  BIGIP_REST_PORT: port, BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (listenerPort === undefined || !host || !username || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the listener port");
}
const driver = new RestDriver({
  host, username, password, port: Number(port ?? 443),
  verifyTLS: !(host === "127.0.0.1" && insecure === "1"),
});
const appliance = createClient().adaptor({ authority: "site", driver });
try {
  const { device, table }: ConnectionSample = appliance.sampleConnections(Number(listenerPort));
  console.log(device.member, device.version, device.build);
  if (table.warning !== null) console.log(table.warning);
  for (const row of table.connections) {
    console.log(row.client.ip, row.client.routeDomain ?? "-", row.listener.ip, table.listenerPort);
    if (row.origin !== null) console.log(row.origin.ip, row.origin.port !== null);
    const counters = [row.clientLeg.bytesReceived, row.originLeg.bytesSent, row.originLeg.packetsReceived];
    console.log(...counters.map(value => value?.toString(10) ?? "-"));
  }
} catch (error) {
  if (!(error instanceof BindingError)) throw error;
  console.error(`${error.code}: ${error.message}`);
  process.exitCode = 1;
}
