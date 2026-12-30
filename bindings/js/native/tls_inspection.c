/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

static napi_value tls_address_value(napi_env env, bigip_tls_socket_endpoint address) {
    napi_value value, port, scope;
    if (napi_create_object(env, &value) != napi_ok ||
        napi_create_uint32(env, address.port, &port) != napi_ok ||
        napi_create_uint32(env, address.scope_id, &scope) != napi_ok) return NULL;
    set_text(env, value, "ip", address.ip);
    napi_set_named_property(env, value, "port", port);
    napi_set_named_property(env, value, "scopeId", scope);
    return value;
}

/* Copy the borrowed summary under the lock before invoking the callback. */
static bool tls_deliver(napi_env env, slot *self, napi_value *out) {
    bool copied = false;
    pthread_mutex_lock(&self->lock);
    if (self->state == S_WAITS) {
        const bigip_tls_inspection_summary *summary = self->tls_summary;
        napi_value evidence = tls_summary_value(env, summary->handshake);
        napi_value local = tls_address_value(env, summary->local);
        napi_value peer = tls_address_value(env, summary->peer);
        copied = evidence != NULL && local != NULL && peer != NULL &&
            napi_create_object(env, out) == napi_ok &&
            napi_set_named_property(env, *out, "handshake", evidence) == napi_ok &&
            napi_set_named_property(env, *out, "local", local) == napi_ok &&
            napi_set_named_property(env, *out, "peer", peer) == napi_ok;
    }
    pthread_mutex_unlock(&self->lock);
    return copied;
}

static void perform_tls_io(uint64_t token, tls_operation *op) {
    switch (op->kind) {
    case TLS_REMAINING:
        op->result = bigip_tls_inspection_remaining_ms(token, &op->remaining, &op->error);
        break;
    case TLS_READ:
        op->result = bigip_tls_inspection_read(token, op->bytes, op->length, &op->count, &op->error);
        break;
    case TLS_WRITE:
        op->result = bigip_tls_inspection_write(token, (bigip_bytes){op->bytes, op->length}, &op->count, &op->error);
        break;
    case TLS_FLUSH:
        op->result = bigip_tls_inspection_flush(token, &op->error);
        break;
    }
}

/* The TLS token stays on the native thread on which the library issued it. */
static bool program_tls(void *context, uint64_t token, const bigip_tls_inspection_summary *summary) {
    job *job = context;
    callback *target = job->handshake.inspect;
    slot *self = new_slot(target);
    if (self == NULL) return false;
    self->tls_summary = summary;
    self->serving = job->op == OP_TLS_SERVING;
    pthread_mutex_lock(&target->lock);
    target->active_tls = self;
    const bool open = !target->closed;
    pthread_mutex_unlock(&target->lock);

    bool sent = false;
    if (open && target->sync_only) {
        sent = enqueue(self);
    } else if (open) {
        /* Unlike other callbacks, TLS can expire before its queued delivery. */
        ++self->refs;
        sent = post(self);
        if (!sent) slot_release(self);
    }
    if (!sent) slot_end(self, false);

    pthread_mutex_lock(&self->lock);
    while (self->state == S_WAITS) {
        if (self->tls_io != NULL) {
            tls_operation *op = self->tls_io;
            op->started = true;
            pthread_mutex_unlock(&self->lock);
            perform_tls_io(token, op);
            pthread_mutex_lock(&self->lock);
            self->tls_io = NULL;
            op->done = true;
            pthread_cond_broadcast(&self->changed);
            continue;
        }
        uint64_t remaining = 0;
        if (bigip_tls_inspection_remaining_ms(token, &remaining, &job->handshake.callback_error) != BIGIP_SUCCEEDED) {
            self->state = S_FAILED;
            pthread_cond_broadcast(&self->changed);
            break;
        }
        /* The wait and the TLS deadline both use elapsed time. */
        const long nanos = (long)(remaining < 100 ? remaining : 100) * 1000000L;
#ifdef __APPLE__
        const struct timespec relative = {.tv_nsec = nanos};
        pthread_cond_timedwait_relative_np(&self->changed, &self->lock, &relative);
#else
        struct timespec until;
        if (clock_gettime(CLOCK_MONOTONIC, &until) != 0) {
            self->state = S_FAILED;
            pthread_cond_broadcast(&self->changed);
            break;
        }
        until.tv_nsec += nanos;
        if (until.tv_nsec >= 1000000000L) {
            ++until.tv_sec;
            until.tv_nsec -= 1000000000L;
        }
        pthread_cond_timedwait(&self->changed, &self->lock, &until);
#endif
    }
    bool accepted = self->state == S_ANSWERED;
    if (accepted && self->serving) {
        accepted = bigip_tls_serving_set_attribution(token, self->member, self->selector_digest,
            &job->handshake.callback_error) == BIGIP_SUCCEEDED;
    }
    self->tls_summary = NULL;
    pthread_mutex_unlock(&self->lock);

    pthread_mutex_lock(&target->lock);
    target->active_tls = NULL;
    pthread_mutex_unlock(&target->lock);
    slot_release(self);
    return accepted;
}

/* An I/O job cannot free its request until the TLS thread is finished with it. */
static bool execute_tls_io(slot *self, tls_operation *op) {
    pthread_mutex_lock(&self->lock);
    if (self->state != S_WAITS || self->tls_io != NULL) {
        pthread_mutex_unlock(&self->lock);
        return false;
    }
    self->tls_io = op;
    pthread_cond_broadcast(&self->changed);
    while (!op->done && (self->state == S_WAITS || op->started)) {
        pthread_cond_wait(&self->changed, &self->lock);
    }
    if (!op->done) self->tls_io = NULL;
    pthread_mutex_unlock(&self->lock);
    return op->done;
}

static napi_value tls_io_value(napi_env env, const tls_operation *op) {
    napi_value value = NULL;
    switch (op->kind) {
    case TLS_REMAINING: napi_create_double(env, (double)op->remaining, &value); break;
    case TLS_READ: napi_create_buffer_copy(env, op->count, op->bytes, NULL, &value); break;
    case TLS_WRITE: napi_create_uint32(env, (uint32_t)op->count, &value); break;
    }
    return value;
}

static slot *tls_slot_of(napi_env env, napi_value value) {
    slot *self = slot_of(env, value);
    if (self != NULL && !self->tls) {
        napi_throw_type_error(env, NULL, "expected a TLS inspection handle");
        return NULL;
    }
    return self;
}

static napi_value end_tls_inspection(napi_env env, napi_callback_info info) {
    ARGS(2)
    slot *self = tls_slot_of(env, args[0]);
    if (self == NULL) return NULL;
    bool accepted;
    if (napi_get_value_bool(env, args[1], &accepted) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected an inspection outcome");
        return NULL;
    }
    pthread_mutex_lock(&self->lock);
    const bool waiting = self->state == S_WAITS;
    if (waiting && (!accepted || !self->serving)) {
        self->state = accepted ? S_ANSWERED : S_FAILED;
        pthread_cond_broadcast(&self->changed);
    }
    pthread_mutex_unlock(&self->lock);
    napi_value result;
    napi_get_boolean(env, waiting && (!accepted || !self->serving), &result);
    return result;
}

static napi_value finish_tls_serving(napi_env env, napi_callback_info info) {
    ARGS(2)
    slot *self = tls_slot_of(env, args[0]);
    if (self == NULL) return NULL;
    if (!self->serving) {
        napi_throw_type_error(env, NULL, "expected a TLS serving inspection handle");
        return NULL;
    }
    arena attribution = {0};
    const char *member, *selector_digest;
    if (!tls_text(env, args[1], "member", &attribution, &member, true) ||
        !tls_text(env, args[1], "selectorDigest", &attribution, &selector_digest, true)) {
        arena_free(&attribution);
        return NULL;
    }
    pthread_mutex_lock(&self->lock);
    const bool waiting = self->state == S_WAITS;
    if (waiting) {
        self->attribution = attribution;
        self->member = member;
        self->selector_digest = selector_digest;
        self->state = S_ANSWERED;
        pthread_cond_broadcast(&self->changed);
    }
    pthread_mutex_unlock(&self->lock);
    if (!waiting) arena_free(&attribution);
    napi_value result;
    napi_get_boolean(env, waiting, &result);
    return result;
}

static napi_value tls_inspection_io(napi_env env, napi_callback_info info) {
    ARGS(4)
    slot *self = tls_slot_of(env, args[0]);
    if (self == NULL) return NULL;
    bool sync;
    uint64_t kind, capacity = 0;
    size_t length = 0;
    void *data = NULL;
    if (!count_arg(env, args[2], &kind, "invalid TLS inspection operation")) return NULL;
    if (napi_get_value_bool(env, args[1], &sync) != napi_ok ||
        kind < TLS_REMAINING || kind > TLS_FLUSH) {
        napi_throw_type_error(env, NULL, "invalid TLS inspection operation");
        return NULL;
    }
    if (kind == TLS_READ) {
        if (!count_arg(env, args[3], &capacity, "the TLS read capacity must be an integer")) return NULL;
        if (capacity > 0 && capacity <= TLS_MAX_IO) length = (size_t)capacity;
    } else if (kind == TLS_WRITE) {
        napi_typedarray_type type;
        if (napi_get_typedarray_info(env, args[3], &type, &length, &data, NULL, NULL) != napi_ok ||
            type != napi_uint8_array) {
            napi_throw_type_error(env, NULL, "the TLS write requires a Uint8Array");
            return NULL;
        }
    }
    if ((kind == TLS_READ || kind == TLS_WRITE) && (length == 0 || length > TLS_MAX_IO)) {
        napi_throw_range_error(env, NULL, "the TLS inspection I/O size must be from 1 through 65536 bytes");
        return NULL;
    }
    job *op = new_job(env, OP_TLS_IO, NULL, 0);
    if (op == NULL) return NULL;
    if (length != 0) {
        op->tls_io.bytes = malloc(length);
        if (op->tls_io.bytes == NULL) {
            job_free(env, op);
            napi_throw_error(env, NULL, "there is not sufficient memory");
            return NULL;
        }
        if (data != NULL) memcpy(op->tls_io.bytes, data, length);
    }
    op->tls_io.kind = (uint32_t)kind;
    op->tls_io.length = length;
    pthread_mutex_lock(&self->lock);
    ++self->refs;
    pthread_mutex_unlock(&self->lock);
    op->tls_slot = self;
    return run_job(env, op, sync);
}
