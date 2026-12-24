// SPDX-License-Identifier: MIT

// Show the processor cycles of each event of an iRule on a device.
//
// The program reads a BIG-IP with iControl REST, and it changes nothing. It needs BIGIP_HOST, BIGIP_USERNAME and
// BIGIP_PASSWORD in the environment.
//
//     node sample_timing.mjs /Common/checkout

import { BigipError, Connection, RestDriver } from "bigip-control";

const [rule] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!rule || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the rule path");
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
  // Read the counters one time. The driver makes sure that the same device answers from start to end.
  const { device, timing } = await new RestDriver(connection).sampleRuleTiming(rule, settings);
  console.log(device.member, device.version, device.build);

  // The device can add a warning to its answer. The program shows "-" if there is none.
  console.log(timing.warning ?? "-");

  // Each row is one event, such as HTTP_REQUEST. A counter is a bigint, or null if the device does not give it.
  for (const row of timing.events) {
    const counters = [row.executions, row.minCycles, row.aborts];
    console.log(row.event, ...counters.map(value => value?.toString() ?? "-"));
  }
} catch (error) {
  // Each refusal of the device or of the library is a BigipError. Its code has the reason.
  if (!(error instanceof BigipError)) throw error;
  console.error(`${error.code}: ${error.message}`);
  process.exitCode = 1;
}
