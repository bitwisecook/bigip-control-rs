/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The reads and the deployment of Declarative Onboarding.
 */

#include "adaptor.h"

/* One read with a document or a task ID, or nil. It gives JSON. */
static VALUE
onboarding_read(VALUE self, int op, VALUE input, const char *what, VALUE timeout)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    wait_call call = {.op = op, .a = device->pointer, .b = arena_optional_text(memory, input, what),
                      .limit = limit_ms(timeout)};
    char *json = wait_for(&call, device->adaptor);
    RB_GC_GUARD(self);
    RB_GC_GUARD(holder);
    return owned_json(json);
}

static VALUE
device_onboarding_extension(VALUE self, VALUE timeout)
{
    return onboarding_read(self, OP_ONBOARDING_EXTENSION, Qnil, "", timeout);
}

static VALUE
device_onboarding_preview(VALUE self, VALUE document, VALUE timeout)
{
    return onboarding_read(self, OP_ONBOARDING_PREVIEW, document, "the document", timeout);
}

static VALUE
device_onboarding_changes(VALUE self, VALUE document, VALUE timeout)
{
    return onboarding_read(self, OP_ONBOARDING_CHANGES, document, "the document", timeout);
}

static VALUE
device_onboarding_task(VALUE self, VALUE id, VALUE timeout)
{
    return onboarding_read(self, OP_ONBOARDING_TASK, id, "the task ID", timeout);
}

static VALUE
device_onboarding_deployment(VALUE self, VALUE reviewed, VALUE document, VALUE request_id)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *text = arena_text(memory, reviewed, "the reviewed document");
    const bigip_secret_token token = arena_secret_token(memory, document);
    const char *id = arena_optional_text(memory, request_id, "the request ID");
    bigip_transaction *transaction = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_device_onboarding(device->pointer, text, &token, id, &transaction, &error);
    RB_GC_GUARD(holder);
    if (result != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    return transaction_value(transaction, device->adaptor);
}

void
define_onboarding_methods(void)
{
    rb_define_private_method(cDevice, "native_onboarding_extension", device_onboarding_extension, 1);
    rb_define_private_method(cDevice, "native_onboarding_preview", device_onboarding_preview, 2);
    rb_define_private_method(cDevice, "native_onboarding_changes", device_onboarding_changes, 2);
    rb_define_private_method(cDevice, "native_onboarding_task", device_onboarding_task, 2);
    rb_define_private_method(cDevice, "native_onboarding_deployment", device_onboarding_deployment, 3);
}
