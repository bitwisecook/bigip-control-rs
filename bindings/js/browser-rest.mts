// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { argumentError, isBigipError, localError, makeError } from "./adaptor/errors.mjs";
import { connectionLookupOf, lookupInput } from "./profile/profile.mjs";
import type { ConnectionLookup, ConnectionLookupSample, DeviceIdentity } from "./profile/profile.mjs";

const maxBodyBytes = 2 * 1024 * 1024;

/** The live lookup export of an initialised `bigip-control-wasm` module. */
export type BrowserConnectionReader = (
  authority: string,
  device: string,
  query: string,
  send: (path: string) => Promise<string>,
) => Promise<string>;

/** Credentials and cancellation for a browser read. */
export interface BrowserLookupOptions {
  /** An explicit Authorization value for the configured management origin. */
  readonly authorization?: string;
  /** A BIG-IP iControl REST token for the configured management origin. */
  readonly token?: string;
  readonly signal?: AbortSignal;
}

/** Reads filtered connections over browser Fetch, using WebAssembly to verify the evidence. */
export class BrowserRestDriver {
  readonly #origin: string;
  readonly #authority: string;
  readonly #device: string;
  readonly #read: BrowserConnectionReader;

  /**
   * Binds a lookup to one HTTPS origin and one reviewed physical member/build.
   * The origin must permit the page's Fetch requests.
   */
  constructor(origin: string, device: Readonly<DeviceIdentity>, read: BrowserConnectionReader) {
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
    this.#device = JSON.stringify({ member, version, build });
    this.#read = read;
  }

  /** Validates both traffic legs and returns one complete member-attributed observation. */
  async lookupConnections(query: ConnectionLookup, options: BrowserLookupOptions = {}): Promise<ConnectionLookupSample> {
    const request = JSON.stringify(lookupInput(query));
    const { authorization, token, signal } = options;
    if (authorization !== undefined && token !== undefined) throw argumentError("choose one authentication header");
    const headers = new Headers({ Accept: "application/json" });
    if (authorization !== undefined) headers.set("Authorization", authorization);
    if (token !== undefined) headers.set("X-F5-Auth-Token", token);
    signal?.throwIfAborted();

    let cause: unknown;
    const send = async (path: string): Promise<string> => {
      try {
        signal?.throwIfAborted();
        const target = new URL(path, this.#origin);
        const identityRead = path === "/mgmt/tm/sys/version" || path === "/mgmt/tm/cm/device";
        const tableRead = target.pathname === "/mgmt/tm/sys/connection" && path.startsWith("/mgmt/tm/sys/connection?options=");
        if ((!identityRead && !tableRead) || target.origin !== this.#origin || target.hash) {
          throw argumentError("the WebAssembly reader returned an invalid management path");
        }
        const init = {
          method: "GET", headers, signal: signal ?? null, credentials: "omit",
          redirect: "error", cache: "no-store", referrerPolicy: "no-referrer",
        } satisfies RequestInit & { cache: "no-store"; referrerPolicy: "no-referrer" };
        const response = await fetch(target, init);
        if (response.redirected || response.url !== target.href || response.status === 0) {
          await response.body?.cancel();
          throw localError("integrity", "bigip.rest.reply", "the browser response did not confirm the requested URL");
        }
        const body = await readBody(response);
        signal?.throwIfAborted();
        const warning = response.headers.get("X-F5-API-Status") ??
          (response.type === "cors" ? "The browser cannot confirm whether the server sent a statistics warning." : null);
        return JSON.stringify({ status: response.status, body, warning });
      } catch (error) {
        cause = error;
        throw error;
      }
    };
    let reply: string;
    try {
      reply = await this.#read(this.#authority, this.#device, request, send);
    } catch (error) {
      signal?.throwIfAborted();
      if (isBigipError(cause)) throw cause;
      if (typeof error !== "string") throw error;
      throw makeError({ record: JSON.parse(error) }, { cause });
    }
    signal?.throwIfAborted();
    return connectionLookupOf(JSON.parse(reply));
  }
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
      if (length > maxBodyBytes) {
        await reader.cancel();
        throw localError("exhausted", "bigip.protocol.too-large", "the browser response exceeds 2 MiB");
      }
      chunks.push(decode.decode(value, { stream: true }));
    }
  } finally {
    reader.releaseLock();
  }
}
