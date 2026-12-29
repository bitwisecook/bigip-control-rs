// SPDX-License-Identifier: MIT

// Show the connections of one listener port, with the two sides of each connection and their counters.
//
// The program reads a BIG-IP with iControl REST, and it changes nothing. It needs BIGIP_HOST, BIGIP_USERNAME and
// BIGIP_PASSWORD in the environment.
//
//     node sample_connections.mjs 443

import { BigipError, Connection, RestDriver } from "bigip-control";

const [listenerPort] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (listenerPort === undefined || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the listener port");
}

// Connect to the management address with HTTPS, and verify the TLS certificate of the device.
// The verification stops only for the test device of this repository, which has no certificate.
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});

// The driver asks for the password at each login, and it does not keep it.
const settings = { credentials: () => password };
try {
  // Read the connection table one time. The driver makes sure that the same device answers from start to end.
  const { device, table } = await new RestDriver(connection).sampleConnections(Number(listenerPort), settings);
  console.log(device.member, device.version, device.build);

  // The device can add a warning to its answer, for example about counters that it does not have.
  if (table.warning !== null) console.log(table.warning);
  for (const row of table.connections) {
    // Show the client and the listener that it uses.
    console.log(row.client.ip, row.client.routeDomain ?? "-", row.listener.ip, table.listenerPort);

    // The origin is the pool member. It is null if BIG-IP has not selected one.
    if (row.origin !== null) console.log(row.origin.ip, row.origin.port !== null);

    // A counter is a bigint. It is null if the device does not give it, and the program then shows "-".
    const counters = [row.clientLeg.bytesReceived, row.originLeg.bytesSent, row.originLeg.packetsReceived];
    console.log(...counters.map(value => value?.toString() ?? "-"));
  }
} catch (error) {
  // Each refusal of the device or of the library is a BigipError. Its code has the reason.
  if (!(error instanceof BigipError)) throw error;
  console.error(`${error.code}: ${error.message}`);
  process.exitCode = 1;
}
