// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_transport_HttpProbe_Native.h"
#include "arena.h"

static jobject copied(const jni_context *context, bigip_bytes bytes, bool optional) {
    if (failed(context) || (optional && bytes.length == 0)) return NULL;
    return jni_bytes(context->env, bytes.length == 0 ? (const uint8_t *)"" : bytes.data, bytes.length);
}

static jobjectArray http_probe_addresses(const jni_context *context, const bigip_http_probe_summary *value) {
    jobjectArray result = objects(context, 3);
    put(context, result, 0, copied(context, value->endpoint, false));
    put(context, result, 1, copied(context, value->peer, false));
    put(context, result, 2, copied(context, value->local, true));
    return result;
}

static jobjectArray http_probe_scope(const jni_context *context, const bigip_http_probe_summary *value) {
    jobjectArray result = objects(context, 5);
    put(context, result, 0, copied(context, value->vantage, false));
    put(context, result, 1, copied(context, value->scope_revision, false));
    put(context, result, 2, copied(context, value->authority, false));
    put(context, result, 3, copied(context, value->resource, false));
    put(context, result, 4, copied(context, value->http_host, true));
    return result;
}

static jobjectArray http_probe_time(const jni_context *context, const bigip_http_probe_summary *value) {
    if (value->headers_elapsed_seconds > INT64_MAX) {
        jni_throw(context->env, "java/lang/IllegalStateException", "Invalid native HTTP probe duration");
        return NULL;
    }
    jobjectArray result = objects(context, 4);
    put(context, result, 0, box(context, value->started_at.seconds));
    put(context, result, 1, box(context, value->started_at.nanoseconds));
    put(context, result, 2, box(context, (int64_t)value->headers_elapsed_seconds));
    put(context, result, 3, box(context, value->headers_elapsed_nanoseconds));
    return result;
}

static jobjectArray http_probe_protocol(const jni_context *context, const bigip_http_probe_summary *value) {
    jobjectArray result = objects(context, 4);
    put(context, result, 0, box(context, value->requested_protocol));
    put(context, result, 1, box(context, value->observed_protocol));
    put(context, result, 2, box(context, value->method));
    put(context, result, 3, box(context, value->status));
    return result;
}

static jobjectArray http_probe_trust(const jni_context *context, const bigip_http_probe_summary *value) {
    if (value->trust == BIGIP_HTTP_PROBE_PLAIN || failed(context)) return NULL;
    if (value->trust != BIGIP_HTTP_PROBE_TLS || value->leaf_sha256.length != 32 ||
        (value->roots_sha256.length != 0 && value->roots_sha256.length != 32)) {
        jni_throw(context->env, "java/lang/IllegalStateException", "Invalid native HTTP probe trust evidence");
        return NULL;
    }
    jobjectArray result = objects(context, 3);
    put(context, result, 0, copied(context, value->verified_name, false));
    put(context, result, 1, copied(context, value->leaf_sha256, false));
    put(context, result, 2, copied(context, value->roots_sha256, true));
    return result;
}

static jobjectArray http_probe_headers(const jni_context *context, const bigip_http_probe_evidence *evidence) {
    const size_t count = bigip_http_probe_header_count(evidence);
    jobjectArray result = objects(context, count);
    for (size_t i = 0; result != NULL && i < count && !failed(context); ++i) {
        bigip_bytes name, value;
        if (!bigip_http_probe_get_header(evidence, i, &name, &value)) {
            jni_throw(context->env, "java/lang/IllegalStateException", "Invalid native HTTP probe header");
            break;
        }
        jobjectArray pair = objects(context, 2);
        put(context, pair, 0, copied(context, name, false));
        put(context, pair, 1, copied(context, value, false));
        put(context, result, i, pair);
    }
    return result;
}

static jobjectArray http_probe_result(JNIEnv *env, const bigip_http_probe_evidence *evidence) {
    bigip_http_probe_summary value;
    if (!bigip_http_probe_get_summary(evidence, &value)) {
        jni_throw(env, "java/lang/IllegalStateException", "Missing native HTTP probe evidence");
        return NULL;
    }
    jni_context context;
    if (!context_init(env, &context)) return NULL;
    jobjectArray result = objects(&context, 6);
    put(&context, result, 0, http_probe_addresses(&context, &value));
    put(&context, result, 1, http_probe_scope(&context, &value));
    put(&context, result, 2, http_probe_time(&context, &value));
    put(&context, result, 3, http_probe_protocol(&context, &value));
    put(&context, result, 4, http_probe_trust(&context, &value));
    put(&context, result, 5, http_probe_headers(&context, evidence));
    return failed(&context) ? NULL : result;
}

static bool http_probe_inputs(JNIEnv *env, arena *inputs, jobjectArray fields, bigip_http_probe_request *out) {
    bigip_bytes *const spans[] = {
        &out->endpoint, &out->vantage, &out->scope_revision, &out->authority,
        &out->resource, &out->http_host, &out->ca_pem, &out->leaf_sha256,
    };
    const jsize limits[] = {128, 1024, 1024, 260, 1024, 260, 64 * 1024, 32};
    const jsize count = (jsize)(sizeof spans / sizeof spans[0]);
    if (fields == NULL || (*env)->GetArrayLength(env, fields) != count) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Missing HTTP probe fields");
        return false;
    }
    for (jsize i = 0; i < count; ++i) {
        jbyteArray field = (*env)->GetObjectArrayElement(env, fields, i);
        if ((*env)->ExceptionCheck(env)) return false;
        if (field == NULL) continue;
        const jsize length = (*env)->GetArrayLength(env, field);
        if (length > limits[i]) {
            (*env)->DeleteLocalRef(env, field);
            jni_throw(env, "java/lang/IllegalArgumentException", "HTTP probe field exceeds its byte limit");
            return false;
        }
        char *data = arena_text(env, inputs, field);
        (*env)->DeleteLocalRef(env, field);
        if (data == NULL || (*env)->ExceptionCheck(env)) return false;
        *spans[i] = (bigip_bytes){(const uint8_t *)data, (size_t)length};
    }
    return true;
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_transport_HttpProbe_00024Native_observe(
    JNIEnv *env, jclass type, jobjectArray fields, jint protocol, jint method, jint trust, jlong timeout_ms
) {
    (void)type;
    arena inputs = {0};
    jobjectArray result = NULL;
    bigip_http_probe_request request = {
        .timeout_ms = timeout_ms > 0 ? (uint64_t)timeout_ms : 0,
        .protocol = (uint32_t)protocol, .method = (uint32_t)method, .trust = (uint32_t)trust,
    };
    bigip_http_probe_evidence *evidence = NULL;
    bigip_error *error = NULL;
    if (!http_probe_inputs(env, &inputs, fields, &request)) goto done;
    if (bigip_http_probe_observe(&request, &evidence, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else {
        result = http_probe_result(env, evidence);
    }
done:
    bigip_http_probe_free(evidence);
    arena_free(&inputs);
    return result;
}
