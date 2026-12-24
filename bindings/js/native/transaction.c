/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * A transaction: its edits, its preview, its run, and a prepared transaction.
 */

SUBJECT_CALL(tx_load, OP_TX_LOAD, H_TX)
SUBJECT_CALL(tx_qualify, OP_QUALIFY, H_TX)
SUBJECT_CALL(tx_find_run, OP_FIND_RUN, H_TX)
SUBJECT_CALL(tx_submit, OP_SUBMIT, H_TX)
SUBJECT_CALL(tx_commit, OP_COMMIT, H_TX)
SUBJECT_CALL(tx_prepare, OP_PREPARE, H_TX)
SUBJECT_CALL(prepared_commit, OP_PREPARED_COMMIT, H_PREPARED)
SUBJECT_CALL(prepared_stop, OP_PREPARED_STOP, H_PREPARED)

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

/* The parts of an edit: the transaction, the device and the key. */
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
    return device != NULL && key_arg(env, device, args[2], &self->texts, &self->key, &self->error);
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

/* txSet(tx, device, key, path, value) */
static napi_value tx_set(napi_env env, napi_callback_info info) {
    ARGS(5)
    edit self;
    const char **path;
    size_t length;
    bigip_data value;
    if (!edit_begin(env, args, &self) || self.key == NULL ||
        !texts_arg(env, args[3], &self.texts, &path, &length) ||
        !data_arg(env, args[4], &self.texts, &value, false)) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self, bigip_transaction_set(self.tx->ptr, self.key, path, length, &value, &self.error), true);
}

/* txClear(tx, device, key, path) */
static napi_value tx_clear(napi_env env, napi_callback_info info) {
    ARGS(4)
    edit self;
    const char **path;
    size_t length;
    if (!edit_begin(env, args, &self) || self.key == NULL ||
        !texts_arg(env, args[3], &self.texts, &path, &length)) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self, bigip_transaction_clear(self.tx->ptr, self.key, path, length, &self.error), true);
}

/* txPending(tx, device, key, path, source) */
static napi_value tx_pending(napi_env env, napi_callback_info info) {
    ARGS(5)
    edit self;
    const char **path;
    size_t length;
    char *source;
    if (!edit_begin(env, args, &self) || self.key == NULL ||
        !texts_arg(env, args[3], &self.texts, &path, &length) ||
        (source = text_arg(env, args[4], &self.texts)) == NULL) {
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

/* txAdd(tx, device, key, fields) */
static napi_value tx_add(napi_env env, napi_callback_info info) {
    ARGS(4)
    edit self;
    bigip_field_value *fields;
    size_t length;
    if (!edit_begin(env, args, &self) || self.key == NULL ||
        !fields_arg(env, args[3], &self.texts, &fields, &length)) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self, bigip_transaction_add(self.tx->ptr, self.key, fields, length, &self.error), true);
}

/* txDelete(tx, device, key) */
static napi_value tx_delete(napi_env env, napi_callback_info info) {
    ARGS(3)
    edit self;
    if (!edit_begin(env, args, &self) || self.key == NULL) return edit_end(env, &self, BIGIP_FAILED, false);
    return edit_end(env, &self, bigip_transaction_delete(self.tx->ptr, self.key, &self.error), true);
}

/* txActivation(tx, device, key, mode) */
static napi_value tx_activation(napi_env env, napi_callback_info info) {
    ARGS(4)
    edit self;
    char *mode;
    if (!edit_begin(env, args, &self) || self.key == NULL ||
        (mode = text_arg(env, args[3], &self.texts)) == NULL) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self, bigip_transaction_activation(self.tx->ptr, self.key, mode, &self.error), true);
}

/* txConverge(tx, device, key, fields, managed|null) */
static napi_value tx_converge(napi_env env, napi_callback_info info) {
    ARGS(5)
    edit self;
    bigip_field_value *fields;
    size_t length, managed_count = 0;
    const char **managed = NULL;
    if (!edit_begin(env, args, &self) || self.key == NULL ||
        !fields_arg(env, args[3], &self.texts, &fields, &length) ||
        (!is_nullish(env, args[4]) &&
         !texts_arg(env, args[4], &self.texts, &managed, &managed_count))) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    return edit_end(env, &self,
                    bigip_transaction_converge(self.tx->ptr, self.key, fields, length, managed, managed_count,
                                               &self.error),
                    true);
}

/* txSecret(tx, device, key, path, secret, source|null, version|null) */
static napi_value tx_secret(napi_env env, napi_callback_info info) {
    ARGS(7)
    edit self;
    const char **path;
    size_t length;
    bool source_ok = false, version_ok = false;
    bigip_secret_token token = {0};
    if (!edit_begin(env, args, &self) || self.key == NULL ||
        !texts_arg(env, args[3], &self.texts, &path, &length) ||
        (token.secret = text_arg(env, args[4], &self.texts)) == NULL) {
        return edit_end(env, &self, BIGIP_FAILED, false);
    }
    token.source = optional_text(env, args[5], &self.texts, &source_ok);
    token.version = source_ok ? optional_text(env, args[6], &self.texts, &version_ok) : NULL;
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
