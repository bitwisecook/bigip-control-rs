// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The drivers that have other drivers: a cache, and a list.

import type { InspectOptionsStylized } from "node:util";
import { argumentError, rangeError } from "../adaptor/errors.mjs";
import { inspect, optionsOf, shown } from "../internal.mjs";
import type { Inspect } from "../internal.mjs";
import { ConnectedDriver } from "./options.mjs";

/** A driver of either entry: over a connection, or with other drivers. */
export type AnyDriver = ConnectedDriver | CachedDriver<unknown> | DriverList<unknown>;

/** The options of a `CachedDriver`. */
export interface CacheOptions {
  /** Longest time that the cache keeps an answer, in milliseconds. */
  maxAge: number;
  /** Approximate limit of the memory. The default is 64 MiB. */
  maxBytes?: number | undefined;
}

/** A whole number of milliseconds. A part of one rounds up, so that only 0 is 0. */
export function ageOf(maxAge: unknown): number {
  if (typeof maxAge !== "number" || !(maxAge >= 0) || maxAge > Number.MAX_SAFE_INTEGER) {
    throw rangeError("maxAge is a number of milliseconds from 0");
  }
  return Math.ceil(maxAge);
}

function driverIn<D>(driver: D, what: string): D {
  if (driver instanceof ConnectedDriver || driver instanceof CachedDriver || driver instanceof DriverList) return driver;
  throw argumentError(`${what} is a driver`);
}

/**
 * A driver with a cache in front of another driver.
 *
 * Only `device.load` and `device.names` can use an answer that the cache kept. A transaction, an adoption and a recovery
 * read from the device. A write of the adaptor empties the caches of all its devices. The cache does not see a change
 * by another program: use `maxAge: 0` in a load, or `device.clearCaches()`. Its data is in memory only, and has no
 * secret value. It never keeps the answers of an archive.
 */
export class CachedDriver<D = AnyDriver> {
  readonly driver: D;
  readonly maxAge: number;
  /** Limit of the memory, or null for the default. */
  readonly maxBytes: number | null;

  constructor(driver: D, options: CacheOptions) {
    const { maxAge, maxBytes = null } = optionsOf(options, ["maxAge", "maxBytes"], ["maxAge"]);
    if (maxBytes !== null && !(Number.isSafeInteger(maxBytes) && maxBytes > 0)) {
      throw rangeError("maxBytes is a whole number from 1");
    }
    this.driver = driverIn(driver, "the first argument of a CachedDriver");
    this.maxAge = ageOf(maxAge);
    this.maxBytes = maxBytes;
    Object.freeze(this);
  }

  /** @internal */
  [inspect](depth: number, options: InspectOptionsStylized, show: Inspect): string {
    return shown("CachedDriver", () => ({ ...this }), depth, options, show);
  }
}

/**
 * One driver from the drivers of one device, in order, such as REST and then tmsh.
 *
 * A read uses the first driver that answers, and the next driver gives the fields that the first does not give. A write
 * goes through the first driver that can carry it. All the drivers must reach the same device.
 */
export class DriverList<D = AnyDriver> implements Iterable<D> {
  readonly drivers: readonly D[];

  constructor(drivers: Iterable<D>) {
    this.drivers = Object.freeze(Array.from(drivers, driver => driverIn(driver, "each entry of a DriverList")));
    if (this.drivers.length === 0) throw argumentError("a DriverList has at least one driver");
    Object.freeze(this);
  }

  [Symbol.iterator](): Iterator<D> { return this.drivers[Symbol.iterator](); }

  /** @internal */
  [inspect](depth: number, options: InspectOptionsStylized, show: Inspect): string {
    return shown("DriverList", () => this.drivers, depth, options, show);
  }
}
