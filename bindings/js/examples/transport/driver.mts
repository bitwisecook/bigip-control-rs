// SPDX-License-Identifier: MIT

// Reads a pool and writes a secret through a driver that uses `fetch`.

import {
  Adaptor, BigipError, Connection, EnvSecretResolver, Exchange, Providers, RestDriver, SecretToken,
} from "../../index.mjs";

interface Account {
  origin: string;
  username: string;
  password: string;
}

// A driver for one device. The client does not follow a redirect.
function fetchDriver({ origin, username, password }: Account): Exchange {
  const authorization = `Basic ${Buffer.from(`${username}:${password}`).toString("base64")}`;
  const management = new URL(origin);
  return new Exchange(({ method, target, headers, body }) => {
    const url = new URL(target, management);
    if (url.origin !== management.origin) throw new Error("request is outside the management origin");
    return fetch(url, {
      method, body, headers: { ...headers, authorization, "user-agent": "shop-release/1" },
      redirect: "manual", signal: AbortSignal.timeout(30_000),
    });
  }, { verifiesTls: true });
}

if (process.env.NODE_TLS_REJECT_UNAUTHORIZED === "0") {
  throw new Error("TLS verification is required");
}

const [pool, monitor, secret] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_JOURNAL: journal } = process.env;
if (secret === undefined || !host || !username || password === undefined || !journal) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, BIGIP_JOURNAL, and the pool, HTTP monitor and secret");
}
const endpoint = host.includes(":") && !host.startsWith("[") ? `[${host}]` : host;
const exchange = fetchDriver({ origin: `https://${endpoint}:${port}`, username, password });
const driver = new RestDriver(Connection.exchange(exchange).withAccount(username));
const appliance = await Adaptor.open({ site: driver }, {
  providers: Providers.journal(journal).secrets(new EnvSecretResolver("SHOP_")),
});
try {
  const device = appliance.device("site");
  const poolKey = device.key("ltm/pool", pool);
  const view = await device.load({ keys: [poolKey] });
  const backend = view.get(poolKey);
  if (!backend || backend.presence !== "present") throw new Error(`pool ${pool} is unavailable`);
  console.log(`${pool} has ${backend.parts.size} members`);
  const transaction = device.transaction();
  transaction.secret(device.key("ltm/monitor/http", monitor), ["password"], new SecretToken(secret));
  transaction.acceptIrreversible();
  const outcome = await transaction.commit();
  console.log(`password of ltm monitor http ${monitor}: ${outcome.committed ? "committed" : "unchanged"}`);
} catch (error) {
  // A callback cause may repeat protected input, so it stays out of the report.
  if (!(error instanceof BigipError)) throw error;
  console.error(`${error.code}: the checked operation failed`);
  process.exitCode = 1;
} finally {
  await appliance.close();
}
