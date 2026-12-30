// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_transport_TlsHandshake_Native.h"
#include "tls-callback.h"

static jobject copy_bytes(const jni_context *context, bigip_bytes bytes) {
    return failed(context) ? NULL : jni_bytes(context->env, bytes.data, bytes.length);
}

jobjectArray tls_handshake_result(JNIEnv *env, const bigip_tls_handshake_summary *summary) {
    jni_context context;
    if (!context_init(env, &context)) return NULL;
    jobjectArray result = objects(&context, 6);
    put(&context, result, 0, box(&context, summary->started_at.seconds));
    put(&context, result, 1, box(&context, summary->started_at.nanoseconds));
    put(&context, result, 2, copy_bytes(&context, summary->trust_roots_sha256));
    put(&context, result, 3, copy_bytes(&context, summary->leaf_der));
    put(&context, result, 4, text(&context, summary->verified_name));
    put(&context, result, 5, box(&context, summary->sni));
    return failed(&context) ? NULL : result;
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
    result = tls_handshake_result(env, &summary);
done:
    bigip_tls_handshake_free(observation);
    arena_free(&inputs);
    return result;
}

bool tls_inspection_init(tls_inspection_callback *callback, JNIEnv *env, jobject invocation) {
    jclass owner = (*env)->GetObjectClass(env, invocation);
    if (owner == NULL) return false;
    jmethodID run = (*env)->GetMethodID(env, owner, "run",
        "(J[Ljava/lang/Object;Ljava/lang/String;IILjava/lang/String;II)Ljava/lang/Object;");
    (*env)->DeleteLocalRef(env, owner);
    if (run == NULL) return false;
    *callback = (tls_inspection_callback){env, invocation, run};
    return true;
}

jobject tls_invoke_inspector(tls_inspection_callback *callback, uint64_t token,
                             const bigip_tls_inspection_summary *summary) {
    JNIEnv *env = callback->env;
    if ((*env)->PushLocalFrame(env, 16) != JNI_OK) return NULL;
    jobject result = NULL;
    jobjectArray observation = tls_handshake_result(env, &summary->handshake);
    if (observation == NULL) goto done;
    jstring local = (*env)->NewStringUTF(env, summary->local.ip);
    if (local == NULL) goto done;
    jstring peer = (*env)->NewStringUTF(env, summary->peer.ip);
    if (peer == NULL) goto done;
    result = (*env)->CallObjectMethod(env, callback->invocation, callback->run, (jlong)token, observation,
        local, (jint)summary->local.port, (jint)summary->local.scope_id,
        peer, (jint)summary->peer.port, (jint)summary->peer.scope_id);
done:
    // Keep an application exception pending while the native scope closes.
    return (*env)->PopLocalFrame(env, (*env)->ExceptionCheck(env) ? NULL : result);
}

static bool inspect_on_thread(void *opaque, uint64_t token, const bigip_tls_inspection_summary *summary) {
    tls_inspection_callback *callback = opaque;
    JNIEnv *env = callback->env;
    jobject ignored = tls_invoke_inspector(callback, token, summary);
    bool accepted = !(*env)->ExceptionCheck(env);
    if (ignored != NULL) (*env)->DeleteLocalRef(env, ignored);
    return accepted;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_transport_TlsHandshake_00024Native_inspect(
    JNIEnv *env, jclass type, jbyteArray endpoint, jbyteArray name, jint sni, jbyteArray ca_pem,
    jlong timeout_ms, jobject invocation
) {
    (void)type;
    arena inputs = {0};
    bigip_tls_handshake *observation = NULL;
    bigip_error *error = NULL;
    const char *place = arena_text(env, &inputs, endpoint);
    const char *verification_name = arena_text(env, &inputs, name);
    const uint8_t *roots = (const uint8_t *)arena_text(env, &inputs, ca_pem);
    if ((*env)->ExceptionCheck(env)) goto done;

    tls_inspection_callback callback;
    if (!tls_inspection_init(&callback, env, invocation)) goto done;
    const bigip_bytes pem = {roots, (size_t)(*env)->GetArrayLength(env, ca_pem)};
    if (bigip_tls_inspect_handshake(place, verification_name, (uint32_t)sni, pem, (uint64_t)timeout_ms,
                                   inspect_on_thread, &callback, &observation, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
done:
    bigip_tls_handshake_free(observation);
    arena_free(&inputs);
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_transport_TlsHandshake_00024Native_remaining(
    JNIEnv *env, jclass type, jlong token
) {
    (void)type;
    uint64_t time = 0;
    bigip_error *error = NULL;
    if (bigip_tls_inspection_remaining_ms((uint64_t)token, &time, &error) != BIGIP_SUCCEEDED)
        throw_error(env, error);
    return (jlong)time;
}

// Keep oversized Java arrays out of native allocations. Invalid sizes go through the C error mapping.
#define TLS_IO_LIMIT 65536

JNIEXPORT jbyteArray JNICALL Java_io_github_bitwisecook_bigip_transport_TlsHandshake_00024Native_read(
    JNIEnv *env, jclass type, jlong token, jint capacity
) {
    (void)type;
    arena storage = {0};
    uint8_t *buffer = NULL;
    size_t count = 0;
    bigip_error *error = NULL;
    jbyteArray result = NULL;
    if (capacity > 0 && capacity <= TLS_IO_LIMIT) {
        buffer = arena_keep(env, &storage, malloc((size_t)capacity));
        if (buffer == NULL) goto done;
    }
    if (bigip_tls_inspection_read((uint64_t)token, buffer, (size_t)capacity, &count, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else {
        result = jni_bytes(env, buffer, count);
    }
done:
    arena_free(&storage);
    return result;
}

JNIEXPORT jint JNICALL Java_io_github_bitwisecook_bigip_transport_TlsHandshake_00024Native_write(
    JNIEnv *env, jclass type, jlong token, jbyteArray source
) {
    (void)type;
    arena storage = {0};
    size_t count = 0;
    bigip_error *error = NULL;
    jsize length = (*env)->GetArrayLength(env, source);
    uint8_t *buffer = NULL;
    if (length > 0 && length <= TLS_IO_LIMIT) {
        buffer = arena_keep(env, &storage, malloc((size_t)length));
        if (buffer == NULL) goto done;
        (*env)->GetByteArrayRegion(env, source, 0, length, (jbyte *)buffer);
        if ((*env)->ExceptionCheck(env)) goto done;
    }
    const bigip_bytes bytes = {buffer, buffer == NULL ? 0 : (size_t)length};
    if (bigip_tls_inspection_write((uint64_t)token, bytes, &count, &error) != BIGIP_SUCCEEDED)
        throw_error(env, error);
done:
    arena_free(&storage);
    return (jint)count;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_transport_TlsHandshake_00024Native_flush(
    JNIEnv *env, jclass type, jlong token
) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_tls_inspection_flush((uint64_t)token, &error) != BIGIP_SUCCEEDED) throw_error(env, error);
}
