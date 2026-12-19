/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Ownership: the adoption, the claims and the relinquish of the objects of a device.
 */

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
