// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// A device of an adaptor and its facets, for the sync entry.

import { fastOf } from "../adaptor/as3.mjs";
import type { FastApplication } from "../adaptor/as3.mjs";
import { downloadUCS, ucsOptionNames, ucsReceipt } from "../adaptor/ucs-download.mjs";
import type { EncryptedUCSOptions, EncryptedUCSReceipt, EncryptedUCSRequest, UCSStaging } from "../adaptor/ucs-download.mjs";
import { block, blockJournal } from "../adaptor/call.mjs";
import { cachesOf, clearCaches } from "../adaptor/cache.mjs";
import type { CacheStatus } from "../adaptor/cache.mjs";
import { claimsOf, heldOf } from "../adaptor/claim.mjs";
import type { AdoptOptions, Claim, RelinquishOptions } from "../adaptor/claim.mjs";
import { calls, copyOf, keyOn, names, namesOf, newTransaction, restored } from "../adaptor/device.mjs";
import type { KeptLoadOptions, KeptOptions, LoadOptions, PresentCopy } from "../adaptor/device.mjs";
import { draftsOn } from "../adaptor/draft.mjs";
import type { DeviceHandle } from "../adaptor/host.mjs";
import type { Key } from "../adaptor/key.mjs";
import { persistenceCountOf, persistenceRead } from "../adaptor/persistence.mjs";
import type { PersistenceCount, PersistenceQuery } from "../adaptor/persistence.mjs";
import type { StoredPreview } from "../adaptor/preview.mjs";
import { rrdArchiveOf, startRrdArchive } from "../adaptor/rrd-archive.mjs";
import type { SyncOptions } from "../adaptor/run.mjs";
import { statisticsFacet } from "../adaptor/statistics.mjs";
import type { Statistics } from "../adaptor/statistics.mjs";
import type { TransactionOptions } from "../adaptor/transaction.mjs";
import { viewOf } from "../adaptor/view.mjs";
import type { View } from "../adaptor/view.mjs";
import { BaselineDrafts, baselineReads, reports } from "../baseline/baseline.mjs";
import type {
  FirstContact, LicenseStatus, NetworkService, NetworkSettingsOf, OnboardingDocument, OnboardingExtension,
  OnboardingChanges, OnboardingPreview, OnboardingTask, Readiness, SoftwareInventory,
} from "../baseline/baseline.mjs";
import { nonNegativeInteger } from "../driver/composition.mjs";
import { made, onlyLibrary } from "../internal.mjs";
import type { KindName } from "../model/_catalogue.mjs";
import type {
  RrdArchive, RrdArchiveOrigin, RrdArchiveRequest, SyncRrdArchiveProvider,
} from "../profile/rrd-archive.mjs";
import type { SecretToken } from "../secret/index.mjs";
import { WorkloadDrafts, fastRender, statusRead, statusesOf } from "../workload/workload.mjs";
import type { FastRequest, ObjectStatus, Placement, WorkloadDocument } from "../workload/workload.mjs";
import { draftOf, transactionOf } from "./transaction.mjs";
import type { Draft, Transaction } from "./transaction.mjs";

let baselineOf: (device: DeviceHandle) => Baseline;

/** The setup of a device, from `device.baseline`. A read gives a report, and a change gives a `Draft`. */
export class Baseline extends BaselineDrafts<Draft> {
  readonly #reads: ReturnType<typeof baselineReads>;

  static { baselineOf = device => new Baseline(made, device); }

  private constructor(token: typeof made, device: DeviceHandle) {
    super(token, draftsOn(device, draftOf));
    this.#reads = baselineReads(device);
    Object.freeze(this);
  }

  /** Reads whether the device can take configuration. */
  readiness(options?: SyncOptions): Readiness { return block(options, this.#reads.readiness(), reports.readiness); }

  /** Reads the dates and the version of the licence, without its registration key. */
  license(options?: SyncOptions): LicenseStatus { return block(options, this.#reads.license(), reports.license); }

  /** Tries a password of the account of the REST driver, for example the one of the first login. */
  firstContact(current: SecretToken, options?: SyncOptions): FirstContact {
    return block(options, this.#reads.firstContact(current), reports.firstContact);
  }

  /** Reads the management DNS or NTP lists. It needs a driver with tmsh. */
  network<S extends NetworkService>(service: S, options?: SyncOptions): NetworkSettingsOf<S> {
    return block(options, this.#reads.network(service), json => reports.network<S>(json));
  }

  /** Reads the images on the device and its boot volumes. It needs a driver with tmsh. */
  software(options?: SyncOptions): SoftwareInventory { return block(options, this.#reads.software(), reports.software); }

  /** Reads which Declarative Onboarding extension the device has. A device without it gives a `NotFoundError`. */
  onboardingExtension(options?: SyncOptions): OnboardingExtension {
    return block(options, this.#reads.onboardingExtension(), reports.onboardingExtension);
  }

  /**
   * Shows what a deployment of this document would change. It changes nothing. Read `sideEffects`: Declarative
   * Onboarding also removes objects that the document does not name.
   */
  onboardingPreview(document: OnboardingDocument, options?: SyncOptions): OnboardingPreview {
    return block(options, this.#reads.onboardingPreview(document), reports.onboardingPreview);
  }

  /**
   * Reads the objects that this document names, and gives the values of now and after for each native field that the
   * document sets. It changes nothing. The engine also changes objects that the document does not name, so read
   * `onboardingPreview` too.
   */
  onboardingChanges(document: OnboardingDocument, options?: SyncOptions): OnboardingChanges {
    return block(options, this.#reads.onboardingChanges(document), reports.onboardingChanges);
  }

  /** Reads the result of one Declarative Onboarding task, from the ID that the extension gave. */
  onboardingTask(id: string, options?: SyncOptions): OnboardingTask {
    return block(options, this.#reads.onboardingTask(id), reports.onboardingTask);
  }
}

let workloadsOf: (device: DeviceHandle) => Workloads;

/** The applications on a device, from `device.workloads`. Each method except `status` and `renderFast` gives a `Draft` and does no I/O. */
export class Workloads extends WorkloadDrafts<Draft> {
  readonly #device: DeviceHandle;

  static { workloadsOf = device => new Workloads(made, device); }

  private constructor(token: typeof made, device: DeviceHandle) {
    super(token, device, draftOf);
    this.#device = device;
    Object.freeze(this);
  }

  /**
   * Renders a template of FAST on the device. FAST makes no application, and gets a marker in place of each secret.
   */
  renderFast(request: FastRequest | string, options?: SyncOptions): FastApplication {
    return block(options, fastRender(this.#device, request), fastOf);
  }

  /** Reads the state that the device gives for each object of a native document. It changes no run. */
  status<Role extends string>(
    document: WorkloadDocument<Role, object> | string, options: { placement: Placement<NoInfer<Role>> } & SyncOptions,
  ): readonly ObjectStatus[] {
    return block(options, statusRead(this.#device, document, options, "timeout"), statusesOf, ["placement"]);
  }
}

export let deviceOf: (handle: DeviceHandle, authority: string) => Device;

/** A device of an adaptor. */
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

  /** Loads objects into an immutable view: every object of `kind`, or the `keys`, and each link of `follow`. */
  load(options: LoadOptions & SyncOptions): View {
    return block(options, calls.load(this.#handle, options), viewOf, names.load);
  }

  /**
   * Reads a view allowing kept answers within both age limits. This call blocks.
   * Use {@link Device.load} for a fresh read.
   */
  loadKept(options: KeptLoadOptions & SyncOptions): View {
    const maxAge = nonNegativeInteger(options?.maxAgeMilliseconds, "maxAgeMilliseconds");
    return block(options, calls.load(this.#handle, options, maxAge), viewOf, names.loadKept);
  }

  /** Reads the key of each object of a kind, without its settings. The device answers. */
  names<K extends KindName>(kind: K, options?: SyncOptions): readonly Key<K>[] {
    return block(options, calls.names(this.#handle, kind, 0), namesOf<K>);
  }

  /** As `names`, and permits kept answers by the rule of {@link Device.loadKept}. */
  namesKept<K extends KindName>(kind: K, options: KeptOptions & SyncOptions): readonly Key<K>[] {
    const maxAge = nonNegativeInteger(options?.maxAgeMilliseconds, "maxAgeMilliseconds");
    return block(options, calls.names(this.#handle, kind, maxAge), namesOf<K>, names.namesKept);
  }

  /** The status of each cache in the driver of the device, an inner cache before the outer one. No I/O. */
  caches(): readonly CacheStatus[] { return cachesOf(this.#handle); }

  /** Empties each cache of the device, for example after a change in the Configuration utility. No I/O. */
  clearCaches(): void { clearCaches(this.#handle); }

  /** Exports verified original RRD bytes using a synchronous qualified provider. */
  rrdArchive(
    request: RrdArchiveRequest, expected: RrdArchiveOrigin, provider: SyncRrdArchiveProvider, options?: SyncOptions,
  ): RrdArchive {
    return block(options, startRrdArchive(this.#handle, request, expected, provider), rrdArchiveOf);
  }

  /** Streams a verified encrypted UCS into private staging using synchronous write and flush methods. */
  downloadEncryptedUCS(request: EncryptedUCSRequest, staging: UCSStaging<void | undefined>,
    options: EncryptedUCSOptions & SyncOptions): EncryptedUCSReceipt {
    return block(options, downloadUCS(this.#handle, request, staging, options?.maxBytes), ucsReceipt, ucsOptionNames);
  }

  /** Reads statistics against a loaded view of this device, preserving integer values as bigint. */
  statistics(view: View, kind: KindName, options?: SyncOptions): Statistics {
    return block(options, calls.statistics(this.#handle, view, kind), statisticsFacet);
  }

  /** Counts scoped records through the protected tmsh driver. This call blocks. */
  persistenceCount(query: PersistenceQuery, options?: SyncOptions): PersistenceCount {
    return block(options, persistenceRead(this.#handle, query), persistenceCountOf);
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
   * Records ownership claims of existing objects, with no change to their fields. All claims are written, or none.
   * @throws `NotFoundError` (`bigip.adopt.absent`), `StaleError` (`bigip.adopt.changed`) or `ConflictError`
   * (`bigip.ownership.other`).
   */
  adopt(keys: Iterable<Key>, options: AdoptOptions & SyncOptions): readonly Claim[] {
    return block(options, calls.adopt(this.#handle, keys, options), claimsOf, names.adopt);
  }

  /**
   * Finds the copy that traffic uses in the place of a WAF policy or an access profile, after a change through a copy.
   * The result is null when traffic uses the object itself, or neither.
   * @throws `InvalidError` (`bigip.copy.superseded`) if the records of the library do not name the one copy.
   */
  presentCopy(original: Key, options?: SyncOptions): PresentCopy | null {
    return block(options, calls.presentCopy(this.#handle, original), copyOf);
  }

  /** The claim of each key, or null. It reads the journal only. */
  claims(keys: Iterable<Key>): readonly (Claim | null)[] {
    return blockJournal(undefined, calls.claims(this.#handle, keys), heldOf);
  }

  /**
   * Ends the management of objects by their owner, and leaves the objects in place. It reads and writes the journal
   * only.
   * @throws `NotFoundError` (`bigip.ownership.none`) for an object with no claim.
   */
  relinquish(keys: Iterable<Key>, options: RelinquishOptions): readonly Claim[] {
    return blockJournal(options, calls.relinquish(this.#handle, keys, options), claimsOf, names.relinquish);
  }
}
