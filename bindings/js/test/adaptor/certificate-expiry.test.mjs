// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import test from "node:test";
import assert from "node:assert/strict";
import * as asyncApi from "bigip-control";
import * as syncApi from "bigip-control/sync";

const kind = "sys/file/ssl-cert";
const route = "/mgmt/tm/sys/file/ssl-cert";
const file = (name, fields = {}) => ({ name, partition: "Common", fullPath: "/Common/" + name, ...fields });

let skip = false;
try {
  asyncApi.FixtureDevice.withPool("/P/x", [["/P/y:80", 1]]);
} catch (error) {
  if (process.env.BIGIP_NATIVE_REQUIRED === "1") throw error;
  skip = `no native module: ${error.message}`;
}

for (const [mode, api] of [["async", asyncApi], ["sync", syncApi]]) {
  test(`the ${mode} certificate inventory owns file evidence and distinguishes refusal`, { skip }, async () => {
    let calls = 0;
    let status = 200;
    let body = { items: [
      file("a.crt", { expirationDate: -1 }),
      file("b.crt", { expirationDate: 2 ** 31 }),
      file("c.crt", { expirationDate: "soon" }),
      file("d.crt"),
    ] };
    const adaptor = await api.Adaptor.open({
      edge: new api.RestDriver(api.Connection.exchange({ send(request) {
        assert.equal(request.target.split("?")[0], route);
        assert.equal(request.method, "GET");
        calls++;
        return { status, body: JSON.stringify(body) };
      } })),
    });
    let report;
    try {
      const device = adaptor.device("edge");
      const view = await device.load({ kind, whole: true });
      const before = calls;
      report = api.certificateExpiryInventory(view);
      assert.equal(calls, before);
      assert.ok(before > 0);
      assert.equal(report.authority, "edge");
      assert.ok(report.readAtUnixNs > 0n && report.complete);
      assert.equal(report.refusal, null);
      assert.equal(report.files.length, 4);
      assert.ok(Object.isFrozen(report) && Object.isFrozen(report.files) && Object.isFrozen(report.files[0]));

      body = { items: [] };
      const empty = api.certificateExpiryInventory(await device.load({ kind, whole: true }));
      assert.ok(empty.complete);
      assert.equal(empty.refusal, null);
      assert.deepEqual(empty.files, []);

      status = 403;
      body = { code: 403, message: "Certificate list refused" };
      await assert.rejects(async () => device.load({ kind, whole: true }), { class: "denied" });
      const refused = api.certificateExpiryInventory(await device.load({ kind, whole: true, partial: true }));
      assert.equal(refused.complete, false);
      assert.deepEqual(refused.files, []);
      assert.equal(refused.refusal.class, "denied");
      assert.ok(refused.refusal.code);
      const kept = api.certificateExpiryInventory(await device.loadKept({
        kind, whole: true, partial: true, maxAgeMilliseconds: 0,
      }));
      assert.equal(kept.complete, false);
      assert.equal(kept.refusal.code, refused.refusal.code);
    } finally {
      await adaptor.close();
    }

    assert.equal(report.files[0].key.name, "/Common/a.crt");
    assert.equal(report.files[0].expiresUnixNs, -1_000_000_000n);
    assert.equal(report.files[1].expiresUnixNs, 2_147_483_648_000_000_000n);
    assert.equal(report.files[2].state, "invalid");
    assert.equal(report.files[3].state, "missing");
  });
}

test("a saved certificate file retains unread expiry evidence", { skip }, async () => {
  const scf = new TextEncoder().encode("sys file ssl-cert /Common/saved.crt {\n    revision 1\n}\n");
  const adaptor = await asyncApi.Adaptor.open({
    saved: new asyncApi.ArchiveDriver(asyncApi.Connection.bytes("saved.scf", scf)),
  });
  const result = asyncApi.certificateExpiryInventory(await adaptor.device("saved").load({ kind }));
  await adaptor.close();
  assert.equal(result.files.length, 1);
  assert.equal(result.files[0].key.name, "/Common/saved.crt");
  assert.equal(result.files[0].state, "unread");
  assert.ok(result.files[0].unreadReason);
  assert.throws(() => asyncApi.certificateExpiryInventory({}), TypeError);
});
