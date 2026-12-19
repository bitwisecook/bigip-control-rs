// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The providers of an adaptor: the journal and the resolver of secrets.

import { keyBrand } from "./key.mjs";

/** The providers of an adaptor: the journal and the resolver of secrets. */
export class Providers {
  #journal;
  #secrets;

  constructor(token, journal, secrets) {
    if (token !== keyBrand) throw new TypeError("use Providers.inMemory() or Providers.journal(directory)");
    this.#journal = journal;
    this.#secrets = secrets;
    Object.freeze(this);
  }

  /** A journal in memory, which ends with the process. */
  static inMemory() { return new Providers(keyBrand, null, null); }
  /** A durable journal in a directory. */
  static journal(directory) { return new Providers(keyBrand, String(directory), null); }
  /** The same providers with a resolver of secrets: a `SecretResolver` or a function. */
  secrets(resolver) {
    if (typeof resolver !== "function" && typeof resolver?.resolve !== "function") {
      throw new TypeError("a resolver has resolve(lookup), or is a function");
    }
    return new Providers(keyBrand, this.#journal, resolver);
  }

  get _journal() { return this.#journal; }
  get _secrets() { return this.#secrets; }
}
