// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import test from "node:test";
import * as asynchronous from "bigip-control";
import * as synchronous from "bigip-control/sync";
import { skip } from "./lab.mjs";

const kind = "security/log/profile";
const path = "/mgmt/tm/security/log/profile";
const profile = (name, marker, generation) => ({
  name, partition: "Common", fullPath: `/Common/${name}`, builtIn: marker, generation,
});

for (const [mode, api] of [["async", asynchronous], ["sync", synchronous]]) {
  test(`${mode} classification follows full and projected observations`, { skip }, async () => {
    const driver = new api.RestDriver(api.Connection.exchange({ send(request) {
      assert.equal(request.method, "GET");
      const route = request.target.split("?")[0];
      let body;
      switch (route) {
        case "/mgmt/tm/sys/version":
          body = { entries: { version: { nestedStats: { entries: {
            Version: { description: "21.1.0.1" }, Build: { description: "0.0.26" },
          } } } } };
          break;
        case "/mgmt/tm/cm/device":
          body = { items: [{ selfDevice: true, machineId: "lab" }] };
          break;
        case path:
          body = {
            kind: "tm:security:log:profile:profilecollectionstate", totalItems: 3,
            items: [profile("system", "enabled", 12), profile("unread"), profile("user", "disabled", 14)],
          };
          break;
        default: assert.fail(`unexpected fixture route ${route}`);
      }
      return { status: 200, body: JSON.stringify(body) };
    } }));
    const adaptor = await api.Adaptor.open({ edge: driver });
    let full;
    try {
      const view = await adaptor.device("edge").load({ kind, whole: true });
      full = [...view].map(row => row.classification);
    } finally {
      await adaptor.close();
    }

    const snapshot = await driver.inventorySnapshot([{
      authority: "edge", kind, partition: "Common", fields: ["built-in"], pageSize: 4, maxRows: 4,
    }]);
    let rows;
    try {
      const scan = snapshot.scan({ kind, partition: "Common", fields: [] });
      try {
        rows = scan.page(4).rows;
      } finally {
        scan.close();
      }
    } finally {
      snapshot.close();
    }
    const expected = [
      { kind: "system", field: "built-in", source: "rest", revision: 12n },
      { kind: "unknown" },
      { kind: "user", field: "built-in", source: "rest", revision: 14n },
    ];
    assert.deepEqual(full, expected);
    assert.deepEqual(rows.map(row => row.classification), expected);
    assert.ok(rows.every(row => row.fields.size === 0 && Object.isFrozen(row.classification)));
    assert.deepEqual(rows[0].toJSON().classification, { ...expected[0], revision: "12" });
  });
}
