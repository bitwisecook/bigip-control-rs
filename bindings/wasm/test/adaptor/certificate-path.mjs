// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const [moduleUrl, exampleUrl, path] = process.argv.slice(2);
const { initSync } = await import(moduleUrl);
initSync({ module: readFileSync(new URL("index_bg.wasm", moduleUrl)) });

const { readTlsAssociation } = await import(exampleUrl);
const file = new Blob([readFileSync(path)]);
for (const [listener, profile, certificate, key, serialNumber] of [
  ["checkout", "shop-tls", "shop.crt", "shop.key", "4A0FC301"],
  ["mismatch", "mismatch-tls", "old.crt", "shop.key", "9B21"],
  ["locked", "locked-tls", "shop.crt", "locked.key", "4A0FC301"],
]) {
  const name = `/Shop/${listener}`;
  assert.deepEqual(await readTlsAssociation(file, name), {
    listener: name,
    associations: [{
      profile: `/Shop/${profile}`,
      certificate: `/Shop/${certificate}`,
      key: `/Shop/${key}`,
      serialNumber,
    }],
  });
}
await assert.rejects(() => readTlsAssociation(file, "/Shop/missing"), /has no ltm\/virtual/);
console.log("Browser UCS listener, client SSL profile, certificate and key associations verified");
