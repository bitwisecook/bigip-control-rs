// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A device of an adaptor.

import type { AdoptOptions, Claim, RelinquishOptions } from "./claim.mjs";
import type { Key } from "./key.mjs";
import type { StoredPreview } from "./preview.mjs";
import type { WaitOptions } from "./run.mjs";
import type { FieldPath, Transaction, TransactionOptions } from "./transaction.mjs";
import type { View } from "./view.mjs";

/** What a load reads: every object of `kind`, or the `keys`, and each link of `follow`. */
export interface LoadOptions {
  kind?: string | null;
  keys?: Iterable<Key>;
  /** Link paths to follow, such as `pool`. */
  follow?: FieldPath;
  /** The account sees every partition, so a missing object is absent. */
  whole?: boolean;
}

/** A device of an adaptor. */
export class Device {
  private constructor();
  readonly authority: string;
  /** The key of an object of a catalogue kind, such as `ltm/pool`. No I/O. */
  key(kind: string, path: string): Key;
  /** Loads objects into an immutable view. */
  load(options: LoadOptions & WaitOptions): Promise<View>;
  /** A transaction on the device. No I/O. */
  transaction(options?: TransactionOptions): Transaction;
  /** A transaction from the stored form of a preview. Qualify reads again. */
  restore(stored: StoredPreview | string): Transaction;
  /**
   * Records ownership claims of existing objects, with no change to their fields. All claims are written, or none.
   * @throws `NotFoundError` (`bigip.adopt.absent`), `StaleError` (`bigip.adopt.changed`) or `ConflictError`
   * (`bigip.ownership.other`).
   */
  adopt(keys: Iterable<Key>, options: AdoptOptions & WaitOptions): Promise<readonly Claim[]>;
  /** The claim of each key, or null. It reads the journal only. */
  claims(keys: Iterable<Key>): readonly (Claim | null)[];
  /**
   * Ends the management of objects by their owner, and leaves the objects in place. It reads and writes the journal
   * only.
   * @throws `NotFoundError` (`bigip.ownership.none`) for an object with no claim.
   */
  relinquish(keys: Iterable<Key>, options: RelinquishOptions): readonly Claim[];
}
