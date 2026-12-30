// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { persistenceCountOf, persistenceInput } from "./adaptor/persistence.mjs";
import type { PersistenceCount, PersistenceQuery } from "./adaptor/persistence.mjs";
import { argumentError, isBigipError, localError, makeError } from "./adaptor/errors.mjs";
import { BrowserInventorySet } from "./browser-inventory.mjs";
import type { BrowserInventoryModule } from "./browser-inventory.mjs";
import { readProjectedInventory } from "./driver/browser-inventory.mjs";
import type { WasmInventoryModule } from "./driver/browser-inventory.mjs";
import type { InventoryRequest, RestInventory } from "./driver/inventory.mjs";
import { connectionLookupOf, lookupInput } from "./profile/profile.mjs";
import type { ConnectionLookup, ConnectionLookupSample, DeviceIdentity } from "./profile/profile.mjs";

const maxBodyBytes = 2 * 1024 * 1024;
const maxUtilityBytes = 16 * 1024;
const utilityPath = "/mgmt/tm/util/bash";
/** Sends one scoped request for the WebAssembly persistence reader. */
export type BrowserPersistenceExchange = (path: string, body?: string) => Promise<string>;

/** The live lookup export of an initialised `bigip-control-wasm` module. */
export type BrowserConnectionReader = (
  authority: string,
  device: string,
  query: string,
  send: (path: string) => Promise<string>,
) => Promise<string>;

/** The scoped persistence export of an initialised `bigip-control-wasm` module. */
export type BrowserPersistenceReader = (device: string, query: string, send: BrowserPersistenceExchange) => Promise<string>;

/** Credentials and cancellation for a browser read. */
export interface BrowserLookupOptions {
  /** An explicit Authorization value for the configured management origin. */
  readonly authorization?: string;
  /** A BIG-IP iControl REST token for the configured management origin. */
  readonly token?: string;
  readonly signal?: AbortSignal;
}

/** Reads scoped traffic observations over browser Fetch and verifies them in WebAssembly. */
export class BrowserRestDriver {
  readonly #origin: string;
  readonly #authority: string;
  readonly #device: Readonly<DeviceIdentity>;
  readonly #read: BrowserConnectionReader;
  readonly #persistence: BrowserPersistenceReader | undefined;

  /**
   * Binds a lookup to one HTTPS origin and one reviewed physical member/build.
   * The origin must permit the page's Fetch requests.
   */
  constructor(
    origin: string, device: Readonly<DeviceIdentity>, read: BrowserConnectionReader,
    persistence?: BrowserPersistenceReader,
  ) {
    if (!URL.canParse(origin)) throw argumentError("expected an HTTPS management origin");
    const target = new URL(origin);
    if (target.protocol !== "https:" || target.username || target.password ||
      target.pathname !== "/" || target.search || target.hash) {
      throw argumentError("expected an HTTPS management origin without credentials or a path");
    }
    const { member, version, build } = device;
    if ([member, version, build].some(value => typeof value !== "string" || value.length === 0)) {
      throw argumentError("expected a physical member, version and build");
    }
    if (typeof read !== "function") throw argumentError("expected the WebAssembly lookupConnections export");
    this.#origin = target.origin;
    this.#authority = target.host;
    this.#device = Object.freeze({ member, version, build });
    if (persistence !== undefined && typeof persistence !== "function") {
      throw argumentError("expected the WebAssembly persistenceCount export");
    }
    this.#read = read;
    this.#persistence = persistence;
  }

  /** Validates both traffic legs and returns one complete member-attributed observation. */
  async lookupConnections(query: ConnectionLookup, options: BrowserLookupOptions = {}): Promise<ConnectionLookupSample> {
    const request = JSON.stringify(lookupInput(query));
    const reply = await this.#exchange(options, "connections", send => this.#read(this.#authority, JSON.stringify(this.#device), request, send));
    return connectionLookupOf(JSON.parse(reply));
  }

  /** Counts one scope using the appliance's REST utility without returning persistence rows. */
  async persistenceCount(query: PersistenceQuery, options: BrowserLookupOptions = {}): Promise<PersistenceCount> {
    const read = this.#persistence;
    if (read === undefined) {
      throw localError("unsupported", "bigip.wasm.persistence", "configure the WebAssembly persistenceCount export");
    }
    const request = persistenceInput(query);
    const reply = await this.#exchange(options, "persistence", send => read(JSON.stringify(this.#device), request, send));
    return persistenceCountOf(reply);
  }

  /** Reads a bounded REST collection on the configured origin. */
  async inventory(request: InventoryRequest, module: WasmInventoryModule, options: BrowserLookupOptions = {}): Promise<RestInventory> {
    const { signal } = options;
    const headers = readHeaders(options);
    return readProjectedInventory(request, {
      module,
      appliance: this.#device,
      ...(signal === undefined ? {} : { signal }),
      exchange: (path, stop) => {
        const target = new URL(path, this.#origin);
        const identityRead = path === "/mgmt/tm/sys/version" || path === "/mgmt/tm/cm/device";
        const query = target.searchParams;
        const collection = target.pathname.startsWith("/mgmt/tm/") && query.size === 4 &&
          ["$select", "$filter", "$top", "$skip"].every(key => query.has(key));
        if (!identityRead && !collection) {
          throw argumentError("the WebAssembly reader returned an invalid inventory path");
        }
        return this.#fetch(target, headers, stop);
      },
    });
  }

  /** Captures a fixed plan for later scoped refreshes on the configured appliance. */
  inventorySet<Snapshot>(
    requests: readonly InventoryRequest[], module: BrowserInventoryModule<Snapshot>, options: BrowserLookupOptions = {},
  ): Promise<BrowserInventorySet<Snapshot>> {
    return BrowserInventorySet.open(module, this.#origin, this.#device, requests, options);
  }

  async #exchange(
    options: BrowserLookupOptions, operation: "connections" | "persistence",
    read: (send: BrowserPersistenceExchange) => Promise<string>,
  ): Promise<string> {
    const { signal } = options;
    const headers = readHeaders(options);
    signal?.throwIfAborted();

    let cause: unknown;
    let utilitySent = false;
    const send: BrowserPersistenceExchange = async (path, body) => {
      try {
        signal?.throwIfAborted();
        const target = new URL(path, this.#origin);
        const identityRead = body === undefined && (path === "/mgmt/tm/sys/version" || path === "/mgmt/tm/cm/device");
        const tableRead = body === undefined && operation === "connections" &&
          target.pathname === "/mgmt/tm/sys/connection" && path.startsWith("/mgmt/tm/sys/connection?options=");
        const utilityRead = operation === "persistence" && path === utilityPath &&
          typeof body === "string" && body.length > 0 && body.length <= maxUtilityBytes && !utilitySent;
        if (!identityRead && !tableRead && !utilityRead) {
          throw argumentError("the WebAssembly reader returned an invalid management path");
        }
        const requestHeaders = new Headers(headers);
        if (utilityRead) {
          utilitySent = true;
          requestHeaders.set("Content-Type", "application/json");
        }
        const response = await this.#fetch(target, requestHeaders, signal, utilityRead ? body : undefined);
        const reply = await readBody(response, utilityRead ? maxUtilityBytes : maxBodyBytes);
        signal?.throwIfAborted();
        const warning = response.headers.get("X-F5-API-Status") ??
          (response.type === "cors" ? "The browser cannot confirm whether the server sent a statistics warning." : null);
        return JSON.stringify({ status: response.status, body: reply, warning });
      } catch (error) {
        cause = error;
        throw error;
      }
    };
    let reply: string;
    try {
      reply = await read(send);
    } catch (error) {
      signal?.throwIfAborted();
      if (isBigipError(cause)) throw cause;
      if (typeof error !== "string") throw error;
      throw makeError({ record: JSON.parse(error) }, { cause });
    }
    signal?.throwIfAborted();
    return reply;
  }

  async #fetch(target: URL, headers: Headers, signal?: AbortSignal, body?: string): Promise<Response> {
    signal?.throwIfAborted();
    if (target.origin !== this.#origin || target.hash || target.username || target.password) {
      throw argumentError("the WebAssembly reader returned an invalid management path");
    }
    const init = {
      method: body === undefined ? "GET" : "POST",
      ...(body === undefined ? {} : { body }),
      headers, signal: signal ?? null, credentials: "omit",
      redirect: "error", cache: "no-store", referrerPolicy: "no-referrer",
    } satisfies RequestInit & { cache: "no-store"; referrerPolicy: "no-referrer" };
    const response = await fetch(target, init);
    if (response.redirected || response.url !== target.href || response.status === 0) {
      await response.body?.cancel();
      throw localError("integrity", "bigip.rest.reply", "the browser response did not confirm the requested URL");
    }
    return response;
  }
}

function readHeaders({ authorization, token }: BrowserLookupOptions): Headers {
  if (authorization !== undefined && token !== undefined) throw argumentError("choose one authentication header");
  const headers = new Headers({ Accept: "application/json" });
  if (authorization !== undefined) headers.set("Authorization", authorization);
  if (token !== undefined) headers.set("X-F5-Auth-Token", token);
  return headers;

}

async function readBody(response: Response, maxBytes: number): Promise<string> {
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
      if (length > maxBytes) {
        await reader.cancel();
        throw localError("exhausted", "bigip.protocol.too-large", `the browser response exceeds ${maxBytes} bytes`);
      }
      chunks.push(decode.decode(value, { stream: true }));
    }
  } finally {
    reader.releaseLock();
  }
}
