// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { block, native, unwrap, wait } from "../adaptor/call.mjs";
import type { Start } from "../adaptor/call.mjs";
import type { SyncOptions, WaitOptions } from "../adaptor/run.mjs";
import { keyOf, keyTexts } from "../adaptor/key.mjs";
import type { Key } from "../adaptor/key.mjs";
import type {
  InventoryCapture, InventoryCursorHandle, InventoryLinkReason, InventoryScanHandle, InventoryScopeTexts,
  InventorySetHandle, InventorySnapshotHandle,
} from "../adaptor/host.mjs";
import { rangeError } from "../adaptor/errors.mjs";
import { copiedObservation, viewOf } from "../adaptor/view.mjs";
import type { ObservedObject, View } from "../adaptor/view.mjs";
import { inventorySearchDocument } from "./inventory-search.mjs";
import type { InventorySearchQuery } from "./inventory-search.mjs";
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

/** Keeps the host SDK's exact tagged projection for an offline consumer. */
export function inventoryDocument(raw: WireInventory): string { return JSON.stringify(raw); }

export function inventoryOf(raw: WireInventory): RestInventory {
  const { authority, member, version, build, read_at_ms, observations } = raw;
  return Object.freeze({
    authority, member, version, build, readAtMilliseconds: read_at_ms,
    observations: Object.freeze(observations.map(row => copiedObservation(observation(row)))),
  });
}

export function inventoryCaptures(requests: readonly InventoryRequest[]): readonly InventoryCapture[] {
  return requests.map(request => {
    const { authority, kind, partition, fields, page_size, max_rows } = inventorySelection(request);
    return [authority, kind, partition, fields, page_size, max_rows];
  });
}

/** A local query against the evidence held by one snapshot. */
export interface InventoryQuery {
  readonly kind: string;
  readonly partition?: string;
  /** Omit to keep all loaded fields. Use an empty list for identity and provenance only. */
  readonly fields?: readonly string[];
}

export type { InventoryLinkReason } from "../adaptor/host.mjs";

export type InventoryLink =
  | { readonly reason: "resolved"; readonly observation: ObservedObject }
  | { readonly reason: InventoryLinkReason; readonly observation: null };

export interface InventoryPage {
  readonly rows: readonly ObservedObject[];
  /** Null when the scan has no more observed rows. See InventoryScan.hasCoverage for completeness. */
  readonly next: InventoryCursor | null;
}

let cursorOf: (handle: InventoryCursorHandle) => InventoryCursor;
let cursorHandle: (cursor: InventoryCursor) => InventoryCursorHandle;

/** An opaque continuation that only the scan that produced it can resume. */
export class InventoryCursor {
  readonly #handle: InventoryCursorHandle;

  static {
    cursorOf = handle => new InventoryCursor(handle);
    cursorHandle = cursor => cursor.#handle;
  }

  private constructor(handle: InventoryCursorHandle) { this.#handle = handle; }
}

let scanOf: (handle: InventoryScanHandle) => InventoryScan;

/** An independent native scan. It can outlive the snapshot that created it. */
export class InventoryScan {
  readonly #handle: InventoryScanHandle;

  static { scanOf = handle => new InventoryScan(handle); }

  private constructor(handle: InventoryScanHandle) { this.#handle = handle; }

  /** Whether the source proved complete coverage for this query. */
  get hasCoverage(): boolean { return native().inventoryCoverage(this.#handle); }

  /** Compare snapshot revisions without transferring ownership of either scan's cursors. */
  sharesRevision(other: InventoryScan): boolean {
    return native().inventorySharesRevision(this.#handle, other.#handle);
  }

  /** Read a page from native memory without contacting the source. */
  page(limit: number, after?: InventoryCursor | null): InventoryPage {
    const [rows, next] = unwrap(native().inventoryPage(this.#handle, limit, after == null ? null : cursorHandle(after)));
    return Object.freeze({ rows: Object.freeze(rows.map(copiedObservation)), next: next === null ? null : cursorOf(next) });
  }

  close(): void { native().close(this.#handle); }
  [Symbol.dispose](): void { this.close(); }
}

export let inventorySnapshotOf: (handle: InventorySnapshotHandle) => InventorySnapshot;

/** Evidence from related REST collections on one physical member and build. */
export class InventorySnapshot {
  readonly #handle: InventorySnapshotHandle;
  readonly authority: string;
  readonly member: string;
  readonly version: string;
  readonly build: string;
  readonly readAtMilliseconds: number;

  static { inventorySnapshotOf = handle => new InventorySnapshot(handle); }

  private constructor(handle: InventorySnapshotHandle) {
    this.#handle = handle;
    const { authority, member, version, build, readAtMilliseconds } = native().inventoryInfo(handle);
    this.authority = authority;
    this.member = member;
    this.version = version;
    this.build = build;
    this.readAtMilliseconds = readAtMilliseconds;
    Object.freeze(this);
  }

  /** Copy the observations into an immutable view without contacting the source. */
  view(): View { return viewOf(native().inventoryView(this.#handle)); }

  /** Follow one catalogue link within the captured evidence without contacting the source. */
  link(key: Key, field: string): InventoryLink {
    const [reason, row] = unwrap(native().inventoryLink(this.#handle, keyTexts(keyOf(key)), field));
    if (reason === "resolved") return { reason, observation: copiedObservation(row) };
    return { reason, observation: null };
  }

  /** Index one local query over the snapshot. */
  scan({ kind, partition, fields }: InventoryQuery): InventoryScan {
    return scanOf(unwrap(native().inventoryScan(this.#handle, kind, partition ?? null, fields ?? null)));
  }

  /** Search the observations of this revision without contacting the source. */
  search(query: InventorySearchQuery): InventoryScan {
    return scanOf(unwrap(native().inventorySearch(this.#handle, inventorySearchDocument(query))));
  }

  close(): void { native().close(this.#handle); }
  [Symbol.dispose](): void { this.close(); }
}

/** One kind and partition from the set's original collection plan. */
export type InventoryScope = Pick<InventoryRequest, "kind" | "partition">;

function scopeTexts({ kind, partition }: InventoryScope): InventoryScopeTexts {
  return [kind, partition];
}

export let inventorySetOf: (handle: InventorySetHandle) => InventorySet;
export let syncInventorySetOf: (handle: InventorySetHandle) => InventorySet<SyncOptions, void>;

/** Retained REST collections for one verified member. Readers can keep earlier snapshots across refreshes. */
export class InventorySet<Options = WaitOptions, RefreshResult = Promise<void>> {
  readonly #handle: InventorySetHandle;
  readonly #performRefresh: (options: Options | undefined, start: Start<void>) => RefreshResult;

  static {
    inventorySetOf = handle => new InventorySet(handle, (options, start) => wait(options, start, () => undefined));
    syncInventorySetOf = handle => new InventorySet(handle, (options, start) => block(options, start, () => undefined));
  }

  private constructor(
    handle: InventorySetHandle, performRefresh: (options: Options | undefined, start: Start<void>) => RefreshResult,
  ) {
    this.#handle = handle;
    this.#performRefresh = performRefresh;
  }

  /** Refresh selected collections as one revision. Failure or cancellation preserves the prior revision. */
  refresh(scopes: readonly InventoryScope[], options?: Options): RefreshResult {
    const captures = scopes.map(scopeTexts);
    return this.#performRefresh(options, (sync, call) => native().inventoryRefresh(sync, call, this.#handle, captures));
  }

  /** Pin the current revision for local queries. */
  snapshot(): InventorySnapshot {
    return inventorySnapshotOf(unwrap(native().inventoryCurrent(this.#handle)));
  }

  /** Copy one retained projection and its capture time without contacting the source. */
  projection(scope: InventoryScope): RestInventory {
    const { observations, ...info } = unwrap(native().inventoryProjection(this.#handle, scopeTexts(scope)));
    return Object.freeze({ ...info, observations: Object.freeze(observations.map(copiedObservation)) });
  }

  close(): void { native().close(this.#handle); }
  [Symbol.dispose](): void { this.close(); }
}
