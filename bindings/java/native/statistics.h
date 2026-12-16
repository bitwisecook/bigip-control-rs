// SPDX-License-Identifier: MIT

#ifndef BIGIP_JNI_STATISTICS_H
#define BIGIP_JNI_STATISTICS_H

#include "text.h"

static inline jlongArray counter_array(JNIEnv *env, const bigip_optional_counter *counters, size_t count) {
    /*
     * The first element is a bit mask of the counters that are present. NativeStats.counter
     * reads this layout.
     */
    jlong values[11] = {0};
    for (size_t i = 0; i < count; ++i) {
        if (!counters[i].present) continue;
        values[0] |= (jlong)1 << i;
        memcpy(&values[i + 1], &counters[i].value, sizeof(jlong));
    }
    jlongArray array = (*env)->NewLongArray(env, (jsize)(count + 1));
    if (array != NULL) (*env)->SetLongArrayRegion(env, array, 0, (jsize)(count + 1), values);
    return (*env)->ExceptionCheck(env) ? NULL : array;
}

static inline void fail_sample(JNIEnv *env, jclass type, bigip_read_status status, char *error) {
    jmethodID method = (*env)->GetStaticMethodID(env, type, "failSample", "(I[B)V");
    if (method != NULL) {
        jbyteArray message = jni_text(env, error);
        if (!(*env)->ExceptionCheck(env)) (*env)->CallStaticVoidMethod(env, type, method, (jint)status, message);
    }
    bigip_parse_error_free(error);
}

static inline jbyteArray optional_text(JNIEnv *env, bigip_bytes text) {
    return text.length == 0 ? (*env)->NewByteArray(env, 0) : jni_bytes(env, text.data, text.length);
}

#endif
