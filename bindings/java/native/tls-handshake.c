// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_transport_TlsHandshake_Native.h"
#include "arena.h"

static jobject copy_bytes(const jni_context *context, bigip_bytes bytes) {
    return failed(context) ? NULL : jni_bytes(context->env, bytes.data, bytes.length);
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_transport_TlsHandshake_00024Native_probe(
    JNIEnv *env, jclass type, jbyteArray endpoint, jbyteArray name, jint sni, jbyteArray ca_pem, jlong timeout_ms
) {
    (void)type;
    arena inputs = {0};
    jobjectArray result = NULL;
    bigip_tls_handshake *observation = NULL;
    bigip_error *error = NULL;
    const char *place = arena_text(env, &inputs, endpoint);
    const char *verification_name = arena_text(env, &inputs, name);
    const uint8_t *roots = (const uint8_t *)arena_text(env, &inputs, ca_pem);
    if ((*env)->ExceptionCheck(env)) goto done;

    const bigip_bytes pem = {roots, (size_t)(*env)->GetArrayLength(env, ca_pem)};
    if (bigip_tls_probe_handshake(place, verification_name, (uint32_t)sni, pem, (uint64_t)timeout_ms,
                                  &observation, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        goto done;
    }
    bigip_tls_handshake_summary summary;
    if (!bigip_tls_handshake_get_summary(observation, &summary)) {
        jni_throw(env, "java/lang/IllegalStateException", "Missing native TLS handshake summary");
        goto done;
    }
    jni_context context;
    if (context_init(env, &context)) {
        result = objects(&context, 4);
        put(&context, result, 0, box(&context, summary.started_at.seconds));
        put(&context, result, 1, box(&context, summary.started_at.nanoseconds));
        put(&context, result, 2, copy_bytes(&context, summary.trust_roots_sha256));
        put(&context, result, 3, copy_bytes(&context, summary.leaf_der));
    }
done:
    bigip_tls_handshake_free(observation);
    arena_free(&inputs);
    return result;
}
