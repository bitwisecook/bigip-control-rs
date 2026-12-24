// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The binding refuses each Node.js that has CVE-2026-143945 in JSON.parse.

import test from "node:test";
import assert from "node:assert/strict";
import { checkRuntime, hasUnsafeParser } from "../../dist/adaptor/runtime.mjs";

test("only the versions of the advisory are unsafe", () => {
  for (const version of ["26.0.0", "26.9.0", "26.14.0", "26.15.0", "27.0.0-alpha.0.0.0", "27.0.0-alpha.0.3.0"]) {
    assert.equal(hasUnsafeParser(version), true, version);
  }
  for (const version of ["22.0.0", "22.24.0", "24.24.0", "26.15.1", "26.16.0", "27.0.0-alpha.0.4.0",
    "27.0.0-alpha.0.10.0", "27.0.0", "28.1.0"]) {
    assert.equal(hasUnsafeParser(version), false, version);
  }
});

test("the error names the fault and the version to use", () => {
  assert.throws(() => checkRuntime("26.15.0"), /Node\.js 26\.15\.0.*CVE-2026-143945.*26\.15\.1/);
  checkRuntime();
});
