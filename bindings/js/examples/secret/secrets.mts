// SPDX-License-Identifier: MIT

// Make sure that an agent can supply each secret that a deployment needs, before the deployment starts.
//
// The program reads two files: the map of the secrets, and the manifest of the deployment. It does not connect to a
// BIG-IP, and it shows only the size of each secret.
//
//     node secrets.mts agent.toml manifest.json

import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { SecretAgent, BigipError, SecretMap, estateSecrets, type Manifest, type SecretLookup } from "bigip-control";

// Give the value of a secret from a file, which another program such as Vault Agent writes.
// The settings come from the map. The result null tells that there is no such secret.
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

// Make the agent. The map tells which application can have which secret, and from which source.
// This program has one source, with the name "file" in the map.
const agent = new SecretAgent(SecretMap.parse(await readFile(mapPath, "utf8")), { file: mountedFile });

// Read the manifest. It has only the names of the secrets.
const manifest: Manifest = JSON.parse(await readFile(manifestPath, "utf8"));

// Get each secret that the manifest names, for each device.
for (const [authority, tokens] of estateSecrets(manifest)) {
  for (const token of tokens) {
    try {
      // The agent refuses a secret that the map does not permit for this application.
      const value = await agent.get(manifest.application, token);
      console.log(`${authority} ${token} ${value.revealBytes().length} bytes`);

      // Clear the bytes after the use, so that the secret does not stay in memory.
      value.clear();
    } catch (error) {
      // The code tells why there is no value, for example bigip.secret.not-found. Continue with the next secret.
      if (!(error instanceof BigipError)) throw error;
      console.log(`${authority} ${token} ${error.code}`);
    }
  }
}
