// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The errors of the adaptor: the classes of the record of the library.

import test from "node:test";
import assert from "node:assert/strict";
import {
  BigipError, InvalidError, InvalidRangeError, UnavailableError, UnknownBigipError, isRetryable,
} from "bigip-control";
import { makeError } from "../../dist/adaptor/errors.mjs";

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

test("a word that this version does not know is safe", () => {
  const record = {
    kind: "error", class: "unavailable", code: "bigip.new", message: "no", delivery: "not-sent",
    retry: { advice: "after-delay", seconds: 2 }, retryable: true, cause: null,
    attempts: [{ at: 1, class: "new-class", delivery: "new-delivery", code: "bigip.new" }],
  };
  const known = makeError({ record });
  assert.ok(known instanceof UnavailableError && known.retryable());
  assert.deepEqual(known.attempts, [{ at: new Date(1), class: "unknown", delivery: "maybe-delivered", code: "bigip.new" }]);

  for (const change of [{ class: "new-class" }, { kind: "new-kind" }]) {
    const error = makeError({ record: { ...record, ...change } });
    assert.ok(error instanceof UnknownBigipError && error instanceof BigipError);
    assert.deepEqual([error.name, error.kind, error.class, error.code], ["UnknownBigipError", "error", "unknown", "bigip.new"]);
    assert.equal(isRetryable(error), false);
  }
  const advice = makeError({ record: { ...record, retry: { advice: "new-advice" }, delivery: "new-delivery" } });
  assert.deepEqual([advice.retry, advice.delivery], ["never", "maybe-delivered"]);
});
