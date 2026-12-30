/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

static bool http_probe_text(napi_env env, napi_value argument, arena *texts, size_t limit, bigip_bytes *out) {
    size_t length;
    if (napi_get_value_string_utf8(env, argument, NULL, 0, &length) != napi_ok || length > limit) {
        napi_throw_type_error(env, NULL, "expected bounded HTTP probe text");
        return false;
    }
    const char *value = text_arg(env, argument, texts);
    if (value == NULL) return false;
    if (strlen(value) != length) {
        napi_throw_type_error(env, NULL, "HTTP probe text cannot contain a NUL");
        return false;
    }
    *out = (bigip_bytes){(const uint8_t *)value, length};
    return true;
}

static bool http_probe_pin(napi_env env, napi_value value, arena *texts, bigip_bytes *out) {
    if (is_nullish(env, value)) return true;
    void *bytes;
    size_t length;
    napi_typedarray_type type;
    napi_value backing;
    bool ordinary, detached;
    if (napi_get_typedarray_info(env, value, &type, &length, &bytes, &backing, NULL) != napi_ok ||
        type != napi_uint8_array || length != 32 || bytes == NULL ||
        napi_is_arraybuffer(env, backing, &ordinary) != napi_ok || !ordinary ||
        napi_is_detached_arraybuffer(env, backing, &detached) != napi_ok || detached) {
        napi_throw_type_error(env, NULL, "expected 32 fingerprint bytes in a live, non-shared Uint8Array");
        return false;
    }
    void *copy = keep(texts, malloc(length));
    if (copy == NULL) {
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return false;
    }
    memcpy(copy, bytes, length);
    *out = (bigip_bytes){copy, length};
    return true;
}

static napi_value observe_http(napi_env env, napi_callback_info info) {
    ARGS(13)
    bool sync;
    uint64_t timeout, protocol, method, trust;
    if (napi_get_value_bool(env, args[0], &sync) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected the form of the HTTP probe call");
        return NULL;
    }
    if (!count_arg(env, args[9], &protocol, "expected an HTTP probe protocol") ||
        !count_arg(env, args[10], &method, "expected an HTTP probe method") ||
        !count_arg(env, args[11], &trust, "expected an HTTP probe trust mode") ||
        !count_arg(env, args[12], &timeout, "expected an HTTP probe timeout in milliseconds")) return NULL;
    if (protocol > UINT32_MAX || method > UINT32_MAX || trust > UINT32_MAX) {
        napi_throw_range_error(env, NULL, "invalid HTTP probe protocol, method or trust mode");
        return NULL;
    }
    job *self = new_job(env, OP_HTTP_PROBE, NULL, 0);
    if (self == NULL) return NULL;
    bigip_http_probe_request *request = &self->http_probe;
    request->timeout_ms = timeout;
    request->protocol = (uint32_t)protocol;
    request->method = (uint32_t)method;
    request->trust = (uint32_t)trust;
    if (!http_probe_text(env, args[1], &self->texts, 128, &request->endpoint) ||
        !http_probe_text(env, args[2], &self->texts, 1024, &request->vantage) ||
        !http_probe_text(env, args[3], &self->texts, 1024, &request->scope_revision) ||
        !http_probe_text(env, args[4], &self->texts, 260, &request->authority) ||
        !http_probe_text(env, args[5], &self->texts, 1024, &request->resource) ||
        !http_probe_text(env, args[6], &self->texts, 260, &request->http_host) ||
        !http_probe_text(env, args[7], &self->texts, 64 * 1024, &request->ca_pem) ||
        !http_probe_pin(env, args[8], &self->texts, &request->leaf_sha256)) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

static bool http_set_text(napi_env env, napi_value object, const char *key, bigip_bytes text, bool optional) {
    napi_value value;
    const napi_status status = optional && text.length == 0 ? napi_get_null(env, &value) :
        napi_create_string_utf8(env, text.length ? (const char *)text.data : "", text.length, &value);
    return status == napi_ok && napi_set_named_property(env, object, key, value) == napi_ok;
}

static napi_value http_probe_trust(napi_env env, const bigip_http_probe_summary *summary) {
    napi_value value, leaf, roots;
    if (summary->trust == BIGIP_HTTP_PROBE_PLAIN) {
        return napi_get_null(env, &value) == napi_ok ? value : NULL;
    }
    if (summary->trust != BIGIP_HTTP_PROBE_TLS ||
        summary->leaf_sha256.length != 32 || summary->leaf_sha256.data == NULL ||
        (summary->roots_sha256.length != 0 &&
            (summary->roots_sha256.length != 32 || summary->roots_sha256.data == NULL)) ||
        napi_create_object(env, &value) != napi_ok ||
        napi_create_buffer_copy(env, 32, summary->leaf_sha256.data, NULL, &leaf) != napi_ok ||
        (summary->roots_sha256.length == 0 ? napi_get_null(env, &roots) :
            napi_create_buffer_copy(env, 32, summary->roots_sha256.data, NULL, &roots)) != napi_ok ||
        !http_set_text(env, value, "name", summary->verified_name, false) ||
        napi_set_named_property(env, value, "leafSHA256", leaf) != napi_ok ||
        napi_set_named_property(env, value, "rootsSHA256", roots) != napi_ok) return NULL;
    return value;
}

static napi_value http_probe_headers(napi_env env, const bigip_http_probe_evidence *evidence) {
    const size_t count = bigip_http_probe_header_count(evidence);
    napi_value result;
    if (count > UINT32_MAX || napi_create_array_with_length(env, count, &result) != napi_ok) return NULL;
    for (uint32_t i = 0; i < (uint32_t)count; ++i) {
        bigip_bytes key, value;
        napi_value pair, name, text;
        if (!bigip_http_probe_get_header(evidence, i, &key, &value) ||
            napi_create_array_with_length(env, 2, &pair) != napi_ok ||
            napi_create_string_utf8(env, (const char *)key.data, key.length, &name) != napi_ok ||
            napi_create_string_utf8(env, value.length ? (const char *)value.data : "", value.length, &text) != napi_ok ||
            napi_set_element(env, pair, 0, name) != napi_ok || napi_set_element(env, pair, 1, text) != napi_ok ||
            napi_set_element(env, result, i, pair) != napi_ok) return NULL;
    }
    return result;
}

static napi_value http_probe_value(napi_env env, const bigip_http_probe_evidence *evidence) {
    bigip_http_probe_summary info;
    napi_value value, status, requested, observed, method, elapsed, seconds, nanos;
    if (!bigip_http_probe_get_summary(evidence, &info) ||
        napi_create_object(env, &value) != napi_ok ||
        napi_create_uint32(env, info.status, &status) != napi_ok ||
        napi_create_uint32(env, info.requested_protocol, &requested) != napi_ok ||
        napi_create_uint32(env, info.observed_protocol, &observed) != napi_ok ||
        napi_create_uint32(env, info.method, &method) != napi_ok ||
        napi_create_array_with_length(env, 2, &elapsed) != napi_ok ||
        napi_create_bigint_uint64(env, info.headers_elapsed_seconds, &seconds) != napi_ok ||
        napi_create_uint32(env, info.headers_elapsed_nanoseconds, &nanos) != napi_ok ||
        napi_set_element(env, elapsed, 0, seconds) != napi_ok ||
        napi_set_element(env, elapsed, 1, nanos) != napi_ok) return NULL;
    const napi_value trust = http_probe_trust(env, &info);
    const napi_value headers = http_probe_headers(env, evidence);
    if (trust == NULL || headers == NULL ||
        !http_set_text(env, value, "vantage", info.vantage, false) ||
        !http_set_text(env, value, "scopeRevision", info.scope_revision, false) ||
        !http_set_text(env, value, "endpoint", info.endpoint, false) ||
        !http_set_text(env, value, "authority", info.authority, false) ||
        !http_set_text(env, value, "resource", info.resource, false) ||
        !http_set_text(env, value, "httpHost", info.http_host, true) ||
        !http_set_text(env, value, "peer", info.peer, false) ||
        !http_set_text(env, value, "local", info.local, true) ||
        napi_set_named_property(env, value, "status", status) != napi_ok ||
        napi_set_named_property(env, value, "requestedProtocol", requested) != napi_ok ||
        napi_set_named_property(env, value, "observedProtocol", observed) != napi_ok ||
        napi_set_named_property(env, value, "method", method) != napi_ok ||
        napi_set_named_property(env, value, "startedAt", certificate_timestamp(env, info.started_at)) != napi_ok ||
        napi_set_named_property(env, value, "headersElapsed", elapsed) != napi_ok ||
        napi_set_named_property(env, value, "verified", trust) != napi_ok ||
        napi_set_named_property(env, value, "headers", headers) != napi_ok) return NULL;
    return value;
}
