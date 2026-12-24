// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// An ownership claim of one object, in the journal of the adaptor.

import { keyBrand, keyFrom } from "./key.mjs";
import { argumentError } from "./errors.mjs";

/**
 * An ownership claim of one object, in the journal of the adaptor. `device.adopt`, `device.claims` and
 * `device.relinquish` give it. It never changes.
 */
export class Claim {
  /** Use `device.adopt`, `device.claims` or `device.relinquish`. */
  constructor(token, raw) {
    if (token !== keyBrand) throw argumentError("use device.adopt(keys, options) or device.claims(keys)");
    /** Authority of the device. @readonly */
    this.authority = raw.authority;
    /** Key of the object. @readonly */
    this.key = keyFrom(raw.key);
    /** Owner, such as an application. @readonly */
    this.owner = raw.owner;
    /** Fields that the owner manages. Empty for the full object. @readonly */
    this.managed = Object.freeze([...raw.managed]);
    /** Revision of the object at the adoption, or null. @readonly */
    this.revision = raw.revision;
    /** Digest of the object at the adoption. @readonly */
    this.digest = raw.digest;
    /** Who adopted it. @readonly */
    this.actor = raw.actor;
    /** Approval of the adoption, such as a change ticket. @readonly */
    this.approval = raw.approval;
    /** Time of the adoption. @readonly */
    this.at = new Date(Number(raw.at) * 1000);
    Object.freeze(this);
  }

  /** True if the other claim has the same values. */
  equals(other) {
    return other instanceof Claim && this.key.equals(other.key) && this.authority === other.authority
      && this.owner === other.owner && this.managed.length === other.managed.length
      && this.managed.every((field, i) => field === other.managed[i]) && this.revision === other.revision
      && this.digest === other.digest && this.actor === other.actor && this.approval === other.approval
      && this.at.getTime() === other.at.getTime();
  }

  toString() { return `${this.key} owner=${this.owner}`; }
}

export const claimOf = raw => raw === null ? null : new Claim(keyBrand, raw);
