// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drafts of `device.baseline` and `device.workloads`. Internal: the package does not export this module.

import { native, unwrap } from "./call.mjs";
import { keyBrand } from "./key.mjs";
import { Draft } from "./transaction.mjs";
import { optionsOf } from "../internal.mjs";
import { SecretToken } from "../secret/secret.mjs";
import { argumentError } from "./errors.mjs";

/** The options of a draft. Each of them is necessary, and also the request ID. */
export const needed = (options, ...names) => optionsOf(options, [...names, "requestId"], [...names, "requestId"]);

/** The parts of a token for the native module. */
export function tokenOf(value, name) {
  if (!(value instanceof SecretToken)) throw argumentError(`${name} is a SecretToken`);
  return [value.secret, value.source, value.version];
}

/** A draft of the native module. The last text is the request ID. */
export function draftOf(device, sync, name, texts, { generation = null, tokens = [] } = {}) {
  return new Draft(keyBrand, unwrap(native().deviceDraft(device, name, texts.map(String), generation, tokens)), sync);
}
