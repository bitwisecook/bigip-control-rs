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
    bigip_result result;
    bigip_tls_handshake *observation;
    bigip_error *error;
} handshake_call;

static void *
probe_handshake(void *data)
{
    handshake_call *call = data;
    call->result = bigip_tls_probe_handshake(call->endpoint, call->name, call->sni, call->ca_pem,
        call->timeout_ms, &call->observation, &call->error);
    return NULL;
}

static VALUE
probe_and_copy(VALUE data)
{
    handshake_call *call = (handshake_call *) data;
    /* The probe itself enforces the deadline while Ruby can serve other threads. */
    rb_thread_call_without_gvl(probe_handshake, call, NULL, NULL);
    if (call->result != BIGIP_SUCCEEDED) {
        raise_fields(error_fields_of(call->error), Qnil, Qnil);
    }

    bigip_tls_handshake_summary observed;
    if (!bigip_tls_handshake_get_summary(call->observation, &observed)) {
        rb_raise(rb_eRuntimeError, "missing native TLS handshake observation");
    }
    const char *mode = observed.sni == BIGIP_TLS_SNI_SEND ? "send" : "omit";
    VALUE roots = rb_obj_freeze(rb_str_new((const char *) observed.trust_roots_sha256.data,
                                          (long) observed.trust_roots_sha256.length));
    VALUE leaf = rb_obj_freeze(rb_str_new((const char *) observed.leaf_der.data,
                                         (long) observed.leaf_der.length));
    return rb_ary_new_from_args(7, str(observed.endpoint), str(observed.verified_name),
        ID2SYM(rb_intern(mode)), LL2NUM(observed.started_at.seconds), UINT2NUM(observed.started_at.nanoseconds),
        roots, leaf);
}

static VALUE
probe_release(VALUE data)
{
    handshake_call *call = (handshake_call *) data;
    bigip_tls_handshake_free(call->observation);
    bigip_error_free(call->error);
    return Qnil;
}

static VALUE
native_probe_tls_handshake(VALUE module, VALUE endpoint, VALUE name, VALUE sni, VALUE ca_pem, VALUE timeout_ms)
{
    (void) module;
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
        .result = BIGIP_FAILED,
    };
    VALUE result = rb_ensure(probe_and_copy, (VALUE) &call, probe_release, (VALUE) &call);
    RB_GC_GUARD(holder);
    return result;
}

void
define_tls_handshake_methods(void)
{
    rb_define_module_function(mAdaptorNative, "native_probe_tls_handshake", native_probe_tls_handshake, 5);
}
