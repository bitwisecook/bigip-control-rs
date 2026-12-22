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
