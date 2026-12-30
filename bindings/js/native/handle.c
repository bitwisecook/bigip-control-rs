/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The handles: the values of JavaScript that hold a pointer of the library, and the bigip_call of a wait.
 */

/* Kinds of handle. */
enum { H_FIXTURE = 1, H_ADAPTOR, H_DEVICE, H_TX, H_RUN, H_OUTCOME, H_CALL, H_PREPARED, H_VIEW,
       H_LOG, H_INVENTORY_SNAPSHOT, H_INVENTORY_SCAN, H_INVENTORY_CURSOR, H_INVENTORY_SET };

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
    case H_LOG: bigip_log_reader_free(ptr); break;
    case H_INVENTORY_SNAPSHOT: bigip_inventory_snapshot_free(ptr); break;
    case H_INVENTORY_SCAN: bigip_inventory_scan_free(ptr); break;
    case H_INVENTORY_SET: bigip_inventory_set_free(ptr); break;
    case H_INVENTORY_CURSOR: bigip_inventory_cursor_free(ptr); break;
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
