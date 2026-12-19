/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The errors of the library, as the errors of the taxonomy.
 */

#include "adaptor.h"

/* ---------------------------------------------------------------- errors */

VALUE
error_fields(const bigip_error *error)
{
    VALUE fields = rb_hash_new();
#define FIELD(name, value) rb_hash_aset(fields, rb_str_new_cstr(name), value)
    FIELD("kind", str(bigip_error_kind(error)));
    FIELD("code", str(bigip_error_code(error)));
    FIELD("class", str(bigip_error_class(error)));
    FIELD("message", str(bigip_error_message(error)));
    FIELD("retry", str(bigip_error_retry(error)));
    FIELD("delivery", str(bigip_error_delivery(error)));
    FIELD("retryable", bigip_error_retryable(error) ? Qtrue : Qfalse);
    FIELD("run", str(bigip_error_run(error)));
    FIELD("attempt", str(bigip_error_attempt(error)));
    FIELD("winner", str(bigip_error_winner(error)));
    uint16_t status = bigip_error_native_status(error);
    FIELD("native_status", status == 0 ? Qnil : INT2FIX(status));
    FIELD("operation", str(bigip_error_operation(error)));
    FIELD("device", str(bigip_error_device(error)));
    FIELD("source", str(bigip_error_source(error)));
    FIELD("step", str(bigip_error_step(error)));
    uint64_t seconds = bigip_error_retry_after(error);
    FIELD("retry_after", seconds == 0 ? Qnil : ULL2NUM(seconds));
    FIELD("record", str(bigip_error_record(error)));
    /* The error lends its cause, so the fields of the cause are read before the caller frees it. */
    const bigip_error *cause = bigip_error_cause(error);
    FIELD("cause", cause == NULL ? Qnil : error_fields(cause));
#undef FIELD
    return fields;
}

/* An error that is not raised, such as a blocker of a preview. */
VALUE
error_value(const bigip_error *error, VALUE adaptor)
{
    return rb_funcall(mAdaptorNative, id_error, 2, error_fields(error), adaptor);
}

/* The fields of an error, or of "no error" for NULL. */
VALUE
error_fields_of(const bigip_error *error)
{
    if (error != NULL) {
        return error_fields(error);
    }
    VALUE fields = rb_hash_new();
    rb_hash_aset(fields, rb_str_new_cstr("class"), rb_str_new_cstr("internal"));
    rb_hash_aset(fields, rb_str_new_cstr("code"), rb_str_new_cstr("bigip.ruby.no-error"));
    rb_hash_aset(fields, rb_str_new_cstr("message"), rb_str_new_cstr("the library failed with no error"));
    return fields;
}

void
raise_fields(VALUE fields, VALUE adaptor, VALUE cause)
{
    rb_funcall(mAdaptorNative, id_raise_error, 3, fields, adaptor, cause);
    rb_raise(rb_eRuntimeError, "the error was not raised");
}

/* Frees the error, then raises it. The caller frees every other handle first. */
void
raise_error(bigip_error *error, VALUE adaptor, VALUE cause)
{
    VALUE fields = error_fields_of(error);
    bigip_error_free(error);
    raise_fields(fields, adaptor, cause);
}

/* The fields of the error of one record of the library, or nil if the text is not a record. */
static VALUE
native_error_fields(VALUE self, VALUE record)
{
    (void) self;
    bigip_error *error = bigip_error_from_record(StringValueCStr(record));
    RB_GC_GUARD(record);
    if (error == NULL) {
        return Qnil;
    }
    VALUE fields = error_fields(error);
    bigip_error_free(error);
    return fields;
}

void
define_error_methods(void)
{
    rb_define_singleton_method(mAdaptorNative, "native_error_fields", native_error_fields, 1);
}
