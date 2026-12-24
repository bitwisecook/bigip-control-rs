// SPDX-License-Identifier: MIT

// Use your own HTTP client with the library: read a pool, and write the password of a monitor.
//
// The program changes the device. This example uses fetch, and any other client can take its place. It needs
// BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, BIGIP_JOURNAL and SHOP_CHECKOUT_PROBE in the environment.
//
//     node driver.mts /Common/backend /Common/probe checkout-probe

import {
  Adaptor, BigipError, Connection, EnvSecretResolver, Exchange, RestDriver, SecretToken,
} from "bigip-control";
import { MonitorHttp, Pool } from "bigip-control/model/ltm";

interface Account {
  origin: string;
  username: string;
  password: string;
}

/** An exchange sends one request and gives its answer. The library makes the request and checks the answer. */
function fetchExchange({ origin, username, password }: Account): Exchange {
  const authorization = `Basic ${Buffer.from(`${username}:${password}`).toString("base64")}`;
  const management = new URL(origin);

  // Send each request one time, with a time limit. The library decides if a second try is safe.
  // Refuse a redirect and another address, because a request can have a secret in its body.
  return new Exchange(({ method, target, headers, body }) => {
    const url = new URL(target, management);
    if (url.origin !== management.origin) throw new Error("request is outside the management origin");
    return fetch(url, {
      method, body, headers: { ...headers, authorization, "user-agent": "shop-release/1" },
      redirect: "manual", signal: AbortSignal.timeout(30_000),
    });
  }, { verifiesTls: true });
}

// This variable stops the verification of TLS certificates in Node.js. The secret must not go to an unknown server.
if (process.env.NODE_TLS_REJECT_UNAUTHORIZED === "0") {
  throw new Error("TLS verification is required");
}

const [pool, monitor, secret] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_JOURNAL: journal } = process.env;
if (secret === undefined || !host || !username || password === undefined || !journal) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, BIGIP_JOURNAL, "
    + "and the pool, HTTP monitor and secret");
}

// Give the exchange to the REST driver. The other steps are the same as with the HTTP client of the library.
const endpoint = host.includes(":") && !host.startsWith("[") ? `[${host}]` : host;
const exchange = fetchExchange({ origin: `https://${endpoint}:${port}`, username, password });
const driver = new RestDriver(Connection.exchange(exchange).withAccount(username));

// Open the device. The journal records each change, and the resolver finds the secret in the environment.
const adaptor = await Adaptor.open({ site: driver }, { journal, secrets: new EnvSecretResolver("SHOP_") });
try {
  const device = adaptor.device("site");

  // Read the pool with its members, and show how many it has.
  const key = Pool.keyOf(device, pool);
  const backend = Pool.find(await device.load({ keys: [key] }), key);
  if (backend?.observation.presence !== "present") throw new Error(`pool ${pool} is unavailable`);
  console.log(`${pool} has ${backend.members.size} members`);

  // Write the password of the monitor. The transaction has only the name of the secret.
  // BIG-IP does not show the old password, so the library cannot put it back. Accept that before the commit.
  const transaction = device.transaction();
  transaction.secret(MonitorHttp.keyOf(device, monitor), ["password"], new SecretToken(secret));
  transaction.acceptIrreversible();
  const outcome = await transaction.commit();
  console.log(`password of ltm monitor http ${monitor}: ${outcome.committed ? "committed" : "unchanged"}`);
} catch (error) {
  // Show only the code. The cause of an error can have a part of a request.
  if (!(error instanceof BigipError)) throw error;
  console.error(`${error.code}: the checked operation failed`);
  process.exitCode = 1;
} finally {
  // Close the adaptor, also after an error. The library then ends its session on the device.
  await adaptor.close();
}
