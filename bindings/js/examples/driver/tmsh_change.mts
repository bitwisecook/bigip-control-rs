// SPDX-License-Identifier: MIT

// Change the description of a pool with tmsh, and show it before and after the change.
//
// The program changes the running configuration of the device, and it does not save it. It uses SSH, or the REST
// utility with BIGIP_TMSH_TRANSPORT=rest. It needs BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD in the
// environment, and BIGIP_KNOWN_HOSTS for SSH.
//
//     node tmsh_change.mts /Common/web "Web service"

import { BigipError, Connection, TmshDriver, type TmshCommand } from "bigip-control";

const [pool, description] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password } = process.env;
if (pool === undefined || description === undefined || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, and the pool and its description");
}

/** The connection that carries the tmsh commands. SSH verifies the key of the device with a known hosts file. */
function shell(host: string, account: string): Connection {
  const { env } = process;
  if (env.BIGIP_TMSH_TRANSPORT !== "rest") {
    return Connection.ssh(`${host}:${env.BIGIP_SSH_PORT ?? 22}`, account, env.BIGIP_KNOWN_HOSTS ?? "");
  }
  return Connection.shellOverRest(Connection.https(`${host}:${env.BIGIP_REST_PORT ?? 443}`, account, {
    verifyTls: !(host === "127.0.0.1" && env.BIGIP_REST_TEST_INSECURE === "1"),
    caFile: env.BIGIP_CA_FILE,
  }));
}

// Use the driver without an adaptor. It then runs exactly the commands of this program.
// Nothing makes sure that another person does not change the pool at the same time. For that, use a transaction
// of an adaptor.
const driver = new TmshDriver(shell(host, account));
const settings = { credentials: () => password };

// Describe the read and the change. A driver puts each argument in quotes, so a description can have spaces.
const query = { component: "ltm pool", name: pool };
const change: TmshCommand = {
  verb: "modify", component: "ltm pool", name: pool, arguments: ["description", description],
};

/** Read the pool from the device, and show its description. */
async function show(): Promise<void> {
  const { entries } = await driver.read(query, settings);
  for (const { settings } of entries ?? []) {
    console.log(`${pool} has description ${new Map(settings).get("description")}`);
  }
}

try {
  await show();

  // Let the device validate the change. It finds the errors, and it changes nothing.
  const writer = driver.writer(settings);
  await writer.transaction([change], "validate");

  // Send the change. The writer sends it one time, and never again after a failure.
  await writer.run(change);
  await show();
} catch (error) {
  // The delivery tells how far the change came: not sent, possibly sent, or refused by the device.
  if (!(error instanceof BigipError)) throw error;
  console.error(`${error.delivery}: ${error.message}`);
  process.exitCode = 1;
}
