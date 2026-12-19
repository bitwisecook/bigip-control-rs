// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The answer of a driver of the program.

#include "io_github_bitwisecook_bigip_transport_Callbacks_Native.h"
#include "tree.h"

/* Returns NULL if the text has a null byte, because C would lose the remaining bytes. */
static char *copy_header(JNIEnv *env, jobjectArray headers, jsize index) {
    jbyteArray source = (*env)->GetObjectArrayElement(env, headers, index);
    char *copy = jni_copy_text(env, source);
    if (copy != NULL && strlen(copy) != (size_t)(*env)->GetArrayLength(env, source)) {
        free(copy);
        copy = NULL;
    }
    (*env)->DeleteLocalRef(env, source);
    return copy;
}

JNIEXPORT jboolean JNICALL Java_io_github_bitwisecook_bigip_transport_Callbacks_00024Native_answer(
    JNIEnv *env, jclass type, jlong output, jint status, jobjectArray headers, jbyteArray body
) {
    (void)type;
    bigip_rest_answer *answer = POINTER(bigip_rest_answer, output);
    if (status < 0 || status > UINT16_MAX || !bigip_rest_answer_set_status(answer, (uint16_t)status)) return JNI_FALSE;
    const jsize count = (*env)->GetArrayLength(env, headers);
    for (jsize i = 0; i + 1 < count; i += 2) {
        char *name = copy_header(env, headers, i), *value = name == NULL ? NULL : copy_header(env, headers, i + 1);
        const bool added = value != NULL && bigip_rest_answer_add_header(answer, name, value);
        free(name);
        free(value);
        if (!added) return JNI_FALSE;
    }
    jbyte *bytes = (*env)->GetByteArrayElements(env, body, NULL);
    if (bytes == NULL) return JNI_FALSE;
    const bool added = bigip_rest_answer_add_body(answer, bytes, (size_t)(*env)->GetArrayLength(env, body));
    (*env)->ReleaseByteArrayElements(env, body, bytes, JNI_ABORT);
    return added ? JNI_TRUE : JNI_FALSE;
}
