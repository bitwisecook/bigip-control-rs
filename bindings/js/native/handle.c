/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The handles: the values of JavaScript that hold a pointer of the library, and the bigip_call of a wait.
 */

/* Kinds of handle. */
enum { H_FIXTURE = 1, H_ADAPTOR, H_DEVICE, H_TX, H_RUN, H_OUTCOME, H_CALL, H_PREPARED, H_VIEW,
       H_LOG, H_INVENTORY_SNAPSHOT, H_INVENTORY_SCAN, H_INVENTORY_CURSOR, H_INVENTORY_SET, H_FAST };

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
    pthread_mutex_t lock;
    unsigned busy; /* jobs that use the handle now */
    bool closed;   /* JavaScript closed it, and the last job frees the pointer */
    bool finalized; /* the JavaScript value no longer owns the handle */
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
    case H_FAST: bigip_fast_application_free(ptr); break;
    case H_LOG: bigip_log_reader_free(ptr); break;
    case H_INVENTORY_SNAPSHOT: bigip_inventory_snapshot_free(ptr); break;
    case H_INVENTORY_SCAN: bigip_inventory_scan_free(ptr); break;
    case H_INVENTORY_SET: bigip_inventory_set_free(ptr); break;
    case H_INVENTORY_CURSOR: bigip_inventory_cursor_free(ptr); break;
    default: break;
    }
}

enum handle_end { END_JOB, CLOSE_HANDLE, FINALIZE_HANDLE };

/* Environment teardown can finalize an external even while a native job holds
 * it. Leave both the handle and its pointer alive until the last job returns. */
static void end_handle(handle *self, enum handle_end event) {
    pthread_mutex_lock(&self->lock);
    if (event == END_JOB) --self->busy;
    else self->closed = true;
    if (event == FINALIZE_HANDLE) self->finalized = true;
    const bool destroy = self->finalized && self->busy == 0;
    const uint32_t type = self->type;
    void *pointer = NULL;
    if (self->closed && self->busy == 0) {
        pointer = self->ptr;
        self->ptr = NULL;
    }
    pthread_mutex_unlock(&self->lock);
    if (pointer != NULL) free_pointer(type, pointer);
    if (destroy) {
        pthread_mutex_destroy(&self->lock);
        free(self);
    }
}

static void finalize_handle(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    end_handle(data, FINALIZE_HANDLE);
}

static napi_value wrap(napi_env env, uint32_t type, void *ptr) {
    napi_value value;
    handle *self = calloc(1, sizeof *self);
    if (self == NULL) {
        free_pointer(type, ptr);
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return NULL;
    }
    if (pthread_mutex_init(&self->lock, NULL) != 0) {
        free_pointer(type, ptr);
        free(self);
        napi_throw_error(env, NULL, "could not initialize a native handle");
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
    pthread_mutex_lock(&self->lock);
    const bool closed = self->ptr == NULL || self->closed;
    pthread_mutex_unlock(&self->lock);
    if (closed) {
        napi_throw_error(env, "ERR_BIGIP_CLOSED", "the object is closed");
        return NULL;
    }
    return self;
}

static void retain_use(handle *self) {
    pthread_mutex_lock(&self->lock);
    ++self->busy;
    pthread_mutex_unlock(&self->lock);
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
    end_handle(data, CLOSE_HANDLE);
    return NULL;
}
