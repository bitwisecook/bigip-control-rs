// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { RrdDataset } from "../driver/rrd.mjs";
import type { DeviceIdentity } from "./profile.mjs";

/** The authenticated appliance authority, physical member, build and boot. */
export interface RrdArchiveOrigin {
  readonly authority: string;
  readonly device: Readonly<DeviceIdentity>;
  readonly bootId: string;
}

/** One fixed device dataset and a positive byte ceiling. */
export interface RrdArchiveRequest {
  readonly dataset: RrdDataset;
  readonly maxBytes: number;
}

/** How the provider obtained a consistent image of the file. */
export type RrdArchiveConsistency = "unverified" | "immutable-snapshot" | "coordinated-read";

/** Evidence for the exact bytes that the provider read. */
export interface RrdArchiveReceipt {
  readonly origin: RrdArchiveOrigin;
  readonly dataset: RrdDataset;
  readonly consistency: RrdArchiveConsistency;
  readonly length: number;
  readonly sha256: string;
}

/** Owned original database bytes and a verified receipt. */
export interface RrdArchive {
  readonly receipt: RrdArchiveReceipt;
  readonly data: Uint8Array;
}

/** A snapshot stream. Empty bytes mean EOF. */
export interface RrdArchiveStream {
  /** Return private, non-shared bytes, at most maxBytes. */
  read(maxBytes: number): Uint8Array | PromiseLike<Uint8Array>;
  /** Give the actual observed metadata and digest after EOF. */
  receipt(): RrdArchiveReceipt | PromiseLike<RrdArchiveReceipt>;
  /** Release the opened snapshot and any coordination it owns. */
  close(): void | PromiseLike<void>;
}

/** A trusted snapshot provider qualified for its authenticated transport and exact build. */
export interface RrdArchiveProvider {
  origin(): RrdArchiveOrigin | PromiseLike<RrdArchiveOrigin>;
  open(expected: RrdArchiveOrigin, request: RrdArchiveRequest): RrdArchiveStream | PromiseLike<RrdArchiveStream>;
}

/** A snapshot stream for the sync entry. Empty bytes mean EOF. */
export interface SyncRrdArchiveStream {
  read(maxBytes: number): Uint8Array;
  receipt(): RrdArchiveReceipt;
  close(): void;
}

/** An explicitly qualified snapshot provider whose callbacks are synchronous. */
export interface SyncRrdArchiveProvider {
  origin(): RrdArchiveOrigin;
  open(expected: RrdArchiveOrigin, request: RrdArchiveRequest): SyncRrdArchiveStream;
}
