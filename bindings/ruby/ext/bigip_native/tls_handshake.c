/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "adaptor.h"

typedef struct {
    const char *endpoint;
    const char *name;
    uint32_t sni;
    bigip_bytes ca_pem;
    uint64_t timeout_ms;
    enum { TLS_PROBE, TLS_INSPECT, TLS_SERVING } operation;
    arena *inputs;
    bigip_tls_rollout_request rollout;
    bigip_tls_serving_path path;
    bigip_tls_serving_receipt *receipt;
    bigip_result attribution;
    bigip_error *attribution_error;
    int jump;
    VALUE block_result;
    bigip_result result;
    bigip_tls_handshake *observation;
    bigip_error *error;
} handshake_call;

static VALUE
copy_observation(bigip_tls_handshake_summary observed)
{
    const char *mode = observed.sni == BIGIP_TLS_SNI_SEND ? "send" : "omit";
    VALUE roots = rb_obj_freeze(rb_str_new((const char *) observed.trust_roots_sha256.data,
                                          (long) observed.trust_roots_sha256.length));
    VALUE leaf = rb_obj_freeze(rb_str_new((const char *) observed.leaf_der.data,
                                         (long) observed.leaf_der.length));
    return rb_ary_new_from_args(7, str(observed.endpoint), str(observed.verified_name),
        ID2SYM(rb_intern(mode)), LL2NUM(observed.started_at.seconds), UINT2NUM(observed.started_at.nanoseconds),
        roots, leaf);
}

typedef struct {
    handshake_call *call;
    uint64_t token;
    const bigip_tls_inspection_summary *summary;
} inspection_callback;

static VALUE
copy_address(bigip_tls_socket_endpoint endpoint)
{
    return rb_ary_new_from_args(3, str(endpoint.ip), UINT2NUM(endpoint.port), UINT2NUM(endpoint.scope_id));
}

static VALUE
yield_inspection(VALUE data)
{
    const inspection_callback *callback = (inspection_callback *) data;
    const bigip_tls_inspection_summary *summary = callback->summary;
    VALUE value = rb_yield_values(4, ULL2NUM(callback->token), copy_observation(summary->handshake),
        copy_address(summary->local), copy_address(summary->peer));
    handshake_call *call = callback->call;
    if (call->operation != TLS_SERVING) return value;

    Check_Type(value, T_ARRAY);
    if (RARRAY_LEN(value) != 2) rb_raise(rb_eArgError, "expected member and selector evidence");
    VALUE member_value = rb_ary_entry(value, 0);
    VALUE selector_value = rb_ary_entry(value, 1);
    if (!NIL_P(member_value)) Check_Type(member_value, T_STRING);
    if (!NIL_P(selector_value)) Check_Type(selector_value, T_STRING);
    const char *member = arena_optional_text(call->inputs, member_value, "the serving member");
    const char *selector = arena_optional_text(call->inputs, selector_value, "the selector digest");
    call->attribution = bigip_tls_serving_set_attribution(callback->token, member, selector, &call->attribution_error);
    return Qnil;
}

static void *
inspect_with_gvl(void *data)
{
    inspection_callback *callback = data;
    handshake_call *call = callback->call;
    /* The block can raise, break, return or throw. Preserve the Ruby jump
     * for after the native inspection has closed the socket. */
    call->block_result = rb_protect(yield_inspection, (VALUE) callback, &call->jump);
    return NULL;
}

static bool
inspect_handshake(void *context, uint64_t token, const bigip_tls_inspection_summary *summary)
{
    handshake_call *call = context;
    inspection_callback callback = {call, token, summary};
    /* The handshake was entered by this Ruby thread without the GVL. */
    rb_thread_call_with_gvl(inspect_with_gvl, &callback);
    return call->jump == 0 && (call->operation != TLS_SERVING || call->attribution == BIGIP_SUCCEEDED);
}

static void *
perform_handshake(void *data)
{
    handshake_call *call = data;
    switch (call->operation) {
    case TLS_INSPECT:
        call->result = bigip_tls_inspect_handshake(call->endpoint, call->name, call->sni, call->ca_pem,
            call->timeout_ms, inspect_handshake, call, &call->observation, &call->error);
        break;
    case TLS_SERVING:
        call->result = bigip_tls_observe_serving(&call->rollout, &call->path, call->endpoint, call->ca_pem,
            call->timeout_ms, inspect_handshake, call, &call->receipt, &call->error);
        break;
    case TLS_PROBE:
        call->result = bigip_tls_probe_handshake(call->endpoint, call->name, call->sni, call->ca_pem,
            call->timeout_ms, &call->observation, &call->error);
        break;
    }
    return NULL;
}

static VALUE
perform_and_copy(VALUE data)
{
    handshake_call *call = (handshake_call *) data;
    rb_thread_call_without_gvl(perform_handshake, call, NULL, NULL);
    if (call->jump != 0) rb_jump_tag(call->jump);
    if (call->result != BIGIP_SUCCEEDED) {
        const bigip_error *error = call->attribution_error == NULL ? call->error : call->attribution_error;
        raise_fields(error_fields_of(error), Qnil, Qnil);
    }
    if (call->operation == TLS_SERVING) return ruby_tls_receipt(call->receipt);

    bigip_tls_handshake_summary observed;
    if (!bigip_tls_handshake_get_summary(call->observation, &observed)) {
        rb_raise(rb_eRuntimeError, "missing native TLS handshake observation");
    }
    VALUE handshake = copy_observation(observed);
    return call->operation == TLS_INSPECT ? rb_ary_new_from_args(2, handshake, call->block_result) : handshake;
}

static VALUE
release_handshake(VALUE data)
{
    handshake_call *call = (handshake_call *) data;
    if (call->operation != TLS_PROBE) rb_gc_unregister_address(&call->block_result);
    bigip_tls_handshake_free(call->observation);
    bigip_tls_serving_receipt_free(call->receipt);
    bigip_error_free(call->attribution_error);
    bigip_error_free(call->error);
    return Qnil;
}

static VALUE
native_handshake(VALUE endpoint, VALUE name, VALUE sni, VALUE ca_pem, VALUE timeout_ms, bool inspect)
{
    uint32_t mode;
    if (sni == ID2SYM(rb_intern("send"))) mode = BIGIP_TLS_SNI_SEND;
    else if (sni == ID2SYM(rb_intern("omit"))) mode = BIGIP_TLS_SNI_OMIT;
    else rb_raise(rb_eArgError, "the TLS SNI mode is :send or :omit");

    Check_Type(endpoint, T_STRING);
    Check_Type(name, T_STRING);
    Check_Type(ca_pem, T_STRING);
    arena *inputs;
    VALUE holder = arena_new(&inputs);
    const char *pem = arena_text(inputs, ca_pem, "the PEM trust roots");
    handshake_call call = {
        .endpoint = arena_text(inputs, endpoint, "the TLS socket address"),
        .name = arena_text(inputs, name, "the DNS verification name"),
        .sni = mode,
        .ca_pem = {(const uint8_t *) pem, strlen(pem)},
        .timeout_ms = cache_number(timeout_ms, "the TLS timeout in milliseconds"),
        .operation = inspect ? TLS_INSPECT : TLS_PROBE,
        .block_result = Qnil,
        .result = BIGIP_FAILED,
    };
    if (inspect) rb_gc_register_address(&call.block_result);
    VALUE result = rb_ensure(perform_and_copy, (VALUE) &call, release_handshake, (VALUE) &call);
    RB_GC_GUARD(holder);
    return result;
}

static VALUE
native_probe_tls_handshake(VALUE module, VALUE endpoint, VALUE name, VALUE sni, VALUE ca_pem, VALUE timeout_ms)
{
    (void) module;
    return native_handshake(endpoint, name, sni, ca_pem, timeout_ms, false);
}

static VALUE
native_inspect_tls_handshake(VALUE module, VALUE endpoint, VALUE name, VALUE sni, VALUE ca_pem, VALUE timeout_ms)
{
    (void) module;
    if (!rb_block_given_p()) rb_raise(rb_eArgError, "the TLS inspection needs a block");
    return native_handshake(endpoint, name, sni, ca_pem, timeout_ms, true);
}

static VALUE
native_observe_tls_serving(VALUE module, VALUE request, VALUE path, VALUE endpoint, VALUE ca_pem, VALUE timeout_ms)
{
    (void) module;
    if (!rb_block_given_p()) rb_raise(rb_eArgError, "TLS serving attribution needs a block");
    Check_Type(endpoint, T_STRING);
    Check_Type(ca_pem, T_STRING);

    arena *inputs;
    VALUE holder = arena_new(&inputs);
    const char *pem = arena_text(inputs, ca_pem, "the PEM trust roots");
    handshake_call call = {
        .operation = TLS_SERVING,
        .inputs = inputs,
        .rollout = ruby_tls_request(inputs, request),
        .path = ruby_tls_path(inputs, path),
        .endpoint = arena_text(inputs, endpoint, "the TLS socket address"),
        .ca_pem = {(const uint8_t *) pem, strlen(pem)},
        .timeout_ms = cache_number(timeout_ms, "the TLS timeout in milliseconds"),
        .block_result = Qnil,
        .result = BIGIP_FAILED,
        .attribution = BIGIP_FAILED,
    };
    rb_gc_register_address(&call.block_result);
    VALUE result = rb_ensure(perform_and_copy, (VALUE) &call, release_handshake, (VALUE) &call);
    RB_GC_GUARD(holder);
    return result;
}

static VALUE
trust_revision_value(VALUE data)
{
    return str((const char *) data);
}

static VALUE
trust_revision_free(VALUE data)
{
    bigip_text_free((char *) data);
    return Qnil;
}

static VALUE
native_tls_serving_trust_revision(VALUE module, VALUE ca_pem)
{
    (void) module;
    Check_Type(ca_pem, T_STRING);
    const char *pem = RSTRING_PTR(ca_pem);
    bigip_bytes contents = {(const uint8_t *) pem, (size_t) RSTRING_LEN(ca_pem)};
    char *revision = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_tls_serving_trust_revision(contents, &revision, &error);
    RB_GC_GUARD(ca_pem);
    if (result != BIGIP_SUCCEEDED) {
        bigip_text_free(revision);
        raise_error(error, Qnil, Qnil);
    }
    return rb_ensure(trust_revision_value, (VALUE) revision, trust_revision_free, (VALUE) revision);
}

enum { TLS_MAX_IO = 64 * 1024 };

typedef struct {
    enum { TLS_REMAINING, TLS_READ, TLS_WRITE, TLS_FLUSH } operation;
    uint64_t token, remaining;
    uint8_t *bytes;
    size_t length, count;
    bigip_result result;
    bigip_error *error;
} inspection_io;

static void *
perform_io(void *data)
{
    inspection_io *io = data;
    switch (io->operation) {
    case TLS_REMAINING:
        io->result = bigip_tls_inspection_remaining_ms(io->token, &io->remaining, &io->error);
        break;
    case TLS_READ:
        io->result = bigip_tls_inspection_read(io->token, io->bytes, io->length, &io->count, &io->error);
        break;
    case TLS_WRITE:
        io->result = bigip_tls_inspection_write(io->token, (bigip_bytes){io->bytes, io->length}, &io->count, &io->error);
        break;
    case TLS_FLUSH:
        io->result = bigip_tls_inspection_flush(io->token, &io->error);
        break;
    }
    return NULL;
}

static VALUE
io_and_copy(VALUE data)
{
    inspection_io *io = (inspection_io *) data;
    if (io->operation == TLS_REMAINING) perform_io(io);
    else rb_thread_call_without_gvl(perform_io, io, NULL, NULL);
    if (io->result != BIGIP_SUCCEEDED) {
        raise_fields(error_fields_of(io->error), Qnil, Qnil);
    }

    switch (io->operation) {
    case TLS_REMAINING: return ULL2NUM(io->remaining);
    case TLS_READ: return rb_str_new((const char *) io->bytes, (long) io->count);
    case TLS_WRITE: return SIZET2NUM(io->count);
    case TLS_FLUSH: return Qnil;
    }
    return Qnil;
}

static VALUE
release_io(VALUE data)
{
    inspection_io *io = (inspection_io *) data;
    if (io->bytes != NULL) {
        for (size_t i = 0; i < io->length; ++i) ((volatile uint8_t *) io->bytes)[i] = 0;
        free(io->bytes);
    }
    bigip_error_free(io->error);
    return Qnil;
}

static VALUE
native_tls_inspection_io(VALUE module, VALUE token, VALUE operation, VALUE argument)
{
    (void) module;
    inspection_io io = {.token = cache_number(token, "the TLS inspection handle"), .result = BIGIP_FAILED};
    uint64_t length = 0;
    if (operation == ID2SYM(rb_intern("remaining"))) io.operation = TLS_REMAINING;
    else if (operation == ID2SYM(rb_intern("flush"))) io.operation = TLS_FLUSH;
    else if (operation == ID2SYM(rb_intern("read"))) {
        io.operation = TLS_READ;
        length = cache_number(argument, "the TLS read size");
    } else if (operation == ID2SYM(rb_intern("write"))) {
        io.operation = TLS_WRITE;
        Check_Type(argument, T_STRING);
        length = (uint64_t) RSTRING_LEN(argument);
    } else rb_raise(rb_eArgError, "unknown TLS inspection operation");

    if (io.operation == TLS_READ || io.operation == TLS_WRITE) {
        if (length == 0 || length > TLS_MAX_IO) {
            rb_raise(rb_eArgError, "the TLS inspection I/O size must be from 1 through 65536 bytes");
        }
        io.length = (size_t) length;
        io.bytes = malloc(io.length);
        if (io.bytes == NULL) rb_memerror();
        if (io.operation == TLS_WRITE) memcpy(io.bytes, RSTRING_PTR(argument), io.length);
    }
    return rb_ensure(io_and_copy, (VALUE) &io, release_io, (VALUE) &io);
}

void
define_tls_handshake_methods(void)
{
    rb_define_module_function(mAdaptorNative, "native_probe_tls_handshake", native_probe_tls_handshake, 5);
    rb_define_module_function(mAdaptorNative, "native_inspect_tls_handshake", native_inspect_tls_handshake, 5);
    rb_define_module_function(mAdaptorNative, "native_tls_inspection_io", native_tls_inspection_io, 3);
    rb_define_module_function(mAdaptorNative, "native_observe_tls_serving", native_observe_tls_serving, 5);
    rb_define_module_function(mAdaptorNative, "native_tls_serving_trust_revision", native_tls_serving_trust_revision, 1);
}
