// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "io_github_bitwisecook_bigip_driver_Driver_Native.h"
#include "arena.h"

// The name of a driver, and the names, the present copy and the caches of a device.

#define DRIVER(name) JNICALL Java_io_github_bitwisecook_bigip_driver_Driver_00024Native_##name

JNIEXPORT void DRIVER(setName)(JNIEnv *env, jclass type, jlong driver, jbyteArray name) {
    (void)type;
    char *text = jni_copy_text(env, name);
    if (text == NULL) return;
    bigip_error *error = NULL;
    if (bigip_driver_set_name(POINTER(bigip_driver, driver), text, &error) != BIGIP_SUCCEEDED) throw_error(env, error);
    free(text);
}

JNIEXPORT jobjectArray NATIVE(deviceNames)(JNIEnv *env, jclass type, jlong device, jbyteArray kind,
                                           jlong max_age, jlong call) {
    (void)type;
    char *text = jni_copy_text(env, kind);
    if (text == NULL) return NULL;
    bigip_keys *keys = NULL;
    bigip_error *error = NULL;
    jobjectArray tree = NULL;
    jni_context c;
    if (bigip_device_names_kept(POINTER(const bigip_device, device), text, (uint64_t)max_age, CALL(call), &keys,
                                &error) != BIGIP_SUCCEEDED) {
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

/* Object[]{key, version}, or NULL for no copy. */
JNIEXPORT jobjectArray NATIVE(devicePresentCopy)(JNIEnv *env, jclass type, jlong device,
                                                 jobjectArray key_texts, jlong call) {
    (void)type;
    bigip_key *original = key_of(env, device, key_texts);
    if (original == NULL) return NULL;
    bigip_key *copy = NULL;
    char *version = NULL;
    bigip_error *error = NULL;
    jobjectArray tree = NULL;
    jni_context c;
    if (bigip_device_present_copy(POINTER(const bigip_device, device), original, CALL(call), &copy, &version,
                                  &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else if (copy != NULL && context_init(env, &c)) {
        tree = objects(&c, 2);
        put(&c, tree, 0, key_tree(&c, copy));
        put(&c, tree, 1, text(&c, version));
    }
    bigip_text_free(version);
    bigip_key_free(copy);
    bigip_key_free(original);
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
