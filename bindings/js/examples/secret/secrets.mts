// SPDX-License-Identifier: MIT

// Checks that an agent can supply the secrets of a plan.

import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { SecretAgent, SecretError, createClient, type Manifest, type SecretLookup } from "../../index.mjs";

// Reads a secret that another program, such as Vault Agent, writes to a file.
async function mountedFile({ settings, location }: SecretLookup): Promise<Uint8Array | null> {
  try {
    const bytes = await readFile(join(settings.directory, location));
    return bytes.at(-1) === 0x0a ? bytes.subarray(0, -1) : bytes;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return null;
    throw error;
  }
}

const [mapPath, manifestPath] = process.argv.slice(2);
if (manifestPath === undefined) throw new Error("usage: secrets.mts agent.toml manifest.json");
const client = createClient();
const agent = new SecretAgent(client.secretMap(await readFile(mapPath, "utf8")), { file: mountedFile });
const manifest: Manifest = JSON.parse(await readFile(manifestPath, "utf8"));

for (const [authority, tokens] of client.estate(manifest).secrets()) {
  for (const token of tokens) {
    try {
      const value = await agent.get(manifest.application, token);
      console.log(`${authority} ${token} ${value.revealBytes().length} bytes`);
      value.clear();
    } catch (error) {
      if (!(error instanceof SecretError)) throw error;
      console.log(`${authority} ${token} ${error.reason}`);
    }
  }
}
