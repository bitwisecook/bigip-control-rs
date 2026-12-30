/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "adaptor.h"

typedef struct {
    bigip_http_probe_request request;
    bigip_http_probe_evidence *evidence;
    bigip_error *error;
    bigip_result result;
} probe_call;

static const char *const protocols[] = {"http10", "http11", "http2", "http3"};
static const char *const methods[] = {"head", "get"};
static const char *const trusts[] = {"plain", "tls"};

static VALUE
symbol(const char *name)
{
    return ID2SYM(rb_intern(name));
}

static uint32_t
choice(VALUE value, const char *const *names, size_t count, const char *label)
{
    for (size_t i = 0; i < count; i++) {
        if (value == symbol(names[i])) return (uint32_t) (i + 1);
    }
    rb_raise(rb_eArgError, "unknown HTTP probe %s", label);
}

static bigip_bytes
text_in(arena *inputs, VALUE value, const char *label)
{
    if (NIL_P(value)) return (bigip_bytes) {0};
    const char *text = arena_text(inputs, value, label);
    return (bigip_bytes) {(const uint8_t *) text, strlen(text)};
}

static bigip_bytes
pin_in(arena *inputs, VALUE value)
{
    if (NIL_P(value)) return (bigip_bytes) {0};
    Check_Type(value, T_STRING);
    if (RSTRING_LEN(value) != 32) rb_raise(rb_eArgError, "leaf_sha256 must contain exactly 32 bytes");
    uint8_t *copy = arena_alloc(inputs, 32);
    memcpy(copy, RSTRING_PTR(value), 32);
    return (bigip_bytes) {copy, 32};
}

static VALUE
text_out(bigip_bytes field)
{
    if (field.length == 0) return Qnil;
    return rb_obj_freeze(rb_utf8_str_new((const char *) field.data, (long) field.length));
}

static VALUE
bytes_out(bigip_bytes field)
{
    if (field.length == 0) return Qnil;
    return rb_obj_freeze(rb_str_new((const char *) field.data, (long) field.length));
}

static void
put(VALUE record, const char *name, VALUE value)
{
    rb_hash_aset(record, symbol(name), value);
}

static void *
perform_probe(void *data)
{
    probe_call *call = data;
    call->result = bigip_http_probe_observe(&call->request, &call->evidence, &call->error);
    return NULL;
}

static VALUE
collect_probe(VALUE data)
{
    probe_call *call = (probe_call *) data;
    rb_thread_call_without_gvl(perform_probe, call, NULL, NULL);
    if (call->result != BIGIP_SUCCEEDED) raise_fields(error_fields_of(call->error), Qnil, Qnil);

    bigip_http_probe_summary summary;
    if (!bigip_http_probe_get_summary(call->evidence, &summary)) {
        rb_raise(rb_eRuntimeError, "missing native HTTP probe evidence");
    }
    VALUE record = rb_hash_new();
    put(record, "vantage", text_out(summary.vantage));
    put(record, "scope_revision", text_out(summary.scope_revision));
    put(record, "endpoint", text_out(summary.endpoint));
    put(record, "authority", text_out(summary.authority));
    put(record, "resource", text_out(summary.resource));
    put(record, "http_host", text_out(summary.http_host));
    put(record, "peer", text_out(summary.peer));
    put(record, "local", text_out(summary.local));
    put(record, "verified_name", text_out(summary.verified_name));
    put(record, "leaf_sha256", bytes_out(summary.leaf_sha256));
    put(record, "roots_sha256", bytes_out(summary.roots_sha256));
    put(record, "started_at", rb_ary_new_from_args(2, LL2NUM(summary.started_at.seconds),
        UINT2NUM(summary.started_at.nanoseconds)));
    put(record, "headers_elapsed", rb_ary_new_from_args(2, ULL2NUM(summary.headers_elapsed_seconds),
        UINT2NUM(summary.headers_elapsed_nanoseconds)));
    put(record, "requested_protocol", symbol(protocols[summary.requested_protocol - 1]));
    put(record, "observed_protocol", symbol(protocols[summary.observed_protocol - 1]));
    put(record, "method", symbol(methods[summary.method - 1]));
    put(record, "trust", symbol(trusts[summary.trust - 1]));
    put(record, "status", UINT2NUM(summary.status));

    size_t count = bigip_http_probe_header_count(call->evidence);
    VALUE headers = rb_ary_new_capa((long) count);
    for (size_t i = 0; i < count; i++) {
        bigip_bytes name, value;
        if (!bigip_http_probe_get_header(call->evidence, i, &name, &value)) {
            rb_raise(rb_eRuntimeError, "missing native HTTP header");
        }
        VALUE text = value.length == 0 ? rb_obj_freeze(rb_utf8_str_new("", 0)) : text_out(value);
        rb_ary_push(headers, rb_obj_freeze(rb_ary_new_from_args(2, text_out(name), text)));
    }
    put(record, "headers", rb_obj_freeze(headers));
    return record;
}

static VALUE
release_probe(VALUE data)
{
    probe_call *call = (probe_call *) data;
    bigip_http_probe_free(call->evidence);
    bigip_error_free(call->error);
    return Qnil;
}

static VALUE
native_http_probe(VALUE module, VALUE endpoint, VALUE options)
{
    (void) module;
    Check_Type(options, T_HASH);
    arena *inputs;
    VALUE holder = arena_new(&inputs);
    probe_call call = {0};
    bigip_http_probe_request *request = &call.request;
    request->endpoint = text_in(inputs, endpoint, "the HTTP probe socket address");
    request->vantage = text_in(inputs, rb_hash_aref(options, symbol("vantage")), "the vantage");
    request->scope_revision = text_in(inputs, rb_hash_aref(options, symbol("scope_revision")), "the scope revision");
    request->authority = text_in(inputs, rb_hash_aref(options, symbol("authority")), "the HTTP authority");
    request->resource = text_in(inputs, rb_hash_aref(options, symbol("resource")), "the resource");
    request->http_host = text_in(inputs, rb_hash_aref(options, symbol("http_host")), "the HTTP Host");
    request->ca_pem = text_in(inputs, rb_hash_aref(options, symbol("ca_pem")), "the PEM trust roots");
    request->leaf_sha256 = pin_in(inputs, rb_hash_aref(options, symbol("leaf_sha256")));
    request->timeout_ms = cache_number(rb_hash_aref(options, symbol("timeout_ms")), "the HTTP timeout");
    request->protocol = choice(rb_hash_aref(options, symbol("protocol")), protocols, 4, "protocol");
    request->method = choice(rb_hash_aref(options, symbol("method")), methods, 2, "method");
    request->trust = choice(rb_hash_aref(options, symbol("trust")), trusts, 2, "trust");
    VALUE result = rb_ensure(collect_probe, (VALUE) &call, release_probe, (VALUE) &call);
    RB_GC_GUARD(holder);
    return result;
}

void
define_http_probe_methods(void)
{
    rb_define_singleton_method(mAdaptorNative, "http_probe", native_http_probe, 2);
}
