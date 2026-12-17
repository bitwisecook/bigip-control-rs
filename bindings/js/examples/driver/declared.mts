// SPDX-License-Identifier: MIT

import { BindingError, Declaration, RestDriver, createClient, type DeclaredCheck, type DeclaredPlan } from "../../index.mjs";

const [application, option] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password,
  BIGIP_REST_PORT: port, BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (application === undefined || !host || !username || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the application path");
}

const shop = (description: string): Declaration => new Declaration(application, [{
  kind: "tm:ltm:pool",
  properties: { name: "web", description, members: [{ name: "192.0.2.10:80" }] },
}]);

const driver = new RestDriver({
  host, username, password, port: Number(port ?? 443),
  verifyTLS: !(host === "127.0.0.1" && insecure === "1"),
});
const client = createClient();
const appliance = client.adaptor({ authority: "site", driver });
try {
  const plan: DeclaredPlan = client.planDeclared({ previous: shop("before"), desired: shop("after") });
  if (option === "--apply") {
    const applied = appliance.applyDeclared(plan, { onlyWriter: true });
    console.log(`${applied.application} ${applied.action}`);
  } else {
    const { device, applications } = appliance.declaredApplications();
    console.log(device.member, device.version, device.build);
    for (const path of applications) console.log(String(path));
    const read = appliance.declaredApplication(application);
    for (const { kind, path } of read.application?.resources ?? []) console.log(`${kind} ${path}`);
    for (const { kind, name, properties } of plan.changes) console.log(kind, name, ...properties);
    const check: DeclaredCheck = appliance.checkDeclared(plan);
    console.log("ready", check.ready);
    for (const { message } of check.blockers) console.log(message);
    for (const { kind, name, property } of check.comparison?.unconfirmed ?? []) console.log(kind, name, property);
  }
} catch (error) {
  if (!(error instanceof BindingError)) throw error;
  console.error(`${error.code}: ${error.message}`);
  process.exitCode = 1;
}
