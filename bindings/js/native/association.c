/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

typedef struct {
    bigip_association_evidence evidence;
    bigip_workload_association *rows;
    uint32_t count;
} association_source;

struct association_reply {
    arena texts;
    association_source *sources;
    uint32_t count;
};

static bool key_arg(napi_env env, const handle *device, napi_value value, arena *texts,
                    bigip_key **key, bigip_error **error);

static void association_reply_free(association_reply *reply) {
    for (uint32_t i = 0; i < reply->count; ++i) {
        association_source *source = &reply->sources[i];
        if (source->rows == NULL) continue;
        for (uint32_t j = 0; j < source->count; ++j)
            bigip_key_free((bigip_key *)source->rows[j].object.key);
    }
    arena_free(&reply->texts);
}

static bool association_tuple(napi_env env, napi_value value, uint32_t count, napi_value *parts) {
    uint32_t length;
    if (napi_get_array_length(env, value, &length) != napi_ok || length != count) {
        napi_throw_type_error(env, NULL, "expected a workload association tuple");
        return false;
    }
    for (uint32_t i = 0; i < count; ++i) {
        if (napi_get_element(env, value, i, &parts[i]) != napi_ok) return false;
    }
    return true;
}

static bool association_workload_arg(napi_env env, const napi_value *parts, arena *texts, bigip_workload_id *workload) {
    workload->provider = text_arg(env, parts[0], texts);
    if (workload->provider == NULL) return false;
    workload->name = text_arg(env, parts[1], texts);
    return workload->name != NULL;
}

static bool association_object_arg(napi_env env, const napi_value *parts, arena *texts, bigip_association_object *object) {
    object->authority = text_arg(env, parts[0], texts);
    if (object->authority == NULL) return false;
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    const bool read = key_arg(env, NULL, parts[1], texts, &key, &error);
    bigip_error_free(error);
    object->key = key;
    if (read && key == NULL) napi_throw_type_error(env, NULL, "expected an association object key");
    return read && key != NULL;
}

static bool association_row_arg(napi_env env, napi_value value, arena *texts, bigip_workload_association *row) {
    napi_value parts[5];
    if (!association_tuple(env, value, 5, parts) ||
        !association_workload_arg(env, parts, texts, &row->workload) ||
        !association_object_arg(env, &parts[2], texts, &row->object)) return false;
    bool ok;
    row->ambiguity = optional_text(env, parts[4], texts, &ok);
    return ok;
}

static bool association_source_arg(napi_env env, napi_value value, arena *texts, association_source *source) {
    napi_value parts[4];
    bool ok;
    if (!association_tuple(env, value, 4, parts)) return false;
    source->evidence.source = text_arg(env, parts[0], texts);
    if (source->evidence.source == NULL) return false;
    source->evidence.revision = optional_text(env, parts[1], texts, &ok);
    if (!ok) return false;
    source->evidence.partial_reason = optional_text(env, parts[2], texts, &ok);
    if (!ok || napi_get_array_length(env, parts[3], &source->count) != napi_ok) return false;
    if (source->count == 0) return true;
    source->rows = keep(texts, calloc(source->count, sizeof *source->rows));
    if (source->rows == NULL) return false;
    for (uint32_t i = 0; i < source->count; ++i) {
        napi_value row;
        if (napi_get_element(env, parts[3], i, &row) != napi_ok ||
            !association_row_arg(env, row, texts, &source->rows[i])) return false;
    }
    return true;
}

static bool association_reply_arg(napi_env env, napi_value value, association_reply *reply) {
    uint32_t count;
    if (napi_get_array_length(env, value, &count) != napi_ok) return false;
    if (count == 0) return true;
    reply->sources = keep(&reply->texts, calloc(count, sizeof *reply->sources));
    if (reply->sources == NULL) return false;
    reply->count = count;
    for (uint32_t i = 0; i < count; ++i) {
        napi_value entry;
        if (napi_get_element(env, value, i, &entry) != napi_ok ||
            !association_source_arg(env, entry, &reply->texts, &reply->sources[i])) return false;
    }
    return true;
}

/* Parse JS values before locking the slot, so a failing or reentrant getter
 * cannot leave a lock held. Only copy the reply while the worker is waiting. */
static napi_value slot_association_answer(napi_env env, napi_callback_info info) {
    ARGS(2)
    slot *self = slot_of(env, args[0]);
    if (self == NULL) return NULL;
    bool pending;
    pthread_mutex_lock(&self->lock);
    pending = self->association != NULL && self->state == S_WAITS;
    pthread_mutex_unlock(&self->lock);
    bool accepted = false;
    association_reply reply = {0};
    if (pending && association_reply_arg(env, args[1], &reply)) {
        pthread_mutex_lock(&self->lock);
        if (self->state == S_WAITS) {
            *self->association = reply;
            reply = (association_reply){0};
            self->state = S_ANSWERED;
            pthread_cond_signal(&self->changed);
            accepted = true;
        }
        pthread_mutex_unlock(&self->lock);
    }
    association_reply_free(&reply);
    napi_value result;
    return napi_get_boolean(env, accepted, &result) == napi_ok ? result : NULL;
}

static bool observe_association(void *context, const bigip_association_lookup *lookup,
                                bigip_association_answer *answer) {
    /* The callback has its own immutable copy of the exact admitted lookup. */
    (void)lookup;
    if (!bigip_association_answer_active(answer)) return false;
    slot *pending = new_slot(context);
    if (pending == NULL) return false;
    association_reply reply = {0};
    pending->association = &reply;
    bool ok = call_program(pending);
    for (uint32_t i = 0; ok && i < reply.count; ++i) {
        const association_source *source = &reply.sources[i];
        ok = bigip_association_answer_add(answer, &source->evidence, source->rows, source->count);
    }
    association_reply_free(&reply);
    return ok;
}

static napi_value association_array(napi_env env, const napi_value *parts, uint32_t count) {
    napi_value result;
    if (napi_create_array_with_length(env, count, &result) != napi_ok) return NULL;
    for (uint32_t i = 0; i < count; ++i) {
        if (parts[i] == NULL || napi_set_element(env, result, i, parts[i]) != napi_ok) return NULL;
    }
    return result;
}

static napi_value association_report_value(napi_env env, const bigip_association_report *report) {
    const size_t count = bigip_association_report_count(report);
    napi_value sources;
    if (count > UINT32_MAX || napi_create_array_with_length(env, count, &sources) != napi_ok) return NULL;
    for (uint32_t i = 0; i < count; ++i) {
        bigip_association_evidence evidence;
        size_t rows;
        napi_value entries;
        if (!bigip_association_report_source_at(report, i, &evidence, &rows) || rows > UINT32_MAX ||
            napi_create_array_with_length(env, rows, &entries) != napi_ok) return NULL;
        for (uint32_t j = 0; j < rows; ++j) {
            bigip_workload_association row;
            if (!bigip_association_report_association_at(report, i, j, &row)) return NULL;
            napi_value parts[] = {string_or_null(env, row.workload.provider), string_or_null(env, row.workload.name),
                string_or_null(env, row.object.authority), key_value(env, row.object.key),
                string_or_null(env, row.ambiguity)};
            napi_value entry = association_array(env, parts, 5);
            if (entry == NULL || napi_set_element(env, entries, j, entry) != napi_ok) return NULL;
        }
        napi_value parts[] = {string_or_null(env, evidence.source), string_or_null(env, evidence.revision),
                              string_or_null(env, evidence.partial_reason), entries};
        napi_value item = association_array(env, parts, 4);
        if (item == NULL || napi_set_element(env, sources, i, item) != napi_ok) return NULL;
    }
    return sources;
}
