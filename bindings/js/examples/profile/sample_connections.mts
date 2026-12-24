// SPDX-License-Identifier: MIT

import { BindingError, Connection, Providers, RestDriver, type ConnectionSample } from "../../index.mjs";

const [listenerPort] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (listenerPort === undefined || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the listener port");
}
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});
const providers = Providers.inMemory().credentials(() => password);
try {
  const sample: ConnectionSample = await new RestDriver(connection).sampleConnections(Number(listenerPort), { providers });
  const { device, table } = sample;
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
