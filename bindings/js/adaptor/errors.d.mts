// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The errors of the package: one taxonomy, with one class for each class of error.

import type { DeclaredFailure } from "../driver/declared.mjs";

/** The classes of the taxonomy. `unknown` is a class that this version does not know. */
export type ErrorClass =
  | "invalid" | "unsupported" | "missing-input" | "unauthenticated" | "denied" | "not-found" | "conflict" | "stale"
  | "refused" | "unavailable" | "exhausted" | "deadline" | "cancelled" | "integrity" | "internal" | "unknown";

/** The form of an error. Test it before `class`: an error in doubt keeps the class of its last try. */
export type ErrorKind = "error" | "in-doubt" | "lost-race" | "partial";

/** The advice for a new try. */
export type RetryAdvice = "never" | "refresh" | "after-delay" | "inspect-attempt" | "operator-action";

/** How far a request came. */
export type Delivery = "not-sent" | "maybe-delivered" | "answered";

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
  /** When the try failed, or null. */
  readonly at: Date | null;
  readonly class: ErrorClass;
  readonly delivery: Delivery;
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
  readonly kind: ErrorKind;
  /** The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
  readonly retry: RetryAdvice;
  /** The delay in milliseconds of the advice `after-delay`, or null. */
  readonly retryAfterMs: number | null;
  /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
  readonly delivery: Delivery;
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
  /** The outcome of an operation on a declared application that failed, or null. */
  readonly detail: DeclaredFailure | null;
  /** The run, when a wait stopped after admission, or null. */
  readonly run: RunRef | null;
  /** The one retry question: true only when the class and the delivery permit the same call again. */
  retryable(): boolean;
  /** The fields for a log. A cause that is not an error of the library is not in it. */
  toJSON(): Record<string, unknown>;
}

/** The fields of every error of the library. A class that extends a built-in type has them too. */
export interface BigipErrorFields {
  /** A stable code with a namespace, such as `bigip.preview.changed`. */
  readonly code: string;
  /** The class of the taxonomy. A program handles a class, not a code. */
  readonly class: ErrorClass;
  /** `error`, `in-doubt`, `lost-race` or `partial`. */
  readonly kind: ErrorKind;
  /** The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
  readonly retry: RetryAdvice;
  /** The delay in milliseconds of the advice `after-delay`, or null. */
  readonly retryAfterMs: number | null;
  /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
  readonly delivery: Delivery;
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
  /** The outcome of an operation on a declared application that failed, or null. */
  readonly detail: DeclaredFailure | null;
  /** The run, when a wait stopped after admission, or null. */
  readonly run: RunRef | null;
  retryable(): boolean;
  /** The fields for a log. A cause that is not an error of the library is not in it. */
  toJSON(): Record<string, unknown>;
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
  readonly class: "invalid";
  /** `error`, `in-doubt`, `lost-race` or `partial`. */
  readonly kind: "error";
  /** The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
  readonly retry: RetryAdvice;
  /** The delay in milliseconds of the advice `after-delay`, or null. */
  readonly retryAfterMs: number | null;
  /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
  readonly delivery: Delivery;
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
  /** The outcome of an operation on a declared application that failed, or null. */
  readonly detail: DeclaredFailure | null;
  /** The run, when a wait stopped after admission, or null. */
  readonly run: RunRef | null;
  retryable(): boolean;
  /** The fields for a log. A cause that is not an error of the library is not in it. */
  toJSON(): Record<string, unknown>;
}
/** A value of the request is out of range. It is an `InvalidError` and a `RangeError`. */
export class InvalidRangeError extends RangeError implements BigipErrorFields {
  private constructor();
  /** A stable code with a namespace, such as `bigip.preview.changed`. */
  readonly code: string;
  /** The class of the taxonomy. A program handles a class, not a code. */
  readonly class: "invalid";
  /** `error`, `in-doubt`, `lost-race` or `partial`. */
  readonly kind: "error";
  /** The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
  readonly retry: RetryAdvice;
  /** The delay in milliseconds of the advice `after-delay`, or null. */
  readonly retryAfterMs: number | null;
  /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
  readonly delivery: Delivery;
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
  /** The outcome of an operation on a declared application that failed, or null. */
  readonly detail: DeclaredFailure | null;
  /** The run, when a wait stopped after admission, or null. */
  readonly run: RunRef | null;
  retryable(): boolean;
  /** The fields for a log. A cause that is not an error of the library is not in it. */
  toJSON(): Record<string, unknown>;
}
/** The build, the driver, the carrier or the module cannot do this. */
export class UnsupportedError extends BigipError {
  readonly kind: "error";
  readonly class: "unsupported";
}
/** A secret, a file or a value is not available. */
export class MissingInputError extends BigipError {
  readonly kind: "error";
  readonly class: "missing-input";
}
/** The device refused the credentials, also after one new login. */
export class UnauthenticatedError extends BigipError {
  readonly kind: "error";
  readonly class: "unauthenticated";
}
/** The role or the partition does not permit the operation. */
export class DeniedError extends BigipError {
  readonly kind: "error";
  readonly class: "denied";
}
/** The object, the file or the task does not exist. */
export class NotFoundError extends BigipError {
  readonly kind: "error";
  readonly class: "not-found";
}
/** A property reached a link or a kind that the view did not load. */
export class NotLoadedError extends BigipError {
  readonly kind: "error";
  readonly class: "invalid";
}
/** The object exists, a lock is held, or a fence exists. */
export class ConflictError extends BigipError {
  readonly kind: "error" | "lost-race";
  readonly class: "conflict";
}
/** An attempt of a different run committed the same fence. */
export class LostRaceError extends ConflictError {
  readonly kind: "lost-race";
  /** The attempt that won. */
  readonly winner: string | null;
}
/** The baseline changed after the plan. Read again and plan again. */
export class StaleError extends BigipError {
  readonly kind: "error";
  readonly class: "stale";
}
/** The device examined the change and refused it. */
export class RefusedError extends BigipError {
  readonly kind: "error";
  readonly class: "refused";
  /** The native step that the device refused, or null. */
  readonly step: string | null;
}
/** The device or a service did not answer, after the retries. */
export class UnavailableError extends BigipError {
  readonly kind: "error";
  readonly class: "unavailable";
}
/** A limit of the device or of the caller, after the retries. */
export class ExhaustedError extends BigipError {
  readonly kind: "error";
  readonly class: "exhausted";
}
/** A deadline of the run passed before an effect was possibly delivered. Its name is `TimeoutError`. */
export class DeadlineError extends BigipError {
  readonly kind: "error";
  readonly class: "deadline";
}
/** The caller cancelled. After admission only the wait stopped, and `run` has the handle. Its name is `AbortError`. */
export class CancelledError extends BigipError {
  readonly kind: "error";
  readonly class: "cancelled";
}
/**
 * The limit of a sync wait passed. Only the wait stopped: a run that was admitted continues, and `run` has it. Its
 * name is `TimeoutError`.
 */
export class WaitTimeoutError extends CancelledError {}
/** An effect was possibly applied. Keep `run.id`; `run.outcome()` later. Never send again. */
export class InDoubtError extends BigipError {
  readonly kind: "in-doubt";
  /** The run that holds the attempt. */
  readonly run: RunRef;
  /** An opaque reference to the attempt. */
  readonly attempt: string;
  /** The class, the delivery and the code of the last try. It never changes the type. */
  readonly lastAttempt: { readonly class: ErrorClass; readonly delivery: Delivery; readonly code: string } | null;
  retryable(): false;
}
/** A digest, a readback, an audit or an invariant does not agree. Stop and report. */
export class IntegrityError extends BigipError {
  readonly kind: "error";
  readonly class: "integrity";
}
/** A fault in the library. */
export class InternalError extends BigipError {
  readonly kind: "error";
  readonly class: "internal";
}
/** An error of a class that this version does not know. It is never retryable. */
export class UnknownBigipError extends BigipError {
  readonly kind: "error";
  readonly class: "unknown";
  retryable(): false;
}
/** Some items or participants failed and others succeeded. `errors` has each error. */
export class PartialError extends AggregateError implements BigipErrorFields {
  private constructor();
  /** A stable code with a namespace, such as `bigip.preview.changed`. */
  readonly code: string;
  /** The class of the taxonomy. A program handles a class, not a code. */
  readonly class: ErrorClass;
  /** `error`, `in-doubt`, `lost-race` or `partial`. */
  readonly kind: "partial";
  /** The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
  readonly retry: RetryAdvice;
  /** The delay in milliseconds of the advice `after-delay`, or null. */
  readonly retryAfterMs: number | null;
  /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
  readonly delivery: Delivery;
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
  /** The outcome of an operation on a declared application that failed, or null. */
  readonly detail: DeclaredFailure | null;
  /** The run, when a wait stopped after admission, or null. */
  readonly run: RunRef | null;
  /** Each item or participant with null for a success, or its error. */
  readonly outcomes: ReadonlyArray<readonly [string, AnyBigipError | null]>;
  retryable(): false;
  /** The fields for a log. A cause that is not an error of the library is not in it. */
  toJSON(): Record<string, unknown>;
}

/** True for every error of the library, also from another copy of the package. */
export function isBigipError(value: unknown): value is AnyBigipError;
/**
 * The one retry question. False for anything that is not an error of the library, and for `InDoubtError` and
 * `PartialError`. A retry helper that walks the `cause` chain uses this function.
 */
export function isRetryable(error: unknown): boolean;

/** Every error of the library. Test `kind` first: an error in doubt keeps the `class` of its last try. */
export type AnyBigipError =
  | InDoubtError | PartialError | LostRaceError | (ConflictError & { readonly kind: "error" }) | InvalidError
  | InvalidRangeError | NotLoadedError | UnsupportedError | MissingInputError | UnauthenticatedError | DeniedError
  | NotFoundError | StaleError | RefusedError | UnavailableError | ExhaustedError | DeadlineError | CancelledError
  | IntegrityError | InternalError | UnknownBigipError;
