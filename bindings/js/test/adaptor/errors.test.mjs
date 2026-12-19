// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The errors of the adaptor: the classes of the record of the library.

import test from "node:test";
import assert from "node:assert/strict";
import { BigipError, InvalidError, InvalidRangeError, isRetryable } from "../../index.mjs";
import { makeError } from "../../adaptor/errors.mjs";

test("an error of a value out of range is an InvalidError and a RangeError", () => {
  const error = makeError({
    record: {
      kind: "error", class: "invalid", code: "bigip.view.not-recognised", message: "no", delivery: "not-sent",
      retry: { advice: "never", seconds: null }, retryable: false, attempts: [], cause: {
        kind: "error", class: "not-found", code: "bigip.rest.404", message: "gone", delivery: "answered",
        retry: { advice: "never", seconds: null }, retryable: false, attempts: [], cause: null,
      },
    },
  });
  assert.ok(error instanceof InvalidRangeError && error instanceof InvalidError && error instanceof RangeError);
  assert.ok(!(error instanceof TypeError) && error instanceof BigipError);
  assert.equal(error.retry, "never");
  assert.ok(error.cause instanceof BigipError);
  assert.equal(error.cause.code, "bigip.rest.404");
  assert.equal(isRetryable(error.cause), false);
  assert.equal(isRetryable(new Error("not of the library")), false);
});
