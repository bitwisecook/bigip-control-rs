// SPDX-License-Identifier: MIT

import { BindingError, RestDriver, createClient, type TimingSample } from "../js/index.mjs";

const [rule] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password,
  BIGIP_REST_PORT: port, BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!rule || !host || !username || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the rule path");
}
const driver = new RestDriver({
  host, username, password, port: Number(port ?? 443),
  verifyTLS: !(host === "127.0.0.1" && insecure === "1"),
});
const appliance = createClient().adaptor({ authority: "site", driver });
try {
  const { device, timing }: TimingSample = appliance.rule(rule).sampleTiming();
  console.log(device.member, device.version, device.build);
  console.log(timing.warning ?? "-");
  for (const { event, executions, minCycles, aborts } of timing.events) {
    const counters = [executions, minCycles, aborts];
    console.log(event, ...counters.map(value => value?.toString(10) ?? "-"));
  }
} catch (error) {
  if (!(error instanceof BindingError)) throw error;
  console.error(`${error.code}: ${error.message}`);
  process.exitCode = 1;
}
