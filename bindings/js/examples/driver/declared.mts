// SPDX-License-Identifier: MIT

import {
  BindingError, Connection, Declaration, Providers, RestDriver, type DeclaredCheck, type DeclaredPlan,
} from "../../index.mjs";

const [application, ...options] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (application === undefined || options.length !== 0 || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the application path");
}

const shop = (description: string): Declaration => new Declaration(application, [{
  kind: "tm:ltm:pool",
  properties: { name: "web", description, members: [{ name: "192.0.2.10:80" }] },
}]);

const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});
const providers = Providers.inMemory().credentials(() => password);
const driver = new RestDriver(connection);
try {
  const plan: DeclaredPlan = Declaration.plan({ previous: shop("before"), desired: shop("after") });
  const { device, applications } = await driver.declaredApplications({ providers });
  console.log(device.member, device.version, device.build);
  for (const path of applications) console.log(String(path));
  const read = await driver.declaredApplication(application, { providers });
  for (const { kind, path } of read.application?.resources ?? []) console.log(`${kind} ${path}`);
  for (const { kind, name, properties } of plan.changes) console.log(kind, name, ...properties);
  const check: DeclaredCheck = await driver.checkDeclared(plan, { providers });
  console.log("ready", check.ready);
  for (const { message } of check.blockers) console.log(message);
  for (const { kind, name, property } of check.comparison?.unconfirmed ?? []) console.log(kind, name, property);
} catch (error) {
  if (!(error instanceof BindingError)) throw error;
  console.error(`${error.code}: ${error.message}`);
  process.exitCode = 1;
}
