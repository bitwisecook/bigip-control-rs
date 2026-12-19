// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The providers of an adaptor: the journal, the resolver of secrets and the credentials function.

import type { FoundSecret, SecretLookup, SecretValue } from "../secret/index.mjs";

/** A resolver of the main entry: sync or async. */
export type ResolverLike =
  | { resolve(lookup: SecretLookup): FoundSecret | PromiseLike<FoundSecret> }
  | ((lookup: SecretLookup) => FoundSecret | PromiseLike<FoundSecret>);

/** The password of an account: text, bytes or a `SecretValue`, or null if the function does not have it. */
export type Credential = string | Uint8Array | SecretValue | null;

/** A credentials function of the main entry: sync or async. */
export type CredentialsFunction = (authority: string, account: string) => Credential | PromiseLike<Credential>;

/** The providers of an adaptor: the journal, the resolver of secrets and the credentials function. */
export class Providers {
  private constructor();
  /** A journal in memory, which ends with the process. */
  static inMemory(): Providers;
  /** A durable journal in a directory. */
  static journal(directory: string): Providers;
  /** The same providers with a resolver of secrets. The driver calls it just before the send. */
  secrets(resolver: ResolverLike): Providers;
  /**
   * The same providers with a credentials function, which gives the password of an account. The driver calls it at
   * each login, so a rotation needs no new connection. Null fails the login with `bigip.credentials.failed`.
   */
  credentials(function_: CredentialsFunction): Providers;
}
