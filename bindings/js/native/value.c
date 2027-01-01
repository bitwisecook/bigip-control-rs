/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The values for JavaScript of what the library gives: data, errors, views, previews, runs, outcomes,
 * prepared transactions and claims. A call gives [error, value].
 */

static napi_value string_or_null(napi_env env, const char *text) {
    napi_value value;
    if (text == NULL) napi_get_null(env, &value);
    else napi_create_string_utf8(env, text, NAPI_AUTO_LENGTH, &value);
    return value;
}

static napi_value ucs_receipt_value(napi_env env, const bigip_ucs_receipt *receipt) {
    bigip_ucs_receipt_info info;
    napi_value object, size;
    if (!bigip_ucs_receipt_get_info(receipt, &info) || napi_create_object(env, &object) != napi_ok ||
        napi_create_bigint_uint64(env, info.size, &size) != napi_ok ||
        napi_set_named_property(env, object, "size", size) != napi_ok) return NULL;
    const bigip_bytes texts[] = {info.device.member, info.device.version, info.device.build, info.sha256};
    const char *const names[] = {"member", "version", "build", "sha256"};
    for (size_t i = 0; i < sizeof texts / sizeof *texts; ++i) {
        napi_value text;
        if (napi_create_string_utf8(env, (const char *)texts[i].data, texts[i].length, &text) != napi_ok ||
            napi_set_named_property(env, object, names[i], text) != napi_ok) return NULL;
    }
    return object;
}

static void set_text(napi_env env, napi_value object, const char *name, const char *text) {
    napi_set_named_property(env, object, name, string_or_null(env, text));
}

static void set_bool(napi_env env, napi_value object, const char *name, bool flag) {
    napi_value value;
    napi_get_boolean(env, flag, &value);
    napi_set_named_property(env, object, name, value);
}

static napi_value data_value(napi_env env, const bigip_data *data) {
    static const char *const names[] = {"none", "text", "integer", "flag", "address", "endpoint", "list"};
    napi_value object, value;
    if (data == NULL || data->type == BIGIP_DATA_NONE || data->type > BIGIP_DATA_LIST) {
        napi_get_null(env, &object);
        return object;
    }
    napi_create_object(env, &object);
    set_text(env, object, "type", names[data->type]);
    switch (data->type) {
    case BIGIP_DATA_INTEGER:
        napi_create_bigint_int64(env, data->integer, &value);
        napi_set_named_property(env, object, "value", value);
        break;
    case BIGIP_DATA_FLAG:
        set_bool(env, object, "value", data->flag);
        break;
    case BIGIP_DATA_LIST:
        napi_create_array_with_length(env, data->count, &value);
        for (size_t i = 0; i < data->count; ++i) {
            napi_set_element(env, value, (uint32_t)i, data_value(env, &data->items[i]));
        }
        napi_set_named_property(env, object, "items", value);
        set_text(env, object, "text", data->text);
        break;
    default:
        set_text(env, object, "value", data->text);
        break;
    }
    return object;
}

static napi_value error_value(napi_env env, const bigip_error *error) {
    napi_value object, status;
    if (error == NULL) {
        napi_get_null(env, &object);
        return object;
    }
    napi_create_object(env, &object);
    set_text(env, object, "kind", bigip_error_kind(error));
    set_text(env, object, "code", bigip_error_code(error));
    set_text(env, object, "class", bigip_error_class(error));
    set_text(env, object, "message", bigip_error_message(error));
    set_text(env, object, "retry", bigip_error_retry(error));
    set_text(env, object, "delivery", bigip_error_delivery(error));
    set_bool(env, object, "retryable", bigip_error_retryable(error));
    set_text(env, object, "run", bigip_error_run(error));
    set_text(env, object, "attempt", bigip_error_attempt(error));
    set_text(env, object, "winner", bigip_error_winner(error));
    set_text(env, object, "record", bigip_error_record(error));
    set_text(env, object, "operation", bigip_error_operation(error));
    set_text(env, object, "device", bigip_error_device(error));
    set_text(env, object, "source", bigip_error_source(error));
    set_text(env, object, "step", bigip_error_step(error));
    const uint16_t native = bigip_error_native_status(error);
    if (native == 0) napi_get_null(env, &status);
    else napi_create_uint32(env, native, &status);
    napi_set_named_property(env, object, "nativeStatus", status);
    napi_value after;
    const uint64_t seconds = bigip_error_retry_after(error);
    if (seconds == 0) napi_get_null(env, &after);
    else napi_create_double(env, (double)seconds, &after);
    napi_set_named_property(env, object, "retryAfter", after);
    /* The error lends its cause: the chain stays valid until the caller frees the error. */
    napi_set_named_property(env, object, "cause", error_value(env, bigip_error_cause(error)));
    return object;
}

/* [error, value]: the form of each result. */
static napi_value pair(napi_env env, napi_value error, napi_value value) {
    napi_value result, nothing;
    napi_get_null(env, &nothing);
    napi_create_array_with_length(env, 2, &result);
    napi_set_element(env, result, 0, error != NULL ? error : nothing);
    napi_set_element(env, result, 1, value != NULL ? value : nothing);
    return result;
}

/* The error of an argument that the library refused without an error of its own. */
static napi_value refusal_value(napi_env env, const char *message) {
    napi_value object;
    napi_create_object(env, &object);
    set_text(env, object, "kind", "error");
    set_text(env, object, "code", "bigip.c.argument");
    set_text(env, object, "class", "invalid");
    set_text(env, object, "message", message);
    set_text(env, object, "retry", "never");
    set_text(env, object, "delivery", "not-sent");
    return object;
}

static napi_value failed(napi_env env, bigip_error *error) {
    napi_value value = error_value(env, error);
    bigip_error_free(error);
    return pair(env, value, NULL);
}

/* One field: {name, state}, with `value` when known and `text` when opaque. */
static napi_value field_value(napi_env env, const bigip_field *field) {
    static const char *const states[] = {"known", "null", "unset", "unread", "opaque"};
    napi_value entry;
    napi_create_object(env, &entry);
    set_text(env, entry, "name", field->name);
    set_text(env, entry, "state", field->state <= BIGIP_FIELD_OPAQUE ? states[field->state] : "unread");
    if (field->state == BIGIP_FIELD_KNOWN) {
        napi_set_named_property(env, entry, "value", data_value(env, &field->value));
    } else if (field->state == BIGIP_FIELD_OPAQUE) {
        set_text(env, entry, "text", field->value.text);
    }
    return entry;
}

/* A key: { kind, name, parent (a key or null) }. */
static napi_value key_value(napi_env env, const bigip_key *key) {
    napi_value object;
    if (key == NULL) {
        napi_get_null(env, &object);
        return object;
    }
    napi_create_object(env, &object);
    set_text(env, object, "kind", bigip_key_kind(key));
    set_text(env, object, "name", bigip_key_name(key));
    napi_set_named_property(env, object, "parent", key_value(env, bigip_key_parent(key)));
    return object;
}

static napi_value classification_value(napi_env env, const bigip_observation *observed) {
    const bigip_classification classification = bigip_observation_classification(observed);
    napi_value value;
    napi_create_object(env, &value);
    const char *kind = classification.kind == BIGIP_CLASSIFICATION_SYSTEM ? "system"
        : classification.kind == BIGIP_CLASSIFICATION_USER ? "user" : NULL;
    set_text(env, value, "kind", kind == NULL ? "unknown" : kind);
    if (kind != NULL) {
        set_text(env, value, "field", classification.field);
        set_text(env, value, "source", classification.source);
        napi_value revision;
        if (classification.has_revision) napi_create_bigint_uint64(env, classification.revision, &revision);
        else napi_get_null(env, &revision);
        napi_set_named_property(env, value, "revision", revision);
    }
    return value;
}

static napi_value observation_value(napi_env env, const bigip_observation *observed) {
    napi_value object, fields, sources, parts, revision;
    const bigip_key *key = bigip_observation_key(observed);
    napi_create_object(env, &object);
    napi_set_named_property(env, object, "key", key_value(env, key));
    set_text(env, object, "source", bigip_observation_source(observed));
    const int32_t presence = bigip_observation_presence(observed);
    set_text(env, object, "presence", presence > 0 ? "present" : presence == 0 ? "absent" : "unknown");
    uint64_t number;
    if (bigip_observation_revision(observed, &number)) napi_create_bigint_uint64(env, number, &revision);
    else napi_get_null(env, &revision);
    napi_set_named_property(env, object, "revision", revision);
    napi_set_named_property(env, object, "classification", classification_value(env, observed));
    const size_t field_count = bigip_observation_field_count(observed);
    const char *own = bigip_observation_source(observed);
    uint32_t given = 0;
    napi_create_array_with_length(env, field_count, &fields);
    napi_create_array(env, &sources);
    for (size_t i = 0; i < field_count; ++i) {
        const bigip_field *field = bigip_observation_field_at(observed, i);
        napi_set_element(env, fields, (uint32_t)i, field_value(env, field));
        /* A field that another driver of the device gave: [name, driver]. */
        const char *source = bigip_observation_field_source(observed, field->name);
        if (source != NULL && own != NULL && strcmp(source, own) != 0) {
            napi_value entry;
            napi_create_array_with_length(env, 2, &entry);
            napi_set_element(env, entry, 0, string_or_null(env, field->name));
            napi_set_element(env, entry, 1, string_or_null(env, source));
            napi_set_element(env, sources, given++, entry);
        }
    }
    napi_set_named_property(env, object, "fields", fields);
    napi_set_named_property(env, object, "sources", sources);
    const size_t part_count = bigip_observation_part_count(observed);
    napi_create_array_with_length(env, part_count, &parts);
    for (size_t i = 0; i < part_count; ++i) {
        napi_value entry;
        napi_create_array_with_length(env, 2, &entry);
        napi_set_element(env, entry, 0, string_or_null(env, bigip_observation_part_name(observed, i)));
        napi_set_element(env, entry, 1, observation_value(env, bigip_observation_part_at(observed, i)));
        napi_set_element(env, parts, (uint32_t)i, entry);
    }
    napi_set_named_property(env, object, "parts", parts);
    /* The nested blocks of each field that has some: [field, blocks]. */
    napi_value blocks;
    napi_create_array(env, &blocks);
    const char *field;
    for (uint32_t i = 0; (field = bigip_observation_block_field_at(observed, i)) != NULL; ++i) {
        napi_value entry, list;
        napi_create_array_with_length(env, 2, &entry);
        napi_create_array(env, &list);
        const bigip_observation *block;
        for (uint32_t j = 0; (block = bigip_observation_block_at(observed, field, j)) != NULL; ++j) {
            napi_set_element(env, list, j, observation_value(env, block));
        }
        napi_set_element(env, entry, 0, string_or_null(env, field));
        napi_set_element(env, entry, 1, list);
        napi_set_element(env, blocks, i, entry);
    }
    napi_set_named_property(env, object, "blocks", blocks);
    return object;
}

static napi_value view_value(napi_env env, const bigip_view *view) {
    napi_value object, list;
    napi_create_object(env, &object);
    set_text(env, object, "authority", bigip_view_authority(view));
    const size_t count = bigip_view_count(view);
    napi_create_array_with_length(env, count, &list);
    for (size_t i = 0; i < count; ++i) {
        napi_set_element(env, list, (uint32_t)i, observation_value(env, bigip_view_at(view, i)));
    }
    napi_set_named_property(env, object, "observations", list);
    /* Each field that two drivers give differently: one entry for each other driver of each field. */
    const size_t differences = bigip_view_difference_count(view);
    napi_create_array_with_length(env, differences, &list);
    for (size_t i = 0; i < differences; ++i) {
        const bigip_difference *difference = bigip_view_difference_at(view, i);
        napi_value entry, kept;
        napi_create_object(env, &entry);
        napi_set_named_property(env, entry, "key", key_value(env, difference->key));
        set_text(env, entry, "field", difference->field);
        set_text(env, entry, "keptSource", difference->kept_source);
        if (difference->kept != NULL) kept = field_value(env, difference->kept);
        else napi_get_null(env, &kept);
        napi_set_named_property(env, entry, "kept", kept);
        set_text(env, entry, "source", difference->source);
        napi_set_named_property(env, entry, "other", field_value(env, difference->other));
        napi_set_element(env, list, (uint32_t)i, entry);
    }
    napi_set_named_property(env, object, "differences", list);
    int64_t read_at;
    if (bigip_view_read_at(view, &read_at)) {
        napi_value time;
        napi_create_int64(env, read_at, &time);
        napi_set_named_property(env, object, "readAt", time);
    }
    return object;
}

static napi_value preview_value(napi_env env, const bigip_preview *preview) {
    napi_value object, changes, blockers;
    napi_create_object(env, &object);
    set_text(env, object, "digest", bigip_preview_digest(preview));
    set_bool(env, object, "ready", bigip_preview_ready(preview));
    set_text(env, object, "json", bigip_preview_json(preview));
    const size_t count = bigip_preview_change_count(preview);
    napi_create_array_with_length(env, count, &changes);
    for (size_t i = 0; i < count; ++i) {
        const bigip_change *change = bigip_preview_change_at(preview, i);
        napi_value entry, path;
        napi_create_object(env, &entry);
        napi_set_named_property(env, entry, "key", key_value(env, change->key));
        napi_create_array_with_length(env, change->path_count, &path);
        for (size_t part = 0; part < change->path_count; ++part) {
            napi_set_element(env, path, (uint32_t)part, string_or_null(env, change->path[part]));
        }
        napi_set_named_property(env, entry, "path", path);
        set_text(env, entry, "classification", change->classification);
        napi_set_named_property(env, entry, "before", data_value(env, &change->before));
        set_text(env, entry, "operation", change->operation);
        napi_set_named_property(env, entry, "value", data_value(env, &change->value));
        napi_set_element(env, changes, (uint32_t)i, entry);
    }
    napi_set_named_property(env, object, "changes", changes);
    const size_t blocked = bigip_preview_blocker_count(preview);
    napi_create_array_with_length(env, blocked, &blockers);
    for (size_t i = 0; i < blocked; ++i) {
        napi_set_element(env, blockers, (uint32_t)i, error_value(env, bigip_preview_blocker_at(preview, i)));
    }
    napi_set_named_property(env, object, "blockers", blockers);
    /* The ordered groups: { driver, keys }. */
    napi_value groups;
    const size_t group_count = bigip_preview_group_count(preview);
    napi_create_array_with_length(env, group_count, &groups);
    for (size_t i = 0; i < group_count; ++i) {
        napi_value entry, keys;
        napi_create_object(env, &entry);
        set_text(env, entry, "driver", bigip_preview_group_driver(preview, i));
        const size_t key_count = bigip_preview_group_key_count(preview, i);
        napi_create_array_with_length(env, key_count, &keys);
        for (size_t j = 0; j < key_count; ++j) {
            napi_set_element(env, keys, (uint32_t)j,
                             key_value(env, bigip_preview_group_key_at(preview, i, j)));
        }
        napi_set_named_property(env, entry, "keys", keys);
        napi_set_element(env, groups, (uint32_t)i, entry);
    }
    napi_set_named_property(env, object, "groups", groups);
    return object;
}

static napi_value status_value(napi_env env, const bigip_run_status *status) {
    napi_value object, attempts, cause;
    napi_create_object(env, &object);
    set_text(env, object, "id", bigip_run_status_id(status));
    set_text(env, object, "state", bigip_run_status_state(status));
    napi_create_uint32(env, bigip_run_status_attempts(status), &attempts);
    napi_set_named_property(env, object, "attempts", attempts);
    const bigip_error *problem = bigip_run_status_cause(status);
    if (problem != NULL) cause = error_value(env, problem);
    else napi_get_null(env, &cause);
    napi_set_named_property(env, object, "cause", cause);
    napi_set_named_property(env, object, "closed", string_or_null(env, bigip_run_status_closed(status)));
    return object;
}

/* [handle, id] of a run. */
static napi_value run_value(napi_env env, bigip_run *run) {
    napi_value result, id;
    napi_create_string_utf8(env, bigip_run_id(run), NAPI_AUTO_LENGTH, &id);
    napi_value wrapped = wrap(env, H_RUN, run);
    if (wrapped == NULL) return NULL;
    napi_create_array_with_length(env, 2, &result);
    napi_set_element(env, result, 0, wrapped);
    napi_set_element(env, result, 1, id);
    return result;
}

/* [handle, committed, attempt] of an outcome. */
static napi_value outcome_value(napi_env env, bigip_outcome *outcome) {
    napi_value result, committed;
    napi_value attempt = string_or_null(env, bigip_outcome_attempt(outcome));
    napi_get_boolean(env, bigip_outcome_committed(outcome), &committed);
    napi_value wrapped = wrap(env, H_OUTCOME, outcome);
    if (wrapped == NULL) return NULL;
    napi_create_array_with_length(env, 3, &result);
    napi_set_element(env, result, 0, wrapped);
    napi_set_element(env, result, 1, committed);
    napi_set_element(env, result, 2, attempt);
    return result;
}

/* [handle, [run handle, run id] or null, preview] of a prepared transaction. */
static napi_value prepared_value(napi_env env, bigip_prepared *prepared) {
    napi_value result, run = NULL, preview = NULL;
    bigip_run *held = NULL;
    bigip_preview *qualified = NULL;
    if (bigip_prepared_run(prepared, &held) && held != NULL) {
        run = run_value(env, held);
        if (run == NULL) {
            bigip_prepared_free(prepared);
            return NULL;
        }
    }
    if (bigip_prepared_preview(prepared, &qualified) && qualified != NULL) {
        preview = preview_value(env, qualified);
        bigip_preview_free(qualified);
    }
    napi_value wrapped = wrap(env, H_PREPARED, prepared);
    if (wrapped == NULL) return NULL;
    napi_value nothing;
    napi_get_null(env, &nothing);
    napi_create_array_with_length(env, 3, &result);
    napi_set_element(env, result, 0, wrapped);
    napi_set_element(env, result, 1, run != NULL ? run : nothing);
    napi_set_element(env, result, 2, preview != NULL ? preview : nothing);
    return result;
}

/* A claim: { authority, key, owner, managed, revision (a bigint or null), digest, actor, approval,
 * at }, or null. */
static napi_value claim_value(napi_env env, const bigip_claim *claim) {
    napi_value object, managed, revision, at;
    if (claim == NULL) {
        napi_get_null(env, &object);
        return object;
    }
    const bigip_key *key = bigip_claim_key(claim);
    napi_create_object(env, &object);
    set_text(env, object, "authority", bigip_claim_authority(claim));
    napi_set_named_property(env, object, "key", key_value(env, key));
    set_text(env, object, "owner", bigip_claim_owner(claim));
    const size_t count = bigip_claim_managed_count(claim);
    napi_create_array_with_length(env, count, &managed);
    for (size_t i = 0; i < count; ++i) {
        napi_set_element(env, managed, (uint32_t)i, string_or_null(env, bigip_claim_managed_at(claim, i)));
    }
    napi_set_named_property(env, object, "managed", managed);
    uint64_t number;
    if (bigip_claim_revision(claim, &number)) napi_create_bigint_uint64(env, number, &revision);
    else napi_get_null(env, &revision);
    napi_set_named_property(env, object, "revision", revision);
    set_text(env, object, "digest", bigip_claim_digest(claim));
    set_text(env, object, "actor", bigip_claim_actor(claim));
    set_text(env, object, "approval", bigip_claim_approval(claim));
    napi_create_double(env, (double)bigip_claim_at(claim), &at);
    napi_set_named_property(env, object, "at", at);
    return object;
}

/* One claim, or null, for each key. */
static napi_value claims_value(napi_env env, const bigip_claims *claims) {
    napi_value list;
    const size_t count = bigip_claims_count(claims);
    napi_create_array_with_length(env, count, &list);
    for (size_t i = 0; i < count; ++i) {
        napi_set_element(env, list, (uint32_t)i, claim_value(env, bigip_claims_at(claims, i)));
    }
    return list;
}

static napi_value rrd_cell(napi_env env, bigip_rrd_value cell) {
    napi_value value = NULL;
    if (cell.present) napi_create_double(env, cell.value, &value);
    else napi_get_null(env, &value);
    return value;
}

/* Copies the history before the job releases its native sample. */
static napi_value rrd_value(napi_env env, const bigip_rrd_sample *sample) {
    bigip_rrd_info info;
    napi_value tree, rows, at, step, texts[5];
    if (!bigip_rrd_sample_info(sample, &info) ||
        napi_create_array_with_length(env, 8, &tree) != napi_ok ||
        napi_create_array_with_length(env, info.count, &rows) != napi_ok ||
        napi_create_bigint_uint64(env, info.read_started_at_ms, &at) != napi_ok) return NULL;
    const napi_status spaced = info.observed_step_seconds.present
        ? napi_create_bigint_uint64(env, info.observed_step_seconds.value, &step)
        : napi_get_null(env, &step);
    if (spaced != napi_ok) return NULL;
    const bigip_bytes labels[] = {info.device.member, info.device.version, info.device.build,
                                  info.columns[0], info.columns[1]};
    for (size_t i = 0; i < 5; ++i) {
        if (napi_create_string_utf8(env, (const char *)labels[i].data, labels[i].length, &texts[i]) != napi_ok)
            return NULL;
    }
    for (size_t i = 0; i < info.count; ++i) {
        bigip_rrd_row row;
        napi_value tuple, time;
        if (!bigip_rrd_sample_row(sample, i, &row) ||
            napi_create_array_with_length(env, 3, &tuple) != napi_ok ||
            napi_create_bigint_uint64(env, row.unix_seconds, &time) != napi_ok) return NULL;
        napi_value first = rrd_cell(env, row.values[0]), second = rrd_cell(env, row.values[1]);
        if (first == NULL || second == NULL ||
            napi_set_element(env, tuple, 0, time) != napi_ok ||
            napi_set_element(env, tuple, 1, first) != napi_ok ||
            napi_set_element(env, tuple, 2, second) != napi_ok ||
            napi_set_element(env, rows, (uint32_t)i, tuple) != napi_ok) return NULL;
    }
    const napi_value parts[] = {texts[0], texts[1], texts[2], at, texts[3], texts[4], step, rows};
    for (uint32_t i = 0; i < 8; ++i)
        if (napi_set_element(env, tree, i, parts[i]) != napi_ok) return NULL;
    return tree;
}
