// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "tree.h"

// The run and its outcome.

JNIEXPORT void NATIVE(runFree)(JNIEnv *env, jclass type, jlong run) {
    (void)env;
    (void)type;
    bigip_run_free(POINTER(bigip_run, run));
}

JNIEXPORT jbyteArray NATIVE(runId)(JNIEnv *env, jclass type, jlong run) {
    (void)type;
    return jni_text(env, bigip_run_id(POINTER(bigip_run, run)));
}

JNIEXPORT jobjectArray NATIVE(runStatus)(JNIEnv *env, jclass type, jlong run, jlong call) {
    (void)type;
    bigip_run_status *status = NULL;
    TREE_OR_THROW(bigip_run_status_of(POINTER(bigip_run, run), CALL(call), &status, &error), status_tree, status,
                  bigip_run_status_free);
}

JNIEXPORT jlong NATIVE(runOutcome)(JNIEnv *env, jclass type, jlong run, jlong call) {
    (void)type;
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    if (bigip_run_outcome(POINTER(bigip_run, run), CALL(call), &outcome, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(outcome);
}

JNIEXPORT jobjectArray NATIVE(runStop)(JNIEnv *env, jclass type, jlong run, jlong call) {
    (void)type;
    bigip_run_status *status = NULL;
    TREE_OR_THROW(bigip_run_stop(POINTER(bigip_run, run), CALL(call), &status, &error), status_tree, status,
                  bigip_run_status_free);
}

JNIEXPORT void NATIVE(outcomeFree)(JNIEnv *env, jclass type, jlong outcome) {
    (void)env;
    (void)type;
    bigip_outcome_free(POINTER(bigip_outcome, outcome));
}

JNIEXPORT jboolean NATIVE(outcomeCommitted)(JNIEnv *env, jclass type, jlong outcome) {
    (void)env;
    (void)type;
    return bigip_outcome_committed(POINTER(bigip_outcome, outcome)) ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jbyteArray NATIVE(outcomeAttempt)(JNIEnv *env, jclass type, jlong outcome) {
    (void)type;
    return jni_text(env, bigip_outcome_attempt(POINTER(bigip_outcome, outcome)));
}

JNIEXPORT jlong NATIVE(outcomeRun)(JNIEnv *env, jclass type, jlong outcome) {
    (void)type;
    bigip_run *run = NULL;
    if (!bigip_outcome_run(POINTER(bigip_outcome, outcome), &run)) {
        jni_throw(env, "java/lang/IllegalStateException", "The outcome has no run");
        return 0;
    }
    return HANDLE(run);
}

JNIEXPORT void NATIVE(outcomeAcceptIrreversible)(JNIEnv *env, jclass type, jlong outcome) {
    (void)env;
    (void)type;
    bigip_outcome_accept_irreversible(POINTER(bigip_outcome, outcome));
}

JNIEXPORT void NATIVE(outcomeAcceptOrdered)(JNIEnv *env, jclass type, jlong outcome) {
    (void)env;
    (void)type;
    bigip_outcome_accept_ordered(POINTER(bigip_outcome, outcome));
}

JNIEXPORT void NATIVE(outcomeForbidIrreversible)(JNIEnv *env, jclass type, jlong outcome) {
    (void)env;
    (void)type;
    bigip_outcome_forbid_irreversible(POINTER(bigip_outcome, outcome));
}

JNIEXPORT jlong NATIVE(outcomeRevert)(JNIEnv *env, jclass type, jlong outcome, jlong call) {
    (void)type;
    bigip_outcome *reverted = NULL;
    bigip_error *error = NULL;
    if (bigip_outcome_revert(POINTER(bigip_outcome, outcome), CALL(call), &reverted, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(reverted);
}
