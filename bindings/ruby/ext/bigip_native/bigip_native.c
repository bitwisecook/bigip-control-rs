/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include <ruby.h>
#include <ruby/encoding.h>
#include <string.h>
#include "bigip.h"

typedef struct {
    VALUE sender;
    VALUE body; /* of the request */
    const bigip_rest_message *request;
    bigip_rest_answer *answer;
    VALUE error; /* the last StandardError of the sender */
    int jump;    /* another exception, or a throw, that goes on after the call */
} exchange;

static VALUE
text(bigip_bytes bytes)
{
    return rb_utf8_str_new((const char *) bytes.data, (long) bytes.length);
}

/* The text can have the value of a secret. */
static void
overwrite(VALUE string)
{
    if (!NIL_P(string) && !OBJ_FROZEN(string)) {
        rb_str_modify(string);
        memset(RSTRING_PTR(string), 0, (size_t) RSTRING_LEN(string));
    }
}

static VALUE
call_sender(VALUE data)
{
    exchange *self = (exchange *) data;
    const bigip_rest_message *request = self->request;
    VALUE headers = rb_hash_new();
    for (size_t i = 0; i < request->header_count; ++i) {
        rb_hash_aset(headers, text(request->headers[i].name), text(request->headers[i].value));
    }
    if (request->body.length != 0) {
        self->body = rb_str_new((const char *) request->body.data, (long) request->body.length);
    }
    return rb_funcall(self->sender, rb_intern("call"), 4, rb_utf8_str_new_cstr(request->method),
                      rb_utf8_str_new_cstr(request->target), headers, self->body);
}

static VALUE
clear_body(VALUE data)
{
    overwrite(((exchange *) data)->body);
    return Qnil;
}

static VALUE
send_one(VALUE data)
{
    const exchange *self = (const exchange *) data;
    VALUE found = rb_ensure(call_sender, data, clear_body, data);
    Check_Type(found, T_ARRAY);
    const int status = NUM2INT(rb_ary_entry(found, 0));
    if (status < 0 || status > UINT16_MAX || !bigip_rest_answer_set_status(self->answer, (uint16_t) status)) {
        rb_raise(rb_eArgError, "the status is not an HTTP status");
    }
    VALUE pairs = rb_ary_entry(found, 1);
    Check_Type(pairs, T_ARRAY);
    for (long i = 0; i < RARRAY_LEN(pairs); ++i) {
        VALUE pair = rb_ary_entry(pairs, i);
        Check_Type(pair, T_ARRAY);
        VALUE name = rb_ary_entry(pair, 0), value = rb_ary_entry(pair, 1);
        if (!bigip_rest_answer_add_header(self->answer, StringValueCStr(name), StringValueCStr(value))) {
            rb_raise(rb_eArgError, "a header of the answer is not correct");
        }
    }
    VALUE content = rb_ary_entry(found, 2);
    StringValue(content);
    bigip_rest_answer_add_body(self->answer, RSTRING_PTR(content), (size_t) RSTRING_LEN(content));
    RB_GC_GUARD(content);
    return Qnil;
}

/* An exception must not go through the frames of the library. */
static bool
send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer)
{
    exchange *self = context;
    if (self->jump != 0) {
        return false;
    }
    self->body = Qnil;
    self->request = request;
    self->answer = answer;
    int state = 0;
    rb_protect(send_one, (VALUE) self, &state);
    if (state == 0) {
        return true;
    }
    VALUE error = rb_errinfo();
    /* For a throw, this is not an object of Ruby. */
    if (RB_TYPE_P(error, T_OBJECT) && RTEST(rb_obj_is_kind_of(error, rb_eStandardError))) {
        self->error = error;
        rb_set_errinfo(Qnil);
    } else {
        self->jump = state;
    }
    return false;
}

/*
 * Runs one request of the binding protocol. The sender gets the method, the target, the headers
 * and the body, and returns the status, the pairs of the headers and the body. A secret goes only
 * through a sender that verifies the appliance. Returns the reply, and the exception of the
 * sender or nil. This overwrites the request.
 */
static VALUE
invoke(VALUE module, VALUE request, VALUE sender, VALUE verifies)
{
    (void) module;
    const char *source = StringValueCStr(request);
    volatile exchange self = {sender, Qnil, NULL, NULL, Qnil, 0};
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, (void *) &self, NULL, NULL);
    bigip_rest_driver_set_verifies_tls(driver, RTEST(verifies));
    char *reply = bigip_rest_driver_invoke(driver, source);
    bigip_rest_driver_free(driver);
    overwrite(request);
    if (self.jump != 0) {
        bigip_parse_error_free(reply);
        rb_jump_tag(self.jump);
    }
    VALUE result = reply == NULL ? Qnil : rb_utf8_str_new_cstr(reply);
    bigip_parse_error_free(reply);
    RB_GC_GUARD(request);
    return rb_assoc_new(result, self.error);
}

void bigip_adaptor_init(void);

/* Adds the native methods of the adaptor (adaptor.c and the files beside it) to the classes of
 * lib/bigip/adaptor. BigIP::AdaptorNative calls this one time, after it defines the classes. */
static VALUE
init_adaptor(VALUE module)
{
    (void) module;
    static int done = 0;
    if (!done) {
        bigip_adaptor_init();
        done = 1;
    }
    return Qnil;
}

void
Init_bigip_native(void)
{
    VALUE module = rb_define_module_under(rb_define_module("BigIP"), "Native");
    rb_define_module_function(module, "invoke", invoke, 3);
    rb_define_module_function(module, "init_adaptor", init_adaptor, 0);
    rb_funcall(rb_path2class("BigIP"), rb_intern("private_constant"), 1, ID2SYM(rb_intern("Native")));
}
