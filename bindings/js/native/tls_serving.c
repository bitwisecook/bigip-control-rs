/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

static napi_value tls_serving_value(napi_env env, const bigip_tls_serving_receipt *receipt) {
    bigip_tls_handshake_proof proof;
    bigip_tls_rollout_leaf identity;
    napi_value value, path, selector, time, leaf;
    if (!bigip_tls_serving_receipt_get(receipt, &proof, &identity) ||
        napi_create_object(env, &value) != napi_ok ||
        napi_create_object(env, &path) != napi_ok ||
        napi_create_uint32(env, proof.path.selector, &selector) != napi_ok ||
        napi_create_bigint_uint64(env, proof.observed_at, &time) != napi_ok) return NULL;
    if (proof.leaf != NULL) {
        if (napi_create_object(env, &leaf) != napi_ok) return NULL;
        set_text(env, leaf, "serial", proof.leaf->serial);
        set_text(env, leaf, "sha256", proof.leaf->sha256);
    } else if (napi_get_null(env, &leaf) != napi_ok) return NULL;
    set_text(env, path, "member", proof.path.member);
    set_text(env, path, "listener", proof.path.listener);
    set_text(env, path, "selectorObject", proof.path.selector_object);
    set_text(env, path, "serverName", proof.path.server_name);
    set_text(env, value, "generation", proof.generation);
    set_text(env, value, "scopeRevision", proof.scope_revision);
    set_text(env, value, "servingMember", proof.serving_member);
    set_text(env, value, "selectorDigest", proof.selector_digest);
    set_text(env, value, "trustRevision", proof.trust_revision);
    set_text(env, value, "verifiedName", proof.verified_name);
    set_bool(env, value, "freshHandshake", proof.fresh_handshake);
    set_bool(env, value, "chainVerified", proof.chain_verified);
    if (napi_set_named_property(env, path, "selector", selector) != napi_ok ||
        napi_set_named_property(env, value, "path", path) != napi_ok ||
        napi_set_named_property(env, value, "leaf", leaf) != napi_ok ||
        napi_set_named_property(env, value, "observedAt", time) != napi_ok) return NULL;
    return value;
}

static napi_value tls_serving_trust_revision(napi_env env, napi_callback_info info) {
    ARGS(1)
    arena texts = {0};
    size_t length;
    const char *pem = tls_probe_text(env, args[0], &texts, &length);
    if (pem == NULL) {
        arena_free(&texts);
        return NULL;
    }
    char *revision = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_tls_serving_trust_revision(
        (bigip_bytes){(const uint8_t *)pem, length}, &revision, &error);
    arena_free(&texts);
    napi_value value = result == BIGIP_SUCCEEDED ? pair(env, NULL, string_or_null(env, revision)) : failed(env, error);
    bigip_text_free(revision);
    return value;
}

static napi_value observe_tls_serving(napi_env env, napi_callback_info info) {
    ARGS(7)
    bool sync;
    uint64_t timeout;
    if (napi_get_value_bool(env, args[0], &sync) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected the form of the call");
        return NULL;
    }
    if (!count_arg(env, args[5], &timeout, "the TLS probe timeout must be a nonnegative integer")) return NULL;
    job *self = new_job(env, OP_TLS_SERVING, NULL, 0);
    if (self == NULL) return NULL;

    size_t length;
    if (!tls_request(env, args[1], &self->texts, &self->handshake.rollout) ||
        !tls_path_value(env, args[2], &self->texts, &self->handshake.path)) goto invalid;
    self->handshake.endpoint = tls_probe_text(env, args[3], &self->texts, &length);
    if (self->handshake.endpoint == NULL) goto invalid;
    const char *pem = tls_probe_text(env, args[4], &self->texts, &length);
    if (pem == NULL) goto invalid;
    self->handshake.ca_pem = (bigip_bytes){(const uint8_t *)pem, length};
    self->handshake.timeout_ms = timeout;
    self->handshake.inspect = new_callback(env, args[6], TLS_INSPECTION, sync);
    if (self->handshake.inspect == NULL) goto invalid;
    return run_job(env, self, sync);

invalid:
    job_free(env, self);
    bool pending;
    if (napi_is_exception_pending(env, &pending) == napi_ok && !pending)
        napi_throw_type_error(env, NULL, "invalid TLS serving request");
    return NULL;
}
