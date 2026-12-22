// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/** The library rejected an operation. A reply that is not valid is an ordinary Error. */
export class BindingError extends Error {
  /**
   * @param {string} code Machine-readable rejection code.
   * @param {string} message Reason for the rejection.
   * @param {DeclaredFailure|{secret: {reason: string, delivery: string}}|{tmsh: {delivery: string}}|null} [detail] Fields of the
   * error. Only `tmsh_change` and the operations on declared applications give them.
   * @param {object} [options] Options of `Error`, such as `cause`, and `record`.
   */
  constructor(code, message, detail = null, options) {
    super(message, options);
    /**
     * The namespaced code of the taxonomy, such as `bigip.read.failed`.
     * @type {string}
     */
    this.code = code;
    /**
     * The whole error as the library gave it, with the code and the class of the taxonomy, or null.
     * @type {object|null}
     */
    this.record = options?.record ?? null;
    /**
     * Fields of the error, or null. Only `tmsh_change` and the operations on declared
     * applications give them.
     * @type {DeclaredFailure|{secret: {reason: string, delivery: string}}|{tmsh: {delivery: string}}|null}
     */
    this.detail = detail;
  }
}

/** The cause is the error of an `Exchange`. */
export function openEnvelope(reply, cause) {
  const envelope = JSON.parse(reply);
  if (envelope?.version !== 1 || ("result" in envelope) === ("error" in envelope)) {
    throw new Error("Invalid BIG-IP response envelope");
  }
  if (envelope.error) {
    const { code, message, detail } = envelope.error;
    const options = cause === undefined ? { record: envelope.error } : { cause, record: envelope.error };
    throw new BindingError(code, message, detail, options);
  }
  return envelope.result;
}
