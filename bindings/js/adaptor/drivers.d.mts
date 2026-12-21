// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drivers of Adaptor.open.

import type { ArchiveDriver, RestDriver, TmctlDriver, TmshDriver } from "../transport/index.mjs";

/** A driver over a `Connection`, for `Adaptor.open`. */
export type AdaptorDriver = RestDriver | TmshDriver | TmctlDriver | ArchiveDriver;

/**
 * Drivers keyed by authority: one driver, or a list in order. A read uses the next driver only when the one before it
 * did not send. A write goes through the first driver that carries the whole change; when none does, it runs as
 * ordered groups, which need `tx.acceptOrdered()`. A live list may include REST and tmsh drivers and tmctl for
 * statistics.
 */
export type Drivers =
  | Readonly<Record<string, AdaptorDriver | readonly AdaptorDriver[]>>
  | ReadonlyMap<string, AdaptorDriver | readonly AdaptorDriver[]>;
