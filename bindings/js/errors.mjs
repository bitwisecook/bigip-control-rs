// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/** The library rejected an operation. A process or JSON failure is an ordinary Error. */
export class BindingError extends Error {
  /**
   * @param {string} code Machine-readable rejection code.
   * @param {string} message Reason for the rejection.
   * @param {DeclaredFailure|{secret: {reason: string, delivery: string}}|{tmsh: {delivery: string}}|null} [detail] Fields of the
   * error. Only `secret_write`, `tmsh_change` and the operations on declared applications give them.
   * @param {object} [options] Options of `Error`, such as `cause`.
   */
  constructor(code, message, detail = null, options) {
    super(message, options);
    /**
     * Machine-readable rejection code.
     * @type {string}
     */
    this.code = code;
    /**
     * Fields of the error, or null. Only `secret_write`, `tmsh_change` and the operations on declared
     * applications give them.
     * @type {DeclaredFailure|{secret: {reason: string, delivery: string}}|{tmsh: {delivery: string}}|null}
     */
    this.detail = detail;
  }
}

/** The cause is the error of a `CustomRestDriver`. */
export function openEnvelope(reply, cause) {
  const envelope = JSON.parse(reply);
  if (envelope?.version !== 1 || ("result" in envelope) === ("error" in envelope)) {
    throw new Error("Invalid BIG-IP response envelope");
  }
  if (envelope.error) {
    const { code, message, detail } = envelope.error;
    throw new BindingError(code, message, detail, cause === undefined ? undefined : { cause });
  }
  return envelope.result;
}
