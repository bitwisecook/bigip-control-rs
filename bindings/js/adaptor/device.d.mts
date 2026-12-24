// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A device of an adaptor.

import type { AdoptOptions, Claim, RelinquishOptions } from "./claim.mjs";
import type { Key } from "./key.mjs";
import type { StoredPreview } from "./preview.mjs";
import type { WaitOptions } from "./run.mjs";
import type { Baseline } from "../baseline/index.mjs";
import type { Workloads } from "../workload/index.mjs";
import type { Draft, FieldPath, Transaction, TransactionOptions } from "./transaction.mjs";
import type { View } from "./view.mjs";

/** What each load can have. */
interface LoadScope {
  /** Link paths to follow, such as `pool`. */
  follow?: FieldPath | undefined;
  /** The account sees every partition, so a missing object is absent. */
  whole?: boolean | undefined;
}

/** What a load reads: every object of `kind`, or the `keys`. It must have one of them. */
export type LoadOptions = LoadScope & (
  | { kind: string; keys?: undefined }
  | { keys: Iterable<Key>; kind?: undefined }
);

/** Catalogue identity, including the full parent identity of a part. */
export interface StatisticObject {
  readonly kind: string;
  readonly name: string | null;
  readonly parent: StatisticObject | null;
}

export type StatisticValue = bigint | string | boolean | readonly StatisticValue[];

export interface StatisticSample {
  readonly object: StatisticObject;
  readonly source: string;
  readonly epoch: string | null;
  readonly timeUnixNs: bigint | null;
  readonly values: Readonly<Record<string, StatisticValue>>;
}

/** Device statistics and diagnostics for rows or values that could not be joined or decoded. */
export interface Statistics {
  readonly authority: string;
  readonly samples: readonly StatisticSample[];
  readonly unjoined: readonly {
    readonly kind: string;
    readonly keys: Readonly<Record<string, string>>;
    readonly matches: readonly StatisticObject[];
  }[];
  readonly refused: readonly {
    readonly object: StatisticObject;
    readonly statistic: string;
    readonly text: string;
  }[];
}

/** A device of an adaptor. */
export class Device {
  private constructor();
  readonly authority: string;
  /** The key of an object of a catalogue kind, such as `ltm/pool`. No I/O. */
  key(kind: string, path: string): Key;
  /** The setup of the device: readiness, licence, provisioning, network, packages and software. No I/O. */
  readonly baseline: Baseline;
  /** The applications on the device: documents, declarations, iApps and iApps LX. No I/O. */
  readonly workloads: Workloads;
  /** Loads objects into an immutable view. */
  load(options: LoadOptions & WaitOptions): Promise<View>;
  /** Reads statistics against a loaded view of this device, preserving integer values as bigint. */
  statistics(view: View, kind: string, options?: WaitOptions): Promise<Statistics>;
  /** A transaction on the device. No I/O. */
  transaction(options?: TransactionOptions): Transaction;
  /** A draft from the stored form of a preview. Qualify reads again. */
  restore(stored: StoredPreview | string): Draft;
  /**
   * Records ownership claims of existing objects, with no change to their fields. All claims are written, or none.
   * @throws `NotFoundError` (`bigip.adopt.absent`), `StaleError` (`bigip.adopt.changed`) or `ConflictError`
   * (`bigip.ownership.other`).
   */
  adopt(keys: Iterable<Key>, options: AdoptOptions & WaitOptions): Promise<readonly Claim[]>;
  /** The claim of each key, or null. It reads the journal only. */
  claims(keys: Iterable<Key>, options?: WaitOptions): Promise<readonly (Claim | null)[]>;
  /**
   * Ends the management of objects by their owner, and leaves the objects in place. It reads and writes the journal
   * only.
   * @throws `NotFoundError` (`bigip.ownership.none`) for an object with no claim.
   */
  relinquish(keys: Iterable<Key>, options: RelinquishOptions & WaitOptions): Promise<readonly Claim[]>;
}
