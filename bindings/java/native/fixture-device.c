// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_transport_FixtureDevice_Native.h"
#include "arena.h"
#include "callback.h"

// The fixture device, for tests.

#define FIXTURE(name) JNICALL Java_io_github_bitwisecook_bigip_transport_FixtureDevice_00024Native_##name

JNIEXPORT jlong FIXTURE(pool)(JNIEnv *env, jclass type, jbyteArray pool, jobjectArray names, jlongArray ratios) {
    (void)type;
    arena a = {0};
    size_t count = 0;
    const char *name = arena_text(env, &a, pool);
    const char **members = arena_texts(env, &a, names, &count);
    bigip_fixture_member *rows = arena_keep(env, &a, calloc(count + 1, sizeof *rows));
    jlong *values = rows == NULL ? NULL : (*env)->GetLongArrayElements(env, ratios, NULL);
    bigip_fixture_device *device = NULL;
    if (values != NULL && name != NULL) {
        for (size_t i = 0; i < count; ++i) rows[i] = (bigip_fixture_member){members[i], values[i]};
        bigip_error *error = NULL;
        if (bigip_fixture_device_pool(name, rows, count, &device, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
            device = NULL;
        }
    }
    if (values != NULL) (*env)->ReleaseLongArrayElements(env, ratios, values, JNI_ABORT);
    arena_free(&a);
    return HANDLE(device);
}

JNIEXPORT jlong FIXTURE(verified)(JNIEnv *env, jclass type, jlong device) {
    (void)type;
    bigip_fixture_device *copy = bigip_fixture_device_verified(POINTER(bigip_fixture_device, device));
    if (copy == NULL) jni_throw(env, "java/lang/IllegalStateException", "Cannot copy the fixture");
    return HANDLE(copy);
}

JNIEXPORT jboolean FIXTURE(addMonitor)(JNIEnv *env, jclass type, jlong device, jbyteArray name, jlong interval) {
    (void)type;
    char *monitor = jni_copy_text(env, name);
    const bool added = monitor != NULL &&
        bigip_fixture_device_add_monitor(POINTER(bigip_fixture_device, device), monitor, interval);
    free(monitor);
    return added ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jlongArray FIXTURE(ratio)(JNIEnv *env, jclass type, jlong device, jbyteArray pool, jbyteArray member) {
    (void)type;
    char *pool_name = jni_copy_text(env, pool);
    char *member_name = pool_name == NULL ? NULL : jni_copy_text(env, member);
    int64_t ratio = 0;
    jlongArray output = NULL;
    if (member_name != NULL &&
        bigip_fixture_device_ratio(POINTER(bigip_fixture_device, device), pool_name, member_name, &ratio)) {
        output = (*env)->NewLongArray(env, 1);
        const jlong value = ratio;
        if (output != NULL) (*env)->SetLongArrayRegion(env, output, 0, 1, &value);
    }
    free(pool_name);
    free(member_name);
    return output;
}

JNIEXPORT jboolean FIXTURE(addPortal)(JNIEnv *env, jclass type, jlong device, jbyteArray profile) {
    (void)type;
    char *name = jni_copy_text(env, profile);
    const bool added = name != NULL && bigip_fixture_device_add_portal(POINTER(bigip_fixture_device, device), name);
    free(name);
    return added ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jboolean FIXTURE(serve)(JNIEnv *env, jclass type, jlong device, jbyteArray virtual_server,
                                  jbyteArray profile) {
    (void)type;
    char *name = jni_copy_text(env, virtual_server);
    char *used = name == NULL ? NULL : jni_copy_text(env, profile);
    const bool served =
        used != NULL && bigip_fixture_device_serve(POINTER(bigip_fixture_device, device), name, used);
    free(used);
    free(name);
    return served ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jlong FIXTURE(virtualProfiles)(JNIEnv *env, jclass type, jlong device, jbyteArray virtual_server) {
    (void)type;
    char *name = jni_copy_text(env, virtual_server);
    const size_t count =
        name == NULL ? 0 : bigip_fixture_device_virtual_profiles(POINTER(bigip_fixture_device, device), name);
    free(name);
    return (jlong)count;
}

JNIEXPORT jlong FIXTURE(locks)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    return (jlong)bigip_fixture_device_locks(POINTER(bigip_fixture_device, device));
}

JNIEXPORT jboolean FIXTURE(hasPassword)(JNIEnv *env, jclass type, jlong device, jbyteArray monitor) {
    (void)type;
    char *name = jni_copy_text(env, monitor);
    const bool has = name != NULL && bigip_fixture_device_has_password(POINTER(bigip_fixture_device, device), name);
    free(name);
    return has ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jint FIXTURE(commits)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    return (jint)bigip_fixture_device_commits(POINTER(bigip_fixture_device, device));
}

JNIEXPORT jlong FIXTURE(writes)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    return (jlong)bigip_fixture_device_writes(POINTER(bigip_fixture_device, device));
}

/* Copies bytes to the arena, with a NUL after them. A NULL array gives no bytes. */
static bigip_bytes arena_bytes(JNIEnv *env, arena *a, jbyteArray source) {
    bigip_bytes bytes = {NULL, 0};
    if (source == NULL || (*env)->ExceptionCheck(env)) return bytes;
    const jsize length = (*env)->GetArrayLength(env, source);
    uint8_t *copy = arena_keep(env, a, calloc((size_t)length + 1, 1));
    if (copy == NULL) return bytes;
    (*env)->GetByteArrayRegion(env, source, 0, length, (jbyte *)copy);
    bytes.data = length ? copy : NULL;
    bytes.length = (size_t)length;
    return bytes;
}

/* Object[]{Long status, byte[][] header names and values, byte[] body}. */
static jobject reply_tree(const jni_context *c, const bigip_rest_response *reply) {
    if (!frame(c)) return NULL;
    JNIEnv *env = c->env;
    jobjectArray tree = objects(c, 3);
    put(c, tree, 0, box(c, bigip_rest_response_status(reply)));
    const size_t count = bigip_rest_response_header_count(reply);
    jobjectArray headers = failed(c) || count > INT32_MAX / 2 ? NULL : jni_text_array(env, 2 * count);
    for (size_t i = 0; headers != NULL && i < count && !failed(c); ++i) {
        bigip_rest_header header;
        if (!bigip_rest_response_header(reply, i, &header)) {
            jni_throw(env, "java/lang/IllegalStateException", "missing native REST header");
            break;
        }
        set_bytes(env, headers, 2 * i, header.name);
        set_bytes(env, headers, 2 * i + 1, header.value);
    }
    if (headers == NULL && !failed(c)) jni_throw(env, "java/lang/IllegalArgumentException", "too many REST headers");
    put(c, tree, 1, headers);
    const bigip_bytes body = bigip_rest_response_body(reply);
    if (!failed(c)) {
        put(c, tree, 2, body.length ? jni_bytes(env, body.data, body.length) : (*env)->NewByteArray(env, 0));
    }
    return keep(c, tree);
}

/* Overwrites the copy of a body, which can have the value of a secret. */
static void wipe(bigip_bytes bytes) {
    volatile uint8_t *data = (volatile uint8_t *)(uintptr_t)bytes.data;
    for (size_t i = 0; data != NULL && i < bytes.length; ++i) data[i] = 0;
}

JNIEXPORT jobjectArray FIXTURE(exchange)(JNIEnv *env, jclass type, jlong device, jbyteArray method,
                                         jbyteArray target, jobjectArray headers, jbyteArray body) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    bigip_rest_message message = {0};
    message.method = arena_text(env, &a, method);
    message.target = message.method == NULL ? NULL : arena_text(env, &a, target);
    const jsize entries = headers == NULL ? 0 : (*env)->GetArrayLength(env, headers);
    const size_t count = (size_t)entries / 2;
    bigip_rest_header *rows = message.target == NULL ? NULL : arena_keep(env, &a, calloc(count + 1, sizeof *rows));
    for (size_t i = 0; rows != NULL && i < 2 * count && !(*env)->ExceptionCheck(env); ++i) {
        jbyteArray part = (*env)->GetObjectArrayElement(env, headers, (jsize)i);
        const bigip_bytes bytes = arena_bytes(env, &a, part);
        if (part != NULL) (*env)->DeleteLocalRef(env, part);
        if (i % 2 == 0) rows[i / 2].name = bytes;
        else rows[i / 2].value = bytes;
    }
    message.headers = rows;
    message.header_count = count;
    message.body = arena_bytes(env, &a, body);
    jni_context c;
    if (rows != NULL && !(*env)->ExceptionCheck(env) && context_init(env, &c)) {
        const bigip_rest_response *reply = NULL;
        bigip_error *error = NULL;
        if (bigip_fixture_device_exchange(POINTER(bigip_fixture_device, device), &message, &reply, &error) !=
            BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else {
            tree = reply_tree(&c, reply);
        }
        bigip_rest_response_free(reply);
    }
    wipe(message.body);
    arena_free(&a);
    return tree;
}

JNIEXPORT void FIXTURE(free)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    bigip_fixture_device_free(POINTER(bigip_fixture_device, device));
}
