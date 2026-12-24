// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A device of an adaptor.

import { io, journal, native, path, unwrap } from "./call.mjs";
import { claimOf } from "./claim.mjs";
import { keyBrand, keyFrom, keyOf, keyTexts } from "./key.mjs";
import { Draft, Transaction } from "./transaction.mjs";
import { View, nativeView } from "./view.mjs";
import { statisticsFacet } from "./statistics.mjs";
import { optionsOf, then } from "../internal.mjs";
import { Baseline } from "../baseline/baseline.mjs";
import { Workloads } from "../workload/workload.mjs";
import { argumentError } from "./errors.mjs";

const claimsOf = raw => Object.freeze(raw.map(claimOf));

/** A device of an adaptor. */
export class Device {
  #handle;
  #sync;

  constructor(token, handle, authority, sync) {
    if (token !== keyBrand) throw argumentError("use adaptor.device(authority)");
    this.#handle = handle;
    this.#sync = sync;
    /** @readonly */
    this.authority = authority;
    Object.freeze(this);
  }

  /** The key of an object of a catalogue kind, such as `ltm/pool`. No I/O. */
  key(kind, objectPath) {
    return keyFrom(unwrap(native().deviceKey(this.#handle, [String(kind), String(objectPath)])));
  }

  /** The setup of the device: readiness, licence, provisioning, network, packages and software. No I/O. */
  get baseline() { return new Baseline(keyBrand, this.#handle, this.#sync); }

  /** The applications on the device: documents, declarations, iApps and iApps LX. No I/O. */
  get workloads() { return new Workloads(keyBrand, this.#handle, this.#sync); }

  /** Loads objects into an immutable view: every object of `kind`, or the `keys`, and each link of `follow`. */
  load(options) {
    const { kind, keys, follow, whole } = options ?? {};
    const names = [...keys ?? []].map(key => keyTexts(keyOf(key)));
    const result = io(this.#sync, options, (sync, call) =>
      native().deviceLoad(sync, call, this.#handle, kind ?? null, names, path(follow ?? []), whole === true),
    ["kind", "keys", "follow", "whole"]);
    return this.#sync ? new View(result) : result.then(raw => new View(raw));
  }

  /** Reads statistics against a loaded view of this device. Integer values are bigint. */
  statistics(view, kind, options) {
    const handle = view instanceof View ? nativeView(view) : null;
    if (handle === null) throw argumentError("statistics takes a View from device.load");
    return then(io(this.#sync, options, (sync, call) =>
      native().deviceStatistics(sync, call, this.#handle, handle, kind)), statisticsFacet);
  }

  /**
   * A transaction on the device. No I/O. With an `owner`, it changes objects for that owner: a claim of another owner
   * is a blocker. Without one, it changes only unclaimed objects.
   */
  transaction(options) {
    const { requestId, owner } = optionsOf(options, ["requestId", "owner"]);
    const raw = unwrap(native().deviceTransaction(this.#handle, requestId ?? null));
    if (owner !== null && owner !== undefined) {
      try {
        unwrap(native().txSetOwner(raw[0], String(owner)));
      } catch (error) {
        native().close(raw[0]);
        throw error;
      }
    }
    return new Transaction(keyBrand, raw, this.#handle, this.#sync);
  }

  /**
   * Records ownership claims of existing objects, with no change to their fields: the live revision, the `managed`
   * fields (none is the full object), the `actor` and the `approval`. With `expected`, a view of the review, each
   * object must be as that view read it. All claims are written, or none. It gives a `Claim` for each key.
   *
   * A `NotFoundError` (`bigip.adopt.absent`) is for an object that is not present, a `StaleError`
   * (`bigip.adopt.changed`) for an object that changed since `expected`, and a `ConflictError`
   * (`bigip.ownership.other`) for an object of another owner.
   */
  adopt(keys, options) {
    const { owner, actor, approval, managed, expected } = options ?? {};
    const names = [...keys].map(key => keyTexts(keyOf(key)));
    let view = null;
    if (expected !== null && expected !== undefined) {
      if (!(expected instanceof View)) throw argumentError("expected is a View from device.load");
      view = nativeView(expected);
      if (view === null) throw argumentError("expected is a View from device.load");
    }
    return then(io(this.#sync, options, (sync, call) =>
      native().deviceAdopt(sync, call, this.#handle, names, owner, path(managed ?? []), actor, approval, view),
    ["owner", "actor", "approval", "managed", "expected"]), claimsOf);
  }

  /** The `Claim` of each key, or null. It reads the journal only, with no I/O on the device. */
  claims(keys, options) {
    const names = [...keys].map(key => keyTexts(keyOf(key)));
    return then(journal(this.#sync, options, (sync, call) =>
      native().deviceClaims(sync, call, this.#handle, names)), claimsOf);
  }

  /**
   * Ends the management of objects by their owner, and leaves the objects in place. It gives the `Claim` that ended
   * for each key. A `NotFoundError` (`bigip.ownership.none`) is for an object with no claim. It reads and writes the
   * journal only, with no I/O on the device.
   */
  relinquish(keys, options) {
    const { owner, actor, approval } = options ?? {};
    const names = [...keys].map(key => keyTexts(keyOf(key)));
    return then(journal(this.#sync, options, (sync, call) =>
      native().deviceRelinquish(sync, call, this.#handle, names, owner, actor, approval),
    ["owner", "actor", "approval"]), claimsOf);
  }

  /** A draft from the stored form of a preview. Qualify reads again. */
  restore(stored) {
    const text = typeof stored === "string" ? stored : JSON.stringify(stored);
    return new Draft(keyBrand, unwrap(native().deviceRestore(this.#handle, text)), this.#sync);
  }
}
