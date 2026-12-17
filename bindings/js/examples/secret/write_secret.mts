// SPDX-License-Identifier: MIT

// Writes a secret to one field of an object, and makes sure that the device encrypted it.

import { readFile } from "node:fs/promises";
import { join } from "node:path";
import {
  ChainSecretResolver, EnvSecretResolver, RestDriver, SecretError, SecretToken, createClient,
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

const [component, path, field, secret] = process.argv.slice(2);
const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port,
  BIGIP_REST_TEST_INSECURE: insecure, SECRETS_DIRECTORY: directory } = process.env;
if (secret === undefined || !host || !username || password === undefined || !directory) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, SECRETS_DIRECTORY, "
    + "and the component, object, field and secret");
}

const driver = new RestDriver({
  host, username, password, port: Number(port ?? 443),
  verifyTLS: !(host === "127.0.0.1" && insecure === "1"),
  // The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that name.
  secrets: new ChainSecretResolver(new EnvSecretResolver("SHOP_"), new DirectorySecretResolver(directory)),
});
const appliance = createClient().adaptor({ authority: "site", driver });
try {
  const state = await appliance.writeSecret(component, path, field, new SecretToken(secret));
  console.log(`${field} of ${component} ${path}: ${state}`);
} catch (error) {
  if (!(error instanceof SecretError)) throw error;
  console.error(`${error.reason}: ${error.message}`);
  process.exitCode = 1;
}
