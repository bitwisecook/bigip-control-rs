// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The providers of an adaptor: the journal, the resolver of secrets and the credentials function.

import { keyBrand } from "./key.mjs";

/** The providers of an adaptor: the journal, the resolver of secrets and the credentials function. */
export class Providers {
  #journal;
  #secrets;
  #credentials;

  constructor(token, journal, secrets, credentials) {
    if (token !== keyBrand) throw new TypeError("use Providers.inMemory() or Providers.journal(directory)");
    this.#journal = journal;
    this.#secrets = secrets;
    this.#credentials = credentials;
    Object.freeze(this);
  }

  /** A journal in memory, which ends with the process. */
  static inMemory() { return new Providers(keyBrand, null, null, null); }
  /** A durable journal in a directory. */
  static journal(directory) { return new Providers(keyBrand, String(directory), null, null); }
  /** The same providers with a resolver of secrets: a `SecretResolver` or a function. */
  secrets(resolver) {
    if (typeof resolver !== "function" && typeof resolver?.resolve !== "function") {
      throw new TypeError("a resolver has resolve(lookup), or is a function");
    }
    return new Providers(keyBrand, this.#journal, resolver, this.#credentials);
  }

  /**
   * The same providers with a credentials function: `(authority, account)` gives the password of the account as text,
   * a `Uint8Array` or a `SecretValue`, or null if it does not have it. The driver calls it at each login, so a
   * rotation needs no new connection. Null fails the login with `bigip.credentials.failed`.
   */
  credentials(function_) {
    if (typeof function_ !== "function") throw new TypeError("a credentials function is a function");
    return new Providers(keyBrand, this.#journal, this.#secrets, function_);
  }

  get _journal() { return this.#journal; }
  get _secrets() { return this.#secrets; }
  get _credentials() { return this.#credentials; }
}
