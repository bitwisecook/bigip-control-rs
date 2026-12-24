// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// An ownership claim of one object, and the options of an adoption and a relinquish.

import type { Key } from "./key.mjs";
import type { FieldPath } from "./transaction.mjs";
import type { View } from "./view.mjs";

/** An ownership claim of one object, in the journal of the adaptor. It never changes. */
export class Claim {
  private constructor();
  /** Authority of the device. */
  readonly authority: string;
  /** Key of the object. */
  readonly key: Key;
  /** Owner, such as an application. */
  readonly owner: string;
  /** Fields that the owner manages. Empty for the full object. */
  readonly managed: readonly string[];
  /** Revision of the object at the adoption, or null. */
  readonly revision: bigint | null;
  /** Digest of the object at the adoption. */
  readonly digest: string;
  /** Who adopted it. */
  readonly actor: string;
  /** Approval of the adoption, such as a change ticket. */
  readonly approval: string;
  /** Seconds since 1970 of the adoption. */
  readonly at: number;
  /** True if the other claim has the same values. */
  equals(other: unknown): boolean;
  toString(): string;
}

/** Who relinquishes a claim, and why. */
export interface RelinquishOptions {
  /** Owner of the claims. */
  owner: string;
  /** Who relinquishes. */
  actor: string;
  /** Approval, such as a change ticket. */
  approval: string;
}

/** What an adoption records. */
export interface AdoptOptions extends RelinquishOptions {
  /** Fields that the owner manages. None is the full object. */
  managed?: FieldPath | undefined;
  /** View of the review, from `device.load`. A change since it gives `bigip.adopt.changed`. */
  expected?: View | null | undefined;
}
