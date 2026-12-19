/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The front door over bigip/control.h: an adaptor, its devices, views, transactions, prepared
 * transactions, runs and outcomes. bigip.c includes this file, so that the module stays one translation unit.
 *
 * Each call that does I/O runs on its own thread, not on a thread of libuv: a driver of the
 * program can need those, for example for `fs` or `dns`. It takes a bigip_call, or null:
 *
 * - The async form gives each call a bigip_call. An abort cancels it from the thread of the
 *   environment: before the admission the request ends, and after it only the wait ends.
 * - The sync form gives a bigip_call with the limit of `{ timeout }`, or null for no limit.
 * - JavaScript and each job hold a reference to the call. A job releases its reference on its
 *   own thread, after the function of the library returns.
 *
 * - The async form gives a Promise. A thread-safe function takes the result back to the thread
 *   of the environment, so the event loop never blocks.
 * - The sync form waits on the thread of the caller, inside the native call. While it waits, it
 *   runs the sync callbacks of the program (drivers and resolvers of the sync entry), and only
 *   those. Other callbacks go to the event loop.
 *
 * A library error never throws here. A call gives [error, value], and JavaScript makes the error
 * of its class. A wrong argument throws a TypeError.
 */

#include <string.h>

/* Kinds of handle. */
enum { H_FIXTURE = 1, H_ADAPTOR, H_DEVICE, H_TX, H_RUN, H_OUTCOME, H_CALL, H_PREPARED, H_VIEW };

/* A bigip_call with a count of references: the value of JavaScript, and each job that uses it. */
typedef struct {
    bigip_call *call;
    pthread_mutex_t lock;
    unsigned refs;
} wait_call;

static wait_call *wait_call_retain(wait_call *self) {
    if (self != NULL) {
        pthread_mutex_lock(&self->lock);
        ++self->refs;
        pthread_mutex_unlock(&self->lock);
    }
    return self;
}

/* Any thread can release a reference. The last frees the call, after each wait has returned. */
static void wait_call_release(wait_call *self) {
    if (self == NULL) return;
    pthread_mutex_lock(&self->lock);
    const bool last = --self->refs == 0;
    pthread_mutex_unlock(&self->lock);
    if (last) {
        bigip_call_free(self->call);
        pthread_mutex_destroy(&self->lock);
        free(self);
    }
}

static const bigip_call *call_of(const wait_call *self) { return self != NULL ? self->call : NULL; }

typedef struct {
    uint32_t type;
    void *ptr;
    unsigned busy; /* jobs that use the handle now */
    bool closed;   /* JavaScript closed it, and the last job frees it */
} handle;

static void free_pointer(uint32_t type, void *ptr) {
    switch (type) {
    case H_FIXTURE: bigip_fixture_device_free(ptr); break;
    case H_ADAPTOR: bigip_adaptor_free(ptr); break;
    case H_DEVICE: bigip_device_free(ptr); break;
    case H_TX: bigip_transaction_free(ptr); break;
    case H_RUN: bigip_run_free(ptr); break;
    case H_OUTCOME: bigip_outcome_free(ptr); break;
    case H_CALL: wait_call_release(ptr); break;
    case H_PREPARED: bigip_prepared_free(ptr); break;
    case H_VIEW: bigip_view_free(ptr); break;
    default: break;
    }
}

static void finalize_handle(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    handle *self = data;
    if (self->ptr != NULL) free_pointer(self->type, self->ptr);
    free(self);
}

static napi_value wrap(napi_env env, uint32_t type, void *ptr) {
    napi_value value;
    handle *self = calloc(1, sizeof *self);
    if (self == NULL) {
        free_pointer(type, ptr);
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return NULL;
    }
    self->type = type;
    self->ptr = ptr;
    if (napi_create_external(env, self, finalize_handle, NULL, &value) != napi_ok) {
        finalize_handle(env, self, NULL);
        return NULL;
    }
    return value;
}

/* The handle of a value, or NULL with a pending exception. */
static handle *handle_of(napi_env env, napi_value value, uint32_t type) {
    napi_valuetype kind;
    void *data = NULL;
    if (napi_typeof(env, value, &kind) != napi_ok || kind != napi_external ||
        napi_get_value_external(env, value, &data) != napi_ok || data == NULL ||
        ((handle *)data)->type != type) {
        napi_throw_type_error(env, NULL, "the argument is not a handle of the expected kind");
        return NULL;
    }
    handle *self = data;
    if (self->ptr == NULL || self->closed) {
        napi_throw_error(env, "ERR_BIGIP_CLOSED", "the object is closed");
        return NULL;
    }
    return self;
}

static void release_use(handle *self) {
    if (--self->busy == 0 && self->closed && self->ptr != NULL) {
        free_pointer(self->type, self->ptr);
        self->ptr = NULL;
    }
}

/* Texts and arrays for one call. They are freed together. */
typedef struct {
    void **items;
    size_t count, capacity;
} arena;

static void *keep(arena *self, void *item) {
    if (item == NULL) return NULL;
    if (self->count == self->capacity) {
        size_t capacity = self->capacity ? self->capacity * 2 : 16;
        void **items = realloc(self->items, capacity * sizeof *items);
        if (items == NULL) {
            free(item);
            return NULL;
        }
        self->items = items;
        self->capacity = capacity;
    }
    self->items[self->count++] = item;
    return item;
}

static void arena_free(arena *self) {
    for (size_t i = 0; i < self->count; ++i) free(self->items[i]);
    free(self->items);
    self->items = NULL;
    self->count = self->capacity = 0;
}

static bool is_nullish(napi_env env, napi_value value) {
    napi_valuetype kind;
    return napi_typeof(env, value, &kind) == napi_ok && (kind == napi_null || kind == napi_undefined);
}

/* A string argument, or NULL with a pending exception. */
static char *text_arg(napi_env env, napi_value value, arena *texts) {
    napi_valuetype kind;
    if (napi_typeof(env, value, &kind) != napi_ok || kind != napi_string) {
        napi_throw_type_error(env, NULL, "expected a string");
        return NULL;
    }
    char *text = keep(texts, utf8(env, value));
    if (text == NULL) napi_throw_error(env, NULL, "there is not sufficient memory");
    return text;
}

/* A string or null. *ok is false with a pending exception. */
static char *optional_text(napi_env env, napi_value value, arena *texts, bool *ok) {
    *ok = true;
    if (is_nullish(env, value)) return NULL;
    char *text = text_arg(env, value, texts);
    *ok = text != NULL;
    return text;
}

/* An array of strings. */
static bool texts_arg(napi_env env, napi_value value, arena *texts, const char ***items, size_t *count) {
    bool array = false;
    uint32_t length = 0;
    *items = NULL;
    *count = 0;
    if (napi_is_array(env, value, &array) != napi_ok || !array ||
        napi_get_array_length(env, value, &length) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected an array of strings");
        return false;
    }
    const char **list = keep(texts, calloc(length ? length : 1, sizeof *list));
    if (list == NULL) return false;
    for (uint32_t i = 0; i < length; ++i) {
        napi_value item;
        if (napi_get_element(env, value, i, &item) != napi_ok || (list[i] = text_arg(env, item, texts)) == NULL) {
            return false;
        }
    }
    *items = list;
    *count = length;
    return true;
}

/* A value of a field: null, a Boolean, a safe integer, a bigint, a string, or an array of these. */
static bool data_arg(napi_env env, napi_value value, arena *texts, bigip_data *out, bool nested) {
    napi_valuetype kind;
    memset(out, 0, sizeof *out);
    if (napi_typeof(env, value, &kind) != napi_ok) return false;
    switch (kind) {
    case napi_null:
    case napi_undefined:
        out->type = BIGIP_DATA_NONE;
        return true;
    case napi_boolean:
        out->type = BIGIP_DATA_FLAG;
        return napi_get_value_bool(env, value, &out->flag) == napi_ok;
    case napi_number: {
        double number;
        if (napi_get_value_double(env, value, &number) != napi_ok || !(number <= 9007199254740991.0) ||
            !(number >= -9007199254740991.0) || number != (double)(int64_t)number) {
            napi_throw_range_error(env, NULL, "a number must be a safe integer; give a bigint for a larger one");
            return false;
        }
        out->type = BIGIP_DATA_INTEGER;
        out->integer = (int64_t)number;
        return true;
    }
    case napi_bigint: {
        bool lossless = false;
        if (napi_get_value_bigint_int64(env, value, &out->integer, &lossless) != napi_ok || !lossless) {
            napi_throw_range_error(env, NULL, "the integer is out of the range of 64 bits");
            return false;
        }
        out->type = BIGIP_DATA_INTEGER;
        return true;
    }
    case napi_string:
        out->type = BIGIP_DATA_TEXT;
        return (out->text = text_arg(env, value, texts)) != NULL;
    case napi_object: {
        bool array = false;
        uint32_t length = 0;
        if (!nested && napi_is_array(env, value, &array) == napi_ok && array &&
            napi_get_array_length(env, value, &length) == napi_ok) {
            bigip_data *items = keep(texts, calloc(length ? length : 1, sizeof *items));
            if (items == NULL) return false;
            for (uint32_t i = 0; i < length; ++i) {
                napi_value item;
                if (napi_get_element(env, value, i, &item) != napi_ok ||
                    !data_arg(env, item, texts, &items[i], true)) {
                    return false;
                }
            }
            out->type = BIGIP_DATA_LIST;
            out->items = items;
            out->count = length;
            return true;
        }
        break;
    }
    default:
        break;
    }
    napi_throw_type_error(env, NULL, "a value is a string, a Boolean, an integer, null, or an array of these");
    return false;
}

/* Values for JavaScript. */

static napi_value string_or_null(napi_env env, const char *text) {
    napi_value value;
    if (text == NULL) napi_get_null(env, &value);
    else napi_create_string_utf8(env, text, NAPI_AUTO_LENGTH, &value);
    return value;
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

static napi_value observation_value(napi_env env, const bigip_observation *observed) {
    napi_value object, fields, sources, parts, revision;
    const bigip_key *key = bigip_observation_key(observed);
    napi_create_object(env, &object);
    set_text(env, object, "kind", bigip_key_kind(key));
    set_text(env, object, "name", bigip_key_name(key));
    set_text(env, object, "source", bigip_observation_source(observed));
    const int32_t presence = bigip_observation_presence(observed);
    set_text(env, object, "presence", presence > 0 ? "present" : presence == 0 ? "absent" : "unknown");
    uint64_t number;
    if (bigip_observation_revision(observed, &number)) napi_create_bigint_uint64(env, number, &revision);
    else napi_get_null(env, &revision);
    napi_set_named_property(env, object, "revision", revision);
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
        set_text(env, entry, "kind", bigip_key_kind(difference->key));
        set_text(env, entry, "name", bigip_key_name(difference->key));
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
        set_text(env, entry, "kind", change->kind);
        set_text(env, entry, "name", change->name);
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
    /* The ordered groups: {driver, keys: [[kind, name], ...]}. */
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
            const bigip_key *key = bigip_preview_group_key_at(preview, i, j);
            napi_value pair_value;
            napi_create_array_with_length(env, 2, &pair_value);
            napi_set_element(env, pair_value, 0, string_or_null(env, key != NULL ? bigip_key_kind(key) : NULL));
            napi_set_element(env, pair_value, 1, string_or_null(env, key != NULL ? bigip_key_name(key) : NULL));
            napi_set_element(env, keys, (uint32_t)j, pair_value);
        }
        napi_set_named_property(env, entry, "keys", keys);
        napi_set_element(env, groups, (uint32_t)i, entry);
    }
    napi_set_named_property(env, object, "groups", groups);
    return object;
}

static napi_value status_value(napi_env env, const bigip_run_status *status) {
    napi_value object, attempts;
    napi_create_object(env, &object);
    set_text(env, object, "id", bigip_run_status_id(status));
    set_text(env, object, "state", bigip_run_status_state(status));
    napi_create_uint32(env, bigip_run_status_attempts(status), &attempts);
    napi_set_named_property(env, object, "attempts", attempts);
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

/*
 * The hub of an environment. A sync call on the thread of the environment pumps the queue of
 * the hub while it waits. The hub has a count of references, because a callback of the library
 * can come after the environment closes.
 */
typedef struct slot slot;

typedef struct {
    pthread_mutex_t lock;
    pthread_cond_t changed;
    unsigned pumping; /* sync waits on the thread of the environment */
    slot *head, *tail; /* calls of sync functions; the queue holds a reference to each */
    napi_threadsafe_function wake; /* drains the queue on the event loop when no sync wait pumps */
    unsigned refs;
    bool closing, wake_closed;
} hub;

static void hub_release(hub *self) {
    pthread_mutex_lock(&self->lock);
    const bool last = --self->refs == 0;
    pthread_mutex_unlock(&self->lock);
    if (last) {
        pthread_mutex_destroy(&self->lock);
        pthread_cond_destroy(&self->changed);
        free(self);
    }
}

static hub *hub_of(napi_env env) {
    void *data = NULL;
    napi_get_instance_data(env, &data);
    return data;
}

/* A function of the program: a driver or a resolver. */
enum { DRIVER = 1, RESOLVER };

typedef struct {
    hub *hub;
    int kind;
    napi_threadsafe_function queue; /* to the event loop */
    napi_ref function;              /* for the pump of a sync wait */
    pthread_mutex_t lock;
    bool sync_only; /* registered by the sync entry */
    bool closed;    /* the thread-safe function is released */
    unsigned refs;  /* the library and the thread-safe function */
} callback;

static void callback_release(callback *self) {
    pthread_mutex_lock(&self->lock);
    const bool last = --self->refs == 0;
    pthread_mutex_unlock(&self->lock);
    if (last) {
        hub_release(self->hub);
        pthread_mutex_destroy(&self->lock);
        free(self);
    }
}

/* The library calls this after its last use of the function. */
static void library_release(void *context) {
    callback *self = context;
    pthread_mutex_lock(&self->lock);
    if (!self->closed) {
        self->closed = true;
        napi_release_threadsafe_function(self->queue, napi_tsfn_release);
    }
    pthread_mutex_unlock(&self->lock);
    callback_release(self);
}

/* Node.js calls this when the thread-safe function ends, also when its environment closes. */
static void queue_closed(napi_env env, void *data, void *hint) {
    (void)hint;
    callback *self = data;
    pthread_mutex_lock(&self->lock);
    self->closed = true;
    pthread_mutex_unlock(&self->lock);
    if (env != NULL && self->function != NULL) napi_delete_reference(env, self->function);
    self->function = NULL;
    callback_release(self);
}

/* One call of a function of the program. The library thread waits for its answer. */
struct slot {
    callback *callback;
    const bigip_rest_message *message;
    bigip_rest_answer *answer;
    const bigip_secret_lookup *lookup;
    bigip_secret_answer *secret;
    pthread_mutex_t lock;
    pthread_cond_t changed;
    enum { S_WAITS, S_ANSWERED, S_FAILED } state;
    unsigned refs; /* the waiting thread, and the value that JavaScript holds */
    slot *next;
};

static void slot_release(slot *self) {
    pthread_mutex_lock(&self->lock);
    const bool last = --self->refs == 0;
    pthread_mutex_unlock(&self->lock);
    if (last) {
        pthread_mutex_destroy(&self->lock);
        pthread_cond_destroy(&self->changed);
        free(self);
    }
}

static void slot_end(slot *self, bool answered) {
    pthread_mutex_lock(&self->lock);
    if (self->state == S_WAITS) {
        self->state = answered ? S_ANSWERED : S_FAILED;
        pthread_cond_signal(&self->changed);
    }
    pthread_mutex_unlock(&self->lock);
}

static void finalize_slot(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    slot_release(data);
}

static napi_value lookup_value(napi_env env, const bigip_secret_lookup *lookup) {
    napi_value object, settings;
    napi_create_object(env, &object);
    set_text(env, object, "source", lookup->source != NULL ? lookup->source : "");
    set_text(env, object, "kind", lookup->kind != NULL ? lookup->kind : "");
    set_text(env, object, "location", lookup->location != NULL ? lookup->location : "");
    set_text(env, object, "version", lookup->version);
    set_text(env, object, "application", lookup->application != NULL ? lookup->application : "");
    napi_create_object(env, &settings);
    for (size_t i = 0; i < lookup->setting_count; ++i) {
        set_text(env, settings, lookup->settings[i].name, lookup->settings[i].value);
    }
    napi_set_named_property(env, object, "settings", settings);
    return object;
}

static bool request_values(napi_env env, const bigip_rest_message *message, napi_value *args) {
    if (napi_create_string_utf8(env, message->method, NAPI_AUTO_LENGTH, &args[0]) != napi_ok ||
        napi_create_string_utf8(env, message->target, NAPI_AUTO_LENGTH, &args[1]) != napi_ok ||
        napi_create_array(env, &args[2]) != napi_ok || napi_get_null(env, &args[3]) != napi_ok) {
        return false;
    }
    for (uint32_t i = 0; i < message->header_count; ++i) {
        const bigip_bytes parts[] = {message->headers[i].name, message->headers[i].value};
        napi_value header;
        if (napi_create_array(env, &header) != napi_ok) return false;
        for (uint32_t part = 0; part < 2; ++part) {
            napi_value text;
            if (napi_create_string_latin1(env, (const char *)parts[part].data, parts[part].length, &text) != napi_ok ||
                napi_set_element(env, header, part, text) != napi_ok) {
                return false;
            }
        }
        if (napi_set_element(env, args[2], i, header) != napi_ok) return false;
    }
    return message->body.length == 0 ||
           napi_create_buffer_copy(env, message->body.length, message->body.data, NULL, &args[3]) == napi_ok;
}

/* Gives the call to its function, on the thread of the environment. */
static void deliver(napi_env env, napi_value function, slot *self) {
    napi_value args[5], receiver, external;
    size_t count;
    pthread_mutex_lock(&self->lock);
    ++self->refs;
    pthread_mutex_unlock(&self->lock);
    if (napi_create_external(env, self, finalize_slot, NULL, &external) != napi_ok) {
        slot_release(self);
        slot_end(self, false);
        return;
    }
    args[0] = external;
    if (self->callback->kind == DRIVER) {
        count = 5;
        if (!request_values(env, self->message, &args[1])) {
            slot_end(self, false);
            return;
        }
    } else {
        count = 2;
        args[1] = lookup_value(env, self->lookup);
    }
    napi_get_undefined(env, &receiver);
    if (napi_call_function(env, receiver, function, count, args, NULL) != napi_ok) {
        napi_value ignored;
        napi_get_and_clear_last_exception(env, &ignored);
        slot_end(self, false);
    }
}

static void queue_call(napi_env env, napi_value function, void *context, void *data) {
    (void)context;
    if (env == NULL || function == NULL) {
        slot_end(data, false); /* the environment closes */
        return;
    }
    deliver(env, function, data);
}

/* Sends a call to the queue of the event loop. The caller holds no lock. */
static bool post(slot *self) {
    callback *target = self->callback;
    pthread_mutex_lock(&target->lock);
    const bool posted = !target->closed &&
                        napi_call_threadsafe_function(target->queue, self, napi_tsfn_nonblocking) == napi_ok;
    pthread_mutex_unlock(&target->lock);
    return posted;
}

/*
 * A call of a sync function goes to the queue of the hub. A sync wait on the thread of the
 * environment runs it; else the event loop does. A sync wait that starts later also takes it,
 * so a run that continues after a limit never waits for an event loop that a sync wait holds.
 */
static bool enqueue(slot *self) {
    hub *owner = self->callback->hub;
    pthread_mutex_lock(&owner->lock);
    const bool open = !owner->closing;
    if (open) {
        pthread_mutex_lock(&self->lock);
        ++self->refs;
        pthread_mutex_unlock(&self->lock);
        if (owner->tail != NULL) owner->tail->next = self;
        else owner->head = self;
        owner->tail = self;
        pthread_cond_broadcast(&owner->changed);
        if (owner->pumping == 0 && !owner->wake_closed) {
            napi_call_threadsafe_function(owner->wake, NULL, napi_tsfn_nonblocking);
        }
    }
    pthread_mutex_unlock(&owner->lock);
    return open;
}

/* Takes the next call of the queue, with the reference of the queue, or NULL. */
static slot *dequeue(hub *owner) {
    pthread_mutex_lock(&owner->lock);
    slot *next = owner->head;
    if (next != NULL) {
        owner->head = next->next;
        if (owner->head == NULL) owner->tail = NULL;
        next->next = NULL;
    }
    pthread_mutex_unlock(&owner->lock);
    return next;
}

/* Runs one call of a sync function on this thread. It answers before it returns. */
static void run_queued(napi_env env, slot *next) {
    napi_value function = NULL;
    if (next->callback->function != NULL &&
        napi_get_reference_value(env, next->callback->function, &function) == napi_ok && function != NULL) {
        deliver(env, function, next);
    }
    slot_end(next, false);
    slot_release(next);
}

static void drain(napi_env env, napi_value function, void *context, void *data) {
    (void)function;
    (void)data;
    if (env == NULL) return; /* hub_closed() ends each call */
    for (slot *next; (next = dequeue(context)) != NULL;) run_queued(env, next);
}

static void wake_closed(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    hub *owner = data;
    pthread_mutex_lock(&owner->lock);
    owner->wake_closed = true;
    pthread_mutex_unlock(&owner->lock);
    hub_release(owner);
}

/* Runs on a thread of the library, which waits for the answer. */
static bool call_program(slot *self) {
    const bool sent = self->callback->sync_only ? enqueue(self) : post(self);
    if (!sent) slot_end(self, false);
    pthread_mutex_lock(&self->lock);
    while (self->state == S_WAITS) pthread_cond_wait(&self->changed, &self->lock);
    const bool answered = self->state == S_ANSWERED;
    pthread_mutex_unlock(&self->lock);
    slot_release(self);
    return answered;
}

static slot *new_slot(callback *target) {
    slot *self = calloc(1, sizeof *self);
    if (self == NULL) return NULL;
    pthread_mutex_init(&self->lock, NULL);
    pthread_cond_init(&self->changed, NULL);
    self->callback = target;
    self->refs = 1;
    self->state = S_WAITS;
    return self;
}

static bool program_send(void *context, const bigip_rest_message *message, bigip_rest_answer *answer) {
    slot *self = new_slot(context);
    if (self == NULL) return false;
    self->message = message;
    self->answer = answer;
    return call_program(self);
}

static bool program_resolve(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    slot *self = new_slot(context);
    if (self == NULL) return false;
    self->lookup = lookup;
    self->secret = answer;
    return call_program(self);
}

/* A callback for a dispatch function of JavaScript. */
static callback *new_callback(napi_env env, napi_value function, int kind, bool sync_only) {
    napi_value name;
    callback *self = calloc(1, sizeof *self);
    if (self == NULL) {
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return NULL;
    }
    pthread_mutex_init(&self->lock, NULL);
    self->hub = hub_of(env);
    self->kind = kind;
    self->sync_only = sync_only;
    self->refs = 2;
    if (napi_create_string_utf8(env, kind == DRIVER ? "bigip-control driver" : "bigip-control resolver",
                                NAPI_AUTO_LENGTH, &name) != napi_ok ||
        napi_create_reference(env, function, 1, &self->function) != napi_ok ||
        napi_create_threadsafe_function(env, function, NULL, name, 0, 1, self, queue_closed, NULL, queue_call,
                                        &self->queue) != napi_ok) {
        if (self->function != NULL) napi_delete_reference(env, self->function);
        pthread_mutex_destroy(&self->lock);
        free(self);
        napi_throw_type_error(env, NULL, "expected a function");
        return NULL;
    }
    pthread_mutex_lock(&self->hub->lock);
    ++self->hub->refs;
    pthread_mutex_unlock(&self->hub->lock);
    /* The callback does not keep the program in operation; a job does that. */
    napi_unref_threadsafe_function(env, self->queue);
    return self;
}

/* The answers of JavaScript. Each is valid only while the library thread waits. */

static slot *slot_of(napi_env env, napi_value value) {
    napi_valuetype kind;
    void *data = NULL;
    if (napi_typeof(env, value, &kind) != napi_ok || kind != napi_external ||
        napi_get_value_external(env, value, &data) != napi_ok || data == NULL) {
        napi_throw_type_error(env, NULL, "expected a call of the library");
        return NULL;
    }
    return data;
}

/* slotAnswer(slot, status, headers, body): headers are [name, value, ...]. Without a status, the
 * fixture already gave the answer. */
static napi_value slot_answer(napi_env env, napi_callback_info info) {
    size_t count = 4;
    napi_value args[4], result;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 1) return NULL;
    slot *self = slot_of(env, args[0]);
    if (self == NULL) return NULL;
    bool done = false;
    pthread_mutex_lock(&self->lock);
    if (self->state == S_WAITS && self->answer != NULL) {
        done = count == 1 || (count >= 4 && read_answer(env, self->answer, &args[1]));
        self->state = done ? S_ANSWERED : S_FAILED;
        pthread_cond_signal(&self->changed);
    }
    pthread_mutex_unlock(&self->lock);
    napi_get_boolean(env, done, &result);
    return result;
}

/* slotSecret(slot, bytes): a Uint8Array, or null if the store does not have the secret. */
static napi_value slot_secret(napi_env env, napi_callback_info info) {
    size_t count = 2;
    napi_value args[2], result;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 2) return NULL;
    slot *self = slot_of(env, args[0]);
    if (self == NULL) return NULL;
    bool done = false;
    pthread_mutex_lock(&self->lock);
    if (self->state == S_WAITS && self->secret != NULL) {
        void *data = NULL;
        size_t length = 0;
        done = is_nullish(env, args[1]) ||
               (napi_get_typedarray_info(env, args[1], NULL, &length, &data, NULL, NULL) == napi_ok &&
                bigip_secret_answer_set(self->secret, data, length));
        self->state = done ? S_ANSWERED : S_FAILED;
        pthread_cond_signal(&self->changed);
    }
    pthread_mutex_unlock(&self->lock);
    napi_get_boolean(env, done, &result);
    return result;
}

/* slotFail(slot): the function failed, or has no answer. */
static napi_value slot_fail(napi_env env, napi_callback_info info) {
    size_t count = 1;
    napi_value args[1];
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 1) return NULL;
    slot *self = slot_of(env, args[0]);
    if (self != NULL) slot_end(self, false);
    return NULL;
}

/* slotPending(slot): true while the library thread waits. */
static napi_value slot_pending(napi_env env, napi_callback_info info) {
    size_t count = 1;
    napi_value args[1], result;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 1) return NULL;
    slot *self = slot_of(env, args[0]);
    if (self == NULL) return NULL;
    pthread_mutex_lock(&self->lock);
    const bool waits = self->state == S_WAITS;
    pthread_mutex_unlock(&self->lock);
    napi_get_boolean(env, waits, &result);
    return result;
}

/* A claim: { authority, kind, name, owner, managed, revision (a bigint or null), digest, actor, approval, at },
 * or null. */
static napi_value claim_value(napi_env env, const bigip_claim *claim) {
    napi_value object, managed, revision, at;
    if (claim == NULL) {
        napi_get_null(env, &object);
        return object;
    }
    const bigip_key *key = bigip_claim_key(claim);
    napi_create_object(env, &object);
    set_text(env, object, "authority", bigip_claim_authority(claim));
    set_text(env, object, "kind", bigip_key_kind(key));
    set_text(env, object, "name", bigip_key_name(key));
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

/* Jobs: one call that can do I/O. */

enum {
    OP_OPEN = 1, OP_LOAD, OP_TX_LOAD, OP_QUALIFY, OP_SUBMIT, OP_COMMIT, OP_PREPARE,
    OP_STATUS, OP_OUTCOME, OP_STOP, OP_REVERT, OP_RUN, OP_RECOVER, OP_PREPARED_COMMIT, OP_PREPARED_STOP,
    OP_ADOPT
};

typedef struct {
    int op;
    wait_call *call; /* or NULL: the work runs on the thread of the job, with no limit */
    handle *subject;
    napi_ref subject_ref;
    arena texts;
    /* OP_OPEN */
    bigip_profiles *profiles;
    const char *journal;
    const bigip_secret_resolver *resolver;
    /* OP_LOAD */
    bigip_load_options load;
    bigip_key **keys;
    size_t key_count;
    /* OP_RUN */
    const char *id;
    /* OP_ADOPT: the keys of OP_LOAD, and the view of the review, which the job holds until it ends */
    bigip_adoption adoption;
    handle *view;
    napi_ref view_ref;
    /* the result */
    bigip_result result;
    bigip_error *error;
    void *out;
    /* the async form */
    napi_threadsafe_function queue;
    napi_deferred deferred;
    /* the sync form */
    hub *hub;
    bool done;
} job;

static void execute(job *self) {
    void *subject = self->subject != NULL ? self->subject->ptr : NULL;
    const bigip_call *call = call_of(self->call);
    bigip_error **error = &self->error;
    switch (self->op) {
    case OP_OPEN: {
        bigip_providers *providers = NULL;
        if (self->journal != NULL) {
            self->result = bigip_providers_journal(self->journal, &providers, error);
            if (self->result != BIGIP_SUCCEEDED) return;
        } else {
            providers = bigip_providers_in_memory();
        }
        if (self->resolver != NULL) bigip_providers_set_secrets(providers, self->resolver);
        self->result =
            bigip_adaptor_open(self->profiles, providers, call_of(self->call), (bigip_adaptor **)&self->out, error);
        bigip_providers_free(providers);
        break;
    }
    case OP_LOAD:
        self->result = bigip_device_load(subject, &self->load, (bigip_view **)&self->out, error);
        break;
    case OP_TX_LOAD:
        self->result = bigip_transaction_load(subject, call, error);
        break;
    case OP_QUALIFY:
        self->result = bigip_transaction_qualify(subject, call, (bigip_preview **)&self->out, error);
        break;
    case OP_SUBMIT:
        self->result = bigip_transaction_submit(subject, call, (bigip_run **)&self->out, error);
        break;
    case OP_COMMIT:
        self->result = bigip_transaction_commit(subject, call, (bigip_outcome **)&self->out, error);
        break;
    case OP_PREPARE:
        self->result = bigip_transaction_prepare(subject, call, (bigip_prepared **)&self->out, error);
        break;
    case OP_PREPARED_COMMIT:
        self->result = bigip_prepared_commit(subject, call, (bigip_outcome **)&self->out, error);
        break;
    case OP_PREPARED_STOP:
        self->result = bigip_prepared_stop(subject, call, (bigip_run_status **)&self->out, error);
        break;
    case OP_STATUS:
        self->result = bigip_run_status_of(subject, call, (bigip_run_status **)&self->out, error);
        break;
    case OP_OUTCOME:
        self->result = bigip_run_outcome(subject, call, (bigip_outcome **)&self->out, error);
        break;
    case OP_STOP:
        self->result = bigip_run_stop(subject, call, (bigip_run_status **)&self->out, error);
        break;
    case OP_REVERT:
        self->result = bigip_outcome_revert(subject, call, (bigip_outcome **)&self->out, error);
        break;
    case OP_RUN:
        self->result = bigip_adaptor_run(subject, self->id, call, (bigip_run **)&self->out, error);
        break;
    case OP_RECOVER:
        self->result = bigip_adaptor_recover(subject, call, (bigip_run_statuses **)&self->out, error);
        break;
    case OP_ADOPT:
        self->adoption.call = call;
        self->adoption.expected = self->view != NULL ? self->view->ptr : NULL;
        self->result = bigip_device_adopt(subject, (const bigip_key *const *)self->keys, self->key_count,
                                          &self->adoption, (bigip_claims **)&self->out, error);
        break;
    default:
        break;
    }
}

/* Frees what the job holds. Without an environment, the references stay. */
static void job_free(napi_env env, job *self) {
    if (self->subject != NULL) {
        if (env != NULL) {
            release_use(self->subject);
            napi_delete_reference(env, self->subject_ref);
        }
    }
    if (self->view != NULL && env != NULL) {
        release_use(self->view);
        napi_delete_reference(env, self->view_ref);
    }
    for (size_t i = 0; i < self->key_count; ++i) bigip_key_free(self->keys[i]);
    wait_call_release(self->call);
    bigip_profiles_free(self->profiles);
    bigip_secret_resolver_free(self->resolver);
    bigip_error_free(self->error);
    arena_free(&self->texts);
    free(self);
}

/* The value of a finished job, on the thread of the environment. It takes the output. */
static napi_value job_value(napi_env env, job *self) {
    if (self->result != BIGIP_SUCCEEDED) {
        bigip_error *error = self->error;
        self->error = NULL;
        if (error == NULL) {
            napi_value nothing;
            napi_get_null(env, &nothing);
            return pair(env, nothing, NULL);
        }
        return failed(env, error);
    }
    void *out = self->out;
    self->out = NULL;
    napi_value value = NULL;
    switch (self->op) {
    case OP_OPEN: value = wrap(env, H_ADAPTOR, out); break;
    case OP_LOAD: {
        /* The view keeps the native view, for an adoption that compares with it. */
        value = view_value(env, out);
        napi_value kept = wrap(env, H_VIEW, out);
        if (kept != NULL) napi_set_named_property(env, value, "handle", kept);
        break;
    }
    case OP_ADOPT:
        value = claims_value(env, out);
        bigip_claims_free(out);
        break;
    case OP_QUALIFY:
        value = preview_value(env, out);
        bigip_preview_free(out);
        break;
    case OP_SUBMIT:
    case OP_RUN: value = run_value(env, out); break;
    case OP_PREPARE: value = prepared_value(env, out); break;
    case OP_COMMIT:
    case OP_OUTCOME:
    case OP_REVERT:
    case OP_PREPARED_COMMIT: value = outcome_value(env, out); break;
    case OP_STATUS:
    case OP_STOP:
    case OP_PREPARED_STOP:
        value = status_value(env, out);
        bigip_run_status_free(out);
        break;
    case OP_RECOVER: {
        const size_t count = bigip_run_statuses_count(out);
        napi_create_array_with_length(env, count, &value);
        for (size_t i = 0; i < count; ++i) {
            napi_set_element(env, value, (uint32_t)i, status_value(env, bigip_run_statuses_at(out, i)));
        }
        bigip_run_statuses_free(out);
        break;
    }
    default: break;
    }
    return pair(env, NULL, value);
}

/* The function of the library returned, so the job releases the call on its own thread. */
static void execute_and_release(job *self) {
    execute(self);
    wait_call_release(self->call);
    self->call = NULL;
}

static void *async_job(void *data) {
    job *self = data;
    execute_and_release(self);
    napi_call_threadsafe_function(self->queue, self, napi_tsfn_blocking);
    napi_release_threadsafe_function(self->queue, napi_tsfn_release);
    return NULL;
}

/* Runs on the thread of the environment when the job ends. */
static void job_done(napi_env env, napi_value function, void *context, void *data) {
    (void)function;
    (void)context;
    job *self = data;
    if (env == NULL) {
        job_free(NULL, self);
        return;
    }
    napi_resolve_deferred(env, self->deferred, job_value(env, self));
    job_free(env, self);
}

static void *sync_job(void *data) {
    job *self = data;
    execute_and_release(self);
    hub *owner = self->hub;
    pthread_mutex_lock(&owner->lock);
    self->done = true;
    pthread_cond_broadcast(&owner->changed);
    pthread_mutex_unlock(&owner->lock);
    return NULL;
}

static bool start_thread(void *(*body)(void *), void *data) {
    pthread_attr_t attributes;
    pthread_t thread;
    if (pthread_attr_init(&attributes) != 0) return false;
    const bool started = pthread_attr_setdetachstate(&attributes, PTHREAD_CREATE_DETACHED) == 0 &&
                         pthread_attr_setstacksize(&attributes, STACK_SIZE) == 0 &&
                         pthread_create(&thread, &attributes, body, data) == 0;
    pthread_attr_destroy(&attributes);
    return started;
}

/* After a sync wait: the event loop runs the calls that are still in the queue. */
static void end_pump(hub *owner) {
    pthread_mutex_lock(&owner->lock);
    if (--owner->pumping == 0 && owner->head != NULL && !owner->wake_closed) {
        napi_call_threadsafe_function(owner->wake, NULL, napi_tsfn_nonblocking);
    }
    pthread_mutex_unlock(&owner->lock);
}

/*
 * The sync form: the job runs on its own thread, and this thread waits. While it waits, it runs
 * each call of a sync function of the program, inside this native call.
 */
static napi_value run_sync(napi_env env, job *self) {
    hub *owner = hub_of(env);
    self->hub = owner;
    pthread_mutex_lock(&owner->lock);
    ++owner->pumping;
    pthread_mutex_unlock(&owner->lock);
    if (!start_thread(sync_job, self)) {
        end_pump(owner);
        job_free(env, self);
        napi_throw_error(env, NULL, "the system refused a new thread");
        return NULL;
    }
    for (;;) {
        pthread_mutex_lock(&owner->lock);
        while (!self->done && owner->head == NULL) pthread_cond_wait(&owner->changed, &owner->lock);
        const bool done = self->done && owner->head == NULL;
        pthread_mutex_unlock(&owner->lock);
        if (done) break;
        slot *next = dequeue(owner);
        if (next != NULL) run_queued(env, next);
    }
    end_pump(owner);
    napi_value value = job_value(env, self);
    job_free(env, self);
    return value;
}

static napi_value run_async(napi_env env, job *self) {
    napi_value name, promise;
    if (napi_create_string_utf8(env, "bigip-control call", NAPI_AUTO_LENGTH, &name) != napi_ok ||
        napi_create_threadsafe_function(env, NULL, NULL, name, 0, 1, NULL, NULL, NULL, job_done, &self->queue) !=
            napi_ok) {
        job_free(env, self);
        napi_throw_error(env, NULL, "Node.js refused a thread-safe function");
        return NULL;
    }
    if (napi_create_promise(env, &self->deferred, &promise) != napi_ok) {
        napi_release_threadsafe_function(self->queue, napi_tsfn_abort);
        job_free(env, self);
        return NULL;
    }
    if (!start_thread(async_job, self)) {
        napi_value error, message;
        napi_create_string_utf8(env, "the system refused a new thread", NAPI_AUTO_LENGTH, &message);
        napi_create_error(env, NULL, message, &error);
        napi_reject_deferred(env, self->deferred, error);
        napi_release_threadsafe_function(self->queue, napi_tsfn_abort);
        job_free(env, self);
    }
    return promise;
}

/* A new job, with a subject that it holds until it ends. */
static job *new_job(napi_env env, int op, napi_value subject, uint32_t type) {
    job *self = calloc(1, sizeof *self);
    if (self == NULL) {
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return NULL;
    }
    self->op = op;
    if (subject != NULL) {
        handle *held = handle_of(env, subject, type);
        if (held == NULL || napi_create_reference(env, subject, 1, &self->subject_ref) != napi_ok) {
            free(self);
            return NULL;
        }
        ++held->busy;
        self->subject = held;
    }
    return self;
}

/*
 * The form and the call: (sync, call) are the first two arguments of each call with I/O. The call
 * is a value of callNew(), or null. The job takes its own reference with wait_call_retain().
 */
static bool form_of(napi_env env, napi_value *args, bool *sync, wait_call **call) {
    *call = NULL;
    if (napi_get_value_bool(env, args[0], sync) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected the form and a call");
        return false;
    }
    if (is_nullish(env, args[1])) return true;
    handle *held = handle_of(env, args[1], H_CALL);
    if (held == NULL) return false;
    *call = held->ptr;
    return true;
}

/* callNew(timeout): a call with a limit in milliseconds from now; 0 has no limit. */
static napi_value call_new(napi_env env, napi_callback_info info) {
    size_t count = 1;
    napi_value args[1];
    double limit = 0;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok ||
        (count >= 1 && !is_nullish(env, args[0]) && napi_get_value_double(env, args[0], &limit) != napi_ok) ||
        !(limit >= 0) || limit > 4294967295.0) {
        napi_throw_type_error(env, NULL, "expected a limit in milliseconds");
        return NULL;
    }
    wait_call *self = calloc(1, sizeof *self);
    if (self == NULL || (self->call = bigip_call_new(limit > 0 && limit < 1 ? 1 : (uint32_t)limit)) == NULL) {
        free(self);
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return NULL;
    }
    pthread_mutex_init(&self->lock, NULL);
    self->refs = 1;
    return wrap(env, H_CALL, self);
}

/* callCancel(call): ends each wait that uses the call, now and later. */
static napi_value call_cancel(napi_env env, napi_callback_info info) {
    size_t count = 1;
    napi_value args[1];
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 1) return NULL;
    handle *held = handle_of(env, args[0], H_CALL);
    if (held != NULL) bigip_call_cancel(call_of(held->ptr));
    return NULL;
}

static napi_value run_job(napi_env env, job *self, bool sync) {
    return sync ? run_sync(env, self) : run_async(env, self);
}

/* A job on one subject, with no other argument: load, qualify, submit and others. */
static napi_value subject_call(napi_env env, napi_callback_info info, int op, uint32_t type) {
    size_t count = 3;
    napi_value args[3];
    bool sync;
    wait_call *call;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 3 ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    job *self = new_job(env, op, args[2], type);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    return run_job(env, self, sync);
}

#define SUBJECT_CALL(name, op, type) \
    static napi_value name(napi_env env, napi_callback_info info) { return subject_call(env, info, op, type); }

SUBJECT_CALL(tx_load, OP_TX_LOAD, H_TX)
SUBJECT_CALL(tx_qualify, OP_QUALIFY, H_TX)
SUBJECT_CALL(tx_submit, OP_SUBMIT, H_TX)
SUBJECT_CALL(tx_commit, OP_COMMIT, H_TX)
SUBJECT_CALL(tx_prepare, OP_PREPARE, H_TX)
SUBJECT_CALL(run_status, OP_STATUS, H_RUN)
SUBJECT_CALL(run_outcome, OP_OUTCOME, H_RUN)
SUBJECT_CALL(run_stop, OP_STOP, H_RUN)
SUBJECT_CALL(outcome_revert, OP_REVERT, H_OUTCOME)
SUBJECT_CALL(adaptor_recover, OP_RECOVER, H_ADAPTOR)
SUBJECT_CALL(prepared_commit, OP_PREPARED_COMMIT, H_PREPARED)
SUBJECT_CALL(prepared_stop, OP_PREPARED_STOP, H_PREPARED)

/* adaptorRun(sync, call, adaptor, id) */
static napi_value adaptor_run(napi_env env, napi_callback_info info) {
    size_t count = 4;
    napi_value args[4];
    bool sync;
    wait_call *call;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 4 ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    job *self = new_job(env, OP_RUN, args[2], H_ADAPTOR);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    if ((self->id = text_arg(env, args[3], &self->texts)) == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

/* Throws the error of the library for a profile that it refused. */
static void throw_refused(napi_env env, bigip_error *error) {
    napi_value value = error_value(env, error), thrown, message;
    bigip_error_free(error);
    napi_create_string_utf8(env, "the library refused a profile", NAPI_AUTO_LENGTH, &message);
    napi_create_error(env, NULL, message, &thrown);
    napi_set_named_property(env, thrown, "bigip", value);
    napi_throw(env, thrown);
}

/* A profile value from [kind, a, b]: `fixture` (REST of a fixture), `tmsh` (tmsh of a fixture), `driver` (a function
 * and its verifiesTls) or `ordered` (a list of [kind, a, b]). It throws when it gives false. */
static bool profile_arg(napi_env env, napi_value kind_value, napi_value a, napi_value b, bool sync, arena *texts,
                        bigip_profile **profile) {
    bigip_error *error = NULL;
    char *kind = text_arg(env, kind_value, texts);
    if (kind == NULL) return false;
    bigip_result result = BIGIP_FAILED;
    if (strcmp(kind, "fixture") == 0 || strcmp(kind, "tmsh") == 0) {
        handle *fixture = handle_of(env, a, H_FIXTURE);
        if (fixture == NULL) return false;
        result = kind[0] == 'f' ? bigip_profile_fixture(fixture->ptr, profile, &error)
                                : bigip_profile_fixture_tmsh(fixture->ptr, profile, &error);
    } else if (strcmp(kind, "driver") == 0) {
        bool verifies = false;
        napi_get_value_bool(env, b, &verifies);
        callback *target = new_callback(env, a, DRIVER, sync);
        if (target == NULL) return false;
        const bigip_rest_driver *driver = bigip_rest_driver_new(program_send, target, library_release, NULL);
        if (driver == NULL) {
            library_release(target);
            napi_throw_error(env, NULL, "the library refused the driver");
            return false;
        }
        bigip_rest_driver_set_verifies_tls(driver, verifies);
        result = bigip_profile_driver(driver, profile, &error);
        bigip_rest_driver_free(driver);
    } else if (strcmp(kind, "ordered") == 0) {
        uint32_t count = 0;
        if (napi_get_array_length(env, a, &count) != napi_ok) {
            napi_throw_type_error(env, NULL, "an ordered profile is a list of profiles");
            return false;
        }
        bigip_profile **parts = calloc(count > 0 ? count : 1, sizeof *parts);
        if (parts == NULL) {
            napi_throw_error(env, NULL, "out of memory");
            return false;
        }
        bool ok = true;
        for (uint32_t i = 0; ok && i < count; ++i) {
            napi_value part, part_kind, part_a, part_b;
            ok = napi_get_element(env, a, i, &part) == napi_ok &&
                 napi_get_element(env, part, 0, &part_kind) == napi_ok &&
                 napi_get_element(env, part, 1, &part_a) == napi_ok &&
                 napi_get_element(env, part, 2, &part_b) == napi_ok &&
                 profile_arg(env, part_kind, part_a, part_b, sync, texts, &parts[i]);
        }
        if (ok) result = bigip_profile_ordered((const bigip_profile *const *)parts, count, profile, &error);
        for (uint32_t i = 0; i < count; ++i) bigip_profile_free(parts[i]);
        free(parts);
        if (!ok) return false;
    } else {
        napi_throw_type_error(env, NULL, "a profile is a fixture, tmsh of a fixture, a driver or an ordered list");
        return false;
    }
    if (result != BIGIP_SUCCEEDED) {
        throw_refused(env, error);
        return false;
    }
    return true;
}

static bool add_profile(napi_env env, bigip_profiles *profiles, napi_value entry, bool sync, arena *texts) {
    napi_value authority_value, kind_value, a, b;
    bigip_error *error = NULL;
    char *authority, *kind;
    if (napi_get_element(env, entry, 0, &authority_value) != napi_ok ||
        napi_get_element(env, entry, 1, &kind_value) != napi_ok || napi_get_element(env, entry, 2, &a) != napi_ok ||
        napi_get_element(env, entry, 3, &b) != napi_ok || (authority = text_arg(env, authority_value, texts)) == NULL ||
        (kind = text_arg(env, kind_value, texts)) == NULL) {
        return false;
    }
    bigip_result result = BIGIP_FAILED;
    if (strcmp(kind, "archive") == 0) {
        void *data = NULL;
        size_t length = 0;
        char *name = text_arg(env, a, texts);
        if (name == NULL) return false;
        if (napi_get_typedarray_info(env, b, NULL, &length, &data, NULL, NULL) != napi_ok) {
            napi_throw_type_error(env, NULL, "an archive is a Uint8Array");
            return false;
        }
        result = bigip_profiles_add_archive(profiles, authority, name,
                                            (bigip_bytes){.data = data, .length = length}, &error);
    } else {
        bigip_profile *profile = NULL;
        if (!profile_arg(env, kind_value, a, b, sync, texts, &profile)) return false;
        result = bigip_profiles_add(profiles, authority, profile, &error);
        bigip_profile_free(profile);
    }
    if (result != BIGIP_SUCCEEDED) {
        throw_refused(env, error);
        return false;
    }
    return true;
}

/* adaptorOpen(sync, call, profiles, journal, resolver): profiles are [authority, kind, a, b]. */
static napi_value adaptor_open(napi_env env, napi_callback_info info) {
    size_t count = 5;
    napi_value args[5];
    bool sync, ok;
    wait_call *call;
    uint32_t length = 0;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 5 ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    if (napi_get_array_length(env, args[2], &length) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected the profiles");
        return NULL;
    }
    job *self = new_job(env, OP_OPEN, NULL, 0);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    self->profiles = bigip_profiles_new();
    for (uint32_t i = 0; i < length; ++i) {
        napi_value entry;
        if (napi_get_element(env, args[2], i, &entry) != napi_ok ||
            !add_profile(env, self->profiles, entry, sync, &self->texts)) {
            job_free(env, self);
            return NULL;
        }
    }
    self->journal = optional_text(env, args[3], &self->texts, &ok);
    if (!ok) {
        job_free(env, self);
        return NULL;
    }
    if (!is_nullish(env, args[4])) {
        callback *target = new_callback(env, args[4], RESOLVER, sync);
        if (target == NULL) {
            job_free(env, self);
            return NULL;
        }
        self->resolver = bigip_secret_resolver_new(program_resolve, target, library_release, NULL);
        if (self->resolver == NULL) {
            library_release(target);
            job_free(env, self);
            napi_throw_error(env, NULL, "the library refused the resolver");
            return NULL;
        }
    }
    return run_job(env, self, sync);
}

/* A key of the device, made from its kind and name. */
static bool key_arg(napi_env env, const handle *device, napi_value kind_value, napi_value name_value, arena *texts,
                    bigip_key **key, bigip_error **error) {
    char *kind = text_arg(env, kind_value, texts);
    char *name = kind != NULL ? text_arg(env, name_value, texts) : NULL;
    if (name == NULL) return false;
    bigip_device_key(device->ptr, kind, name, key, error);
    return true;
}

/* deviceLoad(sync, call, device, kind, keys, follow, whole): keys are [kind, name]. */
static napi_value device_load(napi_env env, napi_callback_info info) {
    size_t count = 7;
    napi_value args[7];
    bool sync, ok, array = false;
    wait_call *call;
    uint32_t length = 0;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 7 ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    job *self = new_job(env, OP_LOAD, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    self->load.call = call_of(self->call);
    self->load.kind = optional_text(env, args[3], &self->texts, &ok);
    if (!ok || napi_is_array(env, args[4], &array) != napi_ok || !array ||
        napi_get_array_length(env, args[4], &length) != napi_ok ||
        (self->keys = keep(&self->texts, calloc(length ? length : 1, sizeof *self->keys))) == NULL) {
        if (!ok || !array) napi_throw_type_error(env, NULL, "expected an array of keys");
        job_free(env, self);
        return NULL;
    }
    for (uint32_t i = 0; i < length; ++i) {
        napi_value entry, kind, name;
        bigip_error *error = NULL;
        if (napi_get_element(env, args[4], i, &entry) != napi_ok || napi_get_element(env, entry, 0, &kind) != napi_ok ||
            napi_get_element(env, entry, 1, &name) != napi_ok ||
            !key_arg(env, self->subject, kind, name, &self->texts, &self->keys[i], &error)) {
            job_free(env, self);
            return NULL;
        }
        if (self->keys[i] == NULL) {
            job_free(env, self);
            napi_value value = failed(env, error);
            if (sync) return value;
            napi_deferred deferred;
            napi_value promise;
            napi_create_promise(env, &deferred, &promise);
            napi_resolve_deferred(env, deferred, value);
            return promise;
        }
        self->key_count = i + 1;
    }
    self->load.keys = (const bigip_key *const *)self->keys;
    self->load.key_count = self->key_count;
    if (!texts_arg(env, args[5], &self->texts, (const char ***)&self->load.follow, &self->load.follow_count) ||
        napi_get_value_bool(env, args[6], &self->load.whole) != napi_ok) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

/* Sync calls with no I/O. */

#define ARGS(n)                                                                                \
    size_t count = (n);                                                                        \
    napi_value args[(n)];                                                                      \
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < (n)) {      \
        napi_throw_type_error(env, NULL, "too few arguments");                                 \
        return NULL;                                                                           \
    }

/* adaptorDevice(adaptor, authority) */
static napi_value adaptor_device(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    handle *adaptor = handle_of(env, args[0], H_ADAPTOR);
    char *authority = adaptor != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (authority == NULL) {
        arena_free(&texts);
        return NULL;
    }
    bigip_device *device = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_adaptor_device(adaptor->ptr, authority, &device, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, wrap(env, H_DEVICE, device)) : failed(env, error);
}

/* deviceKey(device, kind, path) gives [kind, name]. */
static napi_value device_key(napi_env env, napi_callback_info info) {
    ARGS(3)
    arena texts = {0};
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    handle *device = handle_of(env, args[0], H_DEVICE);
    if (device == NULL || !key_arg(env, device, args[1], args[2], &texts, &key, &error)) {
        arena_free(&texts);
        return NULL;
    }
    arena_free(&texts);
    if (key == NULL) return failed(env, error);
    napi_value result;
    napi_create_array_with_length(env, 2, &result);
    napi_set_element(env, result, 0, string_or_null(env, bigip_key_kind(key)));
    napi_set_element(env, result, 1, string_or_null(env, bigip_key_name(key)));
    bigip_key_free(key);
    return pair(env, NULL, result);
}

static napi_value transaction_value(napi_env env, bigip_transaction *tx) {
    napi_value result;
    napi_value id = string_or_null(env, bigip_transaction_request_id(tx));
    napi_value wrapped = wrap(env, H_TX, tx);
    if (wrapped == NULL) return NULL;
    napi_create_array_with_length(env, 2, &result);
    napi_set_element(env, result, 0, wrapped);
    napi_set_element(env, result, 1, id);
    return result;
}

/* deviceTransaction(device, requestId|null) gives [handle, requestId]. */
static napi_value device_transaction(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    bool ok = false;
    handle *device = handle_of(env, args[0], H_DEVICE);
    char *id = device != NULL ? optional_text(env, args[1], &texts, &ok) : NULL;
    if (!ok) {
        arena_free(&texts);
        return NULL;
    }
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_device_transaction(device->ptr, id, &tx, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, transaction_value(env, tx)) : failed(env, error);
}

/* deviceRestore(device, stored) gives [handle, requestId]. */
static napi_value device_restore(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    handle *device = handle_of(env, args[0], H_DEVICE);
    char *stored = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (stored == NULL) {
        arena_free(&texts);
        return NULL;
    }
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_device_restore(device->ptr, stored, &tx, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, transaction_value(env, tx)) : failed(env, error);
}

/* Ownership. */

/*
 * The keys of a device from [[kind, name], ...]. False with a pending exception. True with *keys NULL and the
 * error for a key that the library refused. The caller frees the keys with keys_free().
 */
static bool keys_arg(napi_env env, const handle *device, napi_value list, arena *texts, bigip_key ***keys,
                     size_t *count, bigip_error **error) {
    bool array = false;
    uint32_t length = 0;
    *keys = NULL;
    *count = 0;
    if (napi_is_array(env, list, &array) != napi_ok || !array || napi_get_array_length(env, list, &length) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected an array of keys");
        return false;
    }
    bigip_key **made = keep(texts, calloc(length ? length : 1, sizeof *made));
    if (made == NULL) {
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return false;
    }
    for (uint32_t i = 0; i < length; ++i) {
        napi_value entry, kind, name;
        if (napi_get_element(env, list, i, &entry) != napi_ok || napi_get_element(env, entry, 0, &kind) != napi_ok ||
            napi_get_element(env, entry, 1, &name) != napi_ok ||
            !key_arg(env, device, kind, name, texts, &made[i], error)) {
            for (uint32_t j = 0; j < i; ++j) bigip_key_free(made[j]);
            return false;
        }
        if (made[i] == NULL) {
            for (uint32_t j = 0; j < i; ++j) bigip_key_free(made[j]);
            return true;
        }
    }
    *keys = made;
    *count = length;
    return true;
}

static void keys_free(bigip_key **keys, size_t count) {
    for (size_t i = 0; keys != NULL && i < count; ++i) bigip_key_free(keys[i]);
}

/* The value of a library error as the call of its form gives it: [error, null], or a Promise of it. */
static napi_value refused(napi_env env, bigip_error *error, bool sync) {
    napi_value value = failed(env, error);
    if (sync) return value;
    napi_deferred deferred;
    napi_value promise;
    napi_create_promise(env, &deferred, &promise);
    napi_resolve_deferred(env, deferred, value);
    return promise;
}

/* deviceAdopt(sync, call, device, keys, owner, managed, actor, approval, view|null): keys are [kind, name]. */
static napi_value device_adopt(napi_env env, napi_callback_info info) {
    size_t count = 9;
    napi_value args[9];
    bool sync;
    wait_call *call;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 9 ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    job *self = new_job(env, OP_ADOPT, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    bigip_error *error = NULL;
    if (!keys_arg(env, self->subject, args[3], &self->texts, &self->keys, &self->key_count, &error)) {
        job_free(env, self);
        return NULL;
    }
    if (self->keys == NULL) {
        job_free(env, self);
        return refused(env, error, sync);
    }
    if ((self->adoption.owner = text_arg(env, args[4], &self->texts)) == NULL ||
        !texts_arg(env, args[5], &self->texts, (const char ***)&self->adoption.managed,
                   &self->adoption.managed_count) ||
        (self->adoption.actor = text_arg(env, args[6], &self->texts)) == NULL ||
        (self->adoption.approval = text_arg(env, args[7], &self->texts)) == NULL) {
        job_free(env, self);
        return NULL;
    }
    if (!is_nullish(env, args[8])) {
        handle *view = handle_of(env, args[8], H_VIEW);
        if (view == NULL || napi_create_reference(env, args[8], 1, &self->view_ref) != napi_ok) {
            job_free(env, self);
            return NULL;
        }
        ++view->busy;
        self->view = view;
    }
    return run_job(env, self, sync);
}

/* deviceClaims(device, keys) gives one claim, or null, for each key. It reads the journal only. */
static napi_value device_claims(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    bigip_key **keys = NULL;
    size_t key_count = 0;
    bigip_error *error = NULL;
    handle *device = handle_of(env, args[0], H_DEVICE);
    if (device == NULL || !keys_arg(env, device, args[1], &texts, &keys, &key_count, &error)) {
        arena_free(&texts);
        return NULL;
    }
    napi_value value;
    bigip_claims *claims = NULL;
    if (keys == NULL) {
        value = failed(env, error);
    } else if (bigip_device_claims(device->ptr, (const bigip_key *const *)keys, key_count, &claims, &error) !=
               BIGIP_SUCCEEDED) {
        value = failed(env, error);
    } else {
        value = pair(env, NULL, claims_value(env, claims));
    }
    bigip_claims_free(claims);
    keys_free(keys, key_count);
    arena_free(&texts);
    return value;
}

/* deviceRelinquish(device, keys, owner, actor, approval) gives the claim that ended for each key. */
static napi_value device_relinquish(napi_env env, napi_callback_info info) {
    ARGS(5)
    arena texts = {0};
    bigip_key **keys = NULL;
    size_t key_count = 0;
    bigip_error *error = NULL;
    bigip_adoption adoption;
    memset(&adoption, 0, sizeof adoption);
    handle *device = handle_of(env, args[0], H_DEVICE);
    if (device == NULL || !keys_arg(env, device, args[1], &texts, &keys, &key_count, &error)) {
        arena_free(&texts);
        return NULL;
    }
    if (keys != NULL && ((adoption.owner = text_arg(env, args[2], &texts)) == NULL ||
                         (adoption.actor = text_arg(env, args[3], &texts)) == NULL ||
                         (adoption.approval = text_arg(env, args[4], &texts)) == NULL)) {
        keys_free(keys, key_count);
        arena_free(&texts);
        return NULL;
    }
    napi_value value;
    bigip_claims *claims = NULL;
    if (keys == NULL) {
        value = failed(env, error);
    } else if (bigip_device_relinquish(device->ptr, (const bigip_key *const *)keys, key_count, &adoption, &claims,
                                       &error) != BIGIP_SUCCEEDED) {
        value = failed(env, error);
    } else {
        value = pair(env, NULL, claims_value(env, claims));
    }
    bigip_claims_free(claims);
    keys_free(keys, key_count);
    arena_free(&texts);
    return value;
}

/* txSetOwner(tx, owner): the transaction changes objects for the owner. */
static napi_value tx_set_owner(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    handle *tx = handle_of(env, args[0], H_TX);
    char *owner = tx != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (owner == NULL) {
        arena_free(&texts);
        return NULL;
    }
    bigip_error *error = NULL;
    const bigip_result result = bigip_transaction_set_owner(tx->ptr, owner, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, NULL) : failed(env, error);
}

/* The parts of an edit: the transaction, the device, the kind and the name of the key. */
typedef struct {
    arena texts;
    handle *tx;
    bigip_key *key;
    bigip_error *error;
} edit;

static bool edit_begin(napi_env env, napi_value *args, edit *self) {
    memset(self, 0, sizeof *self);
    self->tx = handle_of(env, args[0], H_TX);
    handle *device = self->tx != NULL ? handle_of(env, args[1], H_DEVICE) : NULL;
    return device != NULL && key_arg(env, device, args[2], args[3], &self->texts, &self->key, &self->error);
}

static napi_value edit_end(napi_env env, edit *self, bigip_result result, bool started) {
    bigip_key_free(self->key);
    arena_free(&self->texts);
    if (!started) {
        if (self->error != NULL) return failed(env, self->error);
        return NULL;
    }
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, NULL) : failed(env, self->error);
}

/* txSet(tx, device, kind, name, path, value) */
static napi_value tx_set(napi_env env, napi_callback_info info) {
    ARGS(6)
    edit self;
    const char **path;
    size_t length;
    bigip_data value;
    if (!edit_begin(env, args, &self) || self.key == NULL ||
        !texts_arg(env, args[4], &self.texts, &path, &length) || !data_arg(env, args[5], &self.texts, &value, false)) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self, bigip_transaction_set(self.tx->ptr, self.key, path, length, &value, &self.error), true);
}

/* txClear(tx, device, kind, name, path) */
static napi_value tx_clear(napi_env env, napi_callback_info info) {
    ARGS(5)
    edit self;
    const char **path;
    size_t length;
    if (!edit_begin(env, args, &self) || self.key == NULL || !texts_arg(env, args[4], &self.texts, &path, &length)) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self, bigip_transaction_clear(self.tx->ptr, self.key, path, length, &self.error), true);
}

/* txPending(tx, device, kind, name, path, source) */
static napi_value tx_pending(napi_env env, napi_callback_info info) {
    ARGS(6)
    edit self;
    const char **path;
    size_t length;
    char *source;
    if (!edit_begin(env, args, &self) || self.key == NULL || !texts_arg(env, args[4], &self.texts, &path, &length) ||
        (source = text_arg(env, args[5], &self.texts)) == NULL) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self,
                    bigip_transaction_pending(self.tx->ptr, self.key, path, length, source, &self.error), true);
}

/* Fields of an add or a converge: [name, value, pending|null]. */
static bool fields_arg(napi_env env, napi_value value, arena *texts, bigip_field_value **fields, size_t *count) {
    uint32_t length = 0;
    if (napi_get_array_length(env, value, &length) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected the fields");
        return false;
    }
    bigip_field_value *list = keep(texts, calloc(length ? length : 1, sizeof *list));
    if (list == NULL) return false;
    for (uint32_t i = 0; i < length; ++i) {
        napi_value entry, name, data, pending;
        bool ok;
        if (napi_get_element(env, value, i, &entry) != napi_ok || napi_get_element(env, entry, 0, &name) != napi_ok ||
            napi_get_element(env, entry, 1, &data) != napi_ok || napi_get_element(env, entry, 2, &pending) != napi_ok ||
            (list[i].name = text_arg(env, name, texts)) == NULL ||
            !data_arg(env, data, texts, &list[i].value, false)) {
            return false;
        }
        list[i].pending = optional_text(env, pending, texts, &ok);
        if (!ok) return false;
    }
    *fields = list;
    *count = length;
    return true;
}

/* txAdd(tx, device, kind, name, fields) */
static napi_value tx_add(napi_env env, napi_callback_info info) {
    ARGS(5)
    edit self;
    bigip_field_value *fields;
    size_t length;
    if (!edit_begin(env, args, &self) || self.key == NULL || !fields_arg(env, args[4], &self.texts, &fields, &length)) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self, bigip_transaction_add(self.tx->ptr, self.key, fields, length, &self.error), true);
}

/* txDelete(tx, device, kind, name) */
static napi_value tx_delete(napi_env env, napi_callback_info info) {
    ARGS(4)
    edit self;
    if (!edit_begin(env, args, &self) || self.key == NULL) return edit_end(env, &self, BIGIP_FAILED, false);
    return edit_end(env, &self, bigip_transaction_delete(self.tx->ptr, self.key, &self.error), true);
}

/* txActivation(tx, device, kind, name, mode) */
static napi_value tx_activation(napi_env env, napi_callback_info info) {
    ARGS(5)
    edit self;
    char *mode;
    if (!edit_begin(env, args, &self) || self.key == NULL || (mode = text_arg(env, args[4], &self.texts)) == NULL) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self, bigip_transaction_activation(self.tx->ptr, self.key, mode, &self.error), true);
}

/* txConverge(tx, device, kind, name, fields, managed|null) */
static napi_value tx_converge(napi_env env, napi_callback_info info) {
    ARGS(6)
    edit self;
    bigip_field_value *fields;
    size_t length, managed_count = 0;
    const char **managed = NULL;
    if (!edit_begin(env, args, &self) || self.key == NULL || !fields_arg(env, args[4], &self.texts, &fields, &length) ||
        (!is_nullish(env, args[5]) && !texts_arg(env, args[5], &self.texts, &managed, &managed_count))) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self,
                    bigip_transaction_converge(self.tx->ptr, self.key, fields, length, managed, managed_count,
                                               &self.error),
                    true);
}

/* txSecret(tx, device, kind, name, path, secret, source|null, version|null) */
static napi_value tx_secret(napi_env env, napi_callback_info info) {
    ARGS(8)
    edit self;
    const char **path;
    size_t length;
    bool source_ok = false, version_ok = false;
    bigip_secret_token token = {0};
    if (!edit_begin(env, args, &self) || self.key == NULL || !texts_arg(env, args[4], &self.texts, &path, &length) ||
        (token.secret = text_arg(env, args[5], &self.texts)) == NULL) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    token.source = optional_text(env, args[6], &self.texts, &source_ok);
    token.version = source_ok ? optional_text(env, args[7], &self.texts, &version_ok) : NULL;
    if (!version_ok) return edit_end(env, &self, BIGIP_FAILED, false);
    return edit_end(env, &self,
                    bigip_transaction_secret(self.tx->ptr, self.key, path, length, &token, &self.error), true);
}

/* txStored(tx) gives the JSON text. */
static napi_value tx_stored(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *tx = handle_of(env, args[0], H_TX);
    if (tx == NULL) return NULL;
    char *stored = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_stored(tx->ptr, &stored, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value value = string_or_null(env, stored);
    bigip_text_free(stored);
    return pair(env, NULL, value);
}

/* txPreview(tx) */
static napi_value tx_preview(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *tx = handle_of(env, args[0], H_TX);
    if (tx == NULL) return NULL;
    bigip_preview *preview = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_preview(tx->ptr, &preview, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value value = preview_value(env, preview);
    bigip_preview_free(preview);
    return pair(env, NULL, value);
}

/* txCheck(tx) gives the problems. */
static napi_value tx_check(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *tx = handle_of(env, args[0], H_TX);
    if (tx == NULL) return NULL;
    bigip_errors *errors = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_check(tx->ptr, &errors, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value list;
    const size_t problems = bigip_errors_count(errors);
    napi_create_array_with_length(env, problems, &list);
    for (size_t i = 0; i < problems; ++i) {
        napi_set_element(env, list, (uint32_t)i, error_value(env, bigip_errors_at(errors, i)));
    }
    bigip_errors_free(errors);
    return pair(env, NULL, list);
}

/* txAcceptIrreversible(tx): accepts the steps that have no inverse. */
static napi_value tx_accept_irreversible(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *tx = handle_of(env, args[0], H_TX);
    if (tx == NULL) return NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_accept_irreversible(tx->ptr, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    return pair(env, NULL, NULL);
}

/* txAcceptOrdered(tx): accepts a plan that runs as ordered groups. */
static napi_value tx_accept_ordered(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *tx = handle_of(env, args[0], H_TX);
    if (tx == NULL) return NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_accept_ordered(tx->ptr, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    return pair(env, NULL, NULL);
}

/* txForbidIrreversible(tx): refuses the steps that have no inverse, also after an accept. */
static napi_value tx_forbid_irreversible(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *tx = handle_of(env, args[0], H_TX);
    if (tx == NULL) return NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_forbid_irreversible(tx->ptr, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    return pair(env, NULL, NULL);
}

/* txSetHoldLimit(tx, seconds): how long a prepared transaction waits for the program. Seconds are a
 * safe integer from 0, or a bigint. */
static napi_value tx_set_hold_limit(napi_env env, napi_callback_info info) {
    ARGS(2)
    handle *tx = handle_of(env, args[0], H_TX);
    if (tx == NULL) return NULL;
    napi_valuetype kind;
    uint64_t seconds = 0;
    bool lossless = true;
    if (napi_typeof(env, args[1], &kind) != napi_ok) return NULL;
    if (kind == napi_bigint) {
        if (napi_get_value_bigint_uint64(env, args[1], &seconds, &lossless) != napi_ok || !lossless) {
            napi_throw_range_error(env, NULL, "a hold limit is a whole number of seconds from 0");
            return NULL;
        }
    } else {
        double number;
        if (kind != napi_number || napi_get_value_double(env, args[1], &number) != napi_ok || !(number >= 0) ||
            !(number <= 9007199254740991.0) || number != (double)(uint64_t)number) {
            napi_throw_range_error(env, NULL, "a hold limit is a whole number of seconds from 0");
            return NULL;
        }
        seconds = (uint64_t)number;
    }
    bigip_error *error = NULL;
    if (bigip_transaction_set_hold_limit(tx->ptr, seconds, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    return pair(env, NULL, NULL);
}

/* txRun(tx) gives [handle, id], or null before the admission. */
static napi_value tx_run(napi_env env, napi_callback_info info) {
    ARGS(1)
    napi_value nothing;
    handle *tx = handle_of(env, args[0], H_TX);
    if (tx == NULL) return NULL;
    bigip_run *run = NULL;
    if (!bigip_transaction_run(tx->ptr, &run) || run == NULL) {
        napi_get_null(env, &nothing);
        return nothing;
    }
    return run_value(env, run);
}

/* outcomeRun(outcome) gives [handle, id]. */
static napi_value outcome_run(napi_env env, napi_callback_info info) {
    ARGS(1)
    napi_value nothing;
    handle *outcome = handle_of(env, args[0], H_OUTCOME);
    if (outcome == NULL) return NULL;
    bigip_run *run = NULL;
    if (!bigip_outcome_run(outcome->ptr, &run) || run == NULL) {
        napi_get_null(env, &nothing);
        return nothing;
    }
    return run_value(env, run);
}

/* outcomeAcceptIrreversible(outcome): accepts the steps of the revert that have no inverse. */
static napi_value outcome_accept_irreversible(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *outcome = handle_of(env, args[0], H_OUTCOME);
    if (outcome == NULL) return NULL;
    bigip_outcome_accept_irreversible(outcome->ptr);
    return NULL;
}

/* outcomeAcceptOrdered(outcome): accepts a revert that runs as ordered groups. */
static napi_value outcome_accept_ordered(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *outcome = handle_of(env, args[0], H_OUTCOME);
    if (outcome == NULL) return NULL;
    bigip_outcome_accept_ordered(outcome->ptr);
    return NULL;
}

/* outcomeForbidIrreversible(outcome): refuses the steps of the revert that have no inverse. */
static napi_value outcome_forbid_irreversible(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *outcome = handle_of(env, args[0], H_OUTCOME);
    if (outcome == NULL) return NULL;
    bigip_outcome_forbid_irreversible(outcome->ptr);
    return NULL;
}

/* close(handle): frees it now, or after the last job that uses it. */
static napi_value close_handle(napi_env env, napi_callback_info info) {
    ARGS(1)
    napi_valuetype kind;
    void *data = NULL;
    if (napi_typeof(env, args[0], &kind) != napi_ok || kind != napi_external ||
        napi_get_value_external(env, args[0], &data) != napi_ok || data == NULL) {
        napi_throw_type_error(env, NULL, "expected a handle");
        return NULL;
    }
    handle *self = data;
    self->closed = true;
    if (self->busy == 0 && self->ptr != NULL) {
        free_pointer(self->type, self->ptr);
        self->ptr = NULL;
    }
    return NULL;
}

/* The fixture device, for tests. */

/* fixturePool(pool, [[name, ratio], ...]) */
static napi_value fixture_pool(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    uint32_t length = 0;
    char *pool = text_arg(env, args[0], &texts);
    bigip_fixture_member *members = NULL;
    if (pool == NULL || napi_get_array_length(env, args[1], &length) != napi_ok ||
        (members = keep(&texts, calloc(length ? length : 1, sizeof *members))) == NULL) {
        arena_free(&texts);
        if (pool != NULL) napi_throw_type_error(env, NULL, "expected the members");
        return NULL;
    }
    for (uint32_t i = 0; i < length; ++i) {
        napi_value entry, name, ratio;
        bigip_data number;
        if (napi_get_element(env, args[1], i, &entry) != napi_ok || napi_get_element(env, entry, 0, &name) != napi_ok ||
            napi_get_element(env, entry, 1, &ratio) != napi_ok ||
            (members[i].name = text_arg(env, name, &texts)) == NULL || !data_arg(env, ratio, &texts, &number, true) ||
            number.type != BIGIP_DATA_INTEGER) {
            arena_free(&texts);
            return NULL;
        }
        members[i].ratio = number.integer;
    }
    bigip_fixture_device *device = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_fixture_device_pool(pool, members, length, &device, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, wrap(env, H_FIXTURE, device)) : failed(env, error);
}

static napi_value fixture_verified(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *device = handle_of(env, args[0], H_FIXTURE);
    return device != NULL ? wrap(env, H_FIXTURE, bigip_fixture_device_verified(device->ptr)) : NULL;
}

/* fixtureAddMonitor(device, name, interval) */
static napi_value fixture_add_monitor(napi_env env, napi_callback_info info) {
    ARGS(3)
    arena texts = {0};
    bigip_data interval;
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *name = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (name == NULL || !data_arg(env, args[2], &texts, &interval, true)) {
        arena_free(&texts);
        return NULL;
    }
    napi_get_boolean(env, bigip_fixture_device_add_monitor(device->ptr, name, interval.integer), &result);
    arena_free(&texts);
    return result;
}

/* fixtureRatio(device, pool, member) gives a bigint, or null. */
static napi_value fixture_ratio(napi_env env, napi_callback_info info) {
    ARGS(3)
    arena texts = {0};
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *pool = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    char *member = pool != NULL ? text_arg(env, args[2], &texts) : NULL;
    if (member == NULL) {
        arena_free(&texts);
        return NULL;
    }
    int64_t ratio = 0;
    if (bigip_fixture_device_ratio(device->ptr, pool, member, &ratio)) napi_create_bigint_int64(env, ratio, &result);
    else napi_get_null(env, &result);
    arena_free(&texts);
    return result;
}

/* fixtureHasPassword(device, monitor) */
static napi_value fixture_has_password(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *monitor = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (monitor == NULL) {
        arena_free(&texts);
        return NULL;
    }
    napi_get_boolean(env, bigip_fixture_device_has_password(device->ptr, monitor), &result);
    arena_free(&texts);
    return result;
}

/* fixtureAddPortal(device, profile): an access profile with a policy of two items. */
static napi_value fixture_add_portal(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *profile = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (profile == NULL) {
        arena_free(&texts);
        return NULL;
    }
    napi_get_boolean(env, bigip_fixture_device_add_portal(device->ptr, profile), &result);
    arena_free(&texts);
    return result;
}

/* fixtureServe(device, virtual, profile): adds a virtual server that uses the profile. */
static napi_value fixture_serve(napi_env env, napi_callback_info info) {
    ARGS(3)
    arena texts = {0};
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *name = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    char *profile = name != NULL ? text_arg(env, args[2], &texts) : NULL;
    if (profile == NULL) {
        arena_free(&texts);
        return NULL;
    }
    napi_get_boolean(env, bigip_fixture_device_serve(device->ptr, name, profile), &result);
    arena_free(&texts);
    return result;
}

/* fixtureVirtualProfiles(device, virtual) gives the number of profiles of a virtual server. */
static napi_value fixture_virtual_profiles(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *name = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (name == NULL) {
        arena_free(&texts);
        return NULL;
    }
    napi_create_double(env, (double)bigip_fixture_device_virtual_profiles(device->ptr, name), &result);
    arena_free(&texts);
    return result;
}

/* fixtureLocks(device) gives the number of lock and token data groups. */
static napi_value fixture_locks(napi_env env, napi_callback_info info) {
    ARGS(1)
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    if (device == NULL) return NULL;
    napi_create_double(env, (double)bigip_fixture_device_locks(device->ptr), &result);
    return result;
}

/* fixtureCounts(device) gives [commits, writes]. */
static napi_value fixture_counts(napi_env env, napi_callback_info info) {
    ARGS(1)
    napi_value result, commits, writes;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    if (device == NULL) return NULL;
    napi_create_uint32(env, bigip_fixture_device_commits(device->ptr), &commits);
    napi_create_double(env, (double)bigip_fixture_device_writes(device->ptr), &writes);
    napi_create_array_with_length(env, 2, &result);
    napi_set_element(env, result, 0, commits);
    napi_set_element(env, result, 1, writes);
    return result;
}

/* fixtureAnswer(device, slot): the fixture answers a request that the library gave to a driver. */
static napi_value fixture_answer(napi_env env, napi_callback_info info) {
    ARGS(2)
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    slot *self = device != NULL ? slot_of(env, args[1]) : NULL;
    if (self == NULL) return NULL;
    bool answered = false;
    pthread_mutex_lock(&self->lock);
    if (self->state == S_WAITS && self->message != NULL && self->answer != NULL) {
        answered = bigip_fixture_device_answer(device->ptr, self->message, self->answer);
    }
    pthread_mutex_unlock(&self->lock);
    napi_get_boolean(env, answered, &result);
    return result;
}

/* The environment closes: no sync wait remains, and each queued call fails. */
static void hub_closed(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    hub *self = data;
    pthread_mutex_lock(&self->lock);
    self->closing = true;
    slot *rest = self->head;
    self->head = self->tail = NULL;
    pthread_mutex_unlock(&self->lock);
    while (rest != NULL) {
        slot *next = rest->next;
        slot_end(rest, false);
        slot_release(rest);
        rest = next;
    }
    hub_release(self);
}

/* interfaceModule(module) gives the JSON text of the interface of one module of the catalogue, with the names of
 * JavaScript. model/_kinds.mjs builds the generated classes from it. */
static napi_value interface_module(napi_env env, napi_callback_info info) {
    ARGS(1)
    arena texts = {0};
    const char *module = text_arg(env, args[0], &texts);
    if (module == NULL) return NULL;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_interface_module("js", module, &json, &error);
    arena_free(&texts);
    if (result != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value value = string_or_null(env, json);
    bigip_text_free(json);
    return pair(env, NULL, value);
}

/* The fields of the error of one record of the library, or null if the text is not a record. */
static napi_value error_from_record(napi_env env, napi_callback_info info) {
    ARGS(1)
    arena texts = {0};
    const char *record = text_arg(env, args[0], &texts);
    if (record == NULL) return NULL;
    bigip_error *error = bigip_error_from_record(record);
    arena_free(&texts);
    napi_value value = error_value(env, error);
    bigip_error_free(error);
    return value;
}

static bool front_init(napi_env env, napi_value exports) {
    hub *self = calloc(1, sizeof *self);
    if (self == NULL) return false;
    pthread_mutex_init(&self->lock, NULL);
    pthread_cond_init(&self->changed, NULL);
    self->refs = 2; /* the environment and the wake */
    napi_value name;
    if (napi_create_string_utf8(env, "bigip-control queue", NAPI_AUTO_LENGTH, &name) != napi_ok ||
        napi_create_threadsafe_function(env, NULL, NULL, name, 0, 1, self, wake_closed, self, drain, &self->wake) !=
            napi_ok) {
        free(self);
        return false;
    }
    napi_unref_threadsafe_function(env, self->wake);
    if (napi_set_instance_data(env, self, hub_closed, NULL) != napi_ok) {
        hub_release(self);
        return false;
    }
    static const struct {
        const char *name;
        napi_callback function;
    } functions[] = {
        {"adaptorOpen", adaptor_open}, {"adaptorDevice", adaptor_device}, {"adaptorRun", adaptor_run},
        {"adaptorRecover", adaptor_recover}, {"deviceKey", device_key}, {"deviceLoad", device_load},
        {"deviceTransaction", device_transaction}, {"deviceRestore", device_restore}, {"deviceAdopt", device_adopt},
        {"deviceClaims", device_claims}, {"deviceRelinquish", device_relinquish}, {"txSetOwner", tx_set_owner},
        {"txSet", tx_set},
        {"txClear", tx_clear}, {"txPending", tx_pending}, {"txAdd", tx_add}, {"txDelete", tx_delete},
        {"txActivation", tx_activation},
        {"txConverge", tx_converge}, {"txSecret", tx_secret}, {"txStored", tx_stored}, {"txPreview", tx_preview},
        {"txCheck", tx_check}, {"txRun", tx_run}, {"txLoad", tx_load}, {"txQualify", tx_qualify},
        {"txSubmit", tx_submit}, {"txCommit", tx_commit}, {"txPrepare", tx_prepare},
        {"txSetHoldLimit", tx_set_hold_limit}, {"preparedCommit", prepared_commit}, {"preparedStop", prepared_stop},
        {"runStatus", run_status},
        {"runOutcome", run_outcome}, {"runStop", run_stop}, {"outcomeRevert", outcome_revert},
        {"outcomeRun", outcome_run}, {"txAcceptIrreversible", tx_accept_irreversible},
        {"txForbidIrreversible", tx_forbid_irreversible}, {"outcomeAcceptIrreversible", outcome_accept_irreversible},
        {"outcomeForbidIrreversible", outcome_forbid_irreversible}, {"txAcceptOrdered", tx_accept_ordered},
        {"outcomeAcceptOrdered", outcome_accept_ordered}, {"close", close_handle},
        {"slotAnswer", slot_answer}, {"slotSecret", slot_secret}, {"slotFail", slot_fail},
        {"slotPending", slot_pending}, {"fixturePool", fixture_pool}, {"fixtureVerified", fixture_verified},
        {"fixtureAddMonitor", fixture_add_monitor}, {"fixtureRatio", fixture_ratio},
        {"fixtureHasPassword", fixture_has_password}, {"fixtureCounts", fixture_counts},
        {"fixtureAddPortal", fixture_add_portal}, {"fixtureServe", fixture_serve},
        {"fixtureVirtualProfiles", fixture_virtual_profiles}, {"fixtureLocks", fixture_locks},
        {"fixtureAnswer", fixture_answer}, {"callNew", call_new}, {"callCancel", call_cancel},
        {"interfaceModule", interface_module}, {"errorFromRecord", error_from_record},
    };
    napi_value front;
    if (napi_create_object(env, &front) != napi_ok) return false;
    for (size_t i = 0; i < sizeof functions / sizeof functions[0]; ++i) {
        napi_value function;
        if (napi_create_function(env, functions[i].name, NAPI_AUTO_LENGTH, functions[i].function, NULL, &function) !=
                napi_ok ||
            napi_set_named_property(env, front, functions[i].name, function) != napi_ok) {
            return false;
        }
    }
    return napi_set_named_property(env, exports, "front", front) == napi_ok;
}
