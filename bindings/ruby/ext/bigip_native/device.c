/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Device.
 */

#include "adaptor.h"

/* ---------------------------------------------------------------- Device */

static VALUE
device_key(VALUE self, VALUE kind, VALUE path)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *kind_text = arena_text(memory, kind, "the kind");
    const char *path_text = arena_text(memory, path, "the path");
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    if (bigip_device_key(device->pointer, kind_text, path_text, &key, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(holder);
    return key_value(key, true, Qnil);
}

/* device.native_load(kinds, keys, follow, whole, partial, limit_ms, max_age_ms) returns a view record. */
static VALUE
device_load(VALUE self, VALUE kinds, VALUE keys, VALUE follow, VALUE whole, VALUE partial, VALUE timeout, VALUE age)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    bigip_load_options options;
    memset(&options, 0, sizeof options);
    kinds = rb_Array(kinds);
    const char **kind_list = arena_alloc(memory, sizeof(char *) * (size_t) RARRAY_LEN(kinds));
    for (long i = 0; i < RARRAY_LEN(kinds); ++i) {
        kind_list[i] = arena_text(memory, rb_ary_entry(kinds, i), "a kind");
    }
    options.kinds = kind_list;
    options.kind_count = (size_t) RARRAY_LEN(kinds);
    keys = rb_Array(keys);
    const bigip_key **key_list = arena_alloc(memory, sizeof(bigip_key *) * (size_t) RARRAY_LEN(keys));
    for (long i = 0; i < RARRAY_LEN(keys); ++i) {
        key_list[i] = key_of(rb_ary_entry(keys, i));
    }
    options.keys = key_list;
    options.key_count = (size_t) RARRAY_LEN(keys);
    follow = rb_Array(follow);
    const char **paths = arena_alloc(memory, sizeof(char *) * (size_t) RARRAY_LEN(follow));
    for (long i = 0; i < RARRAY_LEN(follow); ++i) {
        paths[i] = arena_text(memory, rb_ary_entry(follow, i), "a link path");
    }
    options.follow = paths;
    options.follow_count = (size_t) RARRAY_LEN(follow);
    options.whole = RTEST(whole);
    options.partial = RTEST(partial);

    wait_call call = {.op = OP_LOAD, .a = device->pointer, .b = &options, .limit = limit_ms(timeout),
                      .max_age_ms = cache_number(age, "max_age in milliseconds")};
    bigip_view *view = wait_for(&call, device->adaptor);
    RB_GC_GUARD(keys);
    RB_GC_GUARD(holder);
    return view_parts(view);
}

static VALUE
json_string(VALUE json)
{
    return str((const char *) json);
}

static VALUE
free_json_string(VALUE json)
{
    bigip_text_free((char *) json);
    return Qnil;
}

/* Takes the text of the library, and frees it. */
VALUE
owned_json(char *json)
{
    return rb_ensure(json_string, (VALUE) json, free_json_string, (VALUE) json);
}

static VALUE
device_statistics(VALUE self, VALUE view, VALUE kind, VALUE timeout)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const statistics_input input = {
        .view = unwrap(view, &view_type, "BigIP::View::Handle")->pointer,
        .kind = arena_text(memory, kind, "the kind"),
    };
    wait_call call = {.op = OP_STATISTICS, .a = device->pointer, .b = &input, .limit = limit_ms(timeout)};
    char *json = wait_for(&call, device->adaptor);
    RB_GC_GUARD(self);
    RB_GC_GUARD(view);
    RB_GC_GUARD(holder);
    return owned_json(json);
}

static VALUE
device_persistence_count(VALUE self, VALUE query, VALUE timeout)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *scope = arena_text(memory, query, "the persistence query");
    wait_call call = {.op = OP_PERSISTENCE_COUNT, .a = device->pointer, .b = scope, .limit = limit_ms(timeout)};
    char *json = wait_for(&call, device->adaptor);
    RB_GC_GUARD(self);
    RB_GC_GUARD(holder);
    return rb_ensure(json_string, (VALUE) json, free_json_string, (VALUE) json);
}

/* One small read that gives JSON. */
static VALUE
device_read(VALUE self, int op, VALUE timeout)
{
    handle *device = DEVICE(self);
    wait_call call = {.op = op, .a = device->pointer, .limit = limit_ms(timeout)};
    char *json = wait_for(&call, device->adaptor);
    RB_GC_GUARD(self);
    return owned_json(json);
}

static VALUE
device_identity(VALUE self, VALUE timeout)
{
    return device_read(self, OP_IDENTITY, timeout);
}

static VALUE
device_access(VALUE self, VALUE timeout)
{
    return device_read(self, OP_ACCESS, timeout);
}

/* ---------------------------------------------------------------- ownership */

/* The keys of a call, which the arena keeps. */
static const bigip_key *const *
arena_keys(arena *memory, VALUE keys, size_t *count)
{
    const bigip_key **list = arena_alloc(memory, sizeof(bigip_key *) * (size_t) RARRAY_LEN(keys));
    for (long i = 0; i < RARRAY_LEN(keys); ++i) {
        list[i] = key_of(rb_ary_entry(keys, i));
    }
    *count = (size_t) RARRAY_LEN(keys);
    return list;
}


/* device.native_adopt(keys, owner, managed, actor, approval, view handle or nil, limit_ms) => [Claim] */
static VALUE
device_adopt(VALUE self, VALUE keys, VALUE owner, VALUE managed, VALUE actor, VALUE approval, VALUE view,
             VALUE timeout)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    keys = rb_Array(keys);
    managed = rb_Array(managed);
    adopt_input input;
    memset(&input, 0, sizeof input);
    input.keys = arena_keys(memory, keys, &input.key_count);
    input.adoption.owner = arena_text(memory, owner, "the owner");
    const char **fields = arena_alloc(memory, sizeof(char *) * (size_t) RARRAY_LEN(managed));
    for (long i = 0; i < RARRAY_LEN(managed); ++i) {
        fields[i] = arena_text(memory, rb_ary_entry(managed, i), "a managed field");
    }
    input.adoption.managed = fields;
    input.adoption.managed_count = (size_t) RARRAY_LEN(managed);
    input.adoption.actor = arena_text(memory, actor, "the actor");
    input.adoption.approval = arena_text(memory, approval, "the approval");
    if (!NIL_P(view)) {
        input.adoption.expected = unwrap(view, &view_type, "BigIP::View::Handle")->pointer;
    }

    wait_call call = {.op = OP_ADOPT, .a = device->pointer, .b = &input, .limit = limit_ms(timeout)};
    bigip_claims *claims = wait_for(&call, device->adaptor);
    RB_GC_GUARD(keys);
    RB_GC_GUARD(managed);
    RB_GC_GUARD(view);
    RB_GC_GUARD(holder);
    return claims_value(claims);
}

/* device.native_claims(keys) => [Claim or nil]. Reads the journal only. */
static VALUE
device_claims(VALUE self, VALUE keys)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    keys = rb_Array(keys);
    size_t count = 0;
    const bigip_key *const *list = arena_keys(memory, keys, &count);
    bigip_claims *claims = NULL;
    bigip_error *error = NULL;
    if (bigip_device_claims(device->pointer, list, count, &claims, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(keys);
    RB_GC_GUARD(holder);
    return claims_value(claims);
}

/* device.native_relinquish(keys, owner, actor, approval) => [Claim]. Reads and writes the journal only. */
static VALUE
device_relinquish(VALUE self, VALUE keys, VALUE owner, VALUE actor, VALUE approval)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    keys = rb_Array(keys);
    size_t count = 0;
    const bigip_key *const *list = arena_keys(memory, keys, &count);
    bigip_adoption adoption;
    memset(&adoption, 0, sizeof adoption);
    adoption.owner = arena_text(memory, owner, "the owner");
    adoption.actor = arena_text(memory, actor, "the actor");
    adoption.approval = arena_text(memory, approval, "the approval");
    bigip_claims *claims = NULL;
    bigip_error *error = NULL;
    if (bigip_device_relinquish(device->pointer, list, count, &adoption, &claims, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(keys);
    RB_GC_GUARD(holder);
    return claims_value(claims);
}

static VALUE
device_transaction(VALUE self, VALUE request_id)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *id = arena_optional_text(memory, request_id, "the request ID");
    bigip_transaction *transaction = NULL;
    bigip_error *error = NULL;
    if (bigip_device_transaction(device->pointer, id, &transaction, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(holder);
    return transaction_value(transaction, device->adaptor);
}

static VALUE
device_declared_workload(VALUE self, VALUE document, VALUE owner, VALUE request_id)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *text = arena_text(memory, document, "the declaration");
    const char *name = arena_text(memory, owner, "the workload owner");
    const char *id = arena_optional_text(memory, request_id, "the request ID");
    bigip_transaction *transaction = NULL;
    bigip_error *error = NULL;
    if (bigip_device_declared_workload(device->pointer, text, name, id, &transaction, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(holder);
    return transaction_value(transaction, device->adaptor);
}

static VALUE
device_restore(VALUE self, VALUE stored)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *text = arena_text(memory, stored, "the stored preview");
    bigip_transaction *transaction = NULL;
    bigip_error *error = NULL;
    if (bigip_device_restore(device->pointer, text, &transaction, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(holder);
    return transaction_value(transaction, device->adaptor);
}

static VALUE
convert_keys(VALUE data)
{
    const bigip_keys *keys = (const bigip_keys *) data;
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_keys_count(keys); ++i) {
        rb_ary_push(list, key_value(bigip_key_copy(bigip_keys_at(keys, i)), true, Qnil));
    }
    return rb_obj_freeze(list);
}

static VALUE
free_keys(VALUE data)
{
    bigip_keys_free((bigip_keys *) data);
    return Qnil;
}

static VALUE
device_names(VALUE self, VALUE kind, VALUE timeout, VALUE age)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    wait_call call = {.op = OP_NAMES, .a = device->pointer, .b = arena_text(memory, kind, "the kind"),
                      .limit = limit_ms(timeout), .max_age_ms = cache_number(age, "max_age in milliseconds")};
    bigip_keys *keys = wait_for(&call, device->adaptor);
    RB_GC_GUARD(self);
    RB_GC_GUARD(holder);
    return rb_ensure(convert_keys, (VALUE) keys, free_keys, (VALUE) keys);
}

static VALUE
convert_present_copy(VALUE data)
{
    present_copy *copy = (present_copy *) data;
    if (copy->key == NULL) {
        return Qnil;
    }
    VALUE version = rb_obj_freeze(rb_utf8_str_new_cstr(copy->version));
    return rb_ary_new_from_args(2, key_value(bigip_key_copy(copy->key), true, Qnil), version);
}

static VALUE
free_present_copy(VALUE data)
{
    present_copy_free((present_copy *) data);
    return Qnil;
}

static VALUE
device_present_copy(VALUE self, VALUE original, VALUE timeout)
{
    handle *device = DEVICE(self);
    wait_call call = {.op = OP_PRESENT_COPY, .a = device->pointer, .b = key_of(original), .limit = limit_ms(timeout)};
    present_copy *copy = wait_for(&call, device->adaptor);
    RB_GC_GUARD(self);
    RB_GC_GUARD(original);
    return rb_ensure(convert_present_copy, (VALUE) copy, free_present_copy, (VALUE) copy);
}

static VALUE
convert_caches(VALUE data)
{
    const bigip_caches *caches = (const bigip_caches *) data;
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_caches_count(caches); ++i) {
        const bigip_cache_status *status = bigip_caches_at(caches, i);
        rb_ary_push(list, rb_ary_new_from_args(5, SIZET2NUM(status->entries), SIZET2NUM(status->bytes),
                                               ULL2NUM(status->hits), ULL2NUM(status->misses),
                                               SIZET2NUM(status->writes)));
    }
    return list;
}

static VALUE
free_caches(VALUE data)
{
    bigip_caches_free((bigip_caches *) data);
    return Qnil;
}

static VALUE
device_caches(VALUE self)
{
    handle *device = DEVICE(self);
    bigip_caches *caches = NULL;
    bigip_error *error = NULL;
    if (bigip_device_caches(device->pointer, &caches, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    return rb_ensure(convert_caches, (VALUE) caches, free_caches, (VALUE) caches);
}

static VALUE
device_clear_caches(VALUE self)
{
    handle *device = DEVICE(self);
    bigip_error *error = NULL;
    if (bigip_device_clear_caches(device->pointer, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    return Qnil;
}

void
define_device_methods(void)
{
    rb_define_private_method(cDevice, "native_key", device_key, 2);
    rb_define_private_method(cDevice, "native_load", device_load, 7);
    rb_define_private_method(cDevice, "native_names", device_names, 3);
    rb_define_private_method(cDevice, "native_present_copy", device_present_copy, 2);
    rb_define_private_method(cDevice, "native_caches", device_caches, 0);
    rb_define_private_method(cDevice, "native_clear_caches", device_clear_caches, 0);
    rb_define_private_method(cDevice, "native_identity", device_identity, 1);
    rb_define_private_method(cDevice, "native_access", device_access, 1);
    rb_define_private_method(cDevice, "native_rrd_archive", device_rrd_archive, 5);
    rb_define_private_method(cDevice, "native_download_encrypted_ucs", device_download_encrypted_ucs, 4);
    rb_define_private_method(cDevice, "native_statistics", device_statistics, 3);
    rb_define_private_method(cDevice, "native_persistence_count", device_persistence_count, 2);
    rb_define_private_method(cDevice, "native_transaction", device_transaction, 1);
    rb_define_private_method(cDevice, "native_declared_workload", device_declared_workload, 3);
    rb_define_private_method(cDevice, "native_restore", device_restore, 1);
    rb_define_private_method(cDevice, "native_adopt", device_adopt, 7);
    rb_define_private_method(cDevice, "native_claims", device_claims, 1);
    rb_define_private_method(cDevice, "native_relinquish", device_relinquish, 4);
}
