/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * An adaptor: open, a device, a run by its ID or its request ID, and recover.
 */

SUBJECT_CALL(adaptor_recover, OP_RECOVER, H_ADAPTOR)

/* adaptorRun(sync, call, adaptor, id) and adaptorRunForRequest(sync, call, adaptor, requestId) */
static napi_value run_by(napi_env env, napi_callback_info info, int op) {
    size_t count = 4;
    napi_value args[4];
    bool sync;
    wait_call *call;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 4 ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    job *self = new_job(env, op, args[2], H_ADAPTOR);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    if ((self->id = text_arg(env, args[3], &self->texts)) == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

static napi_value adaptor_run(napi_env env, napi_callback_info info) { return run_by(env, info, OP_RUN); }
static napi_value adaptor_run_for_request(napi_env env, napi_callback_info info) {
    return run_by(env, info, OP_RUN_FOR_REQUEST);
}

/* Gives a job its resolver and its credentials function, each of them or null. */
static bool provider_args(napi_env env, job *self, napi_value resolver, napi_value credentials, bool sync) {
    if (!is_nullish(env, resolver)) {
        callback *target = new_callback(env, resolver, RESOLVER, sync);
        if (target == NULL) return false;
        self->resolver = bigip_secret_resolver_new(program_resolve, target, library_release, NULL);
        if (self->resolver == NULL) {
            library_release(target);
            napi_throw_error(env, NULL, "the library refused the resolver");
            return false;
        }
    }
    return is_nullish(env, credentials) ||
           (self->credentials = new_callback(env, credentials, CREDENTIALS, sync)) != NULL;
}

/* Gives a job its drivers by authority. Only the managed adaptor takes driver trees. */
static bool driver_args(napi_env env, job *self, napi_value list, bool sync, bigip_error **error) {
    uint32_t length = 0;
    if (napi_get_array_length(env, list, &length) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected the drivers");
        return false;
    }
    self->drivers = bigip_drivers_new();
    for (uint32_t i = 0; i < length; ++i) {
        napi_value entry;
        if (napi_get_element(env, list, i, &entry) != napi_ok ||
            !add_driver(env, self->drivers, entry, sync, self->op == OP_OPEN, &self->texts, error)) {
            return false;
        }
    }
    return true;
}

/* adaptorOpen(sync, call, drivers, journal, resolver, credentials): drivers are [authority, driver], in order. */
static napi_value adaptor_open(napi_env env, napi_callback_info info) {
    size_t count = 6;
    napi_value args[6];
    bool sync, ok;
    wait_call *call;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 6 ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    job *self = new_job(env, OP_OPEN, NULL, 0);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    bigip_error *error = NULL;
    if (!driver_args(env, self, args[2], sync, &error)) {
        job_free(env, self);
        return error != NULL ? failed(env, error) : NULL;
    }
    self->journal = optional_text(env, args[3], &self->texts, &ok);
    if (!ok) {
        job_free(env, self);
        return NULL;
    }
    if (!provider_args(env, self, args[4], args[5], sync)) {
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

/* The entries are dataset, exclusive start, inclusive end and resolution in seconds. */
static bool rrd_query_arg(napi_env env, napi_value value, bigip_rrd_query *query) {
    uint32_t length;
    if (napi_get_array_length(env, value, &length) != napi_ok || length != 4) {
        napi_throw_type_error(env, NULL, "expected one RRD history query");
        return false;
    }
    uint64_t values[4];
    for (uint32_t i = 0; i < length; ++i) {
        napi_value item;
        if (!element(env, value, i, &item) ||
            !count_arg(env, item, &values[i], "expected an unsigned RRD query value")) return false;
    }
    if (values[0] > UINT32_MAX || values[3] > UINT32_MAX) {
        napi_throw_range_error(env, NULL, "RRD dataset or resolution exceeds its unsigned integer range");
        return false;
    }
    *query = (bigip_rrd_query){
        .dataset = (bigip_rrd_dataset)values[0], .start = values[1],
        .end = values[2], .resolution = (uint32_t)values[3],
    };
    return true;
}

/*
 * driverInvoke(sync, call, driver, resolver, credentials, request) and driversInvoke(sync, call, drivers, ...) run one
 * request of the binding protocol, and give its reply. The request can have the value of a secret.
 * driverRrdHistory takes the same driver and providers with a typed RRD query.
 */
static bool inventory_requests(napi_env env, napi_value input, job *self);

static napi_value invoke_over(napi_env env, napi_callback_info info, int op) {
    size_t count = 6;
    napi_value args[6];
    bool sync;
    wait_call *call;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 6 ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    job *self = new_job(env, op, NULL, 0);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    bigip_error *error = NULL;
    const bool driven = op == OP_INVOKE_DRIVERS ? driver_args(env, self, args[2], sync, &error)
                                                : driver_arg(env, args[2], sync, false, &self->texts, &self->driver, &error);
    if (!driven || !provider_args(env, self, args[3], args[4], sync)) {
        job_free(env, self);
        return error != NULL ? failed(env, error) : NULL;
    }
    if (op == OP_RRD_HISTORY) {
        if (rrd_query_arg(env, args[5], &self->rrd_query)) return run_job(env, self, sync);
    } else if (op == OP_INVENTORY_SNAPSHOT || op == OP_INVENTORY_SET) {
        if (inventory_requests(env, args[5], self)) return run_job(env, self, sync);
        job_free(env, self);
        return NULL;
    }
    if ((self->request = utf8(env, args[5])) == NULL) {
        job_free(env, self);
        napi_throw_type_error(env, NULL, "expected a request");
        return NULL;
    }
    return run_job(env, self, sync);
}

static napi_value driver_invoke(napi_env env, napi_callback_info info) { return invoke_over(env, info, OP_INVOKE); }
static napi_value driver_rrd_history(napi_env env, napi_callback_info info) {
    return invoke_over(env, info, OP_RRD_HISTORY);
}
static napi_value drivers_invoke(napi_env env, napi_callback_info info) {
    return invoke_over(env, info, OP_INVOKE_DRIVERS);
}

/* invoke(request) runs one request that needs no device, on this thread. */
static napi_value invoke(napi_env env, napi_callback_info info) {
    ARGS(1)
    char *request = utf8(env, args[0]);
    if (request == NULL) {
        napi_throw_type_error(env, NULL, "expected a request");
        return NULL;
    }
    char *reply = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_driver_invoke(NULL, NULL, request, NULL, &reply, &error);
    free_text(request);
    if (result != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value value = string_or_null(env, reply);
    bigip_text_free(reply);
    return pair(env, NULL, value);
}

/* adaptorWorkloadAssociations(sync, call, adaptor, by, selectorParts, dispatch) */
static napi_value adaptor_workload_associations(napi_env env, napi_callback_info info) {
    ARGS(6)
    bool sync;
    wait_call *call;
    uint32_t by;
    napi_value parts[2];
    if (!form_of(env, args, &sync, &call) || !association_tuple(env, args[4], 2, parts)) return NULL;
    if (napi_get_value_uint32(env, args[3], &by) != napi_ok ||
        (by != BIGIP_ASSOCIATION_BY_WORKLOAD && by != BIGIP_ASSOCIATION_BY_OBJECT)) {
        napi_throw_type_error(env, NULL, "expected a workload association selector");
        return NULL;
    }
    job *self = new_job(env, OP_ASSOCIATION, args[2], H_ADAPTOR);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    self->association_lookup.by = by;
    const bool selected = by == BIGIP_ASSOCIATION_BY_WORKLOAD
        ? association_workload_arg(env, parts, &self->texts, &self->association_lookup.workload)
        : association_object_arg(env, parts, &self->texts, &self->association_lookup.object);
    if (selected) self->association_resolver = new_callback(env, args[5], ASSOCIATION, sync);
    if (self->association_resolver == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}
