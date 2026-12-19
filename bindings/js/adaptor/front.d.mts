// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The front door: the types that the main entry and the sync entry share, and the async form of each object that
// does I/O. sync/index.d.mts has the sync form.

import type { RestAnswer, RestRequest } from "../transport/index.mjs";
import type { FoundSecret, SecretLookup, SecretToken } from "../secret/index.mjs";

/** The classes of the taxonomy. A class that this version does not know stays as its text. */
export type ErrorClass =
  | "invalid" | "unsupported" | "missing-input" | "unauthenticated" | "denied" | "not-found" | "conflict" | "stale"
  | "refused" | "unavailable" | "exhausted" | "deadline" | "cancelled" | "integrity" | "internal" | (string & {});

/** The handle of a run in an error. `adaptor.run(ref.id)` finds the run from any process. */
export interface RunRef {
  readonly id: string;
}

/** What the device said. For people and tests only. */
export interface NativeDetail {
  readonly status: number | null;
  readonly messageId: string | null;
  readonly text: string;
}

/** The name of the operation, such as `adaptor.commit`, and the IDs of the call and the attempt. */
export interface OperationRef {
  readonly name: string;
  readonly call: string | null;
  readonly attempt: string | null;
}

/** The device of an error: its authority, the name of the address, the build and the account. */
export interface DeviceRef {
  readonly authority: string;
  readonly address: string | null;
  readonly build: string | null;
  readonly account: string | null;
}

/** One failed try of an exchange. */
export interface AttemptRecord {
  /** Milliseconds since 1970 when the try failed, or null. */
  readonly at: number | null;
  readonly class: ErrorClass;
  readonly delivery: string;
  readonly code: string;
}

/**
 * The base of every error of the library. `instanceof BigipError` is true for each class, also for a class that
 * extends a built-in type, and for an error of another copy of the package.
 */
export class BigipError extends Error {
  protected constructor();
  /** A stable code with a namespace, such as `bigip.preview.changed`. */
  readonly code: string;
  /** The class of the taxonomy. A program handles a class, not a code. */
  readonly class: ErrorClass;
  /** `error`, `in-doubt`, `lost-race` or `partial`. */
  readonly kind: string;
  /** The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
  readonly retry: string;
  /** The delay in seconds of the advice `after-delay`, or null. */
  readonly retryAfter: number | null;
  /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
  readonly delivery: string;
  /** The name of the operation and the IDs of the call and the attempt, or null. */
  readonly operation: OperationRef | null;
  /** The object, the key and the field path, or null. */
  readonly target: unknown;
  /** The device, or null. */
  readonly device: DeviceRef | null;
  /** The layer, the driver and the transport, such as `driver:rest`, or null. */
  readonly source: string | null;
  /** What the device said. */
  readonly native: NativeDetail;
  /** Each failed try of the exchange. */
  readonly attempts: readonly AttemptRecord[];
  /** The run, when a wait stopped after admission, or null. */
  readonly run: RunRef | null;
  /** The one retry question: true only when the class and the delivery permit the same call again. */
  retryable(): boolean;
}

/** The fields of every error of the library. A class that extends a built-in type has them too. */
export interface BigipErrorFields {
  /** A stable code with a namespace, such as `bigip.preview.changed`. */
  readonly code: string;
  /** The class of the taxonomy. A program handles a class, not a code. */
  readonly class: ErrorClass;
  /** `error`, `in-doubt`, `lost-race` or `partial`. */
  readonly kind: string;
  /** The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
  readonly retry: string;
  /** The delay in seconds of the advice `after-delay`, or null. */
  readonly retryAfter: number | null;
  /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
  readonly delivery: string;
  /** The name of the operation and the IDs of the call and the attempt, or null. */
  readonly operation: OperationRef | null;
  /** The object, the key and the field path, or null. */
  readonly target: unknown;
  /** The device, or null. */
  readonly device: DeviceRef | null;
  /** The layer, the driver and the transport, such as `driver:rest`, or null. */
  readonly source: string | null;
  /** What the device said. */
  readonly native: NativeDetail;
  /** Each failed try of the exchange. */
  readonly attempts: readonly AttemptRecord[];
  /** The run, when a wait stopped after admission, or null. */
  readonly run: RunRef | null;
  retryable(): boolean;
}

/**
 * The request is not correct: a field, a value, a path, a plan. It is also a `TypeError`. `instanceof InvalidError`
 * is also true for an `InvalidRangeError`.
 */
export class InvalidError extends TypeError implements BigipErrorFields {
  private constructor();
  /** A stable code with a namespace, such as `bigip.preview.changed`. */
  readonly code: string;
  /** The class of the taxonomy. A program handles a class, not a code. */
  readonly class: ErrorClass;
  /** `error`, `in-doubt`, `lost-race` or `partial`. */
  readonly kind: string;
  /** The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
  readonly retry: string;
  /** The delay in seconds of the advice `after-delay`, or null. */
  readonly retryAfter: number | null;
  /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
  readonly delivery: string;
  /** The name of the operation and the IDs of the call and the attempt, or null. */
  readonly operation: OperationRef | null;
  /** The object, the key and the field path, or null. */
  readonly target: unknown;
  /** The device, or null. */
  readonly device: DeviceRef | null;
  /** The layer, the driver and the transport, such as `driver:rest`, or null. */
  readonly source: string | null;
  /** What the device said. */
  readonly native: NativeDetail;
  /** Each failed try of the exchange. */
  readonly attempts: readonly AttemptRecord[];
  /** The run, when a wait stopped after admission, or null. */
  readonly run: RunRef | null;
  retryable(): boolean;
}
/** A value of the request is out of range. It is an `InvalidError` and a `RangeError`. */
export class InvalidRangeError extends RangeError implements BigipErrorFields {
  private constructor();
  /** A stable code with a namespace, such as `bigip.preview.changed`. */
  readonly code: string;
  /** The class of the taxonomy. A program handles a class, not a code. */
  readonly class: ErrorClass;
  /** `error`, `in-doubt`, `lost-race` or `partial`. */
  readonly kind: string;
  /** The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
  readonly retry: string;
  /** The delay in seconds of the advice `after-delay`, or null. */
  readonly retryAfter: number | null;
  /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
  readonly delivery: string;
  /** The name of the operation and the IDs of the call and the attempt, or null. */
  readonly operation: OperationRef | null;
  /** The object, the key and the field path, or null. */
  readonly target: unknown;
  /** The device, or null. */
  readonly device: DeviceRef | null;
  /** The layer, the driver and the transport, such as `driver:rest`, or null. */
  readonly source: string | null;
  /** What the device said. */
  readonly native: NativeDetail;
  /** Each failed try of the exchange. */
  readonly attempts: readonly AttemptRecord[];
  /** The run, when a wait stopped after admission, or null. */
  readonly run: RunRef | null;
  retryable(): boolean;
}
/** The build, the driver, the carrier or the module cannot do this. */
export class UnsupportedError extends BigipError {}
/** A secret, a file or a value is not available. */
export class MissingInputError extends BigipError {}
/** The device refused the credentials, also after one new login. */
export class UnauthenticatedError extends BigipError {}
/** The role or the partition does not permit the operation. */
export class DeniedError extends BigipError {}
/** The object, the file or the task does not exist. */
export class NotFoundError extends BigipError {}
/** A property reached a link or a kind that the view did not load. */
export class NotLoadedError extends BigipError {}
/** The object exists, a lock is held, or a fence exists. */
export class ConflictError extends BigipError {}
/** An attempt of a different run committed the same fence. */
export class LostRaceError extends ConflictError {
  /** The attempt that won. */
  readonly winner: string | null;
}
/** The baseline changed after the plan. Read again and plan again. */
export class StaleError extends BigipError {}
/** The device examined the change and refused it. */
export class RefusedError extends BigipError {
  /** The native step that the device refused, or null. */
  readonly step: string | null;
}
/** The device or a service did not answer, after the retries. */
export class UnavailableError extends BigipError {}
/** A limit of the device or of the caller, after the retries. */
export class ExhaustedError extends BigipError {}
/** A deadline of the run passed before an effect was possibly delivered. Its name is `TimeoutError`. */
export class DeadlineError extends BigipError {}
/** The caller cancelled. After admission only the wait stopped, and `run` has the handle. Its name is `AbortError`. */
export class CancelledError extends BigipError {}
/**
 * The limit of a sync wait passed. Only the wait stopped: a run that was admitted continues, and `run` has it. Its
 * name is `TimeoutError`.
 */
export class WaitTimeoutError extends CancelledError {}
/** An effect was possibly applied. Keep `run.id`; `run.outcome()` later. Never send again. */
export class InDoubtError extends BigipError {
  /** The run that holds the attempt. */
  readonly run: RunRef;
  /** An opaque reference to the attempt. */
  readonly attempt: string;
  /** The class, the delivery and the code of the last try. It never changes the type. */
  readonly lastAttempt: { readonly class: ErrorClass; readonly delivery: string; readonly code: string } | null;
  retryable(): false;
}
/** A digest, a readback, an audit or an invariant does not agree. Stop and report. */
export class IntegrityError extends BigipError {}
/** A fault in the library. */
export class InternalError extends BigipError {}
/** Some items or participants failed and others succeeded. `errors` has each error. */
export class PartialError extends AggregateError implements BigipErrorFields {
  private constructor();
  /** A stable code with a namespace, such as `bigip.preview.changed`. */
  readonly code: string;
  /** The class of the taxonomy. A program handles a class, not a code. */
  readonly class: ErrorClass;
  /** `error`, `in-doubt`, `lost-race` or `partial`. */
  readonly kind: string;
  /** The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
  readonly retry: string;
  /** The delay in seconds of the advice `after-delay`, or null. */
  readonly retryAfter: number | null;
  /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
  readonly delivery: string;
  /** The name of the operation and the IDs of the call and the attempt, or null. */
  readonly operation: OperationRef | null;
  /** The object, the key and the field path, or null. */
  readonly target: unknown;
  /** The device, or null. */
  readonly device: DeviceRef | null;
  /** The layer, the driver and the transport, such as `driver:rest`, or null. */
  readonly source: string | null;
  /** What the device said. */
  readonly native: NativeDetail;
  /** Each failed try of the exchange. */
  readonly attempts: readonly AttemptRecord[];
  /** The run, when a wait stopped after admission, or null. */
  readonly run: RunRef | null;
  /** Each item or participant with null for a success, or its error. */
  readonly outcomes: ReadonlyArray<readonly [string, BigipError | null]>;
  retryable(): false;
}

/** True for every error of the library, also from another copy of the package. */
export function isBigipError(value: unknown): value is BigipError | InvalidError | InvalidRangeError | PartialError;
/**
 * The one retry question. False for anything that is not an error of the library, and for `InDoubtError` and
 * `PartialError`. A retry helper that walks the `cause` chain uses this function.
 */
export function isRetryable(error: unknown): boolean;

/** The key of an object: its kind in catalogue form, such as `ltm/pool`, and its full name. */
export class Key {
  private constructor();
  /** True for a key that the library made. */
  static isKey(value: unknown): value is Key;
  /** Catalogue kind, such as `ltm/pool`. */
  readonly kind: string;
  /** Full name, such as `/Common/web`. */
  readonly name: string;
  /** True if the other key names the same object. */
  equals(other: unknown): boolean;
  toString(): string;
  toJSON(): { kind: string; name: string };
}

/** A value of a field in a view or a preview. A 64-bit integer is an exact `bigint`. */
export type Value =
  | { readonly type: "text" | "address" | "endpoint"; readonly value: string }
  | { readonly type: "integer"; readonly value: bigint }
  | { readonly type: "flag"; readonly value: boolean }
  | { readonly type: "list"; readonly items: readonly Value[]; readonly text: string | null };

/** One field of an observed object. Test `state` first: only a known field has a value. */
export type Field =
  | { readonly name: string; readonly state: "known"; readonly value: Value }
  | { readonly name: string; readonly state: "null" | "unset" | "unread" }
  | { readonly name: string; readonly state: "opaque"; readonly text: string | null };

/** A value of the program for an edit: a scalar, a list of scalars, or a value from a view. */
export type Scalar = string | number | bigint | boolean;
export type FieldInput = Scalar | readonly Scalar[] | Value;

/** A value that another resource gives later, for `tx.converge`. Qualify refuses until a later edit gives it. */
export class Pending {
  constructor(source: string);
  readonly source: string;
}

/** The facts about one object from one source. It never changes, and access does no I/O. */
export class ObservedObject {
  private constructor();
  readonly key: Key;
  /** Source of the facts, such as `rest` or `archive`. */
  readonly source: string;
  readonly presence: "present" | "absent" | "unknown";
  /** Revision of the object, or null. */
  readonly revision: bigint | null;
  /** Each field that the source gave, by catalogue name. */
  readonly fields: ReadonlyMap<string, Field>;
  /** Parts, such as the members of a pool, by name. */
  readonly parts: ReadonlyMap<string, ObservedObject>;
  /**
   * The driver of each field that another driver of the device gave, because the driver of `source` does not give
   * it.
   */
  readonly sources: ReadonlyMap<string, string>;
  /**
   * Each field that another driver gives with a different value: the driver and its value. The field keeps the value
   * of the first driver.
   */
  readonly differences: ReadonlyMap<string, readonly SourceValue[]>;
  /** A field by catalogue name. A field that the source did not give is `unread`. */
  field(name: string): Field;
  /** The driver that gave a field: `source`, or another driver of the device. */
  sourceOf(name: string): string;
}

/** The value of a field from one driver of a device. */
export interface SourceValue {
  /** The driver, such as `rest` or `tmsh`. */
  readonly source: string;
  readonly field: Field;
}

/** One field that two drivers of a device give with different values. */
export interface SourceDifference {
  /** The object or the part. */
  readonly key: Key;
  /** The catalogue name of the field. */
  readonly field: string;
  /** The value that the view keeps, or null. */
  readonly kept: Field | null;
  /** The driver of the kept value: the first driver in the order of the profile. */
  readonly source: string;
  /** The value of each other driver. */
  readonly others: readonly SourceValue[];
}

/**
 * A loaded view. It never changes, and access does no I/O. Iteration gives each object in key order. A view from a
 * load also keeps the native view, for the `expected` of `device.adopt`.
 */
export class View implements Iterable<ObservedObject> {
  private constructor();
  readonly authority: string;
  readonly size: number;
  get(key: Key): ObservedObject | undefined;
  has(key: Key): boolean;
  keys(): Key[];
  values(): ObservedObject[];
  [Symbol.iterator](): Iterator<ObservedObject>;
  /**
   * Each field that two drivers of the device give with different values, in key order, the parts after their
   * object.
   */
  differences(): readonly SourceDifference[];
}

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
  managed?: FieldPath;
  /** View of the review, from `device.load`. A change since it gives `bigip.adopt.changed`. */
  expected?: View | null;
}

/** Options of a new transaction. */
export interface TransactionOptions {
  /** Request ID. A second submit with it finds the same run. */
  requestId?: string | null;
  /** Owner. A claim of another owner is a blocker. Without one, only unclaimed objects change. */
  owner?: string | null;
}

/** One change of a preview. */
export interface Change {
  readonly kind: string;
  readonly name: string;
  readonly path: readonly string[];
  /** Such as `managed_change`, `pending` or `no_change`. */
  readonly classification: string;
  readonly before: Value | null;
  /** The edit: `set`, `clear`, `pending`, `secret` and others. */
  readonly operation: string;
  /** The value of the edit, or null. A secret has no value here. */
  readonly value: Value | null;
}

/** A step of the plan that has no inverse. */
export interface IrreversibleStep {
  /** `bigip.preview.irreversible`. */
  readonly code: string;
  /** The object of the step, or null. */
  readonly target: string | null;
  /** Why the step has no inverse. */
  readonly reason: string;
}

/** An owner that traffic uses and that changes in place, before the switch. */
export interface InPlaceOwner {
  /** The owner, such as an access profile. */
  readonly target: string | null;
  /** What the change does to traffic. */
  readonly reason: string;
}

/** A group of an ordered plan: the keys that one driver changes in its own native transaction. */
export interface OrderedGroup {
  /** The driver, such as `rest` or `tmsh`. */
  readonly driver: string;
  readonly keys: readonly Key[];
}

/** A preview: the changes, the units and the blockers. It never changes. */
export class Preview {
  private constructor();
  /** Digest that a stored preview and an approval name. */
  readonly digest: string;
  /** True when nothing blocks the change. */
  readonly ready: boolean;
  readonly changes: readonly Change[];
  readonly blockers: readonly BigipError[];
  /** Each step that has no inverse. A commit refuses it until `tx.acceptIrreversible()`. */
  readonly irreversible: readonly IrreversibleStep[];
  /** Each owner that changes in place, after `tx.activation(key, "in-place")`. */
  readonly inPlace: readonly InPlaceOwner[];
  /**
   * The ordered groups: empty when one driver carries the whole change as one switch. A commit refuses groups until
   * `tx.acceptOrdered()`.
   */
  readonly groups: readonly OrderedGroup[];
  readonly units: readonly unknown[];
  readonly requirements: readonly unknown[];
  /** The whole preview, as the library gives it. */
  toJSON(): Record<string, unknown>;
}

/** The status of a run, from the journal. */
export interface RunStatus {
  readonly id: string;
  /** Such as `admitted`, `prepared`, `committed`, `stopped`, `satisfied` or `in-doubt`. */
  readonly state: string;
  readonly attempts: number;
}

/** The stored form of a preview, as JSON with no secret. */
export type StoredPreview = Record<string, unknown>;

/** The answer of a `FixtureDevice` to a request that the library gave. */
export interface FixtureAnswer {
  readonly answered: true;
}

/** A device in memory with one pool, for tests. It never gives a secret back. */
export class FixtureDevice {
  private constructor();
  /** A device with one pool. `members` are `[name, ratio]`. */
  static withPool(pool: string, members: Iterable<readonly [string, number | bigint]>): FixtureDevice;
  /** A copy that verifies its transport, so that it carries secrets. */
  verified(): FixtureDevice;
  addMonitor(name: string, interval: number | bigint): boolean;
  /** The ratio of a member, or null. */
  ratio(pool: string, member: string): bigint | null;
  /** True once a monitor has a password. */
  hasPassword(monitor: string): boolean;
  /**
   * Adds an access profile, applied, with a policy of two items: `<profile>_ent` with the caption `Start`, and
   * `<profile>_end` with `Allow`. A change of an item is an apply cycle, so with another change it makes a switch.
   */
  addPortal(profile: string): boolean;
  /** Adds a virtual server that uses the profile, so traffic uses it. */
  serve(virtualServer: string, profile: string): boolean;
  /** Number of profiles of a virtual server. */
  virtualProfiles(virtualServer: string): number;
  /** Number of lock and token data groups on the device. */
  readonly locks: number;
  readonly commits: number;
  /** Number of requests that were not a GET. */
  readonly writes: number;
  /** Answers a request that the library gave to your driver. Return the result from `send`. */
  send(request: RestRequest): FixtureAnswer;
}

/** What a driver of the main entry gives. A sync or an async function is correct. */
export type DriverAnswer = Response | RestAnswer | FixtureAnswer;

/** A driver of the main entry: `send` can return a Promise. */
export interface RestDriverLike {
  send(request: RestRequest): DriverAnswer | PromiseLike<DriverAnswer>;
  /** True if `send` verifies the certificate of the appliance. Only then does the library send a secret through it. */
  readonly verifiesTls?: boolean;
}

/** A resolver of the main entry: sync or async. */
export type ResolverLike =
  | { resolve(lookup: SecretLookup): FoundSecret | PromiseLike<FoundSecret> }
  | ((lookup: SecretLookup) => FoundSecret | PromiseLike<FoundSecret>);

/** How the adaptor reaches one device. */
export class Profile {
  private constructor();
  /**
   * iControl REST through a driver: a `FixtureDevice`, a `CustomRestDriver`, an object with `send(request)` and
   * `verifiesTls`, or a function that sends one request.
   */
  static rest(
    driver: FixtureDevice | RestDriverLike | ((request: RestRequest) => DriverAnswer | PromiseLike<DriverAnswer>),
  ): Profile;
  /** tmsh of a `FixtureDevice`, for tests. */
  static tmsh(fixture: FixtureDevice): Profile;
  /**
   * One device through more than one driver, in this order. A read uses the next driver only when the one before it
   * did not send. A write goes through the first driver that carries the whole change; when none does, it runs as
   * ordered groups, which need `tx.acceptOrdered()`. The parts are REST or tmsh only: an archive gives
   * `bigip.profile.drivers`.
   */
  static ordered(parts: Iterable<Profile>): Profile;
  /** An archive (UCS or SCF) from bytes. It is read-only. */
  static archive(name: string, content: Uint8Array): Profile;
}

/** The providers of an adaptor: the journal and the resolver of secrets. */
export class Providers {
  private constructor();
  /** A journal in memory, which ends with the process. */
  static inMemory(): Providers;
  /** A durable journal in a directory. */
  static journal(directory: string): Providers;
  /** The same providers with a resolver of secrets. The driver calls it just before the send. */
  secrets(resolver: ResolverLike): Providers;
}

/**
 * The options of each async call. An abort rejects the promise with `signal.reason` at once. Before the admission, it
 * also ends the request: nothing is sent, and there is no run. After the admission, it stops only the wait.
 */
export interface WaitOptions {
  signal?: AbortSignal;
}

/** A durable run. `adaptor.run(id)` finds it from another process. */
export class Run {
  private constructor();
  readonly id: string;
  /** The status. It reads only the journal. */
  status(options?: WaitOptions): Promise<RunStatus>;
  /** Continues the run until it has an outcome or is in doubt. An abort ends the wait only. */
  outcome(options?: WaitOptions): Promise<Outcome>;
  /** Asks the core to stop the run at the next safe point. */
  stop(options?: WaitOptions): Promise<RunStatus>;
}

/**
 * A transaction that ran each step before its switch, and holds its locks. The handle renews the locks until
 * `commit`, `stop`, `close` or the hold limit. A commit or a stop uses the handle up. A second use gives
 * `bigip.prepare.done`, a `ConflictError`. `await using` closes it.
 */
export class Prepared implements AsyncDisposable {
  private constructor();
  /** The run. Its state is `prepared` until a commit or a stop. */
  readonly run: Run;
  /** The qualified preview that the run prepared. */
  readonly preview: Preview;
  /** Sends the switch, then waits for the outcome. An abort ends the wait only. */
  commit(options?: WaitOptions): Promise<Outcome>;
  /** Aborts before the switch and gives up the locks. */
  stop(options?: WaitOptions): Promise<RunStatus>;
  /** Frees the handle. Without a commit or a stop, the locks expire, and the hold limit aborts the run. */
  close(): Promise<void>;
  [Symbol.asyncDispose](): Promise<void>;
}

/** The outcome of a run. */
export class Outcome {
  private constructor();
  /** True when the run committed. False when the device already had the values. */
  readonly committed: boolean;
  /** Attempt that committed, or null. */
  readonly attempt: string | null;
  readonly run: Run | null;
  /** Accepts the steps of the revert that have no inverse. Without this, `revert` refuses them. */
  acceptIrreversible(): void;
  /** Refuses every step of the revert that has no inverse, also after an accept. */
  forbidIrreversible(): void;
  /** Accepts a revert that runs as ordered groups. */
  acceptOrdered(): void;
  /** A new transaction that restores the values before the run, and its outcome. */
  revert(options?: WaitOptions): Promise<Outcome>;
}

/** A path of a field, such as `["members", "/Common/web1:80", "ratio"]`. */
export type FieldPath = string | readonly string[];

/** A transaction: a draft bound to a device and its journal. `await using` discards a draft without a submit. */
export class Transaction implements AsyncDisposable {
  private constructor();
  /** The request ID. A second submit with it finds the same run. */
  readonly requestId: string;
  /** The run, from admission, or null before it. No I/O. */
  readonly run: Run | null;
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
  /**
   * Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes into effect. With
   * `in-place` the store and the apply run before the switch, and `preview().inPlace` lists the owner. No I/O.
   */
  activation(key: Key, mode: "copy" | "in-place"): void;
  /**
   * Makes each managed field have its desired value. A managed field with no desired value is cleared, and a field
   * that is not managed does not change. Without `managed`, the fields given are managed.
   */
  converge(key: Key, desired: Readonly<Record<string, FieldInput | Pending | null>>,
    options?: { managed?: readonly string[] | null }): void;
  /** Sets a field for a secret to a token. Only the driver gets the value, from the resolver of the providers. */
  secret(key: Key, path: FieldPath, token: SecretToken): void;
  /** The stored form of the preview, with no secret. `device.restore(stored)` gives the transaction again. */
  stored(): StoredPreview;
  /** The pure preview. It does no I/O. */
  preview(): Preview;
  /** Every reason why the end result of the edits is not valid. Pure. */
  check(): readonly BigipError[];
  /**
   * Accepts the steps that have no inverse, which `preview().irreversible` lists. Without this, `submit` and `commit`
   * refuse them with `bigip.qualify.irreversible`. No I/O.
   */
  acceptIrreversible(): void;
  /** Refuses every step that has no inverse, also after an accept, with `bigip.call.irreversible`. No I/O. */
  forbidIrreversible(): void;
  /**
   * Accepts an ordered plan: a change that no single driver carries runs as the groups that `preview().groups` lists,
   * each in its own native transaction. Without this, `submit`, `commit` and `prepare` refuse it with
   * `bigip.plan.ordered`. No I/O.
   */
  acceptOrdered(): void;
  /** Reads the baseline of each object that the edits name. */
  load(options?: WaitOptions): Promise<void>;
  /** Reads the footprint again and checks it. No effect. */
  qualify(options?: WaitOptions): Promise<Preview>;
  /** Qualifies, admits with the request ID, and gives the run without a wait. */
  submit(options?: WaitOptions): Promise<Run>;
  /** Submits, then waits for the outcome. An abort ends the wait; the run continues in `tx.run`. */
  commit(options?: WaitOptions): Promise<Outcome>;
  /**
   * Locks, runs each step before the switch, and stops before it. The `Prepared` renews the locks until its commit,
   * its stop, its close or the hold limit.
   */
  prepare(options?: WaitOptions): Promise<Prepared>;
  /** Sets how long a prepared transaction waits for the program before it aborts, in seconds. No I/O. */
  setHoldLimit(seconds: number | bigint): void;
  /** Discards a draft without a submit. After a submit, the run continues. */
  close(): Promise<void>;
  [Symbol.asyncDispose](): Promise<void>;
}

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

/** Profiles keyed by authority. */
export type Profiles = Readonly<Record<string, Profile>> | ReadonlyMap<string, Profile>;
