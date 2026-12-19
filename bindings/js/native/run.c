/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * A run and its outcome.
 */

SUBJECT_CALL(run_status, OP_STATUS, H_RUN)
SUBJECT_CALL(run_outcome, OP_OUTCOME, H_RUN)
SUBJECT_CALL(run_stop, OP_STOP, H_RUN)
SUBJECT_CALL(outcome_revert, OP_REVERT, H_OUTCOME)

/* outcomeRun(outcome) gives [handle, id]. */
static napi_value outcome_run(napi_env env, napi_callback_info info) {
    ARGS(1)
    napi_value nothing;
    handle *outcome = handle_of(env, args[0], H_OUTCOME);
    if (outcome == NULL) return NULL;
    bigip_run *run = NULL;
    if (!bigip_outcome_run(outcome->ptr, &run) || run == NULL) {
        napi_get_null(env, &nothing);
        return nothing;
    }
    return run_value(env, run);
}

/* outcomeAcceptIrreversible(outcome): accepts the steps of the revert that have no inverse. */
static napi_value outcome_accept_irreversible(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *outcome = handle_of(env, args[0], H_OUTCOME);
    if (outcome == NULL) return NULL;
    bigip_outcome_accept_irreversible(outcome->ptr);
    return NULL;
}

/* outcomeAcceptOrdered(outcome): accepts a revert that runs as ordered groups. */
static napi_value outcome_accept_ordered(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *outcome = handle_of(env, args[0], H_OUTCOME);
    if (outcome == NULL) return NULL;
    bigip_outcome_accept_ordered(outcome->ptr);
    return NULL;
}

/* outcomeForbidIrreversible(outcome): refuses the steps of the revert that have no inverse. */
static napi_value outcome_forbid_irreversible(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *outcome = handle_of(env, args[0], H_OUTCOME);
    if (outcome == NULL) return NULL;
    bigip_outcome_forbid_irreversible(outcome->ptr);
    return NULL;
}
