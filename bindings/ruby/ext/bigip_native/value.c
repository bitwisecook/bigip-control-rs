/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Texts, values, and the arena of the arguments of one call.
 */

#include "adaptor.h"

/* ---------------------------------------------------------------- texts and values */

VALUE
str(const char *text)
{
    if (text == NULL) {
        return Qnil;
    }
    return rb_obj_freeze(rb_utf8_str_new_cstr(text));
}

VALUE
bytes_text(bigip_bytes bytes)
{
    return rb_utf8_str_new((const char *) bytes.data, (long) bytes.length);
}

/* The text can have the value of a secret. */
void
overwrite(VALUE string)
{
    if (!NIL_P(string) && RB_TYPE_P(string, T_STRING) && !OBJ_FROZEN(string)) {
        rb_str_modify(string);
        memset(RSTRING_PTR(string), 0, (size_t) RSTRING_LEN(string));
    }
}

VALUE
data_value(const bigip_data *data)
{
    switch (data->type) {
    case BIGIP_DATA_TEXT:
    case BIGIP_DATA_ADDRESS:
    case BIGIP_DATA_ENDPOINT:
        return str(data->text);
    case BIGIP_DATA_INTEGER:
        return LL2NUM(data->integer);
    case BIGIP_DATA_FLAG:
        return data->flag ? Qtrue : Qfalse;
    case BIGIP_DATA_LIST: {
        VALUE items = rb_ary_new_capa((long) data->count);
        for (size_t i = 0; i < data->count; ++i) {
            rb_ary_push(items, data_value(&data->items[i]));
        }
        return rb_obj_freeze(items);
    }
    default:
        return Qnil;
    }
}

VALUE
data_type(const bigip_data *data)
{
    static const char *names[] = {NULL, "text", "integer", "flag", "address", "endpoint", "list"};
    if (data->type == BIGIP_DATA_NONE || data->type > BIGIP_DATA_LIST) {
        return Qnil;
    }
    return ID2SYM(rb_intern(names[data->type]));
}


static void
arena_free(void *pointer)
{
    arena *self = pointer;
    for (size_t i = 0; i < self->count; ++i) {
        ruby_xfree(self->blocks[i]);
    }
    ruby_xfree(self->blocks);
    ruby_xfree(self);
}

static const rb_data_type_t arena_type = {
    .wrap_struct_name = "BigIP::Arena", .function = {.dfree = arena_free}, .flags = RUBY_TYPED_FREE_IMMEDIATELY};

VALUE
arena_new(arena **out)
{
    arena *self = ALLOC(arena);
    memset(self, 0, sizeof *self);
    VALUE holder = TypedData_Wrap_Struct(0, &arena_type, self);
    *out = self;
    return holder;
}

void *
arena_alloc(arena *self, size_t size)
{
    if (self->count == self->capacity) {
        self->capacity = self->capacity == 0 ? 8 : self->capacity * 2;
        REALLOC_N(self->blocks, void *, self->capacity);
    }
    void *block = ruby_xcalloc(1, size == 0 ? 1 : size);
    self->blocks[self->count++] = block;
    return block;
}

/* A copy of a String with no NUL in it, which no Ruby thread can change during a wait. */
const char *
arena_text(arena *self, VALUE value, const char *what)
{
    if (SYMBOL_P(value)) {
        value = rb_sym2str(value);
    }
    if (!RB_TYPE_P(value, T_STRING)) {
        rb_raise(rb_eTypeError, "%s must be a String, not %s", what, rb_obj_classname(value));
    }
    long length = RSTRING_LEN(value);
    if (memchr(RSTRING_PTR(value), 0, (size_t) length) != NULL) {
        rb_raise(rb_eArgError, "%s has a NUL character", what);
    }
    char *copy = arena_alloc(self, (size_t) length + 1);
    memcpy(copy, RSTRING_PTR(value), (size_t) length);
    return copy;
}

const char *
arena_optional_text(arena *self, VALUE value, const char *what)
{
    return NIL_P(value) ? NULL : arena_text(self, value, what);
}

const char *const *
arena_path(arena *self, VALUE path, size_t *count)
{
    path = rb_Array(path);
    long length = RARRAY_LEN(path);
    if (length == 0) {
        rb_raise(rb_eArgError, "the path names at least one field");
    }
    const char **names = arena_alloc(self, sizeof(char *) * (size_t) length);
    for (long i = 0; i < length; ++i) {
        names[i] = arena_text(self, rb_ary_entry(path, i), "a name of the path");
    }
    *count = (size_t) length;
    return names;
}

void
arena_data(arena *self, VALUE value, bigip_data *data)
{
    memset(data, 0, sizeof *data);
    if (NIL_P(value)) {
        data->type = BIGIP_DATA_NONE;
    } else if (value == Qtrue || value == Qfalse) {
        data->type = BIGIP_DATA_FLAG;
        data->flag = value == Qtrue;
    } else if (RB_INTEGER_TYPE_P(value)) {
        data->type = BIGIP_DATA_INTEGER;
        data->integer = NUM2LL(value);
    } else if (RB_TYPE_P(value, T_STRING) || SYMBOL_P(value)) {
        data->type = BIGIP_DATA_TEXT;
        data->text = arena_text(self, value, "a value");
    } else if (RB_TYPE_P(value, T_ARRAY)) {
        long length = RARRAY_LEN(value);
        bigip_data *items = arena_alloc(self, sizeof(bigip_data) * (size_t) length);
        for (long i = 0; i < length; ++i) {
            VALUE item = rb_ary_entry(value, i);
            if (NIL_P(item) || RB_TYPE_P(item, T_ARRAY)) {
                rb_raise(rb_eTypeError, "an item of a list is a String, an Integer, true or false");
            }
            arena_data(self, item, &items[i]);
        }
        data->type = BIGIP_DATA_LIST;
        data->items = items;
        data->count = (size_t) length;
    } else {
        rb_raise(rb_eTypeError, "a value is a String, an Integer, true, false or an Array, not %s",
                 rb_obj_classname(value));
    }
}

/* The limit of a call: nil has none. */
uint32_t
limit_ms(VALUE milliseconds)
{
    return NIL_P(milliseconds) ? 0 : NUM2UINT(milliseconds);
}
