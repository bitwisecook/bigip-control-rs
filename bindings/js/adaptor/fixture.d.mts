// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A device in memory, for tests.

import type { RestRequest } from "../transport/index.mjs";

/** The answer of a `FixtureDevice` to a request that the library gave. */
export interface FixtureAnswer {
  readonly answered: true;
}

/** A device in memory with one pool, for tests. It never gives a secret back. */
export class FixtureDevice {
  private constructor();
  /** A device with one pool. `members` are `[name, ratio]`. */
  static withPool(pool: string, members: Iterable<readonly [string, number | bigint]>): FixtureDevice;
  /** A copy that verifies its transport, so that it carries secrets. */
  verified(): FixtureDevice;
  addMonitor(name: string, interval: number | bigint): boolean;
  /** The ratio of a member, or null. */
  ratio(pool: string, member: string): bigint | null;
  /** True once a monitor has a password. */
  hasPassword(monitor: string): boolean;
  /**
   * Adds an access profile, applied, with a policy of two items: `<profile>_ent` with the caption `Start`, and
   * `<profile>_end` with `Allow`. A change of an item is an apply cycle, so with another change it makes a switch.
   */
  addPortal(profile: string): boolean;
  /** Adds a virtual server that uses the profile, so traffic uses it. */
  serve(virtualServer: string, profile: string): boolean;
  /** Number of profiles of a virtual server. */
  virtualProfiles(virtualServer: string): number;
  /** Number of lock and token data groups on the device. */
  readonly locks: number;
  readonly commits: number;
  /** Number of requests that were not a GET. */
  readonly writes: number;
  /** Answers a request that the library gave to your driver. Return the result from `send`. */
  send(request: RestRequest): FixtureAnswer;
}
