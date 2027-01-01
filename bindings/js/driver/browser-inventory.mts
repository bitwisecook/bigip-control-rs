// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { localError, makeError } from "../adaptor/errors.mjs";
import { inventoryOf, inventorySelection } from "./inventory.mjs";
import type { InventoryRequest, RestInventory } from "./inventory.mjs";

const maxReplyBytes = 16 * 1024 * 1024;

/** The physical member and running software reviewed by the host. */
export interface InventoryAppliance {
  readonly member: string;
  readonly version: string;
  readonly build: string;
}

/** A read-only exchange bound by the caller to one authorized source. */
export type InventoryExchange = (relativePath: string, signal?: AbortSignal) => Promise<Response>;

/** The initialized Wasm module exposing the projected inventory API. */
export interface WasmInventoryModule {
  useBrowserClock(): void;
  readonly NativeProjectedInventoryRead: new (
    selection: string, member: string, version: string, build: string,
  ) => {
    nextPath(): string | undefined;
    accept(path: string, status: number, bytes: Uint8Array): void;
    finish(): string;
    free(): void;
  };
}

/** Chooses the host exchange and pins a previously verified appliance identity. */
export interface BrowserInventoryOptions {
  readonly module: WasmInventoryModule;
  readonly appliance: InventoryAppliance;
  readonly exchange: InventoryExchange;
  readonly signal?: AbortSignal;
}

/**
 * Reads one projected REST collection through the host's asynchronous GET exchange.
 *
 * The host supplies the browser's authorized REST path or a trusted relay. It
 * owns connection security, credentials, CORS and cancellation of pending I/O.
 * Use a transport that refuses redirects. The SDK requires the expected
 * member, version and build before and after the paged read. Use the resulting
 * observations for discovery.
 */
export async function readProjectedInventory(
  request: InventoryRequest,
  { module, appliance, exchange, signal }: BrowserInventoryOptions,
): Promise<RestInventory> {
  const selector = JSON.stringify(inventorySelection(request));
  signal?.throwIfAborted();
  module.useBrowserClock();
  const scan = wasmCall(() =>
    new module.NativeProjectedInventoryRead(selector, appliance.member, appliance.version, appliance.build));
  try {
    for (let path = scan.nextPath(); path !== undefined; path = scan.nextPath()) {
      signal?.throwIfAborted();
      const response = await exchange(path, signal);
      signal?.throwIfAborted();
      if (response.redirected) {
        void response.body?.cancel().catch(() => undefined);
        throw localError("integrity", "bigip.rest.reply", "inventory exchange returned a redirect");
      }
      const bytes = await readReply(response, signal);
      signal?.throwIfAborted();
      wasmCall(() => scan.accept(path, response.status, bytes));
    }
    return inventoryOf(JSON.parse(wasmCall(() => scan.finish())));
  } finally {
    scan.free();
  }
}

async function readReply(response: Response, signal?: AbortSignal): Promise<Uint8Array> {
  if (!response.ok || response.body === null) {
    void response.body?.cancel().catch(() => undefined);
    return new Uint8Array();
  }
  const reader = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let length = 0;
  let complete = false;
  try {
    for (;;) {
      signal?.throwIfAborted();
      const { done, value } = await reader.read();
      signal?.throwIfAborted();
      if (done) {
        complete = true;
        break;
      }
      length += value.byteLength;
      if (length > maxReplyBytes) {
        throw localError("exhausted", "bigip.inventory.budget", "inventory reply exceeds 16 MiB");
      }
      chunks.push(value);
    }
    const result = new Uint8Array(length);
    let offset = 0;
    for (const chunk of chunks) {
      result.set(chunk, offset);
      offset += chunk.byteLength;
    }
    return result;
  } finally {
    if (!complete) void reader.cancel().catch(() => undefined);
    reader.releaseLock();
  }
}

function wasmCall<T>(call: () => T): T {
  try {
    return call();
  } catch (error) {
    if (typeof error !== "string") throw error;
    let record: unknown;
    try {
      record = JSON.parse(error);
    } catch {
      throw error;
    }
    if (!record || typeof record !== "object" || !("code" in record)) throw error;
    throw makeError(record as Readonly<Record<string, unknown>>);
  }
}
