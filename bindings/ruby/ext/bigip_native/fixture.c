/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * FixtureDevice.
 */

#include "adaptor.h"

/* ---------------------------------------------------------------- FixtureDevice */

static VALUE
fixture_with_pool(VALUE klass, VALUE pool, VALUE members)
{
    (void) klass;
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *name = arena_text(memory, pool, "the pool");
    members = rb_funcall(members, rb_intern("to_a"), 0);
    long count = RARRAY_LEN(members);
    bigip_fixture_member *list = arena_alloc(memory, sizeof(bigip_fixture_member) * (size_t) count);
    for (long i = 0; i < count; ++i) {
        VALUE member = rb_Array(rb_ary_entry(members, i));
        list[i].name = arena_text(memory, rb_ary_entry(member, 0), "the name of a member");
        list[i].ratio = NUM2LL(rb_ary_entry(member, 1));
    }
    bigip_fixture_device *device = NULL;
    bigip_error *error = NULL;
    if (bigip_fixture_device_pool(name, list, (size_t) count, &device, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    RB_GC_GUARD(members);
    RB_GC_GUARD(holder);
    return wrap(cFixtureDevice, &fixture_type, device, Qnil, Qnil);
}

static VALUE
fixture_verified(VALUE self)
{
    return wrap(cFixtureDevice, &fixture_type, bigip_fixture_device_verified(FIXTURE(self)->pointer), Qnil, Qnil);
}

static VALUE
fixture_add_monitor(VALUE self, VALUE name, VALUE interval)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    bool added = bigip_fixture_device_add_monitor(FIXTURE(self)->pointer, arena_text(memory, name, "the monitor"),
                                                  NUM2LL(interval));
    RB_GC_GUARD(holder);
    if (!added) {
        rb_raise(rb_eArgError, "the fixture did not add the monitor");
    }
    return self;
}

static VALUE
fixture_ratio(VALUE self, VALUE pool, VALUE member)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    int64_t ratio = 0;
    bool found = bigip_fixture_device_ratio(FIXTURE(self)->pointer, arena_text(memory, pool, "the pool"),
                                            arena_text(memory, member, "the member"), &ratio);
    RB_GC_GUARD(holder);
    return found ? LL2NUM(ratio) : Qnil;
}

/* Adds an access profile with a policy of two items. See bigip_fixture_device_add_portal. */
static VALUE
fixture_add_portal(VALUE self, VALUE profile)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    bool added = bigip_fixture_device_add_portal(FIXTURE(self)->pointer, arena_text(memory, profile, "the profile"));
    RB_GC_GUARD(holder);
    if (!added) {
        rb_raise(rb_eArgError, "the fixture did not add the portal");
    }
    return self;
}

/* Adds a virtual server that uses the profile, so traffic uses it. */
static VALUE
fixture_serve(VALUE self, VALUE virtual_server, VALUE profile)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    bool served = bigip_fixture_device_serve(FIXTURE(self)->pointer,
                                             arena_text(memory, virtual_server, "the virtual server"),
                                             arena_text(memory, profile, "the profile"));
    RB_GC_GUARD(holder);
    if (!served) {
        rb_raise(rb_eArgError, "the fixture did not add the virtual server");
    }
    return self;
}

/* The number of profiles of a virtual server. */
static VALUE
fixture_virtual_profiles(VALUE self, VALUE virtual_server)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = bigip_fixture_device_virtual_profiles(FIXTURE(self)->pointer,
                                                         arena_text(memory, virtual_server, "the virtual server"));
    RB_GC_GUARD(holder);
    return SIZET2NUM(count);
}

static VALUE
fixture_locks(VALUE self)
{
    return SIZET2NUM(bigip_fixture_device_locks(FIXTURE(self)->pointer));
}

static VALUE
fixture_has_password(VALUE self, VALUE monitor)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    bool found = bigip_fixture_device_has_password(FIXTURE(self)->pointer, arena_text(memory, monitor, "the monitor"));
    RB_GC_GUARD(holder);
    return found ? Qtrue : Qfalse;
}

static VALUE
fixture_commits(VALUE self)
{
    return UINT2NUM(bigip_fixture_device_commits(FIXTURE(self)->pointer));
}

static VALUE
fixture_writes(VALUE self)
{
    return ULL2NUM(bigip_fixture_device_writes(FIXTURE(self)->pointer));
}

static VALUE answer_of(VALUE data) {
    const bigip_rest_response *reply = (const bigip_rest_response *)data;
    VALUE headers = rb_ary_new();
    bigip_rest_header header;
    for (size_t i = 0; bigip_rest_response_header(reply, i, &header); ++i) {
        rb_ary_push(headers, rb_assoc_new(bytes_text(header.name), bytes_text(header.value)));
    }
    const bigip_bytes body = bigip_rest_response_body(reply);
    VALUE content = rb_str_new((const char *)body.data, (long)body.length);
    return rb_ary_new_from_args(3, UINT2NUM(bigip_rest_response_status(reply)), headers, content);
}

/* Gives a RestRequest of this call of the exchange to the fixture. Returns the answer as an
 * exchange gives it: the status, the headers and the body. */
static VALUE
fixture_answer(VALUE self, VALUE request)
{
    handle *device = FIXTURE(self);
    VALUE holder = rb_obj_is_kind_of(request, cRestRequest) ? rb_ivar_get(request, id_exchange) : Qnil;
    if (NIL_P(holder) || !rb_typeddata_is_kind_of(holder, &exchange_type)) {
        rb_raise(rb_eArgError, "the request is not from the library");
    }
    exchange *place = RTYPEDDATA_DATA(holder);
    if (place->request == NULL) {
        rb_raise(rb_eArgError, "the call of the exchange for this request ended");
    }
    const bigip_rest_response *reply = NULL;
    bigip_error *error = NULL;
    if (bigip_fixture_device_exchange(device->pointer, place->request, &reply, &error) !=
        BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    int state = 0;
    VALUE answer = rb_protect(answer_of, (VALUE)reply, &state);
    bigip_rest_response_free(reply);
    if (state != 0) {
        rb_jump_tag(state);
    }
    return answer;
}

void
define_fixture_methods(void)
{
    rb_define_private_method(rb_singleton_class(cFixtureDevice), "native_with_pool", fixture_with_pool, 2);
    rb_define_private_method(cFixtureDevice, "native_verified", fixture_verified, 0);
    rb_define_private_method(cFixtureDevice, "native_add_monitor", fixture_add_monitor, 2);
    rb_define_private_method(cFixtureDevice, "native_ratio", fixture_ratio, 2);
    rb_define_private_method(cFixtureDevice, "native_add_portal", fixture_add_portal, 1);
    rb_define_private_method(cFixtureDevice, "native_serve", fixture_serve, 2);
    rb_define_private_method(cFixtureDevice, "native_virtual_profiles", fixture_virtual_profiles, 1);
    rb_define_private_method(cFixtureDevice, "native_locks", fixture_locks, 0);
    rb_define_private_method(cFixtureDevice, "native_has_password", fixture_has_password, 1);
    rb_define_private_method(cFixtureDevice, "native_commits", fixture_commits, 0);
    rb_define_private_method(cFixtureDevice, "native_writes", fixture_writes, 0);
    rb_define_private_method(cFixtureDevice, "native_answer", fixture_answer, 1);
}
