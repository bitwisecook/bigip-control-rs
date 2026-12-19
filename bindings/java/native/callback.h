// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_JNI_CALLBACK_H
#define BIGIP_JNI_CALLBACK_H

#include "text.h"

#include <stdbool.h>

#define CALLBACKS_CLASS "io/github/bitwisecook/bigip/transport/Callbacks"

// Callbacks of the program.

/* A registration in Java, which stays in memory for as long as the library uses it. */
typedef struct {
    JavaVM *vm;
    jclass type;
    jobject registration;
    jmethodID method;
} java_callback;

/* Attaches the thread only if it is not attached. */
static inline JNIEnv *attach(const java_callback *callback, bool *attached) {
    void *env = NULL;
    *attached = false;
    const jint found = (*callback->vm)->GetEnv(callback->vm, &env, JNI_VERSION_1_8);
    if (found == JNI_OK) return env;
    if (found == JNI_EDETACHED &&
        (*callback->vm)->AttachCurrentThreadAsDaemon(callback->vm, &env, NULL) == JNI_OK) {
        *attached = true;
        return env;
    }
    return NULL;
}

static inline void detach(const java_callback *callback, bool attached) {
    if (attached) (*callback->vm)->DetachCurrentThread(callback->vm);
}

static inline void release_callback(void *context) {
    java_callback *callback = context;
    bool attached = false;
    JNIEnv *env = attach(callback, &attached);
    if (env != NULL) {
        if (callback->registration != NULL) (*env)->DeleteGlobalRef(env, callback->registration);
        if (callback->type != NULL) (*env)->DeleteGlobalRef(env, callback->type);
    }
    detach(callback, attached);
    free(callback);
}

/* Returns NULL if Java has an exception. */
static inline java_callback *make_callback(JNIEnv *env, const char *name, const char *signature, jobject registration) {
    java_callback *callback = calloc(1, sizeof *callback);
    if (callback == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP callback");
        return NULL;
    }
    jclass type = (*env)->FindClass(env, CALLBACKS_CLASS);
    if (type != NULL) callback->method = (*env)->GetStaticMethodID(env, type, name, signature);
    if (callback->method != NULL && (*env)->GetJavaVM(env, &callback->vm) == JNI_OK) {
        callback->type = (*env)->NewGlobalRef(env, type);
        callback->registration = (*env)->NewGlobalRef(env, registration);
    }
    if (type != NULL) (*env)->DeleteLocalRef(env, type);
    if (callback->type == NULL || callback->registration == NULL) {
        if (callback->vm != NULL) release_callback(callback);
        else free(callback);
        if (!(*env)->ExceptionCheck(env)) jni_throw(env, "java/lang/IllegalStateException", "BIG-IP callback");
        return NULL;
    }
    return callback;
}

static inline void set_bytes(JNIEnv *env, jobjectArray array, size_t index, bigip_bytes bytes) {
    if (array == NULL || (*env)->ExceptionCheck(env)) return;
    jbyteArray value = bytes.length ? jni_bytes(env, bytes.data, bytes.length) : (*env)->NewByteArray(env, 0);
    if (value == NULL) return;
    (*env)->SetObjectArrayElement(env, array, (jsize)index, value);
    (*env)->DeleteLocalRef(env, value);
}

#endif
