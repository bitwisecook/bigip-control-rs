// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A device of an adaptor.

import { downloadUCS, ucsOptionNames, ucsReceipt } from "./ucs-download.mjs";
import type { EncryptedUCSOptions, EncryptedUCSReceipt, EncryptedUCSRequest, UCSStaging } from "./ucs-download.mjs";
import { baselineOf } from "../baseline/baseline.mjs";
import type { Baseline } from "../baseline/baseline.mjs";
import { nonNegativeInteger } from "../driver/composition.mjs";
import { made, onlyLibrary, optionsOf } from "../internal.mjs";
import type { KindName } from "../model/_catalogue.mjs";
import type { RrdArchive, RrdArchiveOrigin, RrdArchiveProvider, RrdArchiveRequest } from "../profile/rrd-archive.mjs";
import { workloadsOf } from "../workload/workload.mjs";
import type { Workloads } from "../workload/workload.mjs";
import { cachesOf, clearCaches } from "./cache.mjs";
import type { CacheStatus } from "./cache.mjs";
import { native, path, unwrap, wait } from "./call.mjs";
import type { Start } from "./call.mjs";
import { claimsOf, heldOf } from "./claim.mjs";
import type { AdoptOptions, Claim, RelinquishOptions } from "./claim.mjs";
import { argumentError } from "./errors.mjs";
import type { DeviceHandle, RawClaim, RawDraft, RawKey, RawView, ViewHandle } from "./host.mjs";
import { keyFrom, keysOf } from "./key.mjs";
import type { Key } from "./key.mjs";
import { persistenceCountOf, persistenceRead } from "./persistence.mjs";
import type { PersistenceCount, PersistenceQuery } from "./persistence.mjs";
import type { StoredPreview } from "./preview.mjs";
import type { WaitOptions } from "./run.mjs";
import { rrdArchiveOf, startRrdArchive } from "./rrd-archive.mjs";
import { statisticsFacet } from "./statistics.mjs";
import type { Statistics } from "./statistics.mjs";
import { draftOf, transactionOf } from "./transaction.mjs";
import type { Draft, FieldPath, Transaction, TransactionOptions } from "./transaction.mjs";
import { View, nativeView, viewOf } from "./view.mjs";

/** What each load can have. */
export interface LoadScope {
  /** Link paths to follow, such as `pool`. */
  follow?: FieldPath | undefined;
  /** The account sees every partition, so a missing object is absent. */
  whole?: boolean | undefined;
  /** Keep the view when a source refuses a kind. */
  partial?: boolean | undefined;
}

/** What a load reads: every object of `kind`, or the `keys`. It must have one of them. */
export type LoadOptions = LoadScope & (
  | { kind: KindName; keys?: undefined }
  | { keys: Iterable<Key>; kind?: undefined }
);

/** Permits an answer up to the stated age. */
export interface KeptOptions {
  /** Maximum age in milliseconds. Use zero for a fresh read. */
  readonly maxAgeMilliseconds: number;
}

/** Selects objects for a read and permits an answer up to the stated age. */
export type KeptLoadOptions = LoadOptions & KeptOptions;

/** The handle of a View from a load. `what` names the argument for the error. */
function handleOf(view: unknown, what: string): ViewHandle {
  const handle = view instanceof View ? nativeView(view) : null;
  if (handle === null) throw argumentError(`${what} a View from device.load`);
  return handle;
}

/** The calls of a device, which each entry waits for in its form. */
export const calls = {
  load(device: DeviceHandle, options: LoadOptions, maxAgeMilliseconds?: number): Start<RawView> {
    const { kind, keys, follow, whole, partial } = options ?? {};
    const selection = [device, kind ?? null, keysOf(keys ?? []), path(follow ?? []), whole === true] as const;
    return maxAgeMilliseconds === undefined
      ? (sync, call) => native().deviceLoad(sync, call, ...selection, partial === true)
      : (sync, call) => native().deviceLoadKept(sync, call, ...selection, maxAgeMilliseconds, partial === true);
  },
  names(device: DeviceHandle, kind: KindName, maxAgeMilliseconds: number): Start<readonly RawKey[]> {
    return (sync, call) => native().deviceNames(sync, call, device, String(kind), maxAgeMilliseconds);
  },
  statistics(device: DeviceHandle, view: View, kind: KindName): Start<string> {
    const handle = handleOf(view, "statistics takes");
    return (sync, call) => native().deviceStatistics(sync, call, device, handle, kind);
  },
  adopt(device: DeviceHandle, keys: Iterable<Key>, options: AdoptOptions): Start<readonly RawClaim[]> {
    const { owner, actor, approval, managed, expected } = options ?? {};
    const names = keysOf(keys);
    const view = expected == null ? null : handleOf(expected, "expected is");
    return (sync, call) =>
      native().deviceAdopt(sync, call, device, names, owner, path(managed ?? []), actor, approval, view);
  },
  claims(device: DeviceHandle, keys: Iterable<Key>): Start<readonly (RawClaim | null)[]> {
    const names = keysOf(keys);
    return (sync, call) => native().deviceClaims(sync, call, device, names);
  },
  presentCopy(device: DeviceHandle, original: Key): Start<readonly [RawKey, string] | null> {
    const names = keysOf([original]);
    return (sync, call) => native().devicePresentCopy(sync, call, device, names);
  },
  relinquish(device: DeviceHandle, keys: Iterable<Key>, options: RelinquishOptions): Start<readonly RawClaim[]> {
    const { owner, actor, approval } = options ?? {};
    const names = keysOf(keys);
    return (sync, call) => native().deviceRelinquish(sync, call, device, names, owner, actor, approval);
  },
};

/** The copy in the place of an original, from `device.presentCopy`. */
export interface PresentCopy {
  readonly key: Key;
  /** The digest of the state of the copy. It changes with each change of the copy. */
  readonly version: string;
}

export const copyOf = (raw: readonly [RawKey, string] | null): PresentCopy | null =>
  raw && Object.freeze({ key: keyFrom(raw[0]), version: raw[1] });

/** The names of the options of each call. */
export const names = {
  load: ["kind", "keys", "follow", "whole", "partial"],
  loadKept: ["kind", "keys", "follow", "whole", "maxAgeMilliseconds", "partial"],
  namesKept: ["maxAgeMilliseconds"],
  adopt: ["owner", "actor", "approval", "managed", "expected"],
  relinquish: ["owner", "actor", "approval"],
};

/** The keys of the objects of one kind. */
export const namesOf = <K extends KindName>(raw: readonly RawKey[]): readonly Key<K>[] =>
  Object.freeze(raw.map(key => keyFrom(key as RawKey & { readonly kind: K })));

export const keyOn = <K extends KindName>(device: DeviceHandle, kind: K, path: string): Key<K> =>
  keyFrom(unwrap(native().deviceKey(device, [String(kind), String(path)])) as RawKey & { readonly kind: K });

export function newTransaction(device: DeviceHandle, options: TransactionOptions | undefined): RawDraft {
  const { requestId, owner } = optionsOf(options, ["requestId", "owner"]);
  const raw = unwrap(native().deviceTransaction(device, requestId ?? null));
  if (owner == null) return raw;
  try {
    unwrap(native().txSetOwner(raw[0], String(owner)));
  } catch (error) {
    native().close(raw[0]);
    throw error;
  }
  return raw;
}

export const restored = (device: DeviceHandle, stored: StoredPreview | string): RawDraft =>
  unwrap(native().deviceRestore(device, typeof stored === "string" ? stored : JSON.stringify(stored)));

export let deviceOf: (handle: DeviceHandle, authority: string) => Device;

/**
 * Selects the configured authority that supplies observations or receives a checked change.
 *
 * @remarks
 * Get a device with {@link Adaptor.device}. Create a key with {@link Device.key} without a read.
 * Await {@link Device.load} to read selected keys or one kind. Add `follow` to include linked
 * objects such as a listener's default pool. The promise fulfils with an immutable {@link View}
 * or rejects if the read fails. An abort rejects with `signal.reason`.
 *
 * A view supplies evidence from that load. Its lookups do not contact the source.
 * {@link View.get} returns `undefined` if the view has no entry for the key. If it has an entry,
 * check {@link ObservedObject.presence} for `present`, `absent` or `unknown`. A saved file can
 * omit fields. {@link ObservedObject.field} reports such a field as `unread`.
 *
 * Use a loaded view as the `expected` baseline for {@link Device.adopt}.
 * {@link Device.transaction} creates a local draft without sending a request.
 *
 * <a id="device-observation-diagram"></a>
 *
 * [![A device load returns evidence that the view retains.](../../../docs/guides/observation-flow.svg)](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/getting-started.html#node-observation-flow)
 *
 * [Observation](https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-Observation) ·
 * [View](https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-View) ·
 * [Read evidence and draft changes](https://bitwisecook.github.io/bigip-control-rs/docs/design/object-model.html#read-evidence-and-draft-changes) ·
 * [Load semantics](https://bitwisecook.github.io/bigip-control-rs/docs/design/layers.html#load) ·
 * [Read a saved listener and TLS association](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/getting-started.html#read-a-saved-listener-and-tls-association)
 *
 * <a id="example"></a>
 *
 * ### Load one listener and follow its default pool
 * Run `node bindings/js/examples/adaptor/archive-evidence.mts`.
 * After {@link Device.load} fulfils, {@link View.get} reads the saved observation and
 * the typed lookup follows the pool within the same view. Expect `snapshot present /Tenant/App/backend`.
 *
 * [Download the complete example](https://bitwisecook.github.io/bigip-control-rs/bindings/js/examples/adaptor/archive-evidence.mts).
 *
 * {@includeCode ../examples/adaptor/archive-evidence.mts#load-saved-listener}
 */
export class Device {
  readonly #handle: DeviceHandle;
  readonly authority: string;

  static { deviceOf = (handle, authority) => new Device(made, handle, authority); }

  private constructor(token: typeof made, handle: DeviceHandle, authority: string) {
    onlyLibrary(token, "use adaptor.device(authority)");
    this.#handle = handle;
    this.authority = authority;
    Object.freeze(this);
  }

  /** The key of an object of a catalogue kind, such as `ltm/pool`. No I/O. */
  key<K extends KindName>(kind: K, path: string): Key<K> { return keyOn(this.#handle, kind, path); }

  /** The setup of the device: readiness, licence, provisioning, network, packages and software. No I/O. */
  get baseline(): Baseline { return baselineOf(this.#handle); }

  /** The applications on the device: documents, declarations, iApps and iApps LX. No I/O. */
  get workloads(): Workloads { return workloadsOf(this.#handle); }

  /**
   * Reads into an immutable view from the configured source without changing its configuration.
   * @param options Select `kind` or `keys`. Use `follow` to include linked objects.
   * @returns A promise for the view. Inspect its evidence after the promise fulfils.
   * @throws The promise rejects on a read failure. With an aborted signal it rejects with `signal.reason`.
   */
  async load(options: LoadOptions & WaitOptions): Promise<View> {
    return wait(options, calls.load(this.#handle, options), viewOf, names.load);
  }

  /**
   * Awaits a view allowing kept answers within both age limits. Use {@link Device.load}
   * for a fresh read. This method does not change the evidence required for a write.
   */
  async loadKept(options: KeptLoadOptions & WaitOptions): Promise<View> {
    const maxAge = nonNegativeInteger(options?.maxAgeMilliseconds, "maxAgeMilliseconds");
    return wait(options, calls.load(this.#handle, options, maxAge), viewOf, names.loadKept);
  }

  /** Reads the key of each object of a kind, without its settings. The device answers. */
  async names<K extends KindName>(kind: K, options?: WaitOptions): Promise<readonly Key<K>[]> {
    return wait(options, calls.names(this.#handle, kind, 0), namesOf<K>);
  }

  /** As `names`, and permits kept answers by the rule of {@link Device.loadKept}. */
  async namesKept<K extends KindName>(kind: K, options: KeptOptions & WaitOptions): Promise<readonly Key<K>[]> {
    const maxAge = nonNegativeInteger(options?.maxAgeMilliseconds, "maxAgeMilliseconds");
    return wait(options, calls.names(this.#handle, kind, maxAge), namesOf<K>, names.namesKept);
  }

  /** The status of each cache in the driver of the device, an inner cache before the outer one. No I/O. */
  caches(): readonly CacheStatus[] { return cachesOf(this.#handle); }

  /** Empties each cache of the device, for example after a change in the Configuration utility. No I/O. */
  clearCaches(): void { clearCaches(this.#handle); }

  /** Exports verified original RRD bytes from an explicitly qualified provider. */
  async rrdArchive(
    request: RrdArchiveRequest, expected: RrdArchiveOrigin, provider: RrdArchiveProvider, options?: WaitOptions,
  ): Promise<RrdArchive> {
    return wait(options, startRrdArchive(this.#handle, request, expected, provider), rrdArchiveOf);
  }

  /** Streams a verified encrypted UCS into private staging. Abort waits for an active write to finish. */
  async downloadEncryptedUCS(request: EncryptedUCSRequest, staging: UCSStaging,
    options: EncryptedUCSOptions & WaitOptions): Promise<EncryptedUCSReceipt> {
    return wait(options, downloadUCS(this.#handle, request, staging, options?.maxBytes), ucsReceipt, ucsOptionNames, "join");
  }

  /** Reads statistics against a loaded view of this device, preserving integer values as bigint. */
  async statistics(view: View, kind: KindName, options?: WaitOptions): Promise<Statistics> {
    return wait(options, calls.statistics(this.#handle, view, kind), statisticsFacet);
  }

  /** Counts scoped records through the protected tmsh driver. Returns no persistence keys or rows. */
  async persistenceCount(query: PersistenceQuery, options?: WaitOptions): Promise<PersistenceCount> {
    return wait(options, persistenceRead(this.#handle, query), persistenceCountOf);
  }

  /**
   * A transaction on the device. No I/O. With an `owner`, it changes objects for that owner: a claim of another owner
   * is a blocker. Without one, it changes only unclaimed objects.
   */
  transaction(options?: TransactionOptions): Transaction {
    return transactionOf(newTransaction(this.#handle, options), this.#handle);
  }

  /** A draft from the stored form of a preview. Qualify reads again. */
  restore(stored: StoredPreview | string): Draft { return draftOf(restored(this.#handle, stored)); }

  /**
   * Records ownership claims of existing objects, with no change to their fields: the live revision, the `managed`
   * fields (none is the full object), the `actor` and the `approval`. With `expected`, a view of the review, each
   * object must be as that view read it. All claims are written, or none.
   * @throws `NotFoundError` (`bigip.adopt.absent`) for an object that is not present, `StaleError`
   * (`bigip.adopt.changed`) for an object that changed since `expected`, and `ConflictError`
   * (`bigip.ownership.other`) for an object of another owner.
   */
  async adopt(keys: Iterable<Key>, options: AdoptOptions & WaitOptions): Promise<readonly Claim[]> {
    return wait(options, calls.adopt(this.#handle, keys, options), claimsOf, names.adopt);
  }

  /**
   * Finds the copy that traffic uses in the place of a WAF policy or an access profile, after a change through a copy.
   * The result is null when traffic uses the object itself, or neither.
   * @throws `InvalidError` (`bigip.copy.superseded`) if the records of the library do not name the one copy.
   */
  presentCopy(original: Key, options?: WaitOptions): Promise<PresentCopy | null> {
    return wait(options, calls.presentCopy(this.#handle, original), copyOf);
  }

  /** The claim of each key, or null. It reads the journal only. */
  async claims(keys: Iterable<Key>, options?: WaitOptions): Promise<readonly (Claim | null)[]> {
    return wait(options, calls.claims(this.#handle, keys), heldOf);
  }

  /**
   * Ends the management of objects by their owner, and leaves the objects in place. It gives the claim that ended for
   * each key. It reads and writes the journal only.
   * @throws `NotFoundError` (`bigip.ownership.none`) for an object with no claim.
   */
  async relinquish(keys: Iterable<Key>, options: RelinquishOptions & WaitOptions): Promise<readonly Claim[]> {
    return wait(options, calls.relinquish(this.#handle, keys, options), claimsOf, names.relinquish);
  }
}
