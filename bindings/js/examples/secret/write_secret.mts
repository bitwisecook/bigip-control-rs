// SPDX-License-Identifier: MIT

// Write a secret to one field of an object, and make sure that the device encrypted it.
//
// The program changes the device. It gets the secret from an environment variable or from a file, and it never shows
// it. It needs BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, BIGIP_JOURNAL and SECRETS_DIRECTORY in the environment.
//
//     node write_secret.mts "ltm monitor http" /Common/probe password checkout-probe

import { readFile } from "node:fs/promises";
import { join } from "node:path";
import {
  Adaptor, BigipError, ChainSecretResolver, Connection, EnvSecretResolver, Exchange, RestDriver, SecretToken,
  type KindName, type SecretLookup, type SecretResolver,
} from "bigip-control";

// A resolver gives the value of a secret when the library needs it. This one reads files, which another program such
// as Vault Agent writes.
class DirectorySecretResolver implements SecretResolver {
  readonly #directory: string;

  constructor(directory: string) { this.#directory = directory; }

  async resolve({ location }: SecretLookup): Promise<Uint8Array | null> {
    // The result null tells that this resolver does not have the secret. The next resolver then looks for it.
    try {
      const bytes = await readFile(join(this.#directory, location));
      return bytes.at(-1) === 0x0a ? bytes.subarray(0, -1) : bytes;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return null;
      throw error;
    }
  }
}

// This variable stops the verification of TLS certificates in Node.js. The secret must not go to an unknown server.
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

// Send the requests with fetch, the HTTP client of Node.js. The library makes each request and checks each answer.
// Refuse a redirect and another address, because a request can have the secret in its body.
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

// Look for the secret in the environment first, and then in the directory.
// For example, the secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with its name.
const resolver = new ChainSecretResolver(new EnvSecretResolver("SHOP_"), new DirectorySecretResolver(directory));

// Open the device with a journal. The journal records each change, so that a new process can find its result.
const adaptor = await Adaptor.open({ site: driver }, { journal, secrets: resolver });
try {
  const device = adaptor.device("site");
  const key = device.key(component.trim().replace(/ +/g, "/") as KindName, path);

  // Put the token of the secret in the transaction, and not the value. The library resolves it immediately before
  // the write.
  const transaction = device.transaction();
  transaction.secret(key, [field], new SecretToken(secret));

  // BIG-IP does not show the old secret, so the library cannot put it back. Accept that before the commit.
  transaction.acceptIrreversible();

  // The commit writes the secret, reads the object again, and makes sure that the device encrypted the field.
  const outcome = await transaction.commit();
  console.log(`${field} of ${component} ${path}: ${outcome.committed ? "committed" : "unchanged"}`);
} catch (error) {
  // Show only the code. The cause of an error can have a part of a request.
  if (!(error instanceof BigipError)) throw error;
  console.error(`${error.code}: the checked operation failed`);
  process.exitCode = 1;
} finally {
  // Close the adaptor, also after an error. The library then ends its session on the device.
  await adaptor.close();
}
