// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drivers of Adaptor.open.

import type { ArchiveDriver, RestDriver, TmctlDriver, TmshDriver } from "../transport/index.mjs";
import type { SecretSource, SecretValue } from "../secret/index.mjs";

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

/** The password of an account: text, bytes or a `SecretValue`, or null if the function does not have it. */
export type Credential = string | Uint8Array | SecretValue | null;

/** Gives the password of an account of an authority. */
export type CredentialsFunction = (authority: string, account: string) => Credential | PromiseLike<Credential>;

/** The functions of the program that a driver asks for a password and for a secret. */
export interface DriverSettings {
  /**
   * Gives the password of an account. The driver calls it at each login, so a rotation needs no new connection. Null
   * fails the login with `bigip.credentials.failed`.
   */
  credentials?: CredentialsFunction | null | undefined;
  /** Gives the value of each `SecretToken`. The driver calls it just before the send. */
  secrets?: SecretSource | null | undefined;
}
