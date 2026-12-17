// SPDX-License-Identifier: MIT

import init, { invoke } from "bigip-control-wasm";
import { SecretError, createBrowserClient } from "bigip-control-wasm/browser";

// Shows the source of each secret in a plan. `agents` has the TOML text of the map for each authority.
export async function explainSecrets(manifest, agents) {
  await init();
  const client = createBrowserClient(invoke);
  const rows = [];
  for (const [authority, tokens] of client.estate(manifest).secrets()) {
    const map = client.secretMap(agents[authority] ?? {});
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
