/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Deployment of AS3 tenants, and of applications that FAST renders.
 */

#include "adaptor.h"

static VALUE cFastApplication;

static VALUE
planned(bigip_result result, bigip_transaction *transaction, bigip_error *error, VALUE adaptor)
{
    if (result != BIGIP_SUCCEEDED) {
        raise_error(error, adaptor, Qnil);
    }
    return transaction_value(transaction, adaptor);
}

static VALUE
device_as3_workload(VALUE self, VALUE declaration, VALUE tenant, VALUE owner, VALUE request_id)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *text = arena_text(memory, declaration, "the declaration");
    const char *name = arena_text(memory, tenant, "the tenant");
    const char *owner_text = arena_text(memory, owner, "the owner");
    const char *id = arena_optional_text(memory, request_id, "the request ID");
    bigip_transaction *transaction = NULL;
    bigip_error *error = NULL;
    bigip_result result =
        bigip_device_as3_workload(device->pointer, text, name, owner_text, id, &transaction, &error);
    RB_GC_GUARD(holder);
    return planned(result, transaction, error, device->adaptor);
}

static VALUE
device_as3_retirement(VALUE self, VALUE tenant, VALUE owner, VALUE request_id)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *name = arena_text(memory, tenant, "the tenant");
    const char *owner_text = arena_text(memory, owner, "the owner");
    const char *id = arena_optional_text(memory, request_id, "the request ID");
    bigip_transaction *transaction = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_device_as3_retirement(device->pointer, name, owner_text, id, &transaction, &error);
    RB_GC_GUARD(holder);
    return planned(result, transaction, error, device->adaptor);
}

static VALUE
device_fast_render(VALUE self, VALUE request, VALUE timeout)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    wait_call call = {.op = OP_FAST_RENDER, .a = device->pointer, .b = arena_text(memory, request, "the request"),
                      .limit = limit_ms(timeout)};
    bigip_fast_application *application = wait_for(&call, device->adaptor);
    RB_GC_GUARD(holder);
    VALUE object = wrap(cFastApplication, &fast_application_type, application, device->adaptor, Qnil);
    rb_ivar_set(object, rb_intern("@template"), str(bigip_fast_application_template(application)));
    rb_ivar_set(object, rb_intern("@tenant"), str(bigip_fast_application_tenant(application)));
    rb_ivar_set(object, rb_intern("@name"), str(bigip_fast_application_name(application)));
    rb_ivar_set(object, rb_intern("@declaration"), str(bigip_fast_application_declaration(application)));
    return rb_obj_freeze(object);
}

static VALUE
device_fast_workload(VALUE self, VALUE application, VALUE owner, VALUE request_id)
{
    handle *device = DEVICE(self);
    handle *rendered = unwrap(application, &fast_application_type, "BigIP::FastApplication");
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *owner_text = arena_text(memory, owner, "the owner");
    const char *id = arena_optional_text(memory, request_id, "the request ID");
    bigip_transaction *transaction = NULL;
    bigip_error *error = NULL;
    bigip_result result =
        bigip_device_fast_workload(device->pointer, rendered->pointer, owner_text, id, &transaction, &error);
    RB_GC_GUARD(holder);
    RB_GC_GUARD(application);
    return planned(result, transaction, error, device->adaptor);
}

static VALUE
device_fast_retirement(VALUE self, VALUE tenant, VALUE application, VALUE owner, VALUE request_id)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *tenant_text = arena_text(memory, tenant, "the tenant");
    const char *name = arena_text(memory, application, "the application");
    const char *owner_text = arena_text(memory, owner, "the owner");
    const char *id = arena_optional_text(memory, request_id, "the request ID");
    bigip_transaction *transaction = NULL;
    bigip_error *error = NULL;
    bigip_result result =
        bigip_device_fast_retirement(device->pointer, tenant_text, name, owner_text, id, &transaction, &error);
    RB_GC_GUARD(holder);
    return planned(result, transaction, error, device->adaptor);
}

static VALUE
transaction_compare(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_COMPARE, .subject = tx->pointer, .limit = limit_ms(timeout)};
    wait_for(&call, tx->adaptor);
    return self;
}

static VALUE
transaction_tenant_reviews(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_tenant_reviews *reviews = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_tenant_reviews(tx->pointer, &reviews, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    VALUE text = rb_utf8_str_new_cstr(bigip_tenant_reviews_json(reviews));
    bigip_tenant_reviews_free(reviews);
    return text;
}

static VALUE
run_temporary_files(VALUE self)
{
    handle *run = RUN(self);
    wait_call call = {.op = OP_TEMPORARY_FILES, .a = run->pointer};
    bigip_temporary_files *files = wait_for(&call, run->adaptor);
    VALUE text = rb_utf8_str_new_cstr(bigip_temporary_files_json(files));
    bigip_temporary_files_free(files);
    return text;
}

void
define_as3_methods(void)
{
    cFastApplication = rb_path2class("BigIP::FastApplication");
    rb_gc_register_mark_object(cFastApplication);
    rb_undef_alloc_func(cFastApplication);
    rb_define_private_method(cDevice, "native_as3_workload", device_as3_workload, 4);
    rb_define_private_method(cDevice, "native_as3_retirement", device_as3_retirement, 3);
    rb_define_private_method(cDevice, "native_fast_render", device_fast_render, 2);
    rb_define_private_method(cDevice, "native_fast_workload", device_fast_workload, 3);
    rb_define_private_method(cDevice, "native_fast_retirement", device_fast_retirement, 4);
    rb_define_private_method(cTransaction, "native_compare", transaction_compare, 1);
    rb_define_private_method(cTransaction, "native_tenant_reviews", transaction_tenant_reviews, 0);
    rb_define_private_method(cRun, "native_temporary_files", run_temporary_files, 0);
}
