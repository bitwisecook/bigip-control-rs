// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_JNI_ARENA_H
#define BIGIP_JNI_ARENA_H

#include "tree.h"

// Inputs from Java.

/* Memory that one native call uses, and frees at its end. */
typedef struct {
    void **items;
    size_t count, capacity;
} arena;

/* Keeps memory for the arena. Returns NULL and throws if there is none. */
static inline void *arena_keep(JNIEnv *env, arena *a, void *memory) {
    if (memory != NULL && a->count == a->capacity) {
        size_t capacity = a->capacity ? 2 * a->capacity : 8;
        void **items = realloc(a->items, capacity * sizeof *items);
        if (items == NULL) {
            free(memory);
            memory = NULL;
        } else {
            a->items = items;
            a->capacity = capacity;
        }
    }
    if (memory == NULL) {
        if (!(*env)->ExceptionCheck(env)) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP input");
        return NULL;
    }
    a->items[a->count++] = memory;
    return memory;
}

static inline void arena_free(arena *a) {
    for (size_t i = 0; i < a->count; ++i) free(a->items[i]);
    free(a->items);
}

/* Copies a text. A NULL array gives NULL without an exception. */
static inline char *arena_text(JNIEnv *env, arena *a, jbyteArray source) {
    if (source == NULL || (*env)->ExceptionCheck(env)) return NULL;
    char *copy = jni_copy_text(env, source);
    return copy == NULL ? NULL : arena_keep(env, a, copy);
}

/* Copies an array of texts. A NULL array gives NULL and a count of 0. */
static inline const char **arena_texts(JNIEnv *env, arena *a, jobjectArray source, size_t *count) {
    *count = 0;
    if (source == NULL || (*env)->ExceptionCheck(env)) return NULL;
    const jsize length = (*env)->GetArrayLength(env, source);
    const char **texts = arena_keep(env, a, calloc((size_t)length + 1, sizeof *texts));
    for (jsize i = 0; texts != NULL && i < length; ++i) {
        jbyteArray item = (*env)->GetObjectArrayElement(env, source, i);
        texts[i] = item == NULL ? NULL : arena_text(env, a, item);
        if (item != NULL) (*env)->DeleteLocalRef(env, item);
        if ((*env)->ExceptionCheck(env)) return NULL;
    }
    *count = (size_t)length;
    return texts;
}

/* The key of its texts: the kind and the name of the object, then those of a part of it, and so on.
 * The device is 0 for a key that needs none.
 * Returns NULL if Java has an exception. */
static inline bigip_key *key_of(JNIEnv *env, jlong device, jobjectArray texts) {
    arena a = {0};
    size_t count = 0;
    const char **parts = arena_texts(env, &a, texts, &count);
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    for (size_t i = 0; parts != NULL && i + 1 < count; i += 2) {
        bigip_key *owner = key;
        key = NULL;
        const bigip_result result =
            owner != NULL ? bigip_key_part(owner, parts[i], parts[i + 1], &key, &error)
            : device == 0 ? bigip_key_new(parts[i], parts[i + 1], &key, &error)
                          : bigip_device_key(POINTER(bigip_device, device), parts[i], parts[i + 1],
                                             &key, &error);
        bigip_key_free(owner);
        if (result != BIGIP_SUCCEEDED) {
            throw_error(env, error);
            break;
        }
    }
    arena_free(&a);
    return key;
}

static inline void fail_with(JNIEnv *env, char *message) {
    if (!(*env)->ExceptionCheck(env)) jni_throw(env, "java/lang/IllegalStateException", message);
    bigip_parse_error_free(message);
}

#endif
