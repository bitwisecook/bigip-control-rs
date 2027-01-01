/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "adaptor.h"

static void
reader_free(void *data)
{
    bigip_log_reader_free(data);
}

static const rb_data_type_t reader_type = {
    .wrap_struct_name = "BigIP::Adaptor::LogReader",
    .function = {.dfree = reader_free},
    .flags = RUBY_TYPED_FREE_IMMEDIATELY,
};

static VALUE
reader_open(VALUE klass, VALUE source, VALUE authority, VALUE member, VALUE version, VALUE build)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    bigip_log_origin origin = {
        .source = NUM2UINT(source),
        .authority = arena_text(memory, authority, "log authority"),
        .member = arena_text(memory, member, "log member"),
        .version = arena_text(memory, version, "log version"),
        .build = arena_text(memory, build, "log build"),
    };
    VALUE object = TypedData_Wrap_Struct(klass, &reader_type, NULL);
    bigip_log_reader *reader = NULL;
    bigip_error *error = NULL;
    if (bigip_log_reader_new(&origin, &reader, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    RTYPEDDATA_DATA(object) = reader;
    RB_GC_GUARD(holder);
    return object;
}

static bigip_log_reader *
reader_pointer(VALUE object)
{
    bigip_log_reader *reader;
    TypedData_Get_Struct(object, bigip_log_reader, &reader_type, reader);
    if (reader == NULL) {
        rb_raise(rb_eIOError, "log reader is closed");
    }
    return reader;
}

static VALUE
reader_close(VALUE object)
{
    bigip_log_reader *reader;
    TypedData_Get_Struct(object, bigip_log_reader, &reader_type, reader);
    RTYPEDDATA_DATA(object) = NULL;
    bigip_log_reader_free(reader);
    return Qnil;
}

static VALUE
copy_evidence(VALUE data)
{
    const bigip_log_batch *batch = (const bigip_log_batch *)data;
    size_t count = bigip_log_batch_count(batch);
    VALUE rows = rb_ary_new_capa((long)count);
    for (size_t i = 0; i < count; ++i) {
        bigip_log_evidence row;
        if (!bigip_log_batch_at(batch, i, &row)) {
            rb_raise(rb_eRuntimeError, "the native log batch is incomplete");
        }
        VALUE values[] = {UINT2NUM(row.kind), str(row.code), str(row.pool), str(row.member)};
        rb_ary_push(rows, rb_ary_new_from_values(4, values));
    }
    return rows;
}

static VALUE
free_batch(VALUE data)
{
    bigip_log_batch_free((bigip_log_batch *)data);
    return Qnil;
}

/* Log decoding is bounded and keeps the GVL. Close and decoding are serialized,
 * and the C library only borrows a String's bytes during the call. */
static VALUE
reader_push(VALUE object, VALUE bytes, VALUE time)
{
    uint64_t millis = NUM2ULL(time);
    Check_Type(bytes, T_STRING);
    bigip_log_reader *reader = reader_pointer(object);
    bigip_error *error = NULL;
    bigip_log_batch *batch = NULL;
    uint32_t status = bigip_log_reader_push(reader, (const uint8_t *)RSTRING_PTR(bytes),
        (size_t)RSTRING_LEN(bytes), millis, &batch, &error);
    RB_GC_GUARD(bytes);
    if (status != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    return rb_ensure(copy_evidence, (VALUE)batch, free_batch, (VALUE)batch);
}

static VALUE
reader_interrupted(VALUE object, VALUE time)
{
    uint64_t millis = NUM2ULL(time);
    bigip_error *error = NULL;
    bigip_log_batch *batch = NULL;
    if (bigip_log_reader_interrupted(reader_pointer(object), millis, &batch, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    return rb_ensure(copy_evidence, (VALUE)batch, free_batch, (VALUE)batch);
}

void
define_log_methods(void)
{
    VALUE reader = rb_define_class_under(cAdaptor, "LogReader", rb_cObject);
    rb_undef_alloc_func(reader);
    rb_define_private_method(rb_singleton_class(reader), "native_open", reader_open, 5);
    rb_define_private_method(reader, "native_push", reader_push, 2);
    rb_define_private_method(reader, "native_interrupted", reader_interrupted, 1);
    rb_define_private_method(reader, "native_close", reader_close, 0);
}
