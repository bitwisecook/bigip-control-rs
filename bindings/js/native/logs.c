/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

static napi_value log_open(napi_env env, napi_callback_info info) {
    ARGS(5)
    arena texts = {0};
    uint32_t source;
    if (napi_get_value_uint32(env, args[0], &source) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected a log source");
        return NULL;
    }
    const char *fields[4];
    for (size_t i = 0; i < 4; ++i) {
        if ((fields[i] = text_arg(env, args[i + 1], &texts)) == NULL) {
            arena_free(&texts);
            return NULL;
        }
    }
    const bigip_log_origin origin = {source, fields[0], fields[1], fields[2], fields[3]};
    bigip_log_reader *reader = NULL;
    bigip_error *error = NULL;
    const uint32_t status = bigip_log_reader_new(&origin, &reader, &error);
    arena_free(&texts);
    return status == BIGIP_SUCCEEDED ? pair(env, NULL, wrap(env, H_LOG, reader)) : failed(env, error);
}

static napi_value log_rows(napi_env env, bigip_log_batch *batch) {
    const size_t count = bigip_log_batch_count(batch);
    napi_value rows;
    if (napi_create_array_with_length(env, count, &rows) != napi_ok) rows = NULL;
    for (uint32_t i = 0; rows != NULL && i < count; ++i) {
        bigip_log_evidence hint;
        napi_value row, kind;
        if (!bigip_log_batch_at(batch, i, &hint) || napi_create_object(env, &row) != napi_ok ||
            napi_create_uint32(env, hint.kind, &kind) != napi_ok ||
            napi_set_named_property(env, row, "kind", kind) != napi_ok ||
            napi_set_element(env, rows, i, row) != napi_ok) {
            rows = NULL;
            break;
        }
        set_text(env, row, "code", hint.code);
        set_text(env, row, "pool", hint.pool);
        set_text(env, row, "member", hint.member);
    }
    bigip_log_batch_free(batch);
    if (rows != NULL) return pair(env, NULL, rows);
    napi_throw_error(env, NULL, "could not return native log evidence");
    return NULL;
}

static napi_value log_push(napi_env env, napi_callback_info info) {
    ARGS(3)
    handle *self = handle_of(env, args[0], H_LOG);
    uint64_t received_at;
    if (self == NULL || !count_arg(env, args[2], &received_at, "invalid log receipt time")) return NULL;
    void *bytes;
    size_t length;
    napi_typedarray_type type;
    napi_value backing;
    bool ordinary, detached;
    // A SharedArrayBuffer can change during a Rust borrow.
    if (napi_get_typedarray_info(env, args[1], &type, &length, &bytes, &backing, NULL) != napi_ok ||
        type != napi_uint8_array || napi_is_arraybuffer(env, backing, &ordinary) != napi_ok ||
        !ordinary || napi_is_detached_arraybuffer(env, backing, &detached) != napi_ok || detached) {
        napi_throw_type_error(env, NULL, "expected a Uint8Array with a live ArrayBuffer");
        return NULL;
    }
    bigip_log_batch *batch = NULL;
    bigip_error *error = NULL;
    const uint32_t status = bigip_log_reader_push(self->ptr, bytes, length, received_at, &batch, &error);
    return status == BIGIP_SUCCEEDED ? log_rows(env, batch) : failed(env, error);
}

static napi_value log_interrupted(napi_env env, napi_callback_info info) {
    ARGS(2)
    handle *self = handle_of(env, args[0], H_LOG);
    uint64_t received_at;
    if (self == NULL || !count_arg(env, args[1], &received_at, "invalid log receipt time")) return NULL;
    bigip_log_batch *batch = NULL;
    bigip_error *error = NULL;
    const uint32_t status = bigip_log_reader_interrupted(self->ptr, received_at, &batch, &error);
    return status == BIGIP_SUCCEEDED ? log_rows(env, batch) : failed(env, error);
}
