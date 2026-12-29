// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_driver_Driver_Native.h"
#include "arena.h"

// Read-only requests to iControl REST.

/* The request refers to the arena. Returns false if Java has an exception. */
static bool read_request(JNIEnv *env, arena *memory, jbyteArray route, jobjectArray parameters, jobjectArray query,
                         bigip_rest_request *request) {
    size_t part_count = 0;
    request->route = arena_text(env, memory, route);
    request->parameters = arena_texts(env, memory, parameters, &request->parameter_count);
    const char **parts = arena_texts(env, memory, query, &part_count);
    if ((*env)->ExceptionCheck(env)) return false;
    request->query_count = part_count / 2;
    bigip_rest_query *pairs = arena_keep(env, memory, calloc(request->query_count + 1, sizeof *pairs));
    if (pairs == NULL) return false;
    for (size_t i = 0; i < request->query_count; ++i) {
        pairs[i] = (bigip_rest_query){.name = parts[2 * i], .value = parts[2 * i + 1]};
    }
    request->query = pairs;
    return true;
}

static jobject bytes(const jni_context *c, bigip_bytes value) {
    if (failed(c)) return NULL;
    return value.length ? jni_bytes(c->env, value.data, value.length) : (*c->env)->NewByteArray(c->env, 0);
}

static jobject response_tree(const jni_context *c, const bigip_rest_response *response) {
    const size_t count = bigip_rest_response_header_count(response);
    jobjectArray tree = objects(c, 2 + 2 * count);
    put(c, tree, 0, box(c, bigip_rest_response_status(response)));
    put(c, tree, 1, bytes(c, bigip_rest_response_body(response)));
    bigip_rest_header header;
    for (size_t i = 0; i < count && !failed(c) && bigip_rest_response_header(response, i, &header); ++i) {
        put(c, tree, 2 + 2 * i, bytes(c, header.name));
        put(c, tree, 3 + 2 * i, bytes(c, header.value));
    }
    return tree;
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_driver_Driver_00024Native_inspect(
    JNIEnv *env, jclass type, jlong driver, jlong providers, jint method, jbyteArray route, jobjectArray parameters,
    jobjectArray query, jlong call
) {
    (void)type;
    arena memory = {0};
    bigip_rest_request request = {.method = (bigip_rest_method)method};
    bigip_rest_response *response = NULL;
    bigip_error *error = NULL;
    jni_context c;
    jobject tree = NULL;
    if (read_request(env, &memory, route, parameters, query, &request)) {
        if (bigip_driver_inspect_rest(POINTER(const bigip_driver, driver), POINTER(const bigip_providers, providers),
                                      &request, CALL(call), &response, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else if (context_init(env, &c)) {
            tree = response_tree(&c, response);
        }
    }
    bigip_rest_response_free(response);
    arena_free(&memory);
    return tree;
}

JNIEXPORT jbyteArray JNICALL Java_io_github_bitwisecook_bigip_driver_Driver_00024Native_requestTarget(
    JNIEnv *env, jclass type, jbyteArray route, jobjectArray parameters, jobjectArray query
) {
    (void)type;
    arena memory = {0};
    bigip_rest_request request = {0};
    jbyteArray result = NULL;
    if (read_request(env, &memory, route, parameters, query, &request)) {
        char *error = NULL;
        char *target = bigip_rest_request_target(&request, &error);
        if (target != NULL) result = jni_text(env, target);
        else jni_throw(env, "java/lang/IllegalArgumentException", error);
        bigip_parse_error_free(target);
        bigip_parse_error_free(error);
    }
    arena_free(&memory);
    return result;
}

#define REST_INVENTORY "io/github/bitwisecook/bigip/adaptor/RestInventory"

jobject rest_inventory_object(JNIEnv *env, const bigip_rest_inventory *inventory) {
    jni_context c;
    if (!context_init(env, &c)) return NULL;
    jclass type = (*env)->FindClass(env, REST_INVENTORY);
    if (type == NULL) return NULL;
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "decode", "([Ljava/lang/Object;)L" REST_INVENTORY ";");
    if (decode == NULL) return NULL;
    jobjectArray tree = objects(&c, 6);
    put(&c, tree, 0, text(&c, bigip_rest_inventory_authority(inventory)));
    put(&c, tree, 1, text(&c, bigip_rest_inventory_member(inventory)));
    put(&c, tree, 2, text(&c, bigip_rest_inventory_version(inventory)));
    put(&c, tree, 3, text(&c, bigip_rest_inventory_build(inventory)));
    put(&c, tree, 4, box(&c, bigip_rest_inventory_read_at_ms(inventory)));
    size_t count = bigip_rest_inventory_count(inventory);
    jobjectArray rows = objects(&c, count);
    for (size_t i = 0; i < count && !failed(&c); ++i) {
        put(&c, rows, i, observation_tree(&c, bigip_rest_inventory_at(inventory, i)));
    }
    put(&c, tree, 5, rows);
    return failed(&c) ? NULL : (*env)->CallStaticObjectMethod(env, type, decode, tree);
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_driver_Driver_00024Native_inventory(
    JNIEnv *env, jclass type, jlong driver, jlong providers, jbyteArray authority, jbyteArray kind,
    jbyteArray partition, jobjectArray fields, jint page_size, jint max_rows, jlong call
) {
    (void)type;
    arena memory = {0};
    bigip_rest_inventory_request request = {
        .authority = arena_text(env, &memory, authority),
        .kind = arena_text(env, &memory, kind),
        .partition = arena_text(env, &memory, partition),
        .page_size = (size_t)page_size,
        .max_rows = (size_t)max_rows,
    };
    request.fields = arena_texts(env, &memory, fields, &request.field_count);
    bigip_rest_inventory *inventory = NULL;
    bigip_error *error = NULL;
    jobject result = NULL;
    if (!(*env)->ExceptionCheck(env)) {
        if (bigip_driver_inventory_rest(POINTER(const bigip_driver, driver), POINTER(const bigip_providers, providers),
                                        &request, CALL(call), &inventory, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else {
            result = rest_inventory_object(env, inventory);
        }
    }
    bigip_rest_inventory_free(inventory);
    arena_free(&memory);
    return result;
}
