/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * A device: a key, a load, a transaction, and the drafts and the status of a workload.
 */

/* A key of the device from its texts: the kind and the name of the object, then those of a part of
 * it, and so on. False with a pending exception. True with *key NULL and the error for a key that
 * the library refused. */
static bool key_arg(napi_env env, const handle *device, napi_value value, arena *texts,
                    bigip_key **key, bigip_error **error) {
    const char **parts;
    size_t count;
    *key = NULL;
    if (!texts_arg(env, value, texts, &parts, &count))
        return false;
    if (count == 0 || count % 2 != 0) {
        napi_throw_type_error(env, NULL, "expected a key");
        return false;
    }
    for (size_t i = 0; i < count; i += 2) {
        bigip_key *owner = *key;
        *key = NULL;
        const bigip_result result =
            owner == NULL ? bigip_device_key(device->ptr, parts[i], parts[i + 1], key, error)
                          : bigip_key_part(owner, parts[i], parts[i + 1], key, error);
        bigip_key_free(owner);
        if (result != BIGIP_SUCCEEDED)
            return true;
    }
    return true;
}

/* deviceLoad(sync, call, device, kind, keys, follow, whole): keys are the texts of key_arg. */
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
        napi_value entry;
        bigip_error *error = NULL;
        if (napi_get_element(env, args[4], i, &entry) != napi_ok ||
            !key_arg(env, self->subject, entry, &self->texts, &self->keys[i], &error)) {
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

/* deviceStatistics(sync, call, device, view, kind) gives the facet as tagged JSON. */
static napi_value device_statistics(napi_env env, napi_callback_info info) {
    ARGS(5)
    bool sync;
    wait_call *call;
    if (!form_of(env, args, &sync, &call)) return NULL;
    job *self = new_job(env, OP_STATISTICS, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    self->statistics_kind = text_arg(env, args[4], &self->texts);
    if (self->statistics_kind == NULL || !job_view(env, self, args[3])) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

/* deviceKey(device, [kind, path]) gives the key. */
static napi_value device_key(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    handle *device = handle_of(env, args[0], H_DEVICE);
    if (device == NULL || !key_arg(env, device, args[1], &texts, &key, &error)) {
        arena_free(&texts);
        return NULL;
    }
    arena_free(&texts);
    if (key == NULL) return failed(env, error);
    napi_value result = key_value(env, key);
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

/* The drafts of a workload. `texts` has the arguments in the order of control.h, and the request ID last. */
typedef enum { NATIVE, DECLARED, DECLARED_RETIREMENT, IAPP, IAPP_CHANGE, IAPP_RETIREMENT, LX, LX_INPUTS, LX_ACTION } draft;

static const struct {
    const char *name;
    size_t texts;
    bool generation, token;
} drafts[] = {
    [NATIVE] = {"native", 3, false, false},
    [DECLARED] = {"declared", 3, false, false},
    [DECLARED_RETIREMENT] = {"retireDeclared", 3, false, false},
    [IAPP] = {"createIapp", 4, true, true},
    [IAPP_CHANGE] = {"reconfigureIapp", 4, true, true},
    [IAPP_RETIREMENT] = {"retireIapp", 3, false, false},
    [LX] = {"createIappLx", 4, true, true},
    [LX_INPUTS] = {"updateIappLx", 3, false, true},
    [LX_ACTION] = {"setIappLx", 4, false, false},
};

/* deviceDraft(device, name, texts, generation|null, [secret, source, version]|null) gives [handle, requestId]. */
static napi_value device_draft(napi_env env, napi_callback_info info) {
    ARGS(5)
    arena texts = {0};
    const char **text = NULL;
    size_t length = 0, kind = 0;
    uint64_t generation = 0;
    bigip_secret_token token = {0};
    handle *device = handle_of(env, args[0], H_DEVICE);
    char *name = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (name == NULL || !texts_arg(env, args[2], &texts, &text, &length)) goto refused;
    while (kind < sizeof drafts / sizeof drafts[0] && strcmp(drafts[kind].name, name) != 0) ++kind;
    if (kind == sizeof drafts / sizeof drafts[0] || length != drafts[kind].texts) {
        napi_throw_type_error(env, NULL, "unknown draft");
        goto refused;
    }
    if (drafts[kind].generation &&
        !count_arg(env, args[3], &generation, "the generation of a template is a whole number from 0")) {
        goto refused;
    }
    if (drafts[kind].token) {
        bool source_ok = false, version_ok = false;
        napi_value part[3];
        for (uint32_t i = 0; i < 3; ++i) {
            if (napi_get_element(env, args[4], i, &part[i]) != napi_ok) goto refused;
        }
        if ((token.secret = text_arg(env, part[0], &texts)) == NULL) goto refused;
        token.source = optional_text(env, part[1], &texts, &source_ok);
        if (source_ok) token.version = optional_text(env, part[2], &texts, &version_ok);
        if (!version_ok) goto refused;
    }

    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_FAILED;
    void *on = device->ptr;
    switch ((draft)kind) {
    case NATIVE: result = bigip_device_workload(on, text[0], text[1], text[2], &tx, &error); break;
    case DECLARED: result = bigip_device_declared_workload(on, text[0], text[1], text[2], &tx, &error); break;
    case DECLARED_RETIREMENT:
        result = bigip_device_declared_retirement(on, text[0], text[1], text[2], &tx, &error);
        break;
    case IAPP:
        result = bigip_device_iapp_creation(on, text[0], text[1], generation, &token, text[2], text[3], &tx, &error);
        break;
    case IAPP_CHANGE:
        result =
            bigip_device_iapp_reconfiguration(on, text[0], text[1], generation, &token, text[2], text[3], &tx, &error);
        break;
    case IAPP_RETIREMENT: result = bigip_device_iapp_retirement(on, text[0], text[1], text[2], &tx, &error); break;
    case LX:
        result = bigip_device_iapps_lx_creation(on, text[0], text[1], generation, &token, text[2], text[3], &tx, &error);
        break;
    case LX_INPUTS:
        result = bigip_device_iapps_lx_input_update(on, text[0], &token, text[1], text[2], &tx, &error);
        break;
    case LX_ACTION:
        result = bigip_device_iapps_lx_lifecycle(on, text[0], text[1], text[2], text[3], &tx, &error);
        break;
    }
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, transaction_value(env, tx)) : failed(env, error);

refused:
    arena_free(&texts);
    return NULL;
}

/* deviceWorkloadStatus(sync, call, device, document, placement) gives the report as JSON. */
static napi_value device_workload_status(napi_env env, napi_callback_info info) {
    ARGS(5)
    bool sync;
    wait_call *call;
    if (!form_of(env, args, &sync, &call)) return NULL;
    job *self = new_job(env, OP_WORKLOAD_STATUS, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    if ((self->document = text_arg(env, args[3], &self->texts)) == NULL ||
        (self->placement = text_arg(env, args[4], &self->texts)) == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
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
