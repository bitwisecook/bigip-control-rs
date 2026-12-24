// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Reads the shared error fixtures from bindings/tests/test_errors.py, one case a line: the name, a tab and the record.
// The native module makes the error of each record through bigip_error_from_record, and errors.mjs makes the error
// of JavaScript. This prints what the binding gives for each case, as one JSON line, for the checker to compare with
// the table.

import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { nativeAdaptor } from "../../adaptor/native.mjs";
import { makeError } from "../../adaptor/errors.mjs";
import { BigipError, InDoubtError, isBigipError, isRetryable } from "../../adaptor/index.mjs";

const table = JSON.parse(readFileSync(new URL("../../../tests/errors.json", import.meta.url), "utf8"));
const cases = new Map(table.cases.map(item => [item.name, item]));

/** True if the error is of the built-in type of this name. `AbortError` and `TimeoutError` are names only. */
function isA(error, name) {
  const Type = globalThis[name];
  return typeof Type === "function" ? error instanceof Type : error.name === name;
}

for await (const line of createInterface({ input: process.stdin, crlfDelay: Infinity })) {
  if (line.trim() === "") continue;
  const tab = line.indexOf("\t");
  const name = line.slice(0, tab);
  const fields = nativeAdaptor().errorFromRecord(line.slice(tab + 1));
  if (fields === null) throw new Error(`${name}: the library did not read the record`);
  const error = makeError(fields);
  if (!(error instanceof BigipError) || !isBigipError(error) || !(error instanceof Error)) {
    throw new Error(`${name}: the error is not a BigipError`);
  }
  const expected = cases.get(name);
  const builtin = [expected.builtin.js ?? []].flat();
  const never = expected.never.js ?? [];
  const chain = error.cause;
  if (chain !== undefined && !(chain instanceof BigipError)) throw new Error(`${name}: the cause is not a BigipError`);
  if (error.kind === "partial") {
    const failed = error.outcomes.filter(([, item]) => item !== null).map(([, item]) => item);
    if (failed.length !== error.errors.length || !failed.every((item, index) => item === error.errors[index])) {
      throw new Error(`${name}: errors is not the failed outcomes`);
    }
  }
  console.log(JSON.stringify({
    name,
    type: error.constructor.name,
    code: error.code,
    class: error.class,
    retry: error.retry,
    retry_after: error.retryAfterMs === null ? null : error.retryAfterMs / 1000,
    delivery: error.delivery,
    retryable: isRetryable(error),
    in_doubt: error instanceof InDoubtError,
    device: error.device?.authority ?? null,
    source: error.source,
    operation: error.operation?.name ?? null,
    attempts: error.attempts.length,
    cause: chain?.code ?? null,
    builtin: builtin.filter(type => isA(error, type)),
    never: never.filter(type => isA(error, type)),
  }));
}
