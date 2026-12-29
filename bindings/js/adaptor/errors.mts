// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The errors of the package: one taxonomy, with one class for each class of error.

import type { DeclaredFailure } from "../driver/declared.mjs";

const brand = Symbol.for("bigip-control.error");
const invalidBrand = Symbol.for("bigip-control.invalid");
const recordKey = Symbol("record");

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

/**
 * The identifier of an admitted run carried by an error. Pass `id` to `adaptor.run()`
 * on an adaptor with the same journal. Use a durable journal to reopen it from another process.
 */
export interface RunRef {
  readonly id: string;
}

/** What the device said. For people and tests only. */
export interface NativeDetail {
  readonly status: number | null;
  readonly messageId: string | null;
  readonly text: string;
  /** The name of the network error of this host, such as `ECONNREFUSED`, or null. `cause` has it as its `code`. */
  readonly osError: string | null;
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

/** The fields of one error, as this module makes them from a record of the library. */
interface ErrorRecord extends Omit<BigipErrorFields, "retryable" | "toJSON"> {
  readonly message: string;
  readonly retryable: boolean;
  readonly step: string | null;
  readonly attempt: string | null;
  readonly winner: string | null;
  readonly lastAttempt: LastAttempt | null;
  readonly outcomes: ReadonlyArray<readonly [string, AnyBigipError | null]>;
  /** The record of the error of the layer below. */
  readonly cause: NativeError | null;
}

/** The last attempt of a change that is in doubt. */
export type LastAttempt = { readonly class: ErrorClass; readonly delivery: Delivery; readonly code: string };

/** An error of the native module or of the binding protocol. `record` has the whole record, or its JSON text. */
export type NativeError = Readonly<Record<string, unknown>>;

/** What a function of the program threw during a call, and the code that the library gives that failure. */
export interface ProgramFailure {
  readonly code: string;
  readonly error: unknown;
}

type Holder = { readonly [recordKey]: ErrorRecord };

/** Keeps the record of an error. `console.log` shows the `code`. */
function hold(error: Error, record: ErrorRecord): void {
  Object.defineProperty(error, recordKey, { value: record });
  Object.defineProperty(error, brand, { value: true });
  Object.defineProperty(error, "code", { value: record.code, enumerable: true });
}

const fieldNames = ["class", "kind", "retry", "delivery", "retryAfterMs", "operation", "target", "device", "source",
  "attempts", "native", "detail", "run"] as const;

/** Gives a class the fields of the record, and its name. */
function define(Type: Function, name: string, extra: readonly (keyof ErrorRecord)[] = [], base = false): void {
  for (const field of [...base ? fieldNames : [], ...extra]) {
    Object.defineProperty(Type.prototype, field, {
      configurable: true, get(this: Holder) { return this[recordKey][field]; },
    });
  }
  Object.defineProperty(Type.prototype, "name", { value: name, configurable: true });
}

function toJSON(error: Error & Holder): Record<string, unknown> {
  const { cause: _, outcomes, ...fields } = error[recordKey];
  return {
    name: error.name, ...fields, retryable: isRetryable(error),
    ...(outcomes.length === 0 ? {} : { outcomes }),
    ...(isBigipError(error.cause) ? { cause: error.cause } : {}),
  };
}

const hasBrand = (value: unknown, symbol: symbol): boolean =>
  value !== null && typeof value === "object" && (value as Record<symbol, unknown>)[symbol] === true;

export interface BigipError extends BigipErrorFields {}
/**
 * The base of the library's structured errors. `instanceof BigipError` also
 * recognises library errors that extend a built-in type or come from another
 * copy of this package. Read `kind`, `code` and `delivery` before choosing
 * what to do next.
 *
 * The typed browser helpers raise structured JavaScript errors. Native Wasm
 * fixture classes throw JSON strings. To recover a fixture run, keep its
 * original adaptor and Wasm instance. Another adaptor has its own in-memory
 * journal even when it shares the fixture. A fresh Wasm instance cannot
 * access the original journal.
 *
 * [Interpret a Node.js error](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/javascript/checked-execution.html#interpret-a-refused-or-uncertain-result) ·
 * [Narrow a TypeScript error](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/typescript/checked-execution.html#narrow-a-checked-result) ·
 * [Read a browser fixture error record](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/checked-execution.html#read-the-error-record)
 */
export class BigipError extends Error {
  protected constructor(record: ErrorRecord, options?: ErrorOptions) {
    super(record.message, options);
    hold(this, record);
  }

  /** @internal */
  static override [Symbol.hasInstance](value: unknown): boolean {
    return this === BigipError ? hasBrand(value, brand) : Function.prototype[Symbol.hasInstance].call(this, value);
  }

  retryable(): boolean { return (this as unknown as Holder)[recordKey].retryable; }
  toJSON(): Record<string, unknown> { return toJSON(this as unknown as Error & Holder); }
}

export interface InvalidError extends BigipErrorFields {
  readonly kind: "error";
  readonly class: "invalid";
}
/**
 * The request is not correct: a field, a value, a path, a plan. It is also a `TypeError`. `instanceof InvalidError`
 * is also true for an `InvalidRangeError`.
 */
export class InvalidError extends TypeError {
  private constructor(record: ErrorRecord, options?: ErrorOptions) {
    super(record.message, options);
    hold(this, record);
    Object.defineProperty(this, invalidBrand, { value: true });
  }

  /** @internal */
  static override [Symbol.hasInstance](value: unknown): boolean {
    return this === InvalidError ? hasBrand(value, invalidBrand) : Function.prototype[Symbol.hasInstance].call(this, value);
  }

  retryable(): boolean { return (this as unknown as Holder)[recordKey].retryable; }
  toJSON(): Record<string, unknown> { return toJSON(this as unknown as Error & Holder); }
}
export interface InvalidRangeError extends BigipErrorFields {
  readonly kind: "error";
  readonly class: "invalid";
}
/** A value of the request is out of range. It is an `InvalidError` and a `RangeError`. */
export class InvalidRangeError extends RangeError {
  private constructor(record: ErrorRecord, options?: ErrorOptions) {
    super(record.message, options);
    hold(this, record);
    Object.defineProperty(this, invalidBrand, { value: true });
  }

  retryable(): boolean { return (this as unknown as Holder)[recordKey].retryable; }
  toJSON(): Record<string, unknown> { return toJSON(this as unknown as Error & Holder); }
}
export interface UnsupportedError {
  readonly kind: "error";
  readonly class: "unsupported";
}
/** The build, the driver, the carrier or the module cannot do this. */
export class UnsupportedError extends BigipError {
}
export interface MissingInputError {
  readonly kind: "error";
  readonly class: "missing-input";
}
/** A secret, a file or a value is not available. */
export class MissingInputError extends BigipError {
}
export interface UnauthenticatedError {
  readonly kind: "error";
  readonly class: "unauthenticated";
}
/** The device refused the credentials, also after one new login. */
export class UnauthenticatedError extends BigipError {
}
export interface DeniedError {
  readonly kind: "error";
  readonly class: "denied";
}
/** The role or the partition does not permit the operation. */
export class DeniedError extends BigipError {
}
export interface NotFoundError {
  readonly kind: "error";
  readonly class: "not-found";
}
/** The object, the file or the task does not exist. */
export class NotFoundError extends BigipError {
}
export interface NotLoadedError {
  readonly kind: "error";
  readonly class: "invalid";
}
/** A property reached a link or a kind that the view did not load. */
export class NotLoadedError extends BigipError {
}
export interface ConflictError {
  readonly kind: "error" | "lost-race";
  readonly class: "conflict";
}
/** The object exists, a lock is held, or a fence exists. */
export class ConflictError extends BigipError {
}
export interface LostRaceError {
  readonly kind: "lost-race";
  /** The attempt that won. */
  readonly winner: string | null;
}
/** An attempt of a different run committed the same fence. */
export class LostRaceError extends ConflictError {
}
export interface StaleError {
  readonly kind: "error";
  readonly class: "stale";
}
/** The baseline changed after the plan. Read again and plan again. */
export class StaleError extends BigipError {
}
export interface RefusedError {
  readonly kind: "error";
  readonly class: "refused";
  /** The native step that the device refused, or null. */
  readonly step: string | null;
}
/** The device examined the change and refused it. */
export class RefusedError extends BigipError {
}
export interface UnavailableError {
  readonly kind: "error";
  readonly class: "unavailable";
}
/** The device or a service did not answer, after the retries. */
export class UnavailableError extends BigipError {
}
export interface ExhaustedError {
  readonly kind: "error";
  readonly class: "exhausted";
}
/** A limit of the device or of the caller, after the retries. */
export class ExhaustedError extends BigipError {
}
export interface DeadlineError {
  readonly kind: "error";
  readonly class: "deadline";
}
/** A deadline of the run passed before an effect was possibly delivered. Its name is `TimeoutError`. */
export class DeadlineError extends BigipError {
}
export interface CancelledError {
  readonly kind: "error";
  readonly class: "cancelled";
}
/** The caller cancelled. After admission only the wait stopped, and `run` has the handle. Its name is `AbortError`. */
export class CancelledError extends BigipError {
}
/**
 * The limit of a sync wait passed. Only the wait stopped: a run that was admitted continues, and `run` has it. Its
 * name is `TimeoutError`.
 */
export class WaitTimeoutError extends CancelledError {}
export interface InDoubtError {
  readonly kind: "in-doubt";
  /** The run that holds the attempt. */
  readonly run: RunRef;
  /** An opaque reference to the attempt. */
  readonly attempt: string;
  /** The class, the delivery and the code of the last try. It never changes the type. */
  readonly lastAttempt: LastAttempt | null;
}
/**
 * A change may have taken effect. The `run` field contains its identifier.
 * Await `adaptor.run(error.run.id)` with the same journal. Inspect the returned
 * run with `status()`, then use `outcome()` to resolve the existing attempt.
 * Keep the original operation and its run ID for recovery.
 *
 * [Reopen the run after a lost reply](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/javascript/checked-execution.html#recover-the-same-run) ·
 * [Narrow a caught error and resolve the run](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/typescript/checked-execution.html#narrow-a-checked-result) ·
 * [Restart with a saved run](https://bitwisecook.github.io/bigip-control-rs/docs/design/async-calls.html#recovering-an-admitted-run)
 */
export class InDoubtError extends BigipError {
  override retryable(): false { return false; }
}
export interface IntegrityError {
  readonly kind: "error";
  readonly class: "integrity";
}
/** A digest, a readback, an audit or an invariant does not agree. Stop and report. */
export class IntegrityError extends BigipError {
}
export interface InternalError {
  readonly kind: "error";
  readonly class: "internal";
}
/** A fault in the library. */
export class InternalError extends BigipError {
}
export interface UnknownBigipError {
  readonly kind: "error";
  readonly class: "unknown";
}
/** An error of a class that this version does not know. It is never retryable. */
export class UnknownBigipError extends BigipError {
  override retryable(): false { return false; }
}
export interface PartialError extends BigipErrorFields {
  readonly kind: "partial";
  /** Each item or participant with null for a success, or its error. */
  readonly outcomes: ReadonlyArray<readonly [string, AnyBigipError | null]>;
}
/** Some items or participants failed and others succeeded. `errors` has each error. */
export class PartialError extends AggregateError {
  private constructor(record: ErrorRecord, options?: ErrorOptions) {
    super(record.outcomes.flatMap(([, error]) => error ?? []), record.message, options);
    hold(this, record);
  }

  retryable(): false { return false; }
  toJSON(): Record<string, unknown> { return toJSON(this as unknown as Error & Holder); }
}

for (const [Type, name] of [
  [BigipError, "BigipError"], [InvalidError, "InvalidError"], [InvalidRangeError, "InvalidRangeError"],
] as const) define(Type, name, [], true);
define(PartialError, "PartialError", ["outcomes"], true);
define(LostRaceError, "LostRaceError", ["winner"]);
define(RefusedError, "RefusedError", ["step"]);
define(InDoubtError, "InDoubtError", ["attempt", "lastAttempt"]);
for (const [Type, name] of Object.entries({
  UnsupportedError, MissingInputError, UnauthenticatedError, DeniedError, NotFoundError, NotLoadedError, ConflictError,
  StaleError, UnavailableError, ExhaustedError, IntegrityError, InternalError, UnknownBigipError,
}).map(([name, Type]) => [Type, name] as const)) define(Type, name);
// The names of the platform, so that a test of `error.name` also finds these.
define(CancelledError, "AbortError");
define(DeadlineError, "TimeoutError");
define(WaitTimeoutError, "TimeoutError");

const types: Readonly<Record<ErrorClass, Function>> = {
  invalid: InvalidError, unsupported: UnsupportedError, "missing-input": MissingInputError,
  unauthenticated: UnauthenticatedError, denied: DeniedError, "not-found": NotFoundError, conflict: ConflictError,
  stale: StaleError, refused: RefusedError, unavailable: UnavailableError, exhausted: ExhaustedError,
  deadline: DeadlineError, cancelled: CancelledError, integrity: IntegrityError, internal: InternalError,
  unknown: UnknownBigipError,
};

const deliveries: ReadonlySet<unknown> = new Set(["not-sent", "maybe-delivered", "answered"]);
const advices: ReadonlySet<unknown> = new Set(["never", "refresh", "after-delay", "inspect-attempt", "operator-action"]);
const kinds: ReadonlySet<unknown> = new Set(["error", "in-doubt", "lost-race", "partial"]);

const recordIn = (value: unknown): NativeError =>
  value !== null && typeof value === "object" ? value as NativeError : {};
const textOrNull = (value: unknown): string | null => (typeof value === "string" ? value : null);
const classOf = (value: unknown): ErrorClass =>
  (typeof value === "string" && Object.hasOwn(types, value) ? value as ErrorClass : "unknown");
/** Only a record with no delivery was not sent. A word that this version does not know can be a sent request. */
const deliveryOf = (value: unknown): Delivery =>
  (deliveries.has(value ?? "not-sent") ? (value ?? "not-sent") as Delivery : "maybe-delivered");
const tryOf = (value: NativeError): LastAttempt => ({
  class: classOf(value.class), delivery: deliveryOf(value.delivery), code: String(value.code ?? ""),
});

/** The parsed record of the fields of the native module, or the record itself. */
function detailOf(fields: NativeError): NativeError {
  if (typeof fields.record !== "string") return recordIn(fields.record);
  try {
    return recordIn(JSON.parse(fields.record));
  } catch {
    return {};
  }
}

function operationOf(name: unknown, detail: unknown): OperationRef | null {
  const given = recordIn(detail);
  const text = textOrNull(name) ?? textOrNull(given.name);
  if (text === null) return null;
  return Object.freeze({ name: text, call: textOrNull(given.call), attempt: textOrNull(given.attempt) });
}

function deviceOf(authority: unknown, detail: unknown): DeviceRef | null {
  const given = recordIn(detail);
  const text = textOrNull(authority) ?? textOrNull(given.authority);
  if (text === null) return null;
  return Object.freeze({
    authority: text, address: textOrNull(given.address), build: textOrNull(given.build),
    account: textOrNull(given.account),
  });
}

function attemptsOf(list: unknown): readonly AttemptRecord[] {
  return Object.freeze((Array.isArray(list) ? list : []).map(recordIn).map(item => Object.freeze({
    at: typeof item.at === "number" ? new Date(item.at) : null, ...tryOf(item),
  })));
}

function frozenCopy(value: unknown): unknown {
  if (value === null || typeof value !== "object") return value ?? null;
  if (Array.isArray(value)) return Object.freeze(value.map(frozenCopy));
  return Object.freeze(Object.fromEntries(Object.entries(value).map(([name, item]) => [name, frozenCopy(item)])));
}

/** The record of the library, with the names of JavaScript. */
function recordOf(fields: NativeError): ErrorRecord {
  const detail = detailOf(fields);
  const native = recordIn(detail.native);
  const retry = recordIn(detail.retry);
  const seconds = fields.retryAfter ?? retry.seconds;
  const kind = fields.kind ?? detail.kind ?? "error";
  const known = kinds.has(kind);
  const advice = textOrNull(fields.retry) ?? textOrNull(retry.advice) ?? textOrNull(detail.retry);
  const run = textOrNull(fields.run) ?? textOrNull(detail.run);
  const outcomes = (Array.isArray(detail.outcomes) ? detail.outcomes : []) as [string, NativeError | null][];
  return Object.freeze({
    kind: known ? kind as ErrorKind : "error",
    code: String(fields.code ?? detail.code ?? ""),
    class: known ? classOf(fields.class ?? detail.class) : "unknown",
    message: String(fields.message ?? detail.message ?? ""),
    retry: advices.has(advice) ? advice as RetryAdvice : "never",
    retryAfterMs: typeof seconds === "number" && seconds > 0 ? seconds * 1000 : null,
    delivery: deliveryOf(fields.delivery ?? detail.delivery),
    retryable: (fields.retryable ?? detail.retryable) === true,
    operation: operationOf(fields.operation, detail.operation),
    target: detail.target ?? null,
    device: deviceOf(fields.device, detail.device),
    source: textOrNull(fields.source) ?? textOrNull(detail.source),
    step: textOrNull(fields.step) ?? textOrNull(detail.step),
    native: Object.freeze({
      status: (fields.nativeStatus ?? native.status ?? null) as number | null,
      messageId: textOrNull(native.message_id),
      text: textOrNull(native.text) ?? "",
      osError: textOrNull(native.os_error),
    }),
    attempts: attemptsOf(detail.attempts),
    run: run === null ? null : Object.freeze({ id: run }),
    attempt: textOrNull(fields.attempt) ?? textOrNull(detail.attempt),
    winner: textOrNull(fields.winner) ?? textOrNull(detail.winner),
    lastAttempt: detail.last_attempt ? Object.freeze(tryOf(recordIn(detail.last_attempt))) : null,
    detail: frozenCopy(detail.detail) as DeclaredFailure | null,
    outcomes: Object.freeze(outcomes.map(([name, error]) =>
      Object.freeze([name, error ? makeError({ record: error }) : null] as const))),
    cause: fields.cause ? recordIn(fields.cause) : detail.cause ? { record: detail.cause } : null,
  });
}

/** The error that Node.js gives for the same failure, for a program that reads `error.cause.code`, as with `fetch`. */
function networkError(code: string, device: DeviceRef | null): Error & { readonly code: string } {
  return Object.assign(new Error(device === null ? code : `${code} ${device.authority}`), { code });
}

// The codes of the class `invalid` for a value out of range: native-types.md gives `RangeError` for a value that
// does not fit, and errors.md gives it for a value out of range. The class stays `invalid`.
const rangeCodes = new Set(["bigip.call.range", "bigip.view.not-recognised", "bigip.protocol.too-large", "bigip.file.limit"]);

/**
 * Makes the error of one record of the library. A kind or a class that this version does not know gives an
 * `UnknownBigipError`. The cause of the record is the native `cause`, unless `options` gives one. `failure` is what a
 * function of the program threw during the call. It is the cause of the error with that code.
 */
export function makeError(fields: NativeError, options?: ErrorOptions, failure?: ProgramFailure | null): AnyBigipError {
  const record = recordOf(fields);
  if (options?.cause === undefined) {
    if (record.cause !== null) options = { ...options, cause: makeError(record.cause, undefined, failure) };
    else if (failure && [record.code, record.lastAttempt?.code].includes(failure.code)) {
      options = { ...options, cause: failure.error };
    } else if (record.native.osError !== null) {
      options = { ...options, cause: networkError(record.native.osError, record.device) };
    }
  }
  return errorOf(record, options);
}

function typeOf(record: ErrorRecord): Function {
  switch (record.kind) {
    case "in-doubt": return InDoubtError;
    case "partial": return PartialError;
    case "lost-race": return LostRaceError;
    default:
  }
  if (record.code === "bigip.view.not-loaded") return NotLoadedError;
  if (record.code === "bigip.wait.timeout") return WaitTimeoutError;
  if (record.class === "invalid" && rangeCodes.has(record.code)) return InvalidRangeError;
  return types[record.class];
}

const errorOf = (record: ErrorRecord, options?: ErrorOptions): AnyBigipError =>
  Reflect.construct(typeOf(record), [record, options]);

/** An error that the package makes itself, such as a refusal before a call starts. */
export function localError(className: ErrorClass, code: string, message: string): AnyBigipError {
  return makeError({ kind: "error", class: className, code, message, retry: "never", delivery: "not-sent" });
}

/** An argument of the wrong type or form: an `InvalidError`, which is a `TypeError`. */
export const argumentError = (message: string): AnyBigipError => localError("invalid", "bigip.call.argument", message);

/** An argument out of range: an `InvalidRangeError`, which is a `RangeError`. */
export const rangeError = (message: string): AnyBigipError => localError("invalid", "bigip.call.range", message);

/** The same error as not sent: a change that failed at its read did not reach the device. */
export function notSent(error: unknown): unknown {
  if (!isBigipError(error) || error.delivery === "not-sent") return error;
  const record = (error as unknown as Holder)[recordKey];
  return errorOf(Object.freeze({ ...record, delivery: "not-sent" as const }), { cause: error.cause });
}

/**
 * Narrows a caught value to the binding's structured error types. Check `kind`
 * before `class`. Recognises errors produced by another copy of this package.
 *
 * Browser helpers such as `MonitorPolicy.parse()` use this guard. Native Wasm
 * fixture classes such as `NativeTransaction` throw encoded records as strings.
 * Use the error handling for the API that raised the error.
 *
 * [Narrow a TypeScript error](https://bitwisecook.github.io/bigip-control-rs/bindings/js/docs/typescript/checked-execution.html#narrow-a-checked-result) ·
 * [Read a browser fixture error record](https://bitwisecook.github.io/bigip-control-rs/bindings/wasm/docs/checked-execution.html#read-the-error-record)
 */
export function isBigipError(value: unknown): value is AnyBigipError { return hasBrand(value, brand); }

/**
 * The one retry question. False for anything that is not an error of the library, and for `InDoubtError` and
 * `PartialError`. A retry helper that walks the `cause` chain uses this function.
 */
export function isRetryable(error: unknown): boolean {
  return isBigipError(error) && typeof error.retryable === "function" && error.retryable() === true;
}

/** Every error of the library. Test `kind` first: an error in doubt keeps the `class` of its last try. */
export type AnyBigipError =
  | InDoubtError | PartialError | LostRaceError | (ConflictError & { readonly kind: "error" }) | InvalidError
  | InvalidRangeError | NotLoadedError | UnsupportedError | MissingInputError | UnauthenticatedError | DeniedError
  | NotFoundError | StaleError | RefusedError | UnavailableError | ExhaustedError | DeadlineError | CancelledError
  | IntegrityError | InternalError | UnknownBigipError;
