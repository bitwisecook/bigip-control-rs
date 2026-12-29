// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A device in memory, for tests.

import { made, onlyLibrary } from "../internal.mjs";
import type { RestRequest } from "../transport/index.mjs";
import { host, native, unwrap } from "./call.mjs";
import type { FixtureHandle } from "./host.mjs";

/** The answer of a `FixtureDevice` to a request that the library gave. */
export interface FixtureAnswer {
  readonly answered: true;
}

/** The device of the native module, for `Connection.fixture`. */
export let fixtureHandle: (fixture: FixtureDevice) => FixtureHandle;

/** A device in memory with one pool, for tests. It never gives a secret back. */
export class FixtureDevice {
  readonly #handle: FixtureHandle;

  static { fixtureHandle = fixture => fixture.#handle; }

  private constructor(token: typeof made, handle: FixtureHandle) {
    onlyLibrary(token, "use FixtureDevice.withPool(pool, members)");
    this.#handle = handle;
    Object.freeze(this);
  }

  /** A device with one pool. `members` are `[name, ratio]`. */
  static withPool(pool: string, members: Iterable<readonly [string, number | bigint]>): FixtureDevice {
    return new FixtureDevice(made, unwrap(native().fixturePool(String(pool), [...members])));
  }

  /** A copy that verifies its transport, so that it carries secrets. */
  verified(): FixtureDevice { return new FixtureDevice(made, native().fixtureVerified(this.#handle)); }
  /** Adds an HTTP monitor. */
  addMonitor(name: string, interval: number | bigint): boolean {
    return native().fixtureAddMonitor(this.#handle, String(name), interval);
  }
  /** The ratio of a member, or null. */
  ratio(pool: string, member: string): bigint | null {
    return native().fixtureRatio(this.#handle, String(pool), String(member));
  }
  /** True once a monitor has a password. */
  hasPassword(monitor: string): boolean { return native().fixtureHasPassword(this.#handle, String(monitor)); }
  /**
   * Adds an access profile, applied, with a policy of two items: `<profile>_ent` with the caption `Start`, and
   * `<profile>_end` with `Allow`. A change of an item is an apply cycle, so with another change it makes a switch.
   */
  addPortal(profile: string): boolean { return native().fixtureAddPortal(this.#handle, String(profile)); }
  /** Adds a virtual server that uses the profile, so traffic uses it. */
  serve(virtualServer: string, profile: string): boolean {
    return native().fixtureServe(this.#handle, String(virtualServer), String(profile));
  }
  /** Number of profiles of a virtual server. */
  virtualProfiles(virtualServer: string): number {
    return native().fixtureVirtualProfiles(this.#handle, String(virtualServer));
  }
  /** Number of lock and token data groups on the device. */
  get locks(): number { return native().fixtureLocks(this.#handle); }
  /** Number of commits. */
  get commits(): number { return native().fixtureCounts(this.#handle)[0]; }
  /** Number of requests that were not a GET. */
  get writes(): number { return native().fixtureCounts(this.#handle)[1]; }
  /**
   * Answers a request that the library gave to your driver, so that a test driver can give it to the fixture. Return
   * the result from `send`.
   */
  send(request: RestRequest): FixtureAnswer { return host().fixtureSend(this.#handle, request); }
}
