/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Ownership: the adoption, the claims and the relinquish of the objects of a device.
 */

/*
 * The keys of a device from a list of the texts of key_arg. False with a pending exception. True
 * with *keys NULL and the error for a key that the library refused. The caller frees the keys with
 * keys_free().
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
        napi_value entry;
        if (napi_get_element(env, list, i, &entry) != napi_ok ||
            !key_arg(env, device, entry, texts, &made[i], error)) {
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

/*
 * A job of (sync, call, device, keys) at the start of the arguments, with the keys in the job. NULL with a pending
 * exception, or with *value the result for a key that the library refused.
 */
static job *claim_job(napi_env env, int op, napi_value *args, bool *sync, napi_value *value) {
    wait_call *call;
    *value = NULL;
    if (!form_of(env, args, sync, &call)) return NULL;
    job *self = new_job(env, op, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    bigip_error *error = NULL;
    const bool read = keys_arg(env, self->subject, args[3], &self->texts, &self->keys, &self->key_count, &error);
    if (read && self->keys != NULL) return self;
    job_free(env, self);
    if (read) *value = refused(env, error, *sync);
    return NULL;
}

/* deviceAdopt(sync, call, device, keys, owner, managed, actor, approval, view|null). */
static napi_value device_adopt(napi_env env, napi_callback_info info) {
    ARGS(9)
    bool sync;
    napi_value value;
    job *self = claim_job(env, OP_ADOPT, args, &sync, &value);
    if (self == NULL) return value;
    if ((self->adoption.owner = text_arg(env, args[4], &self->texts)) == NULL ||
        !texts_arg(env, args[5], &self->texts, (const char ***)&self->adoption.managed,
                   &self->adoption.managed_count) ||
        (self->adoption.actor = text_arg(env, args[6], &self->texts)) == NULL ||
        (self->adoption.approval = text_arg(env, args[7], &self->texts)) == NULL ||
        (!is_nullish(env, args[8]) && !job_view(env, self, args[8]))) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

/* deviceClaims(sync, call, device, keys) gives one claim, or null, for each key. It reads the journal only. */
static napi_value device_claims(napi_env env, napi_callback_info info) {
    ARGS(4)
    bool sync;
    napi_value value;
    job *self = claim_job(env, OP_CLAIMS, args, &sync, &value);
    return self == NULL ? value : run_job(env, self, sync);
}

/* devicePresentCopy(sync, call, device, keys) gives [key, version] for the one key, or null. */
static napi_value device_present_copy(napi_env env, napi_callback_info info) {
    ARGS(4)
    bool sync;
    napi_value value;
    job *self = claim_job(env, OP_PRESENT_COPY, args, &sync, &value);
    return self == NULL ? value : run_job(env, self, sync);
}

/* deviceRelinquish(sync, call, device, keys, owner, actor, approval) gives the claim that ended for each key. */
static napi_value device_relinquish(napi_env env, napi_callback_info info) {
    ARGS(7)
    bool sync;
    napi_value value;
    job *self = claim_job(env, OP_RELINQUISH, args, &sync, &value);
    if (self == NULL) return value;
    if ((self->adoption.owner = text_arg(env, args[4], &self->texts)) == NULL ||
        (self->adoption.actor = text_arg(env, args[5], &self->texts)) == NULL ||
        (self->adoption.approval = text_arg(env, args[6], &self->texts)) == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}
