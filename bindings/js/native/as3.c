/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The comparison of AS3 tenants, the applications that FAST renders, and the temporary files of a run. AS3 drafts
 * without an application are in device.c.
 */

SUBJECT_CALL(tx_compare, OP_COMPARE, H_TX)
SUBJECT_CALL(run_temporary_files, OP_TEMPORARY_FILES, H_RUN)

/* deviceFastRender(sync, call, device, request) gives [handle, template, tenant, name, declaration]. */
static napi_value device_fast_render(napi_env env, napi_callback_info info) {
    ARGS(4)
    bool sync;
    wait_call *call;
    if (!form_of(env, args, &sync, &call)) return NULL;
    job *self = new_job(env, OP_FAST_RENDER, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    if ((self->document = text_arg(env, args[3], &self->texts)) == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

/* deviceFastDraft(device, application, owner, requestId) gives [handle, requestId]. */
static napi_value device_fast_draft(napi_env env, napi_callback_info info) {
    ARGS(4)
    arena texts = {0};
    handle *device = handle_of(env, args[0], H_DEVICE);
    handle *application = device != NULL ? handle_of(env, args[1], H_FAST) : NULL;
    char *owner = application != NULL ? text_arg(env, args[2], &texts) : NULL;
    char *id = owner != NULL ? text_arg(env, args[3], &texts) : NULL;
    if (id == NULL) {
        arena_free(&texts);
        return NULL;
    }
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_device_fast_workload(device->ptr, application->ptr, owner, id, &tx, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, transaction_value(env, tx)) : failed(env, error);
}

/* txTenantReviews(tx) gives the reviews as JSON. */
static napi_value tx_tenant_reviews(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *tx = handle_of(env, args[0], H_TX);
    if (tx == NULL) return NULL;
    bigip_tenant_reviews *reviews = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_tenant_reviews(tx->ptr, &reviews, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value json = string_or_null(env, bigip_tenant_reviews_json(reviews));
    bigip_tenant_reviews_free(reviews);
    return pair(env, NULL, json);
}
