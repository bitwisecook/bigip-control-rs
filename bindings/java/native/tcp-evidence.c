// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_driver_TcpEvidence_Native.h"
#include "arena.h"

enum { MEMBER, VERSION, BUILD, VIRTUAL, ADDRESS, GROUP, LOCAL, FIRST_PEER };

static jobjectArray endpoint(const jni_context *context, bigip_tcp_endpoint value) {
    if (value.address == NULL) return NULL;
    jobjectArray result = objects(context, 3);
    put(context, result, 0, text(context, value.address));
    put(context, result, 1, box(context, value.has_route_domain ? (int64_t)value.route_domain : -1));
    put(context, result, 2, box(context, value.port));
    return result;
}

static jobjectArray sample_result(JNIEnv *env, const bigip_tcp_sample *sample) {
    bigip_tcp_sample_summary summary;
    bigip_tcp_connection_row row;
    if (!bigip_tcp_sample_get_summary(sample, &summary) || summary.count > INT64_MAX
        || (summary.match == BIGIP_TCP_MATCH_UNIQUE && !bigip_tcp_sample_get_row(sample, &row))) {
        jni_throw(env, "java/lang/IllegalStateException", "Invalid native TCP evidence");
        return NULL;
    }
    jni_context context;
    if (!context_init(env, &context)) return NULL;
    jobjectArray result = objects(&context, 13);
    put(&context, result, 0, text(&context, summary.device.member));
    put(&context, result, 1, text(&context, summary.device.version));
    put(&context, result, 2, text(&context, summary.device.build));
    put(&context, result, 3, endpoint(&context, summary.query.client));
    put(&context, result, 4, endpoint(&context, summary.query.listener));
    put(&context, result, 5, box(&context, summary.observed_at.seconds));
    put(&context, result, 6, box(&context, summary.observed_at.nanoseconds));
    put(&context, result, 7, box(&context, summary.match));
    put(&context, result, 8, box(&context, (int64_t)summary.count));
    if (summary.match == BIGIP_TCP_MATCH_UNIQUE) {
        put(&context, result, 9, endpoint(&context, row.client_side.client));
        put(&context, result, 10, endpoint(&context, row.client_side.listener));
        put(&context, result, 11, endpoint(&context, row.translated_source));
        put(&context, result, 12, endpoint(&context, row.origin));
    }
    return result;
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_driver_TcpEvidence_00024Native_read(
    JNIEnv *env, jclass type, jlong connection, jlong providers, jbyteArray client, jint client_port,
    jlong client_domain, jbyteArray listener, jint listener_port, jlong listener_domain, jint kind,
    jobjectArray fields, jlong call
) {
    (void)type;
    arena input = {0};
    jobjectArray result = NULL;
    bigip_tcp_sample *sample = NULL;
    bigip_error *error = NULL;
    size_t count = 0;
    const char **parts = arena_texts(env, &input, fields, &count);
    const char *client_ip = arena_text(env, &input, client);
    const char *listener_ip = arena_text(env, &input, listener);
    if ((*env)->ExceptionCheck(env)) goto done;
    if (parts == NULL || count < FIRST_PEER) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Missing native TCP evidence arguments");
        goto done;
    }

    const bigip_tcp_identity expected = {parts[MEMBER], parts[VERSION], parts[BUILD]};
    const bigip_tcp_tuple query = {
        {client_ip, (uint32_t)client_domain, (uint16_t)client_port, true},
        {listener_ip, (uint32_t)listener_domain, (uint16_t)listener_port, true},
    };
    const bigip_tcp_owner_scope owner = {parts[GROUP], parts[LOCAL], parts + FIRST_PEER, count - FIRST_PEER};
    const bigip_tcp_scope scope = {
        (uint32_t)kind,
        kind == BIGIP_TCP_SCOPE_OWNER || kind == BIGIP_TCP_SCOPE_FLOATING_LISTENER ? &owner : NULL,
        parts[VIRTUAL],
        parts[ADDRESS],
    };
    if (bigip_connection_read_tcp(POINTER(const bigip_connection, connection),
                                  POINTER(const bigip_providers, providers), &expected, &query, &scope, CALL(call),
                                  &sample, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else {
        result = sample_result(env, sample);
    }
done:
    bigip_tcp_sample_free(sample);
    arena_free(&input);
    return result;
}
