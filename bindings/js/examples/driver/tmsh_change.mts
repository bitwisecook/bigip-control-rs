// SPDX-License-Identifier: MIT

// Reads the description of a pool through tmsh, and changes it.

import {
  Connection, Providers, TmshDriver, TmshError, type TmshCommand, type TmshQuery,
} from "../../index.mjs";

declare const process: { env: Record<string, string | undefined>; argv: string[]; exitCode?: number };

const [pool, description] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password } = process.env;
if (pool === undefined || description === undefined || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, and the pool and its description");
}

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

const driver = new TmshDriver(shell(host, account));
const providers = Providers.inMemory().credentials(() => password);
const query: TmshQuery = { component: "ltm pool", name: pool };
const change: TmshCommand = {
  verb: "modify", component: "ltm pool", name: pool, arguments: ["description", description],
};

async function show(): Promise<void> {
  const { entries } = await driver.read(query, { providers });
  for (const { settings } of entries ?? []) {
    console.log(`${pool} has description ${new Map(settings).get("description")}`);
  }
}

try {
  await show();
  const writer = driver.writer({ providers });
  await writer.transaction([change], "validate"); // the device finds the errors, and changes nothing
  await writer.run(change);
  await show();
} catch (error) {
  if (!(error instanceof TmshError)) throw error;
  console.error(`${error.delivery}: ${error.message}`);
  process.exitCode = 1;
}
