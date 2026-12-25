/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The handles of the library in Ruby objects.
 */

#include "adaptor.h"

/* ---------------------------------------------------------------- handles */


static void
handle_mark(void *data)
{
    handle *self = data;
    rb_gc_mark(self->adaptor);
    rb_gc_mark(self->owner);
}

#define HANDLE_TYPE(variable, label, free_function)                                                  \
    static void variable##_free(void *data)                                                           \
    {                                                                                                 \
        handle *self = data;                                                                          \
        if (NIL_P(self->owner)) {                                                                     \
            free_function(self->pointer);                                                             \
        }                                                                                             \
        ruby_xfree(self);                                                                             \
    }                                                                                                 \
    const rb_data_type_t variable = {                                                                 \
        .wrap_struct_name = label, .function = {.dmark = handle_mark, .dfree = variable##_free}};

static void
adaptor_free(void *data)
{
    handle *self = data;
    bigip_adaptor_free(self->pointer);
    group_release(self->group);
    ruby_xfree(self);
}

const rb_data_type_t adaptor_type = {
    .wrap_struct_name = "BigIP::Adaptor", .function = {.dmark = handle_mark, .dfree = adaptor_free}};

HANDLE_TYPE(device_type, "BigIP::Device", bigip_device_free)
HANDLE_TYPE(key_type, "BigIP::Key", bigip_key_free)
HANDLE_TYPE(view_type, "BigIP::View::Handle", bigip_view_free)
HANDLE_TYPE(transaction_type, "BigIP::Transaction", bigip_transaction_free)
HANDLE_TYPE(prepared_type, "BigIP::Prepared", bigip_prepared_free)
HANDLE_TYPE(run_type, "BigIP::Run", bigip_run_free)
HANDLE_TYPE(outcome_type, "BigIP::Outcome", bigip_outcome_free)
HANDLE_TYPE(fixture_type, "BigIP::FixtureDevice", bigip_fixture_device_free)
HANDLE_TYPE(fast_application_type, "BigIP::FastApplication", bigip_fast_application_free)

VALUE
wrap(VALUE klass, const rb_data_type_t *type, void *pointer, VALUE adaptor, VALUE owner)
{
    handle *self = ALLOC(handle);
    self->pointer = pointer;
    self->adaptor = adaptor;
    self->owner = owner;
    self->group = NULL;
    return TypedData_Wrap_Struct(klass, type, self);
}

handle *
unwrap(VALUE object, const rb_data_type_t *type, const char *expected)
{
    if (!rb_typeddata_is_kind_of(object, type)) {
        rb_raise(rb_eTypeError, "expected a %s, not %s", expected, rb_obj_classname(object));
    }
    return RTYPEDDATA_DATA(object);
}

group *
adaptor_group(VALUE adaptor)
{
    return NIL_P(adaptor) ? NULL : ADAPTOR(adaptor)->group;
}
