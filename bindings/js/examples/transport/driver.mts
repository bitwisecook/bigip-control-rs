// SPDX-License-Identifier: MIT

// Reads a pool and writes a secret through a driver that uses `fetch`.

import {
  BindingError, CustomRestDriver, EnvSecretResolver, SecretError, SecretToken, createClient, type SecretSource,
} from "../../index.mjs";

interface Account {
  origin: string;
  username: string;
  password: string;
  secrets: SecretSource;
}

// A driver for one device. The client does not follow a redirect.
function fetchDriver({ origin, username, password, secrets }: Account): CustomRestDriver {
  const authorization = `Basic ${Buffer.from(`${username}:${password}`).toString("base64")}`;
  return new CustomRestDriver(({ method, target, headers, body }) => fetch(new URL(target, origin), {
    method,
    body,
    headers: { ...headers, authorization, "user-agent": "shop-release/1" },
    redirect: "manual",
    signal: AbortSignal.timeout(30_000),
  }), { secrets, verifiesTls: true }); // fetch verifies the certificate, except for a test on this computer
}

const [pool, monitor, secret] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (secret === undefined || !host || !username || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, and the pool, HTTP monitor and secret");
}
// Accepts each certificate. Use this only for a test on this computer.
if (host === "127.0.0.1" && insecure === "1") process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0";

const driver = fetchDriver({
  origin: `https://${host}:${port}`, username, password,
  // The secret checkout-probe is in SHOP_CHECKOUT_PROBE.
  secrets: new EnvSecretResolver("SHOP_"),
});
const appliance = createClient().adaptor({ authority: "site", driver });
try {
  const members = await appliance.pool(pool).members;
  console.log(`${pool} has ${members.length} members`);
  const state = await appliance.writeSecret("ltm monitor http", monitor, "password", new SecretToken(secret));
  console.log(`password of ltm monitor http ${monitor}: ${state}`);
} catch (error) {
  // `cause` has the error of the driver, and its text can have a secret. Thus this does not show it.
  if (!(error instanceof SecretError || error instanceof BindingError)) throw error;
  console.error(`${error instanceof SecretError ? error.reason : error.code}: ${error.message}`);
  process.exitCode = 1;
}
