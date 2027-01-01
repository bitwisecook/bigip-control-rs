// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "tree.h"

// The call of one wait.

static jlong new_call(JNIEnv *env, uint32_t timeout_ms) {
    bigip_call *call = bigip_call_new(timeout_ms);
    if (call == NULL) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP call");
    return HANDLE(call);
}

JNIEXPORT jlong NATIVE(callNew)(JNIEnv *env, jclass type) {
    (void)type;
    return new_call(env, 0);
}

JNIEXPORT jlong NATIVE(callNewFor)(JNIEnv *env, jclass type, jlong timeout_ms) {
    (void)type;
    if (timeout_ms < 0 || timeout_ms > UINT32_MAX) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Invalid BIG-IP call timeout");
        return 0;
    }
    return new_call(env, (uint32_t)timeout_ms);
}

JNIEXPORT void NATIVE(callCancel)(JNIEnv *env, jclass type, jlong call) {
    (void)env;
    (void)type;
    bigip_call_cancel(CALL(call));
}

JNIEXPORT void NATIVE(callFree)(JNIEnv *env, jclass type, jlong call) {
    (void)env;
    (void)type;
    bigip_call_free(POINTER(bigip_call, call));
}
