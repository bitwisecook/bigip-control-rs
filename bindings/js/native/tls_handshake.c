/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

static napi_value tls_summary_value(napi_env env, bigip_tls_handshake_summary summary) {
    napi_value value, leaf, roots;
    if (napi_create_object(env, &value) != napi_ok ||
        napi_create_buffer_copy(env, summary.leaf_der.length, summary.leaf_der.data, NULL, &leaf) != napi_ok ||
        napi_create_buffer_copy(env, summary.trust_roots_sha256.length,
                                summary.trust_roots_sha256.data, NULL, &roots) != napi_ok) {
        return NULL;
    }
    set_text(env, value, "endpoint", summary.endpoint);
    set_text(env, value, "verifiedName", summary.verified_name);
    set_text(env, value, "sni", summary.sni == BIGIP_TLS_SNI_SEND ? "send" : "omit");
    napi_set_named_property(env, value, "startedAt", certificate_timestamp(env, summary.started_at));
    napi_set_named_property(env, value, "leafDER", leaf);
    napi_set_named_property(env, value, "trustRootsSHA256", roots);
    return value;
}

static napi_value tls_handshake_value(napi_env env, const bigip_tls_handshake *observation) {
    bigip_tls_handshake_summary summary;
    if (!bigip_tls_handshake_get_summary(observation, &summary)) return NULL;
    return tls_summary_value(env, summary);
}

/* Take owned copies of the input before the operation leaves the JavaScript thread. */
static const char *tls_probe_text(napi_env env, napi_value argument, arena *texts, size_t *length) {
    const char *value = text_arg(env, argument, texts);
    if (value == NULL) return NULL;
    if (napi_get_value_string_utf8(env, argument, NULL, 0, length) != napi_ok || strlen(value) != *length) {
        napi_throw_type_error(env, NULL, "TLS probe text cannot contain a NUL");
        return NULL;
    }
    return value;
}

static napi_value start_tls_handshake(napi_env env, const napi_value *args, bool inspect) {
    bool sync, send_sni;
    uint64_t timeout;
    if (napi_get_value_bool(env, args[0], &sync) != napi_ok ||
        napi_get_value_bool(env, args[3], &send_sni) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected the form of the call and whether to send SNI");
        return NULL;
    }
    if (!count_arg(env, args[5], &timeout, "the TLS probe timeout must be a nonnegative integer")) return NULL;
    job *self = new_job(env, OP_TLS_HANDSHAKE, NULL, 0);
    if (self == NULL) return NULL;

    size_t length;
    self->handshake.endpoint = tls_probe_text(env, args[1], &self->texts, &length);
    if (self->handshake.endpoint == NULL) goto invalid;
    self->handshake.name = tls_probe_text(env, args[2], &self->texts, &length);
    if (self->handshake.name == NULL) goto invalid;
    const char *pem = tls_probe_text(env, args[4], &self->texts, &length);
    if (pem == NULL) goto invalid;
    self->handshake.ca_pem = (bigip_bytes){(const uint8_t *)pem, length};
    self->handshake.sni = send_sni ? BIGIP_TLS_SNI_SEND : BIGIP_TLS_SNI_OMIT;
    self->handshake.timeout_ms = timeout;
    if (inspect) {
        self->handshake.inspect = new_callback(env, args[6], TLS_INSPECTION, sync);
        if (self->handshake.inspect == NULL) goto invalid;
    }
    return run_job(env, self, sync);

invalid:
    job_free(env, self);
    return NULL;
}


static napi_value probe_tls_handshake(napi_env env, napi_callback_info info) {
    ARGS(6)
    return start_tls_handshake(env, args, false);
}

static napi_value inspect_tls_handshake(napi_env env, napi_callback_info info) {
    ARGS(7)
    return start_tls_handshake(env, args, true);
}
