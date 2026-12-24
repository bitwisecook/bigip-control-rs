// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * The sync entry, for Node.js scripts: the names of the main entry, with sync results. Each call that does I/O waits
 * on the thread of the caller, and takes `{ timeout }` in milliseconds. The limit counts from the start of the call,
 * and the error is a `WaitTimeoutError` with the name `TimeoutError`. Before the admission, the request ends. After
 * it, only the wait ends: the run continues, and `tx.run` gives it.
 *
 * It accepts only sync exchanges, resolvers and credentials functions, and runs them on the thread that waits. An async
 * function needs the event loop, which a sync call holds, so the types refuse it and `Adaptor.open` throws
 * `UnsupportedError`.
 *
 * @example
 * ```ts
 * using adaptor = Adaptor.open({ "east-a": new RestDriver(Connection.https("bigip.example:443", "admin")) },
 *   { providers: Providers.inMemory().credentials((authority, account) => vault.password(authority, account)) });
 * const device = adaptor.device("east-a");
 * using tx = device.transaction({ requestId: "change-1" });
 * tx.set(device.key("ltm/pool", "/Common/web"), ["members", "/Common/web1:80", "ratio"], 5);
 * const outcome = tx.commit({ timeout: 30_000 });
 * ```
 * @module
 */

import type { ArchiveFormat, ConnectionKind, Exchange, HttpsOptions, RestAnswer, RestRequest } from "../transport/index.mjs";
import type {
  DeclaredApplicationRead, DeclaredApplications, DeclaredCheck, DeclaredPlan, Query, RestResponse, TmshCommand,
  TmshMode, TmshOutput, TmshQuery,
} from "../driver/index.mjs";
import type { ObjectPath } from "../model/index.mjs";
import type { ConnectionSample, TimingSample } from "../profile/index.mjs";
import type { FoundSecret, SecretLookup, SecretToken, SecretValue } from "../secret/index.mjs";
import type { AdoptOptions, Claim, RelinquishOptions } from "../adaptor/claim.mjs";
import type { LoadOptions, Statistics } from "../adaptor/device.mjs";
import type { AnyBigipError } from "../adaptor/errors.mjs";
import type { FixtureAnswer, FixtureDevice } from "../adaptor/fixture.mjs";
import type { Key } from "../adaptor/key.mjs";
import type { Preview, StoredPreview } from "../adaptor/preview.mjs";
import type { RunStatus } from "../adaptor/run.mjs";
import type { FieldInput, FieldPath, Pending, TransactionOptions } from "../adaptor/transaction.mjs";
import type { View } from "../adaptor/view.mjs";
import type {
  BaselineDrafts, FirstContact, LicenseStatus, NetworkService, NetworkSettings, Readiness, SoftwareInventory,
} from "../baseline/index.mjs";
import type { ObjectStatus, Placement, WorkloadDocument, WorkloadDrafts } from "../workload/index.mjs";

export { AdoptOptions, Claim, RelinquishOptions } from "../adaptor/claim.mjs";
export { LoadOptions, Statistics, StatisticObject, StatisticSample, StatisticValue } from "../adaptor/device.mjs";
export {
  AnyBigipError, AttemptRecord, BigipError, CancelledError, ConflictError, DeadlineError, Delivery, DeniedError, DeviceRef,
  ErrorClass, ErrorKind, RetryAdvice,
  ExhaustedError, InDoubtError, IntegrityError, InternalError, InvalidError, InvalidRangeError, LostRaceError,
  MissingInputError, NativeDetail, NotFoundError, NotLoadedError, OperationRef, PartialError, RefusedError, RunRef,
  StaleError, UnauthenticatedError, UnavailableError, UnknownBigipError, UnsupportedError, WaitTimeoutError, isBigipError,
  isRetryable,
} from "../adaptor/errors.mjs";
export { FixtureAnswer, FixtureDevice } from "../adaptor/fixture.mjs";
export { Key } from "../adaptor/key.mjs";
export {
  BlockedPreview, Change, InPlaceOwner, IrreversibleStep, OrderedGroup, Preview, PreviewWarning, ReadyPreview, StoredPreview,
} from "../adaptor/preview.mjs";
export { RunState, RunStatus } from "../adaptor/run.mjs";
export { FieldInput, FieldPath, Pending, RequestIdentity, Scalar, TransactionOptions } from "../adaptor/transaction.mjs";
export {
  Field, FieldRecord, ObservedObject, ObservedObjectRecord, SourceDifference, SourceValue, Value, ValueRecord, View, ViewRecord,
} from "../adaptor/view.mjs";
export { TmshError } from "../driver/index.mjs";
export { BindingError } from "../errors.mjs";
export { SecretError, SecretToken } from "../secret/index.mjs";
export {
  BaselineDrafts, BootVolume, FirstContact, LicenseStatus, NetworkChange, NetworkService, NetworkSettings,
  ProvisionLevel, Readiness, SoftwareImage, SoftwareInventory, SoftwareRelease,
} from "../baseline/index.mjs";
export {
  Bridge, Component, Dimension, DocumentHeader, DocumentValue, IappChange, Management, ObjectStatus, Placement,
  WorkloadDocument, WorkloadDrafts, defineWorkload,
} from "../workload/index.mjs";

/** What an exchange of the sync entry gives: never a Promise. A `Response` of `fetch` needs the main entry. */
export type SyncExchangeAnswer = RestAnswer | FixtureAnswer;

/** An exchange of the sync entry. `send` returns its answer, and is not `async`. */
export interface SyncExchangeLike {
  send(request: RestRequest): SyncExchangeAnswer;
  /** True if `send` verifies the certificate of the appliance. Only then does the library send a secret through it. */
  readonly verifiesTls?: boolean;
}

/** A resolver of the sync entry. It returns its answer, and is not `async`. */
export type SyncResolver =
  | { resolve(lookup: SecretLookup): FoundSecret }
  | ((lookup: SecretLookup) => FoundSecret);

/** A credentials function of the sync entry. It returns the password, or null, and is not `async`. */
export type SyncCredentialsFunction = (authority: string, account: string) => string | Uint8Array | SecretValue | null;

/** The transport to one authority. It holds no password: at each login the driver asks `Providers.credentials`. */
export class Connection {
  private constructor();
  /**
   * HTTPS to a management authority, such as `bigip.example:443`, for one account. The certificate of the device must
   * come from a public certificate authority, or from those in the options.
   */
  static https(authority: string, account: string, options?: HttpsOptions): Connection;
  /** SSH to an authority for one account, with an OpenSSH known-hosts file. */
  static ssh(authority: string, account: string, knownHosts: string): Connection;
  /** The device shell and tmsh through the iControl REST driver of an HTTPS connection. */
  static shellOverRest(https: Connection): Connection;
  /** The `/mgmt/tm/asm` routes through the device shell of a connection, for the `asm` option of a `TmshDriver`. */
  static asmShell(shell: Connection): Connection;
  /** A local file, such as a UCS or an SCF. It is read when a driver asks. */
  static file(path: string): Connection;
  /** Bytes in memory, such as an archive, with a name for provenance. The connection keeps a copy. */
  static bytes(name: string, content: Uint8Array): Connection;
  /** The fixture device, for tests: iControl REST and tmsh. */
  static fixture(device: FixtureDevice): Connection;
  /** iControl REST through your sync exchange: an `Exchange`, an object with `send(request)`, or a function. */
  static exchange(exchange: Exchange | SyncExchangeLike | ((request: RestRequest) => SyncExchangeAnswer)): Connection;
  /** A copy of the connection for another account. */
  withAccount(account: string): Connection;
  readonly kind: ConnectionKind;
  readonly authority: string | null;
  readonly account: string | null;
}

/** The tmui driver over an HTTPS connection, for the `tmui` option of a `RestDriver` or a `TmshDriver`. */
export class TmuiDriver {
  #private;
  constructor(connection: Connection);
  readonly connection: Connection;
}

/** Options of a raw operation of a driver: its providers, whose credentials function gives the password, and the wait. */
export interface SyncDriverOptions extends SyncOptions {
  providers?: Providers | null | undefined;
}

/** Read-only catalogue route, on the connection of a driver. `RestDriver.route` makes it. */
export interface SyncRoute {
  readonly template: string;
  readonly parameters: readonly string[];
  /** Read the collection or resource. */
  get(query?: Query, options?: SyncDriverOptions): RestResponse;
  /** Read the response headers. */
  head(query?: Query, options?: SyncDriverOptions): RestResponse;
  /** Read the methods that the device advertises for this route. */
  options(query?: Query, options?: SyncDriverOptions): RestResponse;
  /** Encode the request target. No I/O. */
  requestTarget(query?: Query): string;
}

/** The iControl REST driver over a connection, with the raw operations of the main entry. */
export class RestDriver {
  #private;
  constructor(connection: Connection, options?: { tmui?: TmuiDriver | null | undefined });
  readonly connection: Connection;
  /** A catalogued route. The parameters are in the order of the template. No I/O until a read. */
  route(template: string, ...parameters: string[]): SyncRoute;
  /** Read the event counters of an iRule. */
  sampleRuleTiming(rule: string | ObjectPath, options?: SyncDriverOptions): TimingSample;
  /** Read the two legs of each connection to a listener port, from 0 to 65535. */
  sampleConnections(listenerPort: number, options?: SyncDriverOptions): ConnectionSample;
  /** Read the path of each application of the Declarative API. */
  declaredApplications(options?: SyncDriverOptions): DeclaredApplications;
  /** Read an application, such as `/Common/shop`, as it is now. */
  declaredApplication(application: string | ObjectPath, options?: SyncDriverOptions): DeclaredApplicationRead;
  /** Find what prevents a plan on this device. This changes nothing. */
  checkDeclared(plan: DeclaredPlan, options?: SyncDriverOptions): DeclaredCheck;
}

/** Changes a device through tmsh. `TmshDriver.writer` makes it. The methods are those of the main entry. */
export interface SyncTmshWriter {
  /** Run one command, and give the text that tmsh wrote. */
  run(command: TmshCommand): string;
  /** Run commands in one transaction. */
  transaction(commands: readonly TmshCommand[], mode: TmshMode): void;
  /** Merge configuration text. */
  merge(configuration: string, mode: TmshMode): void;
  /** Change the text of one object. It gives false if the text is the same. */
  edit(component: string, name: string | ObjectPath, mode: TmshMode, edit: (text: string) => string): boolean;
}

/** The tmsh driver over a connection, with the raw operations of the main entry. */
export class TmshDriver {
  #private;
  constructor(
    connection: Connection,
    options?: { tmui?: TmuiDriver | null | undefined; asm?: Connection | null | undefined; shell?: Connection | null | undefined },
  );
  readonly connection: Connection;
  /** Read any component of tmsh. */
  read(query: TmshQuery, options?: SyncDriverOptions): TmshOutput;
  /** Make a writer that changes the device through tmsh. No I/O. */
  writer(options?: { limitSeconds?: number | undefined; providers?: Providers | null | undefined }): SyncTmshWriter;
}

/** The tmctl statistics driver over a shell connection. */
export class TmctlDriver {
  #private;
  constructor(connection: Connection);
  readonly connection: Connection;
}

/** The archive driver over a connection: read-only. */
export class ArchiveDriver {
  #private;
  constructor(connection: Connection, options?: { format?: ArchiveFormat | undefined; passphrase?: SecretToken | undefined });
  readonly connection: Connection;
}

/** A driver over a `Connection`, for `Adaptor.open`. */
export type AdaptorDriver = RestDriver | TmshDriver | TmctlDriver | ArchiveDriver;

/** Drivers by authority, in order. A live list can include tmctl alongside REST and tmsh. */
export type Drivers =
  | Readonly<Record<string, AdaptorDriver | readonly AdaptorDriver[]>>
  | ReadonlyMap<string, AdaptorDriver | readonly AdaptorDriver[]>;

/** The providers of an adaptor: the journal, the resolver of secrets and the credentials function. */
export class Providers {
  private constructor();
  /** A journal in memory, which ends with the process. */
  static inMemory(): Providers;
  /** A durable journal in a directory. */
  static journal(directory: string): Providers;
  /** The same providers with a sync resolver of secrets. */
  secrets(resolver: SyncResolver): Providers;
  /** The same providers with a sync credentials function, which the driver calls at each login. */
  credentials(function_: SyncCredentialsFunction): Providers;
}

/** The limit of a sync wait in milliseconds. 0 or no value has no limit. */
export interface SyncOptions {
  timeout?: number | undefined;
}

/** A durable run. `adaptor.run(id)` finds it from another process. */
export class Run {
  private constructor();
  readonly id: string;
  /** The status. It reads only the journal. */
  status(options?: SyncOptions): RunStatus;
  /** Continues the run until it has an outcome or is in doubt. A limit ends the wait only. */
  outcome(options?: SyncOptions): Outcome;
  /** Asks the core to stop the run at the next safe point. */
  stop(options?: SyncOptions): RunStatus;
}

/**
 * A transaction that ran each step before its switch, and holds its locks. The handle renews the locks until
 * `commit`, `stop`, `close` or the hold limit. A commit or a stop uses the handle up. A second use gives
 * `bigip.prepare.done`, a `ConflictError`. `using` closes it.
 */
export class Prepared implements Disposable {
  private constructor();
  /** The run. Its state is `prepared` until a commit or a stop. */
  readonly run: Run;
  /** The qualified preview that the run prepared. */
  readonly preview: Preview;
  /** Sends the switch, then waits for the outcome. A limit ends the wait only. */
  commit(options?: SyncOptions): Outcome;
  /** Aborts before the switch and gives up the locks. */
  stop(options?: SyncOptions): RunStatus;
  /** Frees the handle. Without a commit or a stop, the locks expire, and the hold limit aborts the run. */
  close(): void;
  [Symbol.dispose](): void;
}

/** What each outcome can do. */
interface OutcomeActions {
  readonly run: Run;
  /** Accepts the steps of the revert that have no inverse. Without this, `revert` refuses them. */
  acceptIrreversible(): void;
  /** Refuses every step of the revert that has no inverse, also after an accept. */
  forbidIrreversible(): void;
  /** Accepts a revert that runs as ordered groups. */
  acceptOrdered(): void;
  /** A new transaction that restores the values before the run, and its outcome. */
  revert(options?: SyncOptions): Outcome;
}

/**
 * The outcome of a run. The device has the values of the change: a failure is always an error, and not an outcome.
 * `committed` is false if no evidence shows that this run made the change. The device had the values before, or a
 * declaration was sent and its answer was lost. The `state` is then `satisfied`, and there is nothing to revert.
 */
export type Outcome = OutcomeActions & (
  | { readonly state: "committed"; readonly committed: true; readonly attempt: string }
  | { readonly state: "satisfied"; readonly committed: false; readonly attempt: null }
);

/**
 * A change that the journal can hold: the edits of a `Transaction`, or a workload. `using` discards a draft without
 * a submit.
 */
export class Draft implements Disposable {
  protected constructor();
  /** The request ID. A second submit with it finds the same run. */
  readonly requestId: string;
  /** The run, from admission or from `findRun`, or null before it. No I/O. */
  readonly run: Run | null;
  /** The stored form of the preview, with no secret. */
  stored(): StoredPreview;
  /** The pure preview. It does no I/O. */
  preview(): Preview;
  /** Every reason why the end result of the edits is not valid. Pure. */
  check(): readonly AnyBigipError[];
  /** Accepts the steps that have no inverse. Without this, `submit` and `commit` refuse them. No I/O. */
  acceptIrreversible(): void;
  /** Refuses every step that has no inverse, also after an accept. No I/O. */
  forbidIrreversible(): void;
  /** Accepts a plan that runs as the groups of `preview().groups`. Without this, a commit refuses it. No I/O. */
  acceptOrdered(): void;
  /** Reads the baseline of each object that the edits name. */
  load(options?: SyncOptions): void;
  /** Reads the footprint again and checks it. No effect. */
  qualify(options?: SyncOptions): Preview;
  /**
   * Finds the run that an earlier process made for the same change with this request ID, or null. It reads only the
   * journal, so it comes before `load`. A found run is then `tx.run`, and a commit sends nothing. It fails with
   * `bigip.request.reused` if that run has another device, owner or edits.
   */
  findRun(options?: SyncOptions): Run | null;
  /** Qualifies, admits with the request ID, and gives the run without a wait. */
  submit(options?: SyncOptions): Run;
  /** Submits, then waits for the outcome. A limit ends the wait; the run continues in `tx.run`. */
  commit(options?: SyncOptions): Outcome;
  /**
   * Locks, runs each step before the switch, and stops before it. The `Prepared` renews the locks until its commit,
   * its stop, its close or the hold limit.
   */
  prepare(options?: SyncOptions): Prepared;
  /** Sets how long a prepared transaction waits for the program before it aborts, in seconds. No I/O. */
  setHoldLimit(seconds: number | bigint): void;
  /** Discards a draft without a submit. After a submit, the run continues. */
  close(): void;
  [Symbol.dispose](): void;
}

/** A draft of edits to objects. */
export class Transaction extends Draft {
  private constructor();
  /** Sets a field. Null is not a value: use `clear`. */
  set(key: Key, path: FieldPath, value: FieldInput): void;
  /** Gives a field back its default. */
  clear(key: Key, path: FieldPath): void;
  /** A value that another resource gives later. Qualify refuses until a later edit gives it. */
  pending(key: Key, path: FieldPath, source: string): void;
  /** Creates an object with these fields. */
  add(key: Key, fields: Readonly<Record<string, FieldInput>>): void;
  /** Deletes an object. */
  delete(key: Key): void;
  /** Sets how the change of an owner that traffic uses goes into effect: `copy` or `in-place`. No I/O. */
  activation(key: Key, mode: "copy" | "in-place"): void;
  /** Makes each managed field have its desired value. Without `managed`, the fields given are managed. */
  converge(key: Key, desired: Readonly<Record<string, FieldInput | Pending | null>>,
    options?: { managed?: readonly string[] | null | undefined }): void;
  /** Sets a field for a secret to a token. Only the driver gets the value, from the resolver of the providers. */
  secret(key: Key, path: FieldPath, token: SecretToken): void;
}

/** The setup of a device, from `device.baseline`. */
export interface Baseline extends BaselineDrafts<Draft> {
  /** Reads whether the device can take configuration. */
  readiness(options?: SyncOptions): Readiness;
  /** Reads the licence. */
  license(options?: SyncOptions): LicenseStatus;
  /** Tries a password of the account of the REST driver, for example the one of the first login. */
  firstContact(current: SecretToken, options?: SyncOptions): FirstContact;
  /** Reads the management DNS or NTP lists. It needs a driver with tmsh. */
  network<S extends NetworkService>(service: S, options?: SyncOptions): Extract<NetworkSettings, { service: S }>;
  /** Reads the images on the device and its boot volumes. It needs a driver with tmsh. */
  software(options?: SyncOptions): SoftwareInventory;
}

/** The applications on a device, from `device.workloads`. */
export interface Workloads extends WorkloadDrafts<Draft> {
  /** Reads the state that the device gives for each object of a native document. It changes no run. */
  status<Role extends string>(
    document: WorkloadDocument<Role> | string, options: { placement: Placement<NoInfer<Role>> } & SyncOptions,
  ): readonly ObjectStatus[];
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
  load(options: LoadOptions & SyncOptions): View;
  /** Reads statistics against a loaded view of this device, preserving integer values as bigint. */
  statistics(view: View, kind: string, options?: SyncOptions): Statistics;
  /** A transaction on the device. No I/O. */
  transaction(options?: TransactionOptions): Transaction;
  /** A draft from the stored form of a preview. Qualify reads again. */
  restore(stored: StoredPreview | string): Draft;
  /**
   * Records ownership claims of existing objects, with no change to their fields. All claims are written, or none.
   * @throws `NotFoundError` (`bigip.adopt.absent`), `StaleError` (`bigip.adopt.changed`) or `ConflictError`
   * (`bigip.ownership.other`).
   */
  adopt(keys: Iterable<Key>, options: AdoptOptions & SyncOptions): readonly Claim[];
  /** The claim of each key, or null. It reads the journal only. */
  claims(keys: Iterable<Key>): readonly (Claim | null)[];
  /**
   * Ends the management of objects by their owner, and leaves the objects in place. It reads and writes the journal
   * only.
   * @throws `NotFoundError` (`bigip.ownership.none`) for an object with no claim.
   */
  relinquish(keys: Iterable<Key>, options: RelinquishOptions): readonly Claim[];
}

/** The adaptor of the sync entry. */
export class Adaptor implements Disposable {
  private constructor();
  /**
   * Opens an adaptor for drivers keyed by authority. A list is the order of the drivers of that authority.
   * @throws `UnsupportedError` with the code `bigip.call.async-in-sync` for an async exchange, resolver or credentials
   * function.
   */
  static open(drivers: Drivers, options?: { providers?: Providers | null | undefined } & SyncOptions): Adaptor;
  /** The device of an authority. No I/O. */
  device(authority: string): Device;
  /** Finds a run by its ID, from this or another process. */
  run(id: string, options?: SyncOptions): Run;
  /** Finds the run of a request ID, or null. It compares nothing else, and `tx.findRun()` also compares the change. */
  runForRequest(requestId: string, options?: SyncOptions): Run | null;
  /** Continues each run of the journal that has no final outcome, and gives their statuses. */
  recover(options?: SyncOptions): readonly RunStatus[];
  /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
  close(): void;
  [Symbol.dispose](): void;
}
