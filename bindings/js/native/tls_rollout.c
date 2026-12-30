/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

static bool tls_text(napi_env env, napi_value object, const char *name, arena *inputs,
                     const char **out, bool optional) {
    napi_value value;
    if (napi_get_named_property(env, object, name, &value) != napi_ok) return false;
    *out = NULL;
    if (optional && is_nullish(env, value)) return true;
    char *text = text_arg(env, value, inputs);
    if (text == NULL) return false;
    size_t bytes;
    if (napi_get_value_string_utf8(env, value, NULL, 0, &bytes) != napi_ok || strlen(text) != bytes) {
        napi_throw_type_error(env, NULL, "TLS rollout text cannot contain a NUL");
        return false;
    }
    *out = text;
    return true;
}

static bool tls_uint64(napi_env env, napi_value value, uint64_t *out) {
    bool lossless = false;
    if (napi_get_value_bigint_uint64(env, value, out, &lossless) == napi_ok && lossless) return true;
    napi_throw_range_error(env, NULL, "TLS rollout time must be an unsigned 64-bit bigint");
    return false;
}

static bool tls_time(napi_env env, napi_value object, const char *name, uint64_t *out) {
    napi_value value;
    return napi_get_named_property(env, object, name, &value) == napi_ok && tls_uint64(env, value, out);
}

static bool tls_bool(napi_env env, napi_value object, const char *name, bool *out) {
    napi_value value;
    return napi_get_named_property(env, object, name, &value) == napi_ok &&
        napi_get_value_bool(env, value, out) == napi_ok;
}

static bool tls_path_value(napi_env env, napi_value value, arena *inputs, bigip_tls_serving_path *out) {
    const char *selector;
    if (!tls_text(env, value, "selector", inputs, &selector, false) ||
        !tls_text(env, value, "member", inputs, &out->member, false) ||
        !tls_text(env, value, "listener", inputs, &out->listener, false) ||
        !tls_text(env, value, "selectorObject", inputs, &out->selector_object, true) ||
        !tls_text(env, value, "serverName", inputs, &out->server_name, true)) return false;
    if (strcmp(selector, "sni") == 0) out->selector = BIGIP_TLS_SELECTOR_SNI;
    else if (strcmp(selector, "default-profile") == 0) out->selector = BIGIP_TLS_SELECTOR_DEFAULT_PROFILE;
    else if (strcmp(selector, "irule") == 0) out->selector = BIGIP_TLS_SELECTOR_IRULE;
    else if (strcmp(selector, "ltm-policy") == 0) out->selector = BIGIP_TLS_SELECTOR_LTM_POLICY;
    else {
        napi_throw_type_error(env, NULL, "unknown TLS rollout selector");
        return false;
    }
    return true;
}

static bool tls_path(napi_env env, napi_value object, arena *inputs, bigip_tls_serving_path *out) {
    napi_value value;
    return napi_get_named_property(env, object, "path", &value) == napi_ok &&
        tls_path_value(env, value, inputs, out);
}

static bool tls_leaf(napi_env env, napi_value value, arena *inputs, bigip_tls_rollout_leaf *out) {
    return tls_text(env, value, "serial", inputs, &out->serial, false) &&
        tls_text(env, value, "sha256", inputs, &out->sha256, false);
}

static bool tls_optional_leaf(napi_env env, napi_value object, arena *inputs,
                              const bigip_tls_rollout_leaf **out) {
    napi_value value;
    if (napi_get_named_property(env, object, "leaf", &value) != napi_ok) return false;
    *out = NULL;
    if (is_nullish(env, value)) return true;
    bigip_tls_rollout_leaf *leaf = keep(inputs, malloc(sizeof *leaf));
    if (leaf == NULL || !tls_leaf(env, value, inputs, leaf)) return false;
    *out = leaf;
    return true;
}

static bool tls_required(napi_env env, napi_value value, arena *inputs, void *target) {
    bigip_tls_required_selection *out = target;
    return tls_path(env, value, inputs, &out->path) &&
        tls_text(env, value, "selectorDigest", inputs, &out->selector_digest, false) &&
        tls_text(env, value, "verificationName", inputs, &out->verification_name, false) &&
        tls_text(env, value, "trustRevision", inputs, &out->trust_revision, false);
}

static bool tls_configured(napi_env env, napi_value value, arena *inputs, void *target) {
    bigip_tls_configured_selection *out = target;
    return tls_path(env, value, inputs, &out->path) &&
        tls_time(env, value, "observedAt", &out->observed_at) &&
        tls_text(env, value, "selectorDigest", inputs, &out->selector_digest, true) &&
        tls_optional_leaf(env, value, inputs, &out->leaf);
}

static bool tls_handshake(napi_env env, napi_value value, arena *inputs, void *target) {
    bigip_tls_handshake_proof *out = target;
    return tls_text(env, value, "generation", inputs, &out->generation, false) &&
        tls_text(env, value, "scopeRevision", inputs, &out->scope_revision, false) &&
        tls_path(env, value, inputs, &out->path) &&
        tls_text(env, value, "servingMember", inputs, &out->serving_member, true) &&
        tls_time(env, value, "observedAt", &out->observed_at) &&
        tls_bool(env, value, "freshHandshake", &out->fresh_handshake) &&
        tls_optional_leaf(env, value, inputs, &out->leaf) &&
        tls_text(env, value, "selectorDigest", inputs, &out->selector_digest, true) &&
        tls_bool(env, value, "chainVerified", &out->chain_verified) &&
        tls_text(env, value, "trustRevision", inputs, &out->trust_revision, true) &&
        tls_text(env, value, "verifiedName", inputs, &out->verified_name, true);
}

typedef bool (*tls_element_decoder)(napi_env, napi_value, arena *, void *);

static void *tls_array(napi_env env, napi_value value, arena *inputs, size_t width, size_t *count,
                       tls_element_decoder decode) {
    uint32_t length;
    if (napi_get_array_length(env, value, &length) != napi_ok) return NULL;
    unsigned char *items = keep(inputs, calloc(length ? length : 1, width));
    if (items == NULL) return NULL;
    for (uint32_t i = 0; i < length; ++i) {
        napi_value item;
        if (napi_get_element(env, value, i, &item) != napi_ok ||
            !decode(env, item, inputs, items + (size_t)i * width)) return NULL;
    }
    *count = length;
    return items;
}

static bool tls_request(napi_env env, napi_value object, arena *inputs, bigip_tls_rollout_request *out) {
    napi_value leaf, required;
    if (!tls_text(env, object, "generation", inputs, &out->generation, false) ||
        !tls_text(env, object, "scopeRevision", inputs, &out->scope_revision, false) ||
        napi_get_named_property(env, object, "expectedLeaf", &leaf) != napi_ok ||
        !tls_leaf(env, leaf, inputs, &out->expected_leaf) ||
        !tls_time(env, object, "evidenceNotBefore", &out->evidence_not_before) ||
        !tls_time(env, object, "leafExpiresAt", &out->leaf_expires_at) ||
        !tls_time(env, object, "maxEvidenceAge", &out->max_evidence_age) ||
        napi_get_named_property(env, object, "required", &required) != napi_ok) return false;
    out->required = tls_array(env, required, inputs, sizeof *out->required, &out->required_count, tls_required);
    return out->required != NULL;
}

static bool tls_inventory(napi_env env, napi_value object, arena *inputs, bigip_tls_configured_inventory *out) {
    napi_value selections;
    if (!tls_text(env, object, "scopeRevision", inputs, &out->scope_revision, false) ||
        !tls_bool(env, object, "complete", &out->complete) ||
        napi_get_named_property(env, object, "selections", &selections) != napi_ok) return false;
    out->selections = tls_array(env, selections, inputs, sizeof *out->selections, &out->selection_count, tls_configured);
    return out->selections != NULL;
}

static napi_value tls_report_value(napi_env env, const bigip_tls_rollout_report *report) {
    bigip_tls_rollout_summary summary;
    napi_value value, timestamp, holds, selections;
    const size_t hold_count = bigip_tls_rollout_hold_count(report);
    const size_t selection_count = bigip_tls_rollout_selection_count(report);
    if (!bigip_tls_rollout_get_summary(report, &summary) ||
        napi_create_object(env, &value) != napi_ok ||
        napi_create_bigint_uint64(env, summary.evaluated_at, &timestamp) != napi_ok ||
        napi_create_array_with_length(env, hold_count, &holds) != napi_ok ||
        napi_create_array_with_length(env, selection_count, &selections) != napi_ok) return NULL;
    set_text(env, value, "generation", summary.generation);
    set_text(env, value, "reviewedScopeRevision", summary.reviewed_scope_revision);
    set_text(env, value, "observedScopeRevision", summary.observed_scope_revision);
    set_bool(env, value, "complete", summary.complete);
    napi_set_named_property(env, value, "evaluatedAt", timestamp);
    for (size_t i = 0; i < hold_count; ++i) {
        napi_value hold;
        if (napi_create_uint32(env, bigip_tls_rollout_hold_at(report, i), &hold) != napi_ok ||
            napi_set_element(env, holds, (uint32_t)i, hold) != napi_ok) return NULL;
    }
    for (size_t i = 0; i < selection_count; ++i) {
        bigip_tls_selection_verification selection;
        napi_value row, path, selector, status;
        if (!bigip_tls_rollout_selection_at(report, i, &selection) ||
            napi_create_object(env, &row) != napi_ok ||
            napi_create_object(env, &path) != napi_ok ||
            napi_create_uint32(env, selection.path.selector, &selector) != napi_ok ||
            napi_create_uint32(env, selection.status, &status) != napi_ok) return NULL;
        set_text(env, path, "member", selection.path.member);
        set_text(env, path, "listener", selection.path.listener);
        set_text(env, path, "selectorObject", selection.path.selector_object);
        set_text(env, path, "serverName", selection.path.server_name);
        napi_set_named_property(env, path, "selector", selector);
        napi_set_named_property(env, row, "path", path);
        napi_set_named_property(env, row, "status", status);
        if (napi_set_element(env, selections, (uint32_t)i, row) != napi_ok) return NULL;
    }
    napi_set_named_property(env, value, "scopeHolds", holds);
    napi_set_named_property(env, value, "selections", selections);
    return value;
}

static napi_value verify_tls_rollout(napi_env env, napi_callback_info info) {
    ARGS(4)
    arena inputs = {0};
    uint64_t now;
    bigip_tls_rollout_request request = {0};
    bigip_tls_configured_inventory inventory = {0};
    size_t proof_count = 0;
    const bigip_tls_handshake_proof *proofs;
    if (!tls_uint64(env, args[3], &now) ||
        !tls_request(env, args[0], &inputs, &request) ||
        !tls_inventory(env, args[1], &inputs, &inventory) ||
        (proofs = tls_array(env, args[2], &inputs, sizeof *proofs, &proof_count, tls_handshake)) == NULL) {
        arena_free(&inputs);
        bool pending;
        if (napi_is_exception_pending(env, &pending) == napi_ok && !pending)
            napi_throw_type_error(env, NULL, "invalid TLS rollout evidence");
        return NULL;
    }
    bigip_error *error = NULL;
    bigip_tls_rollout_report *report = NULL;
    bigip_result result = bigip_tls_verify_rollout(&request, &inventory, proofs, proof_count, now, &report, &error);
    arena_free(&inputs);
    if (result != BIGIP_SUCCEEDED) {
        bigip_tls_rollout_free(report);
        return failed(env, error);
    }
    napi_value value = tls_report_value(env, report);
    bigip_tls_rollout_free(report);
    if (value == NULL) {
        napi_throw_error(env, NULL, "cannot read native TLS rollout report");
        return NULL;
    }
    return pair(env, NULL, value);
}
