// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { rangeError } from "../adaptor/errors.mjs";
import { copiedObservation } from "../adaptor/view.mjs";
import type { ObservedObject } from "../adaptor/view.mjs";
import { observation } from "../adaptor/wire-observation.mjs";
import type { WireObject } from "../adaptor/wire-observation.mjs";

/** A projection of one concrete REST collection in one partition. */
export interface InventoryRequest {
  readonly authority: string;
  readonly kind: string;
  readonly partition: string;
  /** Catalogue field names. Empty reads identity and generation. */
  readonly fields?: readonly string[];
  /** Positive row limit per REST exchange, up to 500. Defaults to 100. */
  readonly pageSize?: number;
  /** Positive total row budget. Defaults to 1,000. */
  readonly maxRows?: number;
}

/** A bounded running observation for discovery, with independent typed rows. */
export interface RestInventory {
  readonly authority: string;
  readonly member: string;
  readonly version: string;
  readonly build: string;
  /** Capture time in milliseconds since the Unix epoch. */
  readonly readAtMilliseconds: number;
  readonly observations: readonly ObservedObject[];
}

interface WireInventory {
  readonly authority: string;
  readonly member: string;
  readonly version: string;
  readonly build: string;
  readonly read_at_ms: number;
  readonly observations: readonly WireObject[];
}

export function inventorySelection({
  authority, kind, partition, fields = [], pageSize = 100, maxRows = 1_000,
}: InventoryRequest) {
  if (!Number.isSafeInteger(pageSize) || pageSize < 1 || pageSize > 500) {
    throw rangeError("pageSize must be an integer from 1 through 500");
  }
  if (!Number.isSafeInteger(maxRows) || maxRows < 1) {
    throw rangeError("maxRows must be a positive safe integer");
  }
  return { authority, kind, partition, fields, page_size: pageSize, max_rows: maxRows };
}

export function inventoryOf(raw: WireInventory): RestInventory {
  const { authority, member, version, build, read_at_ms, observations } = raw;
  return Object.freeze({
    authority, member, version, build, readAtMilliseconds: read_at_ms,
    observations: Object.freeze(observations.map(row => copiedObservation(observation(row)))),
  });
}
