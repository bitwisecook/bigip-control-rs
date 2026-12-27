// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { ConnectedDriver } from "../transport/options.mjs";

/** A driver tree for one authority. The entry point selects the allowed leaf types. */
export type DriverTree<D extends ConnectedDriver> = D | ListDriver<D> | CachedDriver<D>;

/**
 * Composes drivers of one authority in the supplied order. A primary read tries the next
 * child if the previous child did not send. Later children can also supply missing fields.
 * Checked writes use the first driver that can carry the full change where possible.
 *
 * The list copies the supplied children. Opening an adaptor checks the tree.
 * [Driver routing contract](https://bitwisecook.github.io/bigip-control-rs/docs/design/layers.html#connections-and-drivers)
 *
 * @example
 * ```ts
 * const driver = new ListDriver([rest, tmsh], "ordered");
 * const adaptor = await Adaptor.open({ east: driver });
 * ```
 */
export class ListDriver<D extends ConnectedDriver = ConnectedDriver> {
  readonly children: readonly DriverTree<D>[];
  readonly rule: "ordered";

  constructor(children: readonly DriverTree<D>[], rule: "ordered") {
    if (!Array.isArray(children) || children.length === 0) {
      throw new TypeError("a driver list needs one or more children");
    }
    if (rule !== "ordered") throw new TypeError("the driver list rule is ordered");
    this.children = Object.freeze([...children]);
    this.rule = rule;
    Object.freeze(this);
  }
}

/** Limits for a configuration read cache. */
export interface CacheOptions {
  /** Maximum age in milliseconds. Use zero to require fresh answers. */
  readonly maxAgeMilliseconds: number;
  /** Approximate size in bytes. Defaults to 64 MiB. Use zero to keep no answers. */
  readonly maxBytes?: number;
}

/** @internal */
export function nonNegativeInteger(value: number, name: string): number {
  if (!Number.isSafeInteger(value) || value < 0) {
    throw new RangeError(`${name} must be a non-negative safe integer`);
  }
  return value;
}

/**
 * Wraps one driver or list in a configuration read cache. Use
 * `device.loadKept({ keys, maxAgeMilliseconds })` only if an older observation is
 * sufficient. That call applies the shorter of the two age limits.
 *
 * Normal loads, qualification, readback and recovery use fresh observations.
 * A write through the adaptor invalidates the cache. An outside writer can
 * change the source while a kept observation is still within its age limit.
 *
 * [See the complete fixture example](https://bitwisecook.github.io/bigip-control-rs/bindings/js/README.html#compose-drivers-and-choose-read-freshness).
 *
 * @example
 * ```ts
 * const cached = new CachedDriver(rest, { maxAgeMilliseconds: 60_000 });
 * const adaptor = await Adaptor.open({ east: cached });
 * const view = await adaptor.device("east").loadKept({ kind: "ltm/pool", maxAgeMilliseconds: 10_000 });
 * ```
 */
export class CachedDriver<D extends ConnectedDriver = ConnectedDriver> {
  readonly driver: DriverTree<D>;
  readonly maxAgeMilliseconds: number;
  readonly maxBytes: number;

  constructor(driver: DriverTree<D>, options: CacheOptions) {
    this.driver = driver;
    this.maxAgeMilliseconds = nonNegativeInteger(options.maxAgeMilliseconds, "maxAgeMilliseconds");
    this.maxBytes = nonNegativeInteger(options.maxBytes ?? 64 * 1024 * 1024, "maxBytes");
    Object.freeze(this);
  }
}
