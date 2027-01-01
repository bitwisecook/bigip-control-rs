// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { argumentError, localError, makeError } from "./adaptor/errors.mjs";
import { inventoryOf, inventorySelection } from "./driver/inventory.mjs";
import type { InventoryRequest, InventoryScope, RestInventory } from "./driver/inventory.mjs";

const maxResponseBytes = 2 * 1024 * 1024;

/** The expected physical member and running software. */
export interface BrowserInventoryIdentity {
  readonly member: string;
  readonly version: string;
  readonly build: string;
}

/** Authentication for one management origin and cancellation of the initial capture. */
export interface BrowserInventoryOptions {
  readonly authorization?: string;
  readonly token?: string;
  readonly signal?: AbortSignal;
}

/** An asynchronous GET callback supplied to the Wasm capture and retained for refresh. */
export type BrowserInventoryExchange = (path: string, signal?: AbortSignal) => Promise<string>;

/** The exports used from an already initialised WebAssembly inventory set. */
export interface BrowserInventoryModule<Snapshot> {
  capture(device: string, requests: string, send: BrowserInventoryExchange, signal?: AbortSignal):
    Promise<BrowserInventoryNative<Snapshot>>;
}

/** The native handle hidden by BrowserInventorySet. */
export interface BrowserInventoryNative<Snapshot> {
  refresh(scopes: string, signal?: AbortSignal): Promise<void>;
  snapshot(): Snapshot;
  projection(scope: string): string;
  free(): void;
}

/** One retained, asynchronously refreshable inventory plan. */
export class BrowserInventorySet<Snapshot> {
  readonly #native: BrowserInventoryNative<Snapshot>;
  #closed = false;
  #refreshing = false;

  private constructor(native: BrowserInventoryNative<Snapshot>) { this.#native = native; }

  /** Capture the fixed plan using an explicitly trusted HTTPS management origin. */
  static async open<Snapshot>(
    module: BrowserInventoryModule<Snapshot>, origin: string, identity: BrowserInventoryIdentity,
    requests: readonly InventoryRequest[], options: BrowserInventoryOptions = {},
  ): Promise<BrowserInventorySet<Snapshot>> {
    const { member, version, build } = identity;
    const plan = JSON.stringify(requests.map(inventorySelection));
    const send = browserExchange(origin, options);
    const signal = options.signal;
    return new BrowserInventorySet(await wait(signal,
      () => module.capture(JSON.stringify({ member, version, build }), plan, send, signal)));
  }

  /** Publish one new revision from exactly the selected collections. */
  async refresh(scopes: readonly InventoryScope[], options: { readonly signal?: AbortSignal } = {}): Promise<void> {
    this.#checkOpen();
    if (this.#refreshing) throw localError("exhausted", "bigip.inventory.busy", "inventory refresh is in progress");
    const plan = JSON.stringify(scopes.map(({ kind, partition }) => ({ kind, partition })));
    this.#refreshing = true;
    try {
      await wait(options.signal, () => this.#native.refresh(plan, options.signal));
    } finally {
      this.#refreshing = false;
    }
  }

  /** Pin the last published revision. The caller owns the returned Wasm snapshot. */
  snapshot(): Snapshot {
    this.#checkOpen();
    return read(() => this.#native.snapshot());
  }

  /** Return typed copies of the retained observation rows and capture time. */
  projection({ kind, partition }: InventoryScope): RestInventory {
    this.#checkOpen();
    return read(() => inventoryOf(JSON.parse(this.#native.projection(JSON.stringify({ kind, partition })))));
  }

  close(): void {
    if (this.#closed) return;
    if (this.#refreshing) throw localError("exhausted", "bigip.inventory.busy", "inventory refresh is in progress");
    this.#native.free();
    this.#closed = true;
  }

  [Symbol.dispose](): void { this.close(); }

  #checkOpen(): void {
    if (this.#closed) throw localError("invalid", "bigip.inventory.closed", "the inventory set is closed");
  }
}

function fromWasm(error: unknown): unknown {
  if (typeof error !== "string") return error;
  return makeError({ record: JSON.parse(error) });
}

function read<T>(run: () => T): T {
  try {
    return run();
  } catch (error) {
    throw fromWasm(error);
  }
}

async function wait<T>(signal: AbortSignal | undefined, run: () => Promise<T>): Promise<T> {
  signal?.throwIfAborted();
  try {
    return await run();
  } catch (error) {
    signal?.throwIfAborted();
    throw fromWasm(error);
  }
}

function browserExchange(origin: string, { authorization, token }: BrowserInventoryOptions): BrowserInventoryExchange {
  if (!URL.canParse(origin)) throw argumentError("expected an HTTPS management origin");
  const base = new URL(origin);
  if (base.protocol !== "https:" || base.username || base.password || base.pathname !== "/" || base.search || base.hash) {
    throw argumentError("expected an HTTPS management origin without credentials or a path");
  }
  if (authorization !== undefined && token !== undefined) throw argumentError("choose one authentication header");
  const headers = new Headers({ Accept: "application/json" });
  if (authorization !== undefined) headers.set("Authorization", authorization);
  if (token !== undefined) headers.set("X-F5-Auth-Token", token);
  return async (path, signal) => {
    signal?.throwIfAborted();
    const target = new URL(path, base.origin);
    if (!path.startsWith("/mgmt/tm/") || !target.pathname.startsWith("/mgmt/tm/") ||
      target.origin !== base.origin || target.hash) {
      throw argumentError("expected an origin-relative management path");
    }
    const request = {
      method: "GET", headers: new Headers(headers), signal: signal ?? null,
      credentials: "omit", redirect: "error", cache: "no-store", referrerPolicy: "no-referrer",
    } satisfies RequestInit & { cache: "no-store"; referrerPolicy: "no-referrer" };
    const response = await fetch(target, request);
    if (response.redirected || response.url !== target.href || response.status === 0) {
      await response.body?.cancel();
      throw argumentError("the browser response did not confirm the requested URL");
    }
    const body = await readBody(response);
    signal?.throwIfAborted();
    return JSON.stringify({ status: response.status, body });
  };
}

async function readBody(response: Response): Promise<string> {
  const reader = response.body?.getReader();
  if (reader === undefined) return "";
  const decode = new TextDecoder("utf-8", { fatal: true });
  const chunks: string[] = [];
  let length = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return chunks.join("") + decode.decode();
      length += value.byteLength;
      if (length > maxResponseBytes) {
        throw localError("exhausted", "bigip.protocol.too-large", "the browser inventory response exceeds 2 MiB");
      }
      chunks.push(decode.decode(value, { stream: true }));
    }
  } catch (error) {
    await reader.cancel().catch(() => undefined);
    throw error;
  } finally {
    reader.releaseLock();
  }
}
