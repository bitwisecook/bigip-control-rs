// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A device in memory, for tests.

import { host, native, unwrap } from "./call.mjs";
import { keyBrand } from "./key.mjs";
import { argumentError } from "./errors.mjs";

/** A device in memory with one pool, for tests. It never gives a secret back. */
export class FixtureDevice {
  #handle;

  constructor(token, handle) {
    if (token !== keyBrand) throw argumentError("use FixtureDevice.withPool(pool, members)");
    this.#handle = handle;
    Object.freeze(this);
  }

  /** A device with one pool. `members` are `[name, ratio]`. */
  static withPool(pool, members) {
    return new FixtureDevice(keyBrand, unwrap(native().fixturePool(String(pool), [...members])));
  }

  /** A copy that verifies its transport, so that it carries secrets. */
  verified() { return new FixtureDevice(keyBrand, native().fixtureVerified(this.#handle)); }
  /** Adds an HTTP monitor. */
  addMonitor(name, interval) { return native().fixtureAddMonitor(this.#handle, String(name), interval); }
  /** The ratio of a member, or null. */
  ratio(pool, member) { return native().fixtureRatio(this.#handle, String(pool), String(member)); }
  /** True once a monitor has a password. */
  hasPassword(monitor) { return native().fixtureHasPassword(this.#handle, String(monitor)); }
  /**
   * Adds an access profile, applied, with a policy of two items: `<profile>_ent` with the caption `Start`, and
   * `<profile>_end` with `Allow`. A change of an item is an apply cycle, so with another change it makes a switch.
   */
  addPortal(profile) { return native().fixtureAddPortal(this.#handle, String(profile)); }
  /** Adds a virtual server that uses the profile, so traffic uses it. */
  serve(virtualServer, profile) { return native().fixtureServe(this.#handle, String(virtualServer), String(profile)); }
  /** Number of profiles of a virtual server. */
  virtualProfiles(virtualServer) { return native().fixtureVirtualProfiles(this.#handle, String(virtualServer)); }
  /** Number of lock and token data groups on the device. */
  get locks() { return native().fixtureLocks(this.#handle); }
  /** Number of commits. */
  get commits() { return native().fixtureCounts(this.#handle)[0]; }
  /** Number of requests that were not a GET. */
  get writes() { return native().fixtureCounts(this.#handle)[1]; }

  /**
   * Answers a request that the library gave to your driver, so that a test driver can give it to the fixture.
   * Return the result from `send`.
   */
  send(request) { return host.fixtureSend(this.#handle, request); }

  /** For Connection.fixture. */
  get _handle() { return this.#handle; }
}
