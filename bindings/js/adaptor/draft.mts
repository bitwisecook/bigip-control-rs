// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drafts of `device.baseline` and `device.workloads`. The package does not export this module.

import { neededOf } from "../internal.mjs";
import { SecretToken } from "../secret/secret.mjs";
import { native, unwrap } from "./call.mjs";
import { argumentError } from "./errors.mjs";
import type { DeviceHandle, RawDraft, TokenTexts } from "./host.mjs";
import type { RequestIdentity } from "./transaction.mjs";

/** The options of a draft. Each of them is necessary, and also the request ID. */
export const needed = <T extends RequestIdentity>(options: T, ...names: readonly (keyof T & string)[]): T =>
  neededOf(options, [...names, "requestId"]);

/** The parts of a token for the native module. */
export function tokenOf(value: SecretToken, name: string): TokenTexts {
  if (!(value instanceof SecretToken)) throw argumentError(`${name} is a SecretToken`);
  return [value.secret, value.source, value.version];
}

export interface DraftDetails {
  readonly generation?: number | bigint | null;
  readonly tokens?: readonly TokenTexts[];
}

/** Makes the drafts of one device, each as the `D` of the entry. */
export type DraftMaker<D> = (name: string, texts: readonly string[], details?: DraftDetails) => D;

export const draftsOn = <D,>(device: DeviceHandle, finish: (raw: RawDraft) => D): DraftMaker<D> =>
  (name, texts, { generation = null, tokens = [] } = {}) =>
    finish(unwrap(native().deviceDraft(device, name, texts.map(String), generation, tokens)));
