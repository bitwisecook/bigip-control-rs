// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "tree.h"

// The call of one wait.

JNIEXPORT jlong NATIVE(callNew)(JNIEnv *env, jclass type) {
    (void)type;
    bigip_call *call = bigip_call_new(0);
    if (call == NULL) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP call");
    return HANDLE(call);
}

JNIEXPORT jlong NATIVE(callNewWithTimeout)(JNIEnv *env, jclass type, jint timeout_ms) {
    (void)type;
    bigip_call *call = bigip_call_new((uint32_t)timeout_ms);
    if (call == NULL) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP call");
    return HANDLE(call);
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
