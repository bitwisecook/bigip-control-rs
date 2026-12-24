// SPDX-License-Identifier: MIT

import { BindingError, Connection, Providers, RestDriver, type TimingSample } from "../../index.mjs";

const [rule] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!rule || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the rule path");
}
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});
const providers = Providers.inMemory().credentials(() => password);
try {
  const { device, timing }: TimingSample = await new RestDriver(connection).sampleRuleTiming(rule, { providers });
  console.log(device.member, device.version, device.build);
  console.log(timing.warning ?? "-");
  for (const row of timing.events) {
    const counters = [row.executions, row.minCycles, row.aborts];
    console.log(row.event, ...counters.map(value => value?.toString(10) ?? "-"));
  }
} catch (error) {
  if (!(error instanceof BindingError)) throw error;
  console.error(`${error.code}: ${error.message}`);
  process.exitCode = 1;
}
