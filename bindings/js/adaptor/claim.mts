// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// An ownership claim of one object, and the options of an adoption and a relinquish.

import { made, onlyLibrary } from "../internal.mjs";
import type { RawClaim } from "./host.mjs";
import { keyFrom } from "./key.mjs";
import type { Key } from "./key.mjs";
import type { FieldPath } from "./transaction.mjs";
import type { View } from "./view.mjs";

export let claimOf: (raw: RawClaim) => Claim;

export const claimsOf = (raw: readonly RawClaim[]): readonly Claim[] => Object.freeze(raw.map(claimOf));

export const heldOf = (raw: readonly (RawClaim | null)[]): readonly (Claim | null)[] =>
  Object.freeze(raw.map(claim => (claim === null ? null : claimOf(claim))));

/**
 * An ownership claim of one object, in the journal of the adaptor. `device.adopt`, `device.claims` and
 * `device.relinquish` give it. It never changes.
 */
export class Claim {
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
  /** Time of the adoption. */
  readonly at: Date;

  static { claimOf = raw => new Claim(made, raw); }

  private constructor(token: typeof made, raw: RawClaim) {
    onlyLibrary(token, "use device.adopt(keys, options) or device.claims(keys)");
    this.authority = raw.authority;
    this.key = keyFrom(raw.key);
    this.owner = raw.owner;
    this.managed = Object.freeze([...raw.managed]);
    this.revision = raw.revision;
    this.digest = raw.digest;
    this.actor = raw.actor;
    this.approval = raw.approval;
    this.at = new Date(Number(raw.at) * 1000);
    Object.freeze(this);
  }

  /** True if the other claim has the same values. */
  equals(other: unknown): boolean {
    return other instanceof Claim && this.key.equals(other.key) && this.authority === other.authority
      && this.owner === other.owner && this.managed.length === other.managed.length
      && this.managed.every((field, i) => field === other.managed[i]) && this.revision === other.revision
      && this.digest === other.digest && this.actor === other.actor && this.approval === other.approval
      && this.at.getTime() === other.at.getTime();
  }

  toString(): string { return `${this.key} owner=${this.owner}`; }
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
