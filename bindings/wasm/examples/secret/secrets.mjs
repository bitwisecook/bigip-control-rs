// SPDX-License-Identifier: MIT

import init, { invoke } from "bigip-control-wasm";
import { SecretError, SecretMap, estateSecrets, useModule } from "bigip-control-wasm/browser";

// Shows the source of each secret in a plan. `agents` has the TOML text of the map for each authority.
export async function explainSecrets(manifest, agents) {
  await init();
  useModule(invoke);
  const rows = [];
  for (const [authority, tokens] of estateSecrets(manifest)) {
    const map = SecretMap.parse(agents[authority] ?? {});
    for (const token of tokens) {
      try {
        const { source, location } = map.lookup(manifest.application, token);
        rows.push({ authority, secret: String(token), source, location });
      } catch (error) {
        if (!(error instanceof SecretError)) throw error;
        rows.push({ authority, secret: String(token), problem: error.message });
      }
    }
  }
  return rows;
}
