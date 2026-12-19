// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// How the adaptor reaches one device, and what a driver of the main entry gives.

import type { RestAnswer, RestRequest } from "../transport/index.mjs";
import type { FixtureAnswer, FixtureDevice } from "./fixture.mjs";

/** What a driver of the main entry gives. A sync or an async function is correct. */
export type DriverAnswer = Response | RestAnswer | FixtureAnswer;

/** A driver of the main entry: `send` can return a Promise. */
export interface RestDriverLike {
  send(request: RestRequest): DriverAnswer | PromiseLike<DriverAnswer>;
  /** True if `send` verifies the certificate of the appliance. Only then does the library send a secret through it. */
  readonly verifiesTls?: boolean;
}

/** How the adaptor reaches one device. */
export class Profile {
  private constructor();
  /**
   * iControl REST through a driver: a `FixtureDevice`, a `CustomRestDriver`, an object with `send(request)` and
   * `verifiesTls`, or a function that sends one request.
   */
  static rest(
    driver: FixtureDevice | RestDriverLike | ((request: RestRequest) => DriverAnswer | PromiseLike<DriverAnswer>),
  ): Profile;
  /** tmsh of a `FixtureDevice`, for tests. */
  static tmsh(fixture: FixtureDevice): Profile;
  /**
   * One device through more than one driver, in this order. A read uses the next driver only when the one before it
   * did not send. A write goes through the first driver that carries the whole change; when none does, it runs as
   * ordered groups, which need `tx.acceptOrdered()`. The parts are REST or tmsh only: an archive gives
   * `bigip.profile.drivers`.
   */
  static ordered(parts: Iterable<Profile>): Profile;
  /** An archive (UCS or SCF) from bytes. It is read-only. */
  static archive(name: string, content: Uint8Array): Profile;
}

/** Profiles keyed by authority. */
export type Profiles = Readonly<Record<string, Profile>> | ReadonlyMap<string, Profile>;
