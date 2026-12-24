// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The errors of the front door: one taxonomy, with one class for each class of error. The package exports them
// through adaptor/index.mjs and sync/index.mjs.

const brand = Symbol.for("bigip-control.error");
const recordKey = Symbol("record");

/** The parsed record of the fields of the native module, or the record itself. */
function detailOf(fields) {
  if (fields.record !== null && typeof fields.record === "object") return fields.record;
  try {
    const detail = fields.record ? JSON.parse(fields.record) : {};
    return detail !== null && typeof detail === "object" ? detail : {};
  } catch {
    return {};
  }
}

const kinds = new Set(["error", "in-doubt", "lost-race", "partial"]);
const classes = new Set(["invalid", "unsupported", "missing-input", "unauthenticated", "denied", "not-found", "conflict",
  "stale", "refused", "unavailable", "exhausted", "deadline", "cancelled", "integrity", "internal"]);
const deliveries = new Set(["not-sent", "maybe-delivered", "answered"]);
const advices = new Set(["never", "refresh", "after-delay", "inspect-attempt", "operator-action"]);

const classOf = value => (classes.has(value) ? value : "unknown");
/** Only a record with no delivery was not sent. A word that this version does not know can be a sent request. */
const deliveryOf = value => (deliveries.has(value ?? "not-sent") ? value ?? "not-sent" : "maybe-delivered");
/** The class, the delivery and the code of one try. */
const tryOf = value => ({
  class: classOf(value?.class), delivery: deliveryOf(value?.delivery), code: String(value?.code ?? ""),
});

const textOrNull = value => (typeof value === "string" ? value : null);

/** The name of the operation and the IDs of the call and the attempt, or null. */
function operationOf(name, detail) {
  const given = detail !== null && typeof detail === "object" ? detail : {};
  const text = textOrNull(name) ?? textOrNull(given.name);
  if (text === null) return null;
  return Object.freeze({ name: text, call: textOrNull(given.call), attempt: textOrNull(given.attempt) });
}

/** The authority of the device, the name of the address, the build and the account, or null. */
function deviceOf(authority, detail) {
  const given = detail !== null && typeof detail === "object" ? detail : {};
  const text = textOrNull(authority) ?? textOrNull(given.authority);
  if (text === null) return null;
  return Object.freeze({
    authority: text, address: textOrNull(given.address), build: textOrNull(given.build),
    account: textOrNull(given.account),
  });
}

/** Each failed try: its time, its class, its delivery and its code. */
function attemptsOf(list) {
  return Object.freeze((Array.isArray(list) ? list : []).map(item => Object.freeze({
    at: typeof item?.at === "number" ? new Date(item.at) : null,
    ...tryOf(item),
  })));
}

function frozenCopy(value) {
  if (value === null || typeof value !== "object") return value ?? null;
  if (Array.isArray(value)) return Object.freeze(value.map(frozenCopy));
  return Object.freeze(Object.fromEntries(Object.entries(value).map(([name, item]) => [name, frozenCopy(item)])));
}

/** The record of the library, with the names of JavaScript. */
function recordOf(fields) {
  const detail = detailOf(fields);
  const native = detail.native ?? {};
  const last = detail.last_attempt;
  const retry = detail.retry !== null && typeof detail.retry === "object" ? detail.retry : {};
  const seconds = fields.retryAfter ?? retry.seconds;
  const kind = fields.kind ?? detail.kind ?? "error";
  const known = kinds.has(kind);
  const advice = textOrNull(fields.retry) ?? textOrNull(retry.advice) ?? textOrNull(detail.retry);
  return Object.freeze({
    kind: known ? kind : "error",
    code: fields.code ?? detail.code ?? "",
    class: known ? classOf(fields.class ?? detail.class) : "unknown",
    message: fields.message ?? detail.message ?? "",
    retry: advices.has(advice) ? advice : "never",
    retryAfterMs: typeof seconds === "number" && seconds > 0 ? seconds * 1000 : null,
    delivery: deliveryOf(fields.delivery ?? detail.delivery),
    retryable: (fields.retryable ?? detail.retryable) === true,
    operation: operationOf(fields.operation, detail.operation),
    target: detail.target ?? null,
    device: deviceOf(fields.device, detail.device),
    source: textOrNull(fields.source) ?? textOrNull(detail.source),
    step: textOrNull(fields.step) ?? textOrNull(detail.step),
    native: Object.freeze({
      status: fields.nativeStatus ?? native.status ?? null,
      messageId: native.message_id ?? null,
      text: native.text ?? "",
    }),
    attempts: attemptsOf(detail.attempts),
    run: (fields.run ?? detail.run) ? Object.freeze({ id: fields.run ?? detail.run }) : null,
    attempt: fields.attempt ?? detail.attempt ?? null,
    winner: fields.winner ?? detail.winner ?? null,
    lastAttempt: last ? Object.freeze(tryOf(last)) : null,
    detail: frozenCopy(detail.detail),
    outcomes: Object.freeze((detail.outcomes ?? []).map(([name, error]) =>
      Object.freeze([name, error ? makeError({ record: error }) : null]))),
    cause: fields.cause ?? (detail.cause ? { record: detail.cause } : null),
  });
}

/** Adds the fields of the taxonomy to a built-in error type. */
function withRecord(Base) {
  return class extends Base {
    constructor(record, options) {
      if (Base === AggregateError) {
        super(record.outcomes.map(([, error]) => error).filter(Boolean), record.message, options);
      } else {
        super(record.message, options);
      }
      Object.defineProperty(this, recordKey, { value: record });
      Object.defineProperty(this, brand, { value: true });
      /** A stable code with a namespace, such as `bigip.preview.changed`. `console.log` shows it. @readonly */
      Object.defineProperty(this, "code", { value: record.code, enumerable: true });
    }

    /** The class of the taxonomy, such as `stale`, or `unknown` for a class that this version does not know. */
    get class() { return this[recordKey].class; }
    /** `error`, `in-doubt`, `lost-race` or `partial`. */
    get kind() { return this[recordKey].kind; }
    /** Advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
    get retry() { return this[recordKey].retry; }
    /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
    get delivery() { return this[recordKey].delivery; }
    /** The delay in milliseconds of the advice `after-delay`, or null. */
    get retryAfterMs() { return this[recordKey].retryAfterMs; }
    /** The name of the operation, such as `adaptor.commit`, and the IDs of the call and the attempt, or null. */
    get operation() { return this[recordKey].operation; }
    /** The object, the key and the field path, or null. */
    get target() { return this[recordKey].target; }
    /** The authority of the device, the name of the address, the build and the account, or null. */
    get device() { return this[recordKey].device; }
    /** The layer, the driver and the transport, such as `driver:rest`, or null. */
    get source() { return this[recordKey].source; }
    /** Each failed try of the exchange, with its time, class, delivery and code. */
    get attempts() { return this[recordKey].attempts; }
    /** What the device said. For people and tests only. */
    get native() { return this[recordKey].native; }
    /** The outcome of an operation on a declared application that failed, or null. */
    get detail() { return this[recordKey].detail; }
    /** The run, when a wait stopped after admission, or null. `adaptor.run(e.run.id)` finds it. */
    get run() { return this[recordKey].run; }
    /** The one retry question: true only when the class and the delivery permit the same call again. */
    retryable() { return this[recordKey].retryable; }
    /** The fields for a log. A cause that is not an error of the library is not in it, because it can repeat a secret. */
    toJSON() {
      const { cause, outcomes, ...fields } = this[recordKey];
      return {
        name: this.name, ...fields, retryable: this.retryable(),
        ...(outcomes.length === 0 ? {} : { outcomes }),
        ...(isBigipError(this.cause) ? { cause: this.cause } : {}),
      };
    }
  };
}

/**
 * The base of every error of the library. `instanceof BigipError` is true for each class, also for those that
 * extend a built-in type, and for an error of another copy of the package.
 */
export class BigipError extends withRecord(Error) {
  static [Symbol.hasInstance](value) {
    if (this !== BigipError) return Function.prototype[Symbol.hasInstance].call(this, value);
    return value !== null && typeof value === "object" && value[brand] === true;
  }
}

const invalidBrand = Symbol.for("bigip-control.invalid");

/**
 * The request is not correct: a field, a value, a path, a plan. It is a `TypeError`. A value out of range is an
 * `InvalidRangeError`, which is a `RangeError`, and `instanceof InvalidError` is true for it too.
 */
export class InvalidError extends withRecord(TypeError) {
  constructor(record, options) {
    super(record, options);
    Object.defineProperty(this, invalidBrand, { value: true });
  }

  static [Symbol.hasInstance](value) {
    if (this !== InvalidError) return Function.prototype[Symbol.hasInstance].call(this, value);
    return value !== null && typeof value === "object" && value[invalidBrand] === true;
  }
}
/** A value of the request is out of range. It is an `InvalidError` and a `RangeError`. */
export class InvalidRangeError extends withRecord(RangeError) {
  constructor(record, options) {
    super(record, options);
    Object.defineProperty(this, invalidBrand, { value: true });
  }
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
  get winner() { return this[recordKey].winner; }
}
/** The baseline changed after the plan. Read again and plan again. */
export class StaleError extends BigipError {}
/** The device examined the change and refused it. */
export class RefusedError extends BigipError {
  /** The native step that the device refused, or null. */
  get step() { return this[recordKey].step; }
}
/** The device or a service did not answer, after the retries. */
export class UnavailableError extends BigipError {}
/** A limit of the device or of the caller, after the retries. */
export class ExhaustedError extends BigipError {}
/** A deadline of the run passed before an effect was possibly delivered. */
export class DeadlineError extends BigipError {}
Object.defineProperty(DeadlineError.prototype, "name", { value: "TimeoutError" });
/** The caller cancelled. After admission only the wait stopped, and `run` has the handle. */
export class CancelledError extends BigipError {}
Object.defineProperty(CancelledError.prototype, "name", { value: "AbortError" });
/**
 * The limit of a sync wait passed. Only the wait stopped: a run that was admitted continues, and `run` has it.
 * Its name is `TimeoutError`.
 */
export class WaitTimeoutError extends CancelledError {}
Object.defineProperty(WaitTimeoutError.prototype, "name", { value: "TimeoutError" });
/** An effect was possibly applied. Keep `run.id`; `run.outcome()` later. Never send again. */
export class InDoubtError extends BigipError {
  /** An opaque reference to the attempt. */
  get attempt() { return this[recordKey].attempt ?? ""; }
  /** The class, the delivery and the code of the last try. It never changes the type. */
  get lastAttempt() { return this[recordKey].lastAttempt; }
  retryable() { return false; }
}
/** A digest, a readback, an audit or an invariant does not agree. Stop and report. */
export class IntegrityError extends BigipError {}
/** A fault in the library. */
export class InternalError extends BigipError {}
/** An error of a class that this version does not know. It is never retryable. */
export class UnknownBigipError extends BigipError {
  retryable() { return false; }
}
/** Some items or participants failed and others succeeded. `errors` has each error. */
export class PartialError extends withRecord(AggregateError) {
  /** Each item or participant with null for a success, or its error. */
  get outcomes() { return this[recordKey].outcomes; }
  retryable() { return false; }
}

for (const Type of [BigipError, InvalidError, InvalidRangeError, UnsupportedError, MissingInputError, UnauthenticatedError, DeniedError,
  NotFoundError, NotLoadedError, ConflictError, LostRaceError, StaleError, RefusedError, UnavailableError,
  ExhaustedError, InDoubtError, IntegrityError, InternalError, UnknownBigipError, PartialError]) {
  Object.defineProperty(Type.prototype, "name", { value: Type.name });
}

const types = {
  invalid: InvalidError, unsupported: UnsupportedError, "missing-input": MissingInputError,
  unauthenticated: UnauthenticatedError, denied: DeniedError, "not-found": NotFoundError, conflict: ConflictError,
  stale: StaleError, refused: RefusedError, unavailable: UnavailableError, exhausted: ExhaustedError,
  deadline: DeadlineError, cancelled: CancelledError, integrity: IntegrityError, internal: InternalError,
  unknown: UnknownBigipError,
};

// The codes of the class `invalid` for a value out of range: native-types.md gives `RangeError` for a value that
// does not fit, and errors.md gives it for a value out of range. The class stays `invalid`.
const rangeCodes = new Set(["bigip.call.range", "bigip.view.not-recognised", "bigip.protocol.too-large", "bigip.file.limit"]);

/**
 * Makes the error of one record of the library. A kind or a class that this version does not know gives an
 * `UnknownBigipError`. The cause of the record is the native `cause`, unless `options` gives one. `failure` is what a
 * function of the program threw during the call: `{ code, error }`. It is the cause of the error with that code.
 */
export function makeError(fields, options, failure) {
  const record = recordOf(fields);
  if (options?.cause === undefined) {
    if (record.cause !== null) options = { ...options, cause: makeError(record.cause, undefined, failure) };
    else if (failure && [record.code, record.lastAttempt?.code].includes(failure.code)) {
      options = { ...options, cause: failure.error };
    }
  }
  return errorOf(record, options);
}

function errorOf(record, options) {
  if (record.kind === "in-doubt") return new InDoubtError(record, options);
  if (record.kind === "partial") return new PartialError(record, options);
  if (record.kind === "lost-race") return new LostRaceError(record, options);
  if (record.code === "bigip.view.not-loaded") return new NotLoadedError(record, options);
  if (record.code === "bigip.wait.timeout") return new WaitTimeoutError(record, options);
  if (record.class === "invalid" && rangeCodes.has(record.code)) return new InvalidRangeError(record, options);
  return new types[record.class](record, options);
}

/** An error that the package makes itself, such as a refusal before a call starts. */
export function localError(className, code, message) {
  return makeError({ kind: "error", class: className, code, message, retry: "never", delivery: "not-sent" });
}

/** An argument of the wrong type or form: an `InvalidError`, which is a `TypeError`. */
export const argumentError = message => localError("invalid", "bigip.call.argument", message);

/** An argument out of range: an `InvalidRangeError`, which is a `RangeError`. */
export const rangeError = message => localError("invalid", "bigip.call.range", message);

/** The same error as not sent: a change that failed at its read did not reach the device. */
export function notSent(error) {
  if (!isBigipError(error) || error.delivery === "not-sent") return error;
  return errorOf(Object.freeze({ ...error[recordKey], delivery: "not-sent" }), { cause: error.cause });
}

/** True for every error of the library, also from another copy of the package. */
export function isBigipError(value) {
  return value !== null && typeof value === "object" && value[brand] === true;
}

/** The one retry question. False for anything that is not an error of the library. */
export function isRetryable(error) {
  return isBigipError(error) && typeof error.retryable === "function" && error.retryable() === true;
}
