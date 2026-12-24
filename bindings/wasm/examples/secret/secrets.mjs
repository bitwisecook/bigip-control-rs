// SPDX-License-Identifier: MIT

// Tell where an agent finds each secret of a deployment. The page reads no secret, only the map of the sources.

import init, { invoke } from "bigip-control-wasm";
import { BigipError, SecretMap, estateSecrets, useModule } from "bigip-control-wasm/browser";

/** Gives the source of each secret in a manifest. `agents` has the TOML text of the map for each authority. */
export async function explainSecrets(manifest, agents) {
  // Start the WebAssembly module, and give it to the classes.
  await init();
  useModule(invoke);

  const rows = [];
  // The manifest names the secrets that each device needs.
  for (const [authority, tokens] of estateSecrets(manifest)) {
    const map = SecretMap.parse(agents[authority] ?? {});
    for (const token of tokens) {
      try {
        // Find the source in the map. The map can also refuse a secret for this application.
        const { source, location } = map.lookup(manifest.application, token);
        rows.push({ authority, secret: String(token), source, location });
      } catch (error) {
        if (!(error instanceof BigipError)) throw error;

        // Show the problem in the table, and continue with the next secret.
        rows.push({ authority, secret: String(token), problem: error.message });
      }
    }
  }
  return rows;
}
