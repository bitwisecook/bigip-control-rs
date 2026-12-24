// SPDX-License-Identifier: MIT

// Plan a change of an application of the Declarative API, and compare the plan with the device.
//
// The program reads a BIG-IP 21.1 with iControl REST, and it changes nothing. It needs BIGIP_HOST, BIGIP_USERNAME
// and BIGIP_PASSWORD in the environment.
//
//     node declared.mts /Common/shop

import { BigipError, Connection, Declaration, RestDriver } from "bigip-control";

const [application, ...options] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (application === undefined || options.length !== 0 || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the application path");
}

// A declaration holds all the objects of one application. This one has a pool with one member.
const shop = (description: string) => new Declaration(application, [{
  kind: "tm:ltm:pool",
  properties: { name: "web", description, members: [{ name: "192.0.2.10:80" }] },
}]);

// Connect to the management address with HTTPS, and verify the TLS certificate of the device.
// The verification stops only for the test device of this repository, which has no certificate.
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});

// The driver asks for the password at each login, and it does not keep it.
const settings = { credentials: () => password };
const driver = new RestDriver(connection);
try {
  // Compare the application before and after the change. This step makes a plan, and it does not use the device.
  const plan = Declaration.plan({ previous: shop("before"), desired: shop("after") });

  // Read the names of all applications on the device. The answer also tells which device gave it.
  const { device, applications } = await driver.declaredApplications(settings);
  console.log(device.member, device.version, device.build);
  for (const path of applications) console.log(String(path));

  // Read this application. If the device does not have it, there are no resources to show.
  const read = await driver.declaredApplication(application, settings);
  for (const { kind, path } of read.application?.resources ?? []) console.log(`${kind} ${path}`);

  // Show each change of the plan, with the names of the properties that change.
  for (const { kind, name, properties } of plan.changes) console.log(kind, name, ...properties);

  // Compare the plan with the device. Each blocker tells why the device is not ready for the plan.
  // An unconfirmed property is one that the device does not show, so the program cannot compare it.
  const check = await driver.checkDeclared(plan, settings);
  console.log("ready", check.ready);
  for (const { message } of check.blockers) console.log(message);
  for (const { kind, name, property } of check.comparison?.unconfirmed ?? []) console.log(kind, name, property);
} catch (error) {
  // Each refusal of the device or of the library is a BigipError. Its code has the reason.
  if (!(error instanceof BigipError)) throw error;
  console.error(`${error.code}: ${error.message}`);
  process.exitCode = 1;
}
