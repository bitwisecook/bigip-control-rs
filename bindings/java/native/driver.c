// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_driver_Driver_Native.h"
#include "arena.h"

// Drivers over a connection.

#define DRIVER(name) JNICALL Java_io_github_bitwisecook_bigip_driver_Driver_00024Native_##name

typedef bigip_result (*make_driver)(const bigip_connection *, bigip_driver **, bigip_error **);

static jlong driver_of(JNIEnv *env, make_driver make, jlong connection) {
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    if (make(POINTER(const bigip_connection, connection), &driver, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(driver);
}

JNIEXPORT jlong DRIVER(rest)(JNIEnv *env, jclass type, jlong connection) {
    (void)type;
    return driver_of(env, bigip_driver_rest, connection);
}

JNIEXPORT jlong DRIVER(tmsh)(JNIEnv *env, jclass type, jlong connection) {
    (void)type;
    return driver_of(env, bigip_driver_tmsh, connection);
}

JNIEXPORT jlong DRIVER(tmctl)(JNIEnv *env, jclass type, jlong connection) {
    (void)type;
    return driver_of(env, bigip_driver_tmctl, connection);
}

JNIEXPORT jlong DRIVER(archive)(JNIEnv *env, jclass type, jlong connection, jbyteArray format, jbyteArray secret,
                                jbyteArray source, jbyteArray version) {
    (void)type;
    arena memory = {0};
    const char *format_text = arena_text(env, &memory, format);
    const bigip_secret_token token = {
        arena_text(env, &memory, secret),
        arena_text(env, &memory, source),
        arena_text(env, &memory, version),
    };
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    if (!(*env)->ExceptionCheck(env) &&
        bigip_driver_archive_with_options(POINTER(const bigip_connection, connection), format_text,
                                          secret == NULL ? NULL : &token, &driver, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    arena_free(&memory);
    return HANDLE(driver);
}

JNIEXPORT jlong DRIVER(tmui)(JNIEnv *env, jclass type, jlong connection) {
    (void)type;
    return driver_of(env, bigip_driver_tmui, connection);
}

JNIEXPORT jlong DRIVER(ordered)(JNIEnv *env, jclass type, jlongArray handles) {
    (void)type;
    const jsize count = handles == NULL ? 0 : (*env)->GetArrayLength(env, handles);
    if (count == 0) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Give at least one driver");
        return 0;
    }
    const bigip_driver **children = calloc((size_t)count, sizeof *children);
    if (children == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP driver list");
        return 0;
    }
    jlong *pointers = (*env)->GetLongArrayElements(env, handles, NULL);
    if (pointers == NULL) {
        free(children);
        return 0;
    }
    for (jsize i = 0; i < count; ++i) children[i] = POINTER(const bigip_driver, pointers[i]);
    (*env)->ReleaseLongArrayElements(env, handles, pointers, JNI_ABORT);
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_driver_list(children, (size_t)count, BIGIP_LIST_ORDERED, &driver, &error);
    free(children);
    if (result != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(driver);
}

JNIEXPORT jlong DRIVER(cached)(JNIEnv *env, jclass type, jlong child, jlong age, jlong max_bytes) {
    (void)type;
    if (age < 0 || max_bytes < 0 || (uint64_t)max_bytes > SIZE_MAX) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Invalid BIG-IP cache limits");
        return 0;
    }
    const bigip_cache_options options = {.max_age_ms = (uint64_t)age, .max_bytes = (size_t)max_bytes};
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    if (bigip_driver_cached(POINTER(const bigip_driver, child), &options, &driver, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(driver);
}

JNIEXPORT void DRIVER(setTmui)(JNIEnv *env, jclass type, jlong driver, jlong tmui) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_driver_set_tmui(POINTER(bigip_driver, driver), POINTER(const bigip_driver, tmui), &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT void DRIVER(setAsm)(JNIEnv *env, jclass type, jlong driver, jlong carrier) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_driver_set_asm(POINTER(bigip_driver, driver), POINTER(const bigip_connection, carrier), &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT void DRIVER(setShell)(JNIEnv *env, jclass type, jlong driver, jlong shell) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_driver_set_shell(POINTER(bigip_driver, driver), POINTER(const bigip_connection, shell), &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT void DRIVER(free)(JNIEnv *env, jclass type, jlong driver) {
    (void)env;
    (void)type;
    bigip_driver_free(POINTER(bigip_driver, driver));
}
