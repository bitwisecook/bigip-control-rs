// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { argumentError } from "./errors.mjs";

/** The verified member and native file feeding a reader. */
export interface LogOrigin {
  readonly source: "audit" | "ltm";
  readonly authority: string;
  readonly member: string;
  readonly version: string;
  readonly build: string;
}

/** Signal names in their native wire order. */
export const logKinds = Object.freeze([
  "created", "modified", "deleted", "renamed",
  "monitor-up", "monitor-down", "monitor-checking", "monitor-unknown",
  "session-enabled", "session-disabled", "session-unknown",
  "interrupted", "oversize-frame",
] as const);

/** A configuration, monitor, session, or continuity signal. */
export type LogKind = (typeof logKinds)[number];

/** A hint or gap. The code is null for a gap. */
export interface LogEvidence {
  readonly kind: LogKind;
  readonly code: string | null;
  readonly pool: string | null;
  readonly member: string | null;
}

/** Owned evidence at a host receipt time in Unix milliseconds. */
export interface LogBatch {
  readonly origin: LogOrigin;
  readonly receivedAtMs: number;
  readonly evidence: readonly LogEvidence[];
}

/** An in-process reader for one provisioned newline-framed log. */
export interface LogReader {
  /** Supply a chunk of up to 16 KiB, retaining any incomplete frame. */
  push(bytes: Uint8Array, receivedAtMs: number): LogBatch;
  /** Discard a partial frame and report a gap that requires a reread. */
  interrupted(receivedAtMs: number): LogBatch;
  /** Release the reader. Earlier evidence remains usable. */
  close(): void;
}

/** A row from the shared native log wire contract. */
export type RawLogEvidence = Omit<LogEvidence, "kind"> & { readonly kind: number };

interface LogBackend {
  push(bytes: Uint8Array, receivedAtMs: number): readonly RawLogEvidence[];
  interrupted(receivedAtMs: number): readonly RawLogEvidence[];
  close(): void;
}

/** @internal */
export function bindLogReader(origin: LogOrigin, open: (scope: LogOrigin) => LogBackend): LogReader {
  if (origin === null || typeof origin !== "object") throw argumentError("expected a log origin");
  const { source, authority, member, version, build } = origin;
  if (source !== "audit" && source !== "ltm") throw argumentError("unknown log source");
  if ([authority, member, version, build].some(text => typeof text !== "string" || !text || text.includes("\0"))) {
    throw argumentError("log origin fields require nonempty text without NUL");
  }
  const scope = Object.freeze({ source, authority, member, version, build });
  const reader = open(scope);
  let closed = false;
  function collect(receivedAtMs: number, read: () => readonly RawLogEvidence[]): LogBatch {
    if (closed) throw argumentError("the log reader is closed");
    if (!Number.isSafeInteger(receivedAtMs) || receivedAtMs < 0) {
      throw argumentError("log receipt time must be a nonnegative safe integer in Unix milliseconds");
    }
    const evidence = read().map(({ kind: index, code, pool, member }) => {
      const kind = logKinds[index - 1];
      if (kind === undefined) throw argumentError("the native log batch contains an unknown signal");
      return Object.freeze({ kind, code, pool, member });
    });
    return Object.freeze({ origin: scope, receivedAtMs, evidence: Object.freeze(evidence) });
  }
  return {
    push(bytes, receivedAtMs) {
      if (!(bytes instanceof Uint8Array) || bytes.byteLength > 16 * 1024) {
        throw argumentError("log bytes must be a Uint8Array of at most 16 KiB");
      }
      return collect(receivedAtMs, () => reader.push(bytes, receivedAtMs));
    },
    interrupted(receivedAtMs) {
      return collect(receivedAtMs, () => reader.interrupted(receivedAtMs));
    },
    close() {
      if (closed) return;
      closed = true;
      reader.close();
    },
  };
}
