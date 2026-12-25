// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The caches in the drivers of a device.

import { frozen } from "../internal.mjs";
import { native, unwrap } from "./call.mjs";
import type { DeviceHandle } from "./host.mjs";

/** What a cache holds now. */
export interface CacheStatus {
  /** Answers that it keeps. */
  readonly entries: number;
  /** Their approximate size. */
  readonly bytes: number;
  /** Answers that it gave. */
  readonly hits: number;
  /** Questions that it asked the device. */
  readonly misses: number;
  /** Writes that run or are in doubt. If there is one, each read goes to the device. */
  readonly writes: number;
}

export const cachesOf = (device: DeviceHandle): readonly CacheStatus[] => frozen(unwrap(native().deviceCaches(device)));

export function clearCaches(device: DeviceHandle): void { unwrap(native().deviceClearCaches(device)); }
