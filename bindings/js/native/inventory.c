/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

static bool inventory_size(napi_env env, napi_value value, size_t *out) {
    uint64_t count;
    if (!count_arg(env, value, &count, "expected a positive inventory limit")) return false;
    if (count == 0 || count > SIZE_MAX) {
        napi_throw_range_error(env, NULL, "expected a positive inventory limit within the platform range");
        return false;
    }
    *out = (size_t)count;
    return true;
}

static bool inventory_requests(napi_env env, napi_value input, job *self) {
    uint32_t count;
    if (napi_get_array_length(env, input, &count) != napi_ok || count == 0) {
        napi_throw_type_error(env, NULL, "expected at least one inventory request");
        return false;
    }
    self->inventory_requests = keep(&self->texts, calloc(count, sizeof *self->inventory_requests));
    if (self->inventory_requests == NULL) {
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return false;
    }
    self->inventory_count = count;
    for (uint32_t i = 0; i < count; ++i) {
        napi_value row, item[6];
        if (!element(env, input, i, &row)) return false;
        for (uint32_t j = 0; j < 6; ++j) {
            if (!element(env, row, j, &item[j])) return false;
        }
        bigip_rest_inventory_request *request = &self->inventory_requests[i];
        const char **fields;
        if ((request->authority = text_arg(env, item[0], &self->texts)) == NULL ||
            (request->kind = text_arg(env, item[1], &self->texts)) == NULL ||
            (request->partition = text_arg(env, item[2], &self->texts)) == NULL ||
            !texts_arg(env, item[3], &self->texts, &fields, &request->field_count) ||
            !inventory_size(env, item[4], &request->page_size) ||
            !inventory_size(env, item[5], &request->max_rows)) return false;
        request->fields = fields;
    }
    return true;
}

static napi_value inventory_snapshot(napi_env env, napi_callback_info info) {
    return invoke_over(env, info, OP_INVENTORY_SNAPSHOT);
}

static napi_value inventory_info(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *self = handle_of(env, args[0], H_INVENTORY_SNAPSHOT);
    if (self == NULL) return NULL;
    napi_value value, time;
    napi_create_object(env, &value);
    set_text(env, value, "authority", bigip_view_authority(bigip_inventory_snapshot_view(self->ptr)));
    set_text(env, value, "member", bigip_inventory_snapshot_member(self->ptr));
    set_text(env, value, "version", bigip_inventory_snapshot_version(self->ptr));
    set_text(env, value, "build", bigip_inventory_snapshot_build(self->ptr));
    napi_create_double(env, (double)bigip_inventory_snapshot_read_at_ms(self->ptr), &time);
    napi_set_named_property(env, value, "readAtMilliseconds", time);
    return value;
}

static napi_value inventory_view(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *self = handle_of(env, args[0], H_INVENTORY_SNAPSHOT);
    return self == NULL ? NULL : view_value(env, bigip_inventory_snapshot_view(self->ptr));
}

static napi_value inventory_link(napi_env env, napi_callback_info info) {
    ARGS(3)
    handle *self = handle_of(env, args[0], H_INVENTORY_SNAPSHOT);
    if (self == NULL) return NULL;
    arena texts = {0};
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    char *field = text_arg(env, args[2], &texts);
    const bool parsed = field != NULL && key_arg(env, NULL, args[1], &texts, &key, &error);
    const bigip_observation *row = NULL;
    bigip_inventory_link reason;
    bigip_result result = BIGIP_FAILED;
    if (parsed && key != NULL) {
        result = bigip_inventory_snapshot_link(self->ptr, key, field, &row, &reason, &error);
    }
    bigip_key_free(key);
    arena_free(&texts);
    if (!parsed) return NULL;
    if (result != BIGIP_SUCCEEDED) return failed(env, error);
    const char *reasons[] = {"resolved", "not-configured", "not-found", "not-loaded"};
    napi_value value;
    napi_create_array_with_length(env, 2, &value);
    napi_set_element(env, value, 0, string_or_null(env, reasons[reason]));
    napi_set_element(env, value, 1, row == NULL ? string_or_null(env, NULL) : observation_value(env, row));
    return pair(env, NULL, value);
}

static napi_value inventory_scan(napi_env env, napi_callback_info info) {
    ARGS(4)
    handle *self = handle_of(env, args[0], H_INVENTORY_SNAPSHOT);
    if (self == NULL) return NULL;
    arena texts = {0};
    bigip_inventory_query query = {.project_fields = !is_nullish(env, args[3])};
    const char **fields = NULL;
    bool parsed;
    query.partition = optional_text(env, args[2], &texts, &parsed);
    if (!parsed || (query.kind = text_arg(env, args[1], &texts)) == NULL ||
        (query.project_fields && !texts_arg(env, args[3], &texts, &fields, &query.field_count))) {
        arena_free(&texts);
        return NULL;
    }
    query.fields = fields;
    bigip_inventory_scan *scan = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_inventory_snapshot_scan(self->ptr, &query, NULL, &scan, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, wrap(env, H_INVENTORY_SCAN, scan)) : failed(env, error);
}

static napi_value inventory_search(napi_env env, napi_callback_info info) {
    ARGS(2)
    handle *self = handle_of(env, args[0], H_INVENTORY_SNAPSHOT);
    if (self == NULL) return NULL;
    arena texts = {0};
    const char *query = text_arg(env, args[1], &texts);
    if (query == NULL) {
        arena_free(&texts);
        return NULL;
    }
    bigip_inventory_scan *scan = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_inventory_snapshot_search_json(self->ptr, query, NULL, &scan, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, wrap(env, H_INVENTORY_SCAN, scan)) : failed(env, error);
}

static napi_value inventory_coverage(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *self = handle_of(env, args[0], H_INVENTORY_SCAN);
    if (self == NULL) return NULL;
    napi_value value;
    napi_get_boolean(env, bigip_inventory_scan_has_coverage(self->ptr), &value);
    return value;
}

static napi_value inventory_shares_revision(napi_env env, napi_callback_info info) {
    ARGS(2)
    handle *first = handle_of(env, args[0], H_INVENTORY_SCAN);
    if (first == NULL) return NULL;
    handle *second = handle_of(env, args[1], H_INVENTORY_SCAN);
    if (second == NULL) return NULL;
    napi_value value;
    napi_get_boolean(env, bigip_inventory_scans_share_revision(first->ptr, second->ptr), &value);
    return value;
}

static napi_value inventory_page(napi_env env, napi_callback_info info) {
    ARGS(3)
    handle *scan = handle_of(env, args[0], H_INVENTORY_SCAN);
    size_t limit;
    if (scan == NULL || !inventory_size(env, args[1], &limit)) return NULL;
    handle *after = NULL;
    if (!is_nullish(env, args[2]) && (after = handle_of(env, args[2], H_INVENTORY_CURSOR)) == NULL) return NULL;
    bigip_inventory_page *page = NULL;
    bigip_error *error = NULL;
    if (bigip_inventory_scan_page(scan->ptr, limit, after != NULL ? after->ptr : NULL, NULL, &page, &error)
        != BIGIP_SUCCEEDED) return failed(env, error);

    napi_value value, rows;
    const size_t row_count = bigip_inventory_page_count(page);
    napi_create_array_with_length(env, 2, &value);
    napi_create_array_with_length(env, row_count, &rows);
    for (size_t i = 0; i < row_count; ++i) {
        napi_set_element(env, rows, (uint32_t)i, observation_value(env, bigip_inventory_page_at(page, i)));
    }
    napi_set_element(env, value, 0, rows);
    bigip_inventory_cursor *next = bigip_inventory_cursor_copy(bigip_inventory_page_next(page));
    bigip_inventory_page_free(page);
    napi_value cursor = next == NULL ? string_or_null(env, NULL) : wrap(env, H_INVENTORY_CURSOR, next);
    if (cursor == NULL) return NULL;
    napi_set_element(env, value, 1, cursor);
    return pair(env, NULL, value);
}
