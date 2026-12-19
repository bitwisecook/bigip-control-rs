// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The providers of an adaptor: the journal and the resolver of secrets.

import type { FoundSecret, SecretLookup } from "../secret/index.mjs";

/** A resolver of the main entry: sync or async. */
export type ResolverLike =
  | { resolve(lookup: SecretLookup): FoundSecret | PromiseLike<FoundSecret> }
  | ((lookup: SecretLookup) => FoundSecret | PromiseLike<FoundSecret>);

/** The providers of an adaptor: the journal and the resolver of secrets. */
export class Providers {
  private constructor();
  /** A journal in memory, which ends with the process. */
  static inMemory(): Providers;
  /** A durable journal in a directory. */
  static journal(directory: string): Providers;
  /** The same providers with a resolver of secrets. The driver calls it just before the send. */
  secrets(resolver: ResolverLike): Providers;
}
