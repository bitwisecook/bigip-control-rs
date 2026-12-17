// SPDX-License-Identifier: MIT

// Reads the description of a pool through tmsh, and changes it.

import {
  RestDriver, TmshDriver, TmshError, createClient, type TmshCommand, type TmshOutput, type TmshQuery,
} from "../../index.mjs";

declare const process: { env: Record<string, string | undefined>; argv: string[]; exitCode?: number };

const { env } = process;
const [pool, description] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password } = env;
if (description === undefined || !host || !username || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, and the pool and its description");
}

const driver = env.BIGIP_TMSH_TRANSPORT === "rest"
  ? TmshDriver.overREST(new RestDriver({
    host, username, password, port: Number(env.BIGIP_REST_PORT ?? 443),
    verifyTLS: !(host === "127.0.0.1" && env.BIGIP_REST_TEST_INSECURE === "1"),
  }))
  : TmshDriver.overSSH({
    host, username, password, port: Number(env.BIGIP_SSH_PORT ?? 22), knownHosts: env.BIGIP_KNOWN_HOSTS ?? "",
  });
const appliance = createClient().adaptor({ authority: "site", driver });

function show({ entries }: TmshOutput): void {
  for (const { settings } of entries ?? []) {
    console.log(`${pool} has description ${new Map(settings).get("description")}`);
  }
}

const query: TmshQuery = { component: "ltm pool", name: pool };
const change: TmshCommand = {
  verb: "modify", component: "ltm pool", name: pool, arguments: ["description", description],
};
try {
  show(appliance.tmsh(query));
  const writer = appliance.tmshWriter();
  await writer.transaction([change], "validate"); // the device finds the errors, and changes nothing
  await writer.run(change);
  show(appliance.tmsh(query));
} catch (error) {
  if (!(error instanceof TmshError)) throw error;
  console.error(`${error.delivery}: ${error.message}`);
  process.exitCode = 1;
}
