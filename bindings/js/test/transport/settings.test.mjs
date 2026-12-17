// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import { inspect } from "node:util";
import { ArchiveDriver, RestDriver, TmshDriver, createClient } from "../../index.mjs";

const bridge = process.env.BIGIP_TEST_BRIDGE;
const client = createClient({ executable: bridge });

test("no driver or object that holds one shows a password or a passphrase", () => {
  const password = "sentinel-hunter2", passphrase = "sentinel-passphrase";
  const connection = { host: "bigip", username: "deploy", password };
  const rest = new RestDriver(connection);
  const drivers = [
    rest, TmshDriver.overSSH({ ...connection, knownHosts: "known" }), TmshDriver.overREST(rest),
    new ArchiveDriver("backup.ucs", { format: "ucs", passphrase }),
  ];
  const adaptor = client.adaptor({ authority: "east", driver: rest });
  const holders = [
    ...drivers, adaptor, adaptor.virtualServer("/Common/web"), adaptor.pool("/Common/pool"),
    adaptor.tmshWriter(), { drivers },
  ];
  for (const holder of holders) {
    for (const text of [inspect(holder, { depth: Infinity, showHidden: true }), JSON.stringify(holder), String(holder)]) {
      assert.ok(!text.includes("sentinel"), text);
    }
  }
  assert.match(inspect(rest), /RestDriver \{ kind: 'rest', host: 'bigip' \}/);
  assert.deepEqual(JSON.parse(JSON.stringify(drivers[3])), { kind: "archive", path: "backup.ucs", format: "ucs" });
});
