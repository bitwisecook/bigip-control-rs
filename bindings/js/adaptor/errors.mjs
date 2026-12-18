// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The errors of the front door: one taxonomy, with one class for each class of error. The package exports them
// through adaptor/index.mjs and sync/index.mjs.

const brand = Symbol.for("bigip-control.error");
const recordKey = Symbol("record");

/** The record of the library, with the names of JavaScript. */
function recordOf(fields) {
  let detail = {};
  try {
    detail = fields.record ? JSON.parse(fields.record) : {};
  } catch {
    detail = {};
  }
  const native = detail.native ?? {};
  const last = detail.last_attempt;
  return Object.freeze({
    kind: fields.kind ?? detail.kind ?? "error",
    code: fields.code ?? detail.code ?? "",
    class: fields.class ?? detail.class ?? "unknown",
    message: fields.message ?? detail.message ?? "",
    retry: fields.retry ?? detail.retry ?? "never",
    delivery: fields.delivery ?? detail.delivery ?? "not-sent",
    retryable: (fields.retryable ?? detail.retryable) === true,
    operation: detail.operation ?? null,
    target: detail.target ?? null,
    native: Object.freeze({
      status: fields.nativeStatus ?? native.status ?? null,
      messageId: native.message_id ?? null,
      text: native.text ?? "",
    }),
    run: (fields.run ?? detail.run) ? Object.freeze({ id: fields.run ?? detail.run }) : null,
    attempt: fields.attempt ?? detail.attempt ?? null,
    winner: fields.winner ?? detail.winner ?? null,
    lastAttempt: last ? Object.freeze({ class: last.class, delivery: last.delivery, code: last.code }) : null,
    outcomes: Object.freeze((detail.outcomes ?? []).map(([name, error]) =>
      Object.freeze([name, error ? makeError(error) : null]))),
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
    }

    /** A stable code with a namespace, such as `bigip.preview.changed`. */
    get code() { return this[recordKey].code; }
    /** The class of the taxonomy, such as `stale`. A class that this version does not know stays as its text. */
    get class() { return this[recordKey].class; }
    /** `error`, `in-doubt`, `lost-race` or `partial`. */
    get kind() { return this[recordKey].kind; }
    /** Advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
    get retry() { return this[recordKey].retry; }
    /** `not-sent`, `maybe-delivered` or `answered`, from the transport. */
    get delivery() { return this[recordKey].delivery; }
    /** The name of the operation, or null. */
    get operation() { return this[recordKey].operation; }
    /** The object, the key and the field path, or null. */
    get target() { return this[recordKey].target; }
    /** What the device said. For people and tests only. */
    get native() { return this[recordKey].native; }
    /** The run, when a wait stopped after admission, or null. `adaptor.run(e.run.id)` finds it. */
    get run() { return this[recordKey].run; }
    /** The one retry question: true only when the class and the delivery permit the same call again. */
    retryable() { return this[recordKey].retryable; }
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

/** The request is not correct: a field, a value, a path, a plan. */
export class InvalidError extends withRecord(TypeError) {}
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
export class RefusedError extends BigipError {}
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
/** Some items or participants failed and others succeeded. `errors` has each error. */
export class PartialError extends withRecord(AggregateError) {
  /** Each item or participant with null for a success, or its error. */
  get outcomes() { return this[recordKey].outcomes; }
  retryable() { return false; }
}

for (const Type of [BigipError, InvalidError, UnsupportedError, MissingInputError, UnauthenticatedError, DeniedError,
  NotFoundError, NotLoadedError, ConflictError, LostRaceError, StaleError, RefusedError, UnavailableError,
  ExhaustedError, InDoubtError, IntegrityError, InternalError, PartialError]) {
  Object.defineProperty(Type.prototype, "name", { value: Type.name });
}

const types = {
  invalid: InvalidError, unsupported: UnsupportedError, "missing-input": MissingInputError,
  unauthenticated: UnauthenticatedError, denied: DeniedError, "not-found": NotFoundError, conflict: ConflictError,
  stale: StaleError, refused: RefusedError, unavailable: UnavailableError, exhausted: ExhaustedError,
  deadline: DeadlineError, cancelled: CancelledError, integrity: IntegrityError, internal: InternalError,
};

/** Makes the error of one record of the library. A class that this version does not know is never retryable. */
export function makeError(fields, options) {
  const record = recordOf(fields);
  if (record.kind === "in-doubt") return new InDoubtError(record, options);
  if (record.kind === "partial") return new PartialError(record, options);
  if (record.kind === "lost-race") return new LostRaceError(record, options);
  if (record.code === "bigip.view.not-loaded") return new NotLoadedError(record, options);
  if (record.code === "bigip.wait.timeout") return new WaitTimeoutError(record, options);
  const Type = types[record.class];
  if (Type) return new Type(record, options);
  return new BigipError(Object.freeze({ ...record, retryable: false }), options);
}

/** An error that the binding makes itself, such as a refusal before a call starts. */
export function bindingError(className, code, message) {
  return makeError({ kind: "error", class: className, code, message, retry: "never", delivery: "not-sent" });
}

/** True for every error of the library, also from another copy of the package. */
export function isBigipError(value) {
  return value !== null && typeof value === "object" && value[brand] === true;
}

/** The one retry question. False for anything that is not an error of the library. */
export function isRetryable(error) {
  return isBigipError(error) && typeof error.retryable === "function" && error.retryable() === true;
}
