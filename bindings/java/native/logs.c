// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"

enum { LOG_CHUNK_BYTES = 16 * 1024 };

JNIEXPORT jlong NATIVE(logOpen)(
    JNIEnv *env, jclass type, jint source, jbyteArray authority, jbyteArray member,
    jbyteArray version, jbyteArray build
) {
    (void)type;
    arena memory = {0};
    bigip_log_origin origin = {
        .source = (uint32_t)source,
        .authority = arena_text(env, &memory, authority),
        .member = arena_text(env, &memory, member),
        .version = arena_text(env, &memory, version),
        .build = arena_text(env, &memory, build),
    };
    bigip_log_reader *reader = NULL;
    bigip_error *error = NULL;
    if (!(*env)->ExceptionCheck(env) && bigip_log_reader_new(&origin, &reader, &error) != BIGIP_SUCCEEDED)
        throw_error(env, error);
    arena_free(&memory);
    return HANDLE(reader);
}

JNIEXPORT void NATIVE(logFree)(JNIEnv *env, jclass type, jlong reader) {
    (void)env;
    (void)type;
    bigip_log_reader_free(POINTER(bigip_log_reader, reader));
}

static jobjectArray log_rows(JNIEnv *env, bigip_log_batch *batch) {
    jni_context c;
    jobjectArray rows = NULL;
    if (context_init(env, &c)) {
        const size_t count = bigip_log_batch_count(batch);
        rows = objects(&c, count);
        for (size_t i = 0; i < count && frame(&c); ++i) {
            bigip_log_evidence hint;
            jobjectArray row = objects(&c, 4);
            if (bigip_log_batch_at(batch, i, &hint)) {
                put(&c, row, 0, box(&c, hint.kind));
                put(&c, row, 1, text(&c, hint.code));
                put(&c, row, 2, text(&c, hint.pool));
                put(&c, row, 3, text(&c, hint.member));
            }
            put(&c, rows, i, keep(&c, row));
        }
    }
    bigip_log_batch_free(batch);
    return rows;
}

JNIEXPORT jobjectArray NATIVE(logPush)(
    JNIEnv *env, jclass type, jlong reader, jbyteArray bytes, jlong time
) {
    (void)type;
    if (bytes == NULL) {
        jni_throw(env, "java/lang/NullPointerException", "Missing log bytes");
        return NULL;
    }
    const jsize length = (*env)->GetArrayLength(env, bytes);
    if (length > LOG_CHUNK_BYTES || time < 0) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Invalid log chunk or receipt time");
        return NULL;
    }
    uint8_t input[LOG_CHUNK_BYTES];
    (*env)->GetByteArrayRegion(env, bytes, 0, length, (jbyte *)input);
    if ((*env)->ExceptionCheck(env)) return NULL;
    bigip_log_batch *batch = NULL;
    bigip_error *error = NULL;
    if (bigip_log_reader_push(POINTER(bigip_log_reader, reader), input, (size_t)length,
                              (uint64_t)time, &batch, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    return log_rows(env, batch);
}

JNIEXPORT jobjectArray NATIVE(logInterrupted)(JNIEnv *env, jclass type, jlong reader, jlong time) {
    (void)type;
    if (time < 0) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Invalid log receipt time");
        return NULL;
    }
    bigip_log_batch *batch = NULL;
    bigip_error *error = NULL;
    if (bigip_log_reader_interrupted(POINTER(bigip_log_reader, reader), (uint64_t)time,
                                     &batch, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    return log_rows(env, batch);
}
