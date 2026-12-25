// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "io_github_bitwisecook_bigip_driver_Driver_Native.h"
#include "arena.h"

// Caches and lists of drivers.

#define DRIVER(name) JNICALL Java_io_github_bitwisecook_bigip_driver_Driver_00024Native_##name

JNIEXPORT void DRIVER(setName)(JNIEnv *env, jclass type, jlong driver, jbyteArray name) {
    (void)type;
    char *text = jni_copy_text(env, name);
    if (text == NULL) return;
    bigip_error *error = NULL;
    if (bigip_driver_set_name(POINTER(bigip_driver, driver), text, &error) != BIGIP_SUCCEEDED) throw_error(env, error);
    free(text);
}

JNIEXPORT jlong DRIVER(cached)(JNIEnv *env, jclass type, jlong driver, jlong max_age, jlong max_bytes) {
    (void)type;
    const bigip_cache_options options = {.max_age_ms = (uint64_t)max_age, .max_bytes = (size_t)max_bytes};
    bigip_driver *cached = NULL;
    bigip_error *error = NULL;
    if (bigip_driver_cached(POINTER(const bigip_driver, driver), &options, &cached, &error) != BIGIP_SUCCEEDED)
        throw_error(env, error);
    return HANDLE(cached);
}

JNIEXPORT jlong DRIVER(list)(JNIEnv *env, jclass type, jlongArray pointers) {
    (void)type;
    const jsize count = (*env)->GetArrayLength(env, pointers);
    jlong *values = (*env)->GetLongArrayElements(env, pointers, NULL);
    if (values == NULL) return 0;
    arena memory = {0};
    const bigip_driver **drivers = arena_keep(env, &memory, calloc((size_t)count + 1, sizeof *drivers));
    bigip_driver *list = NULL;
    bigip_error *error = NULL;
    if (drivers != NULL) {
        for (jsize i = 0; i < count; ++i) drivers[i] = POINTER(const bigip_driver, values[i]);
        if (bigip_driver_list(drivers, (size_t)count, &list, &error) != BIGIP_SUCCEEDED) throw_error(env, error);
    }
    (*env)->ReleaseLongArrayElements(env, pointers, values, JNI_ABORT);
    arena_free(&memory);
    return HANDLE(list);
}

JNIEXPORT jobjectArray NATIVE(deviceNames)(JNIEnv *env, jclass type, jlong device, jbyteArray kind, jlong call) {
    (void)type;
    char *text = jni_copy_text(env, kind);
    if (text == NULL) return NULL;
    bigip_keys *keys = NULL;
    bigip_error *error = NULL;
    jobjectArray tree = NULL;
    jni_context c;
    if (bigip_device_names(POINTER(const bigip_device, device), text, CALL(call), &keys, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else if (context_init(env, &c)) {
        const size_t count = bigip_keys_count(keys);
        tree = objects(&c, count);
        for (size_t i = 0; i < count && !failed(&c); ++i) put(&c, tree, i, key_tree(&c, bigip_keys_at(keys, i)));
    }
    bigip_keys_free(keys);
    free(text);
    return tree;
}

JNIEXPORT jlongArray NATIVE(deviceCaches)(JNIEnv *env, jclass type, jlong device) {
    (void)type;
    bigip_caches *caches = NULL;
    bigip_error *error = NULL;
    if (bigip_device_caches(POINTER(const bigip_device, device), &caches, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    const jsize count = (jsize)bigip_caches_count(caches);
    jlongArray numbers = (*env)->NewLongArray(env, 5 * count);
    for (jsize i = 0; numbers != NULL && i < count; ++i) {
        const bigip_cache_status *status = bigip_caches_at(caches, (size_t)i);
        const jlong fields[] = {(jlong)status->entries, (jlong)status->bytes, (jlong)status->hits,
                                (jlong)status->misses, (jlong)status->writes};
        (*env)->SetLongArrayRegion(env, numbers, 5 * i, 5, fields);
    }
    bigip_caches_free(caches);
    return numbers;
}

JNIEXPORT void NATIVE(deviceClearCaches)(JNIEnv *env, jclass type, jlong device) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_device_clear_caches(POINTER(const bigip_device, device), &error) != BIGIP_SUCCEEDED)
        throw_error(env, error);
}
