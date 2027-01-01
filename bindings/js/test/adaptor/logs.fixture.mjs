// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";

const encode = new TextEncoder();
const now = 1766895270123;
const origin = { source: "audit", authority: "site", member: "machineId:lab", version: "21.1.0.4", build: "0.0.3" };
const audit = (verb, status = "Command OK") => encode.encode(
  "Dec 28 04:14:30 foreign-host notice tmsh[4]: 01420002:5: AUDIT - pid=4 "
    + `status=[${status}] cmd_data=${verb} ltm pool /Common/backend description never-retained\n`,
);
const member = (code, signal, state) => encode.encode(
  `Dec 28 04:14:30 foreign-host notice mcpd[4]: ${code}:5: Pool /Common/backend member 192.0.2.20:443 `
    + `${signal} status ${state}.\n`,
);

export function checkLogEvidence(openLogReader) {
  const provisioned = { ...origin };
  const reader = openLogReader(provisioned);
  provisioned.member = "other";
  const line = audit("modify");
  const half = Math.floor(line.length / 2);
  assert.deepEqual(reader.push(line.subarray(0, half), now).evidence, []);
  assert.throws(() => reader.push(new Uint8Array(16385), now), { code: "bigip.call.argument" });
  assert.throws(() => reader.push(line.subarray(half), -1), { code: "bigip.call.argument" });
  assert.throws(() => reader.push(line.subarray(half), 1.5), { code: "bigip.call.argument" });
  const retained = reader.push(line.subarray(half), now);
  assert.deepEqual(retained, {
    origin, receivedAtMs: now,
    evidence: [{ kind: "modified", code: "01420002", pool: "/Common/backend", member: null }],
  });
  assert.ok(Object.isFrozen(retained.origin) && Object.isFrozen(retained.evidence[0]));
  assert.ok(!JSON.stringify(retained).includes("never-retained"));
  for (const [command, kind] of [["create", "created"], ["delete", "deleted"], ["mv", "renamed"]]) {
    const [report] = reader.push(audit(command), now).evidence;
    assert.equal(report.kind, kind);
    assert.equal(report.pool, command === "mv" ? null : "/Common/backend");
  }
  assert.deepEqual(reader.push(audit("create", "Command failed"), now).evidence, []);
  reader.push(line.subarray(0, half), now);
  assert.deepEqual(reader.interrupted(now).evidence,
    [{ kind: "interrupted", code: null, pool: null, member: null }]);
  assert.deepEqual(reader.push(line.subarray(half), now).evidence, []);
  assert.deepEqual(reader.push(new Uint8Array(16384).fill(120), now).evidence, []);
  assert.deepEqual(reader.push(encode.encode("x\n"), now).evidence,
    [{ kind: "oversize-frame", code: null, pool: null, member: null }]);
  assert.equal(reader.push(line, now).evidence[0].kind, "modified");
  reader.close();
  reader.close();
  assert.throws(() => reader.interrupted(now), { code: "bigip.call.argument" });
  assert.equal(retained.evidence[0].pool, "/Common/backend");

  const ltm = openLogReader({ ...origin, source: "ltm" });
  const signals = [
    ["01070727", "monitor", "up", "monitor-up"],
    ["01070638", "monitor", "down", "monitor-down"],
    ["01070638", "monitor", "checking", "monitor-checking"],
    ["01070638", "monitor", "other", "monitor-unknown"],
    ["01070639", "session", "enabled", "session-enabled"],
    ["01070639", "session", "disabled", "session-disabled"],
    ["01070639", "session", "other", "session-unknown"],
  ];
  try {
    assert.deepEqual(ltm.push(line, now).evidence, []);
    for (const [code, signal, state, kind] of signals) {
      assert.deepEqual(ltm.push(member(code, signal, state), now).evidence, [
        { kind, code, pool: "/Common/backend", member: "192.0.2.20:443" },
      ]);
    }
  } finally {
    ltm.close();
  }
}
