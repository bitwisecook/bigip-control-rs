// SPDX-License-Identifier: MIT

#ifndef BIGIP_JNI_TEXT_H
#define BIGIP_JNI_TEXT_H

#include <jni.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>

#include "../../c/bigip.h"

static inline void jni_throw(JNIEnv *env, const char *type, const char *message) {
    jclass exception = (*env)->FindClass(env, type);
    if (exception != NULL) (*env)->ThrowNew(env, exception, message);
}

static inline jbyteArray jni_bytes(JNIEnv *env, const void *value, size_t size) {
    if (value == NULL || (*env)->ExceptionCheck(env)) return NULL;
    if (size > INT_MAX) {
        jni_throw(env, "java/lang/IllegalArgumentException", "BIG-IP text exceeds the Java array limit");
        return NULL;
    }
    jbyteArray array = (*env)->NewByteArray(env, (jsize)size);
    if (array != NULL) (*env)->SetByteArrayRegion(env, array, 0, (jsize)size, value);
    return array;
}

static inline jbyteArray jni_text(JNIEnv *env, const char *value) {
    return value == NULL ? NULL : jni_bytes(env, value, strlen(value));
}

static inline char *jni_copy_text(JNIEnv *env, jbyteArray source) {
    if (source == NULL) {
        jni_throw(env, "java/lang/NullPointerException", "missing BIG-IP input");
        return NULL;
    }
    const jsize length = (*env)->GetArrayLength(env, source);
    char *input = malloc((size_t)length + 1);
    if (input == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP input");
        return NULL;
    }
    (*env)->GetByteArrayRegion(env, source, 0, length, (jbyte *)input);
    if ((*env)->ExceptionCheck(env)) {
        free(input);
        return NULL;
    }
    input[length] = '\0';
    return input;
}

static inline void jni_fail(JNIEnv *env, jclass type, char *error) {
    jmethodID method = (*env)->GetStaticMethodID(env, type, "fail", "([B)V");
    if (method != NULL) {
        jbyteArray message = jni_text(env, error);
        if (!(*env)->ExceptionCheck(env)) (*env)->CallStaticVoidMethod(env, type, method, message);
    }
    bigip_parse_error_free(error);
}

#endif
