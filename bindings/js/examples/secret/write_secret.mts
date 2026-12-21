// SPDX-License-Identifier: MIT

// Writes a secret to one field of an object, and makes sure that the device encrypted it.

import { readFile } from "node:fs/promises";
import { join } from "node:path";
import {
  Adaptor, BigipError, ChainSecretResolver, Connection, EnvSecretResolver, Exchange, Providers, RestDriver, SecretToken,
  type SecretLookup, type SecretResolver,
} from "../../index.mjs";

// A resolver for secrets that another program, such as Vault Agent, writes to files.
class DirectorySecretResolver implements SecretResolver {
  readonly #directory: string;

  constructor(directory: string) { this.#directory = directory; }

  async resolve({ location }: SecretLookup): Promise<Uint8Array | null> {
    try {
      const bytes = await readFile(join(this.#directory, location));
      return bytes.at(-1) === 0x0a ? bytes.subarray(0, -1) : bytes;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return null;
      throw error;
    }
  }
}

if (process.env.NODE_TLS_REJECT_UNAUTHORIZED === "0") {
  throw new Error("TLS verification is required");
}

const [component, path, field, secret] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port,
  BIGIP_JOURNAL: journal, SECRETS_DIRECTORY: directory } = process.env;
if (secret === undefined || !host || !username || password === undefined || !directory || !journal) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, SECRETS_DIRECTORY, BIGIP_JOURNAL, "
    + "and the component, object, field and secret");
}

const endpoint = `${host.includes(":") && !host.startsWith("[") ? `[${host}]` : host}:${port ?? 443}`;
const origin = new URL(`https://${endpoint}`);
const authorization = `Basic ${Buffer.from(`${username}:${password}`).toString("base64")}`;
const exchange = new Exchange(({ method, target, headers, body }) => {
  const url = new URL(target, origin);
  if (url.origin !== origin.origin) throw new Error("request is outside the management origin");
  return fetch(url, {
    method, body, headers: { ...headers, authorization },
    redirect: "manual", signal: AbortSignal.timeout(30_000),
  });
}, { verifiesTls: true });
const driver = new RestDriver(Connection.exchange(exchange).withAccount(username));
// The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that name.
const resolver = new ChainSecretResolver(new EnvSecretResolver("SHOP_"), new DirectorySecretResolver(directory));
const appliance = await Adaptor.open({ site: driver }, {
  providers: Providers.journal(journal).secrets(resolver),
});
try {
  const device = appliance.device("site");
  const key = device.key(component.trim().replace(/ +/g, "/"), path);
  const transaction = device.transaction();
  transaction.secret(key, [field], new SecretToken(secret));
  transaction.acceptIrreversible();
  const outcome = await transaction.commit();
  console.log(`${field} of ${component} ${path}: ${outcome.committed ? "committed" : "unchanged"}`);
} catch (error) {
  if (!(error instanceof BigipError)) throw error;
  console.error(`${error.code}: the checked operation failed`);
  process.exitCode = 1;
} finally {
  await appliance.close();
}
