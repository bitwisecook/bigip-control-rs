// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import test from "node:test";

import { openLogReader } from "../../dist/index.mjs";
import { openLogReader as openSyncLogReader } from "../../dist/sync/index.mjs";
import { checkLogEvidence } from "./logs.fixture.mjs";

test("the two Node entry points expose the same in-process log reader", () => {
  assert.equal(openLogReader, openSyncLogReader);
  checkLogEvidence(openLogReader);
});

test("shared or detached Node buffers cannot enter the native log borrow", () => {
  const reader = openLogReader({
    source: "audit", authority: "site", member: "lab", version: "21.1.0.4", build: "0.0.3",
  });
  try {
    assert.throws(() => reader.push(new Uint8Array(new SharedArrayBuffer(1)), 0), TypeError);
    const ordinary = new Uint8Array(2);
    structuredClone(ordinary.buffer, { transfer: [ordinary.buffer] });
    assert.throws(() => reader.push(ordinary, 0), TypeError);
  } finally {
    reader.close();
  }
});
