/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * An adaptor: open, a device, a run by its ID, and recover.
 */

SUBJECT_CALL(adaptor_recover, OP_RECOVER, H_ADAPTOR)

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

/* adaptorOpen(sync, call, drivers, journal, resolver, credentials): drivers are [authority, driver], in order. */
static napi_value adaptor_open(napi_env env, napi_callback_info info) {
    size_t count = 6;
    napi_value args[6];
    bool sync, ok;
    wait_call *call;
    uint32_t length = 0;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 6 ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    if (napi_get_array_length(env, args[2], &length) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected the drivers");
        return NULL;
    }
    job *self = new_job(env, OP_OPEN, NULL, 0);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    self->drivers = bigip_drivers_new();
    for (uint32_t i = 0; i < length; ++i) {
        napi_value entry;
        bigip_error *error = NULL;
        if (napi_get_element(env, args[2], i, &entry) != napi_ok ||
            !add_driver(env, self->drivers, entry, sync, &self->texts, &error)) {
            job_free(env, self);
            return error != NULL ? failed(env, error) : NULL;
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
    if (!is_nullish(env, args[5]) && (self->credentials = new_callback(env, args[5], CREDENTIALS, sync)) == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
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
