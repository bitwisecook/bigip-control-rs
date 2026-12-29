// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The parts that the native calls of the adaptor share: the context of a call, the trees for Java,
// and the errors.
//
// Each native call of the adaptor is sync. Java runs it on a platform thread of the binding, and the
// program waits on a Java future. Each call that does I/O takes a bigip_call, which a cancel of that
// future ends; the work then runs on a thread of the library. A callback can come on a thread that is
// not attached to the JVM: it is attached only for the callback.

#ifndef BIGIP_JNI_TREE_H
#define BIGIP_JNI_TREE_H

#include "text.h"

#include <stdint.h>

#define NATIVE(name) JNICALL Java_io_github_bitwisecook_bigip_adaptor_Native_##name
#define POINTER(type, value) ((type *)(intptr_t)(value))
#define CALL(value) POINTER(const bigip_call, value)
#define HANDLE(value) ((jlong)(intptr_t)(value))

#define NATIVE_CLASS "io/github/bitwisecook/bigip/adaptor/Native"

/* The classes and methods of one native call. */
typedef struct {
    JNIEnv *env;
    jclass object, longs, booleans, bytes, objects;
    jmethodID value_of, long_value, boolean_value;
} jni_context;

/* Returns false if Java has an exception. */
static inline bool context_init(JNIEnv *env, jni_context *c) {
    c->env = env;
    c->object = (*env)->FindClass(env, "java/lang/Object");
    c->longs = c->object == NULL ? NULL : (*env)->FindClass(env, "java/lang/Long");
    c->booleans = c->longs == NULL ? NULL : (*env)->FindClass(env, "java/lang/Boolean");
    c->bytes = c->booleans == NULL ? NULL : (*env)->FindClass(env, "[B");
    c->objects = c->bytes == NULL ? NULL : (*env)->FindClass(env, "[Ljava/lang/Object;");
    if (c->objects == NULL) return false;
    c->value_of = (*env)->GetStaticMethodID(env, c->longs, "valueOf", "(J)Ljava/lang/Long;");
    c->long_value = c->value_of == NULL ? NULL : (*env)->GetMethodID(env, c->longs, "longValue", "()J");
    c->boolean_value = c->long_value == NULL ? NULL
        : (*env)->GetMethodID(env, c->booleans, "booleanValue", "()Z");
    return c->boolean_value != NULL;
}

static inline bool failed(const jni_context *c) { return (*c->env)->ExceptionCheck(c->env) == JNI_TRUE; }

static inline jobject box(const jni_context *c, int64_t value) {
    if (failed(c)) return NULL;
    return (*c->env)->CallStaticObjectMethod(c->env, c->longs, c->value_of, (jlong)value);
}

static inline jobjectArray objects(const jni_context *c, size_t count) {
    if (failed(c)) return NULL;
    if (count > INT32_MAX) {
        jni_throw(c->env, "java/lang/IllegalArgumentException", "BIG-IP result exceeds the Java array limit");
        return NULL;
    }
    return (*c->env)->NewObjectArray(c->env, (jsize)count, c->object, NULL);
}

/* Copies one observation and its parts into a Java object tree. */
jobject observation_tree(const jni_context *c, const bigip_observation *observation);
jobject rest_inventory_object(JNIEnv *env, const bigip_rest_inventory *inventory);

/* Puts a value in an array, and deletes the local reference of the value. */
static inline void put(const jni_context *c, jobjectArray array, size_t index, jobject value) {
    if (array != NULL && value != NULL && !failed(c)) {
        (*c->env)->SetObjectArrayElement(c->env, array, (jsize)index, value);
    }
    if (value != NULL) (*c->env)->DeleteLocalRef(c->env, value);
}

static inline jobject text(const jni_context *c, const char *value) {
    return failed(c) ? NULL : jni_text(c->env, value);
}

/* Ends a local frame and keeps one result. */
static inline jobject keep(const jni_context *c, jobject result) {
    return (*c->env)->PopLocalFrame(c->env, failed(c) ? NULL : result);
}

static inline bool frame(const jni_context *c) {
    return !failed(c) && (*c->env)->PushLocalFrame(c->env, 16) == JNI_OK;
}

// Trees for Java. Java reads them in FromNative.

/* Object[]{Long type, payload, text}, or NULL for NONE. */
static inline jobject value_tree(const jni_context *c, const bigip_data *value) {
    if (value->type == BIGIP_DATA_NONE || !frame(c)) return NULL;
    jobjectArray tree = objects(c, 3);
    put(c, tree, 0, box(c, value->type));
    switch (value->type) {
    case BIGIP_DATA_INTEGER:
        put(c, tree, 1, box(c, value->integer));
        break;
    case BIGIP_DATA_FLAG:
        put(c, tree, 1, box(c, value->flag ? 1 : 0));
        break;
    case BIGIP_DATA_LIST: {
        jobjectArray items = objects(c, value->count);
        for (size_t i = 0; i < value->count && !failed(c); ++i) put(c, items, i, value_tree(c, &value->items[i]));
        put(c, tree, 1, items);
        put(c, tree, 2, text(c, value->text));
        break;
    }
    default:
        put(c, tree, 1, text(c, value->text));
        break;
    }
    return keep(c, tree);
}

/* Object[]{kind, name, the tree of the key of its object or null}. */
static inline jobject key_tree(const jni_context *c, const bigip_key *key) {
    if (!frame(c))
        return NULL;
    jobjectArray tree = objects(c, 3);
    put(c, tree, 0, text(c, bigip_key_kind(key)));
    put(c, tree, 1, text(c, bigip_key_name(key)));
    const bigip_key *parent = bigip_key_parent(key);
    if (parent != NULL)
        put(c, tree, 2, key_tree(c, parent));
    return keep(c, tree);
}

/* The record of an error as bytes. Java reads each field from it, with the cause and the outcomes. */
static inline jobject error_tree(const jni_context *c, const bigip_error *error) {
    return text(c, bigip_error_record(error));
}

/* Object[]{id, state, Long attempts}. */
static inline jobject status_tree(const jni_context *c, const bigip_run_status *status) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 4);
    put(c, tree, 0, text(c, bigip_run_status_id(status)));
    put(c, tree, 1, text(c, bigip_run_status_state(status)));
    put(c, tree, 2, box(c, bigip_run_status_attempts(status)));
    const bigip_error *cause = bigip_run_status_cause(status);
    if (cause != NULL) put(c, tree, 3, error_tree(c, cause));
    return keep(c, tree);
}

/* Throws the Java exception of a native error, and frees the error. */
static inline void throw_error(JNIEnv *env, bigip_error *error) {
    jni_context c;
    if (!(*env)->ExceptionCheck(env)) {
        if (error == NULL) {
            jni_throw(env, "java/lang/IllegalStateException", "The BIG-IP library failed without an error");
        } else if (context_init(env, &c)) {
            jclass native = (*env)->FindClass(env, NATIVE_CLASS);
            jmethodID make = native == NULL ? NULL : (*env)->GetStaticMethodID(env, native, "error",
                "([B)Ljava/lang/RuntimeException;");
            jobject tree = make == NULL ? NULL : error_tree(&c, error);
            jobject thrown = tree == NULL || failed(&c) ? NULL
                : (*env)->CallStaticObjectMethod(env, native, make, tree);
            if (thrown != NULL && !failed(&c)) (*env)->Throw(env, (jthrowable)thrown);
        }
    }
    bigip_error_free(error);
}

/* Returns the result of a call that gives a tree, or throws its error. */
#define TREE_OR_THROW(call, builder, value, freer)                                                \
    do {                                                                                          \
        jni_context c;                                                                            \
        bigip_error *error = NULL;                                                                \
        jobject tree = NULL;                                                                      \
        if ((call) != BIGIP_SUCCEEDED) throw_error(env, error);                                   \
        else if (context_init(env, &c)) tree = builder(&c, value);                                \
        freer(value);                                                                             \
        return tree;                                                                              \
    } while (0)

#endif
