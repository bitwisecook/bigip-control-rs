// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { native, unwrap } from "../adaptor/call.mjs";
import { argumentError, localError, rangeError } from "../adaptor/errors.mjs";
import type { RawTLSHandshake, RawTLSInspection, Result, SlotHandle } from "../adaptor/host.mjs";
import { neededOf } from "../internal.mjs";

/** Whether to send the verification name in the TLS SNI extension. */
export type TLSSNIMode = "send" | "omit";

/** Trust and time limits for one connection to a serving listener. */
export interface TLSHandshakeOptions {
  readonly verificationName: string;
  readonly sni: TLSSNIMode;
  /** PEM text for the only certificate authorities that the probe trusts. */
  readonly caPem: string;
  /** A positive integer in milliseconds for the connection, handshake and any inspection. */
  readonly timeoutMs: number;
}

/** Owned evidence from one fresh, verified handshake. */
export interface TLSHandshakeObservation {
  readonly endpoint: string;
  readonly verifiedName: string;
  readonly sni: TLSSNIMode;
  /** Connection start time in Unix nanoseconds. */
  readonly startedAtUnixNs: bigint;
  /** The fingerprint of the trusted CA root set, as 32 bytes. */
  readonly trustRootsSHA256: Uint8Array;
  /** DER encoding of the certificate returned by the peer. */
  readonly leafDER: Uint8Array;
}

function input(endpoint: string, options: TLSHandshakeOptions): [string, string, boolean, string, number] {
  const { verificationName, sni, caPem, timeoutMs } =
    neededOf(options, ["verificationName", "sni", "caPem", "timeoutMs"]);
  for (const [label, value] of [["TLS endpoint", endpoint], ["verification name", verificationName], ["CA PEM", caPem]]) {
    if (typeof value !== "string" || value.includes("\0")) {
      throw argumentError(`the ${label} must be a string without NUL bytes`);
    }
  }
  if (sni !== "send" && sni !== "omit") throw argumentError("the TLS SNI mode must be send or omit");
  if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 1) {
    throw rangeError("the TLS probe timeout must be a positive safe integer in milliseconds");
  }
  return [endpoint, verificationName, sni === "send", caPem, timeoutMs];
}

function observe({ startedAt: [seconds, nanoseconds], ...record }: RawTLSHandshake): TLSHandshakeObservation {
  return Object.freeze({ ...record, startedAtUnixNs: seconds * 1_000_000_000n + BigInt(nanoseconds) });
}

/**
 * Verify a fresh TLS connection to a literal socket address with port.
 * Both SNI modes verify the DNS name against the explicit PEM trust roots.
 * The probe sends no application data. Attribute the physical serving
 * member independently when the endpoint is shared across devices.
 */
export async function probeTLSHandshake(
  endpoint: string, options: TLSHandshakeOptions,
): Promise<TLSHandshakeObservation> {
  const request = input(endpoint, options);
  return observe(unwrap(await native().probeTLSHandshake(false, ...request)));
}

/** Synchronous variant of {@link probeTLSHandshake} for the sync entry. */
export function probeTLSHandshakeSync(endpoint: string, options: TLSHandshakeOptions): TLSHandshakeObservation {
  const request = input(endpoint, options);
  return observe(unwrap(native().probeTLSHandshake(true, ...request)));
}

/** One actual socket endpoint. The IPv6 interface scope is separate from the address. */
export interface TLSSocketAddress {
  readonly ip: string;
  readonly port: number;
  readonly scopeId: number;
}

interface TLSEvidence {
  readonly handshake: TLSHandshakeObservation;
  readonly local: TLSSocketAddress;
  readonly peer: TLSSocketAddress;
}

/** The verified socket borrowed during an asynchronous inspection callback. */
export interface TLSConnection extends TLSEvidence {
  /** Return the positive remaining budget in whole milliseconds. */
  remainingMs(): Promise<number>;
  /** Read up to 65536 bytes. An empty array indicates end of stream. */
  read(capacity: number): Promise<Uint8Array>;
  /** Write 1 through 65536 bytes once. The result can be a short count. */
  write(bytes: Uint8Array): Promise<number>;
  /** Flush TLS output using the original deadline. */
  flush(): Promise<void>;
}

/** The verified socket borrowed during a synchronous inspection callback. */
export interface SyncTLSConnection extends TLSEvidence {
  /** Return the positive remaining budget in whole milliseconds. */
  remainingMs(): number;
  /** Read up to 65536 bytes. An empty array indicates end of stream. */
  read(capacity: number): Uint8Array;
  /** Write 1 through 65536 bytes once. The result can be a short count. */
  write(bytes: Uint8Array): number;
  /** Flush TLS output using the original deadline. */
  flush(): void;
}

/** The owned handshake evidence and the result of the caller's inspection. */
export interface TLSInspection<T> {
  readonly handshake: TLSHandshakeObservation;
  readonly result: T;
}

const remaining = 1, read = 2, write = 3, flush = 4;
type TLSArgument = number | Uint8Array | null;

function evidence(raw: RawTLSInspection): TLSEvidence {
  return { handshake: observe(raw.handshake), local: Object.freeze(raw.local), peer: Object.freeze(raw.peer) };
}

function inspectionControl<T>() {
  let settled: { value: T } | undefined;
  let rejected: { error: unknown } | undefined;
  return {
    accept(slot: SlotHandle, value: T) {
      if (native().endTLSInspection(slot, true)) settled = { value };
    },
    refuse(slot: SlotHandle, error: unknown) {
      if (native().endTLSInspection(slot, false)) rejected = { error };
    },
    result(raw: Result<RawTLSHandshake>): TLSInspection<T> {
      if (rejected) throw rejected.error;
      const handshake = observe(unwrap(raw));
      if (!settled) throw localError("internal", "bigip.protocol.internal", "missing TLS inspection result");
      return Object.freeze({ handshake, result: settled.value });
    },
  };
}

function ensureSize(size: number): number {
  if (!Number.isSafeInteger(size) || size < 1 || size > 65536) {
    throw rangeError("the TLS inspection I/O size must be from 1 through 65536 bytes");
  }
  return size;
}

function ensureBytes(bytes: Uint8Array): Uint8Array {
  if (!(bytes instanceof Uint8Array)) throw argumentError("the TLS write requires a Uint8Array");
  ensureSize(bytes.byteLength);
  return bytes;
}

/**
 * Verify a fresh TLS connection, then inspect the same socket before it closes.
 * The callback may use application I/O and independently correlate the actual
 * endpoints with a BIG-IP TCP row. Await each socket operation before starting
 * another. Use the remaining budget to bound external work.
 *
 * The socket closes on return, including after a callback exception. The
 * callback is skipped when TLS verification fails. A callback which returns
 * after the original timeout yields no observation.
 */
export async function inspectTLSHandshake<T>(
  endpoint: string, options: TLSHandshakeOptions,
  inspect: (connection: TLSConnection) => T | PromiseLike<T>,
): Promise<TLSInspection<T>> {
  if (typeof inspect !== "function") throw argumentError("a TLS inspection callback is required");
  const ctl = inspectionControl<T>();
  let active = true;
  const result = await native().inspectTLSHandshake(false, ...input(endpoint, options), async (slot, raw) => {
    const call = async (operation: number, value: TLSArgument) => {
      if (!active) throw argumentError("the TLS inspection is inactive");
      return unwrap(await native().tlsInspectionIO(slot, false, operation, value));
    };
    const connection: TLSConnection = Object.freeze({
      ...evidence(raw),
      remainingMs: async () => await call(remaining, null) as number,
      read: async (capacity: number) => await call(read, ensureSize(capacity)) as Uint8Array,
      write: async (bytes: Uint8Array) => await call(write, ensureBytes(bytes)) as number,
      flush: async () => { await call(flush, null); },
    });
    try {
      ctl.accept(slot, await inspect(connection));
    } catch (error) {
      ctl.refuse(slot, error);
    } finally {
      active = false;
    }
  }).finally(() => { active = false; });
  return ctl.result(result);
}

/** Inspect one verified connection synchronously through the sync entry. */
export function inspectTLSHandshakeSync<T>(
  endpoint: string, options: TLSHandshakeOptions,
  inspect: (connection: SyncTLSConnection) => T,
): TLSInspection<T> {
  if (typeof inspect !== "function") throw argumentError("a TLS inspection callback is required");
  const ctl = inspectionControl<T>();
  const result = native().inspectTLSHandshake(true, ...input(endpoint, options), (slot, raw) => {
    let active = true;
    const call = (operation: number, value: TLSArgument) => {
      if (!active) throw argumentError("the TLS inspection is inactive");
      return unwrap(native().tlsInspectionIO(slot, true, operation, value));
    };
    const connection: SyncTLSConnection = Object.freeze({
      ...evidence(raw),
      remainingMs: () => call(remaining, null) as number,
      read: (capacity: number) => call(read, ensureSize(capacity)) as Uint8Array,
      write: (bytes: Uint8Array) => call(write, ensureBytes(bytes)) as number,
      flush: () => { call(flush, null); },
    });
    try {
      const value = inspect(connection);
      if (value != null && typeof (value as Partial<PromiseLike<unknown>>).then === "function") {
        void Promise.resolve(value).catch(() => undefined);
        throw argumentError("a synchronous TLS inspection callback must not return a promise");
      }
      ctl.accept(slot, value);
    } catch (error) {
      ctl.refuse(slot, error);
    } finally {
      active = false;
    }
  });
  return ctl.result(result);
}
