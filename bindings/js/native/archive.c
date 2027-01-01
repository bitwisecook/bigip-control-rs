/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The shared archive ABI verifies each receipt and image. Node callbacks
 * borrow only a rendezvous slot. The worker keeps the native origin and
 * transfer arguments on its own thread. */

static bool archive_text_arg(napi_env env, napi_value value, arena *texts, bigip_bytes *out) {
    size_t length;
    if (napi_get_value_string_utf8(env, value, NULL, 0, &length) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected text in the RRD receipt");
        return false;
    }
    char *text = keep(texts, malloc(length + 1));
    if (text == NULL) {
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return false;
    }
    if (napi_get_value_string_utf8(env, value, text, length + 1, &length) != napi_ok) return false;
    *out = (bigip_bytes){(const uint8_t *)text, length};
    return true;
}

static bool archive_origin_arg(napi_env env, const napi_value *parts, arena *texts, bigip_rrd_origin *origin) {
    return archive_text_arg(env, parts[0], texts, &origin->authority) &&
           archive_text_arg(env, parts[1], texts, &origin->device.member) &&
           archive_text_arg(env, parts[2], texts, &origin->device.version) &&
           archive_text_arg(env, parts[3], texts, &origin->device.build) &&
           archive_text_arg(env, parts[4], texts, &origin->boot_id);
}

static bool archive_receipt_arg(napi_env env, const napi_value *parts, archive_reply *reply) {
    uint64_t dataset, consistency, length;
    if (!archive_origin_arg(env, parts, &reply->texts, &reply->receipt.origin) ||
        !count_arg(env, parts[5], &dataset, "expected an RRD dataset") ||
        !count_arg(env, parts[6], &consistency, "expected RRD consistency evidence") ||
        !count_arg(env, parts[7], &length, "expected the RRD receipt length") ||
        !archive_text_arg(env, parts[8], &reply->texts, &reply->receipt.sha256)) return false;
    if (dataset > BIGIP_RRD_CONNECTIONS || consistency > BIGIP_RRD_COORDINATED_READ || length > SIZE_MAX) return false;
    reply->receipt.dataset = (bigip_rrd_dataset)dataset;
    reply->receipt.consistency = (bigip_rrd_consistency)consistency;
    reply->receipt.length = (size_t)length;
    return true;
}

static bool archive_chunk(napi_env env, napi_value chunk, archive_reply *reply) {
    napi_typedarray_type type;
    size_t length;
    void *data;
    napi_value buffer;
    bool ordinary, detached;
    if (napi_get_typedarray_info(env, chunk, &type, &length, &data, &buffer, NULL) != napi_ok ||
        type != napi_uint8_array || length > reply->limit || (length != 0 && data == NULL) ||
        napi_is_arraybuffer(env, buffer, &ordinary) != napi_ok || !ordinary ||
        napi_is_detached_arraybuffer(env, buffer, &detached) != napi_ok || detached) return false;
    if (length != 0) memcpy(reply->bytes, data, length);
    reply->length = length;
    return true;
}

/* Parses only scalar or typed-array inputs while the slot is locked. The
 * program never receives a Rust callback argument or a writable native view. */
static napi_value slot_rrd_answer(napi_env env, napi_callback_info info) {
    size_t count = 10;
    napi_value args[10], value;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 1) return NULL;
    slot *self = slot_of(env, args[0]);
    if (self == NULL) return NULL;
    bool answered = false;
    pthread_mutex_lock(&self->lock);
    if (self->state == S_WAITS && self->archive_phase != 0) {
        archive_reply *reply = self->archive;
        switch (self->archive_phase) {
        case RRD_ORIGIN:
            answered = count == 6 && archive_origin_arg(env, &args[1], &reply->texts, &reply->receipt.origin);
            break;
        case RRD_OPEN:
        case RRD_CLOSE:
            answered = count == 1;
            break;
        case RRD_READ:
            answered = count == 2 && archive_chunk(env, args[1], reply);
            break;
        case RRD_RECEIPT:
            answered = count == 10 && archive_receipt_arg(env, &args[1], reply);
            break;
        }
        self->state = answered ? S_ANSWERED : S_FAILED;
        pthread_cond_signal(&self->changed);
    }
    pthread_mutex_unlock(&self->lock);
    if (napi_get_boolean(env, answered, &value) != napi_ok) return NULL;
    return value;
}

/* Borrows a worker-owned reply only while the worker is waiting. A late
 * answer checks the slot state before it can dereference that reply. */
static bool archive_program(callback *program, int phase, archive_reply *reply) {
    slot *wait = new_slot(program);
    if (wait == NULL) return false;
    wait->archive_phase = phase;
    wait->archive = reply;
    return call_program(wait);
}

static bool archive_origin(void *context, bigip_rrd_origin_answer *out) {
    archive_reply reply = {0};
    const bool answered = bigip_rrd_origin_active(out) && archive_program(context, RRD_ORIGIN, &reply) &&
                          bigip_rrd_origin_active(out) && bigip_rrd_origin_set(out, &reply.receipt.origin);
    arena_free(&reply.texts);
    return answered;
}

static bool read_archive(callback *program, size_t remaining, bigip_rrd_transfer *transfer) {
    /* At the ceiling one byte distinguishes EOF from a truncated snapshot. */
    uint8_t bytes[64 * 1024];
    archive_reply chunk = {.bytes = bytes};
    while (bigip_rrd_transfer_active(transfer)) {
        chunk.limit = remaining == 0 ? 1 : remaining < sizeof bytes ? remaining : sizeof bytes;
        if (!archive_program(program, RRD_READ, &chunk) || !bigip_rrd_transfer_active(transfer)) return false;
        if (chunk.length == 0) return true;
        if (!bigip_rrd_transfer_write(transfer, (bigip_bytes){bytes, chunk.length}) ||
            chunk.length > remaining) return false;
        remaining -= chunk.length;
    }
    return false;
}

static bool archive_copy(void *context, const bigip_rrd_origin *expected, bigip_rrd_dataset dataset,
                         size_t max_bytes, bigip_rrd_transfer *transfer) {
    /* The dispatch already holds owned copies of the admitted origin and request. */
    (void)expected;
    (void)dataset;
    callback *program = context;
    archive_reply reply = {0};
    if (!bigip_rrd_transfer_active(transfer) || !archive_program(program, RRD_OPEN, &reply)) return false;
    const bool received = read_archive(program, max_bytes, transfer) && archive_program(program, RRD_RECEIPT, &reply);
    archive_reply close = {0};
    const bool closed = archive_program(program, RRD_CLOSE, &close);
    const bool complete = received && closed && bigip_rrd_transfer_active(transfer) &&
                          bigip_rrd_transfer_finish(transfer, &reply.receipt);
    arena_free(&reply.texts);
    return complete;
}

static napi_value archive_value(napi_env env, const bigip_rrd_archive *archive) {
    bigip_rrd_receipt receipt;
    napi_value result, parts[10];
    if (!bigip_rrd_archive_receipt(archive, &receipt) ||
        napi_create_array_with_length(env, 10, &result) != napi_ok) return NULL;
    const bigip_rrd_origin origin = receipt.origin;
    const bigip_bytes texts[] = {
        origin.authority, origin.device.member, origin.device.version, origin.device.build, origin.boot_id,
    };
    for (size_t i = 0; i < 5; ++i) {
        if (napi_create_string_utf8(env, (const char *)texts[i].data, texts[i].length, &parts[i]) != napi_ok) return NULL;
    }
    const bigip_bytes bytes = bigip_rrd_archive_bytes(archive);
    if (napi_create_uint32(env, receipt.dataset, &parts[5]) != napi_ok ||
        napi_create_uint32(env, receipt.consistency, &parts[6]) != napi_ok ||
        napi_create_double(env, (double)receipt.length, &parts[7]) != napi_ok ||
        napi_create_string_utf8(env, (const char *)receipt.sha256.data, receipt.sha256.length, &parts[8]) != napi_ok ||
        napi_create_buffer_copy(env, bytes.length, bytes.data, NULL, &parts[9]) != napi_ok) return NULL;
    for (uint32_t i = 0; i < 10; ++i) {
        if (napi_set_element(env, result, i, parts[i]) != napi_ok) return NULL;
    }
    return result;
}
